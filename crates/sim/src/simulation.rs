//! The simulated world, one tick at a time, and the commands that drive it.
//!
//! A command carries the tick it applies to: input queues it, and it is applied at the
//! start of that tick. A recorded list of commands replays the same match (docs/PLAN.md,
//! section 3: "record a match's inputs and replay them"), and milestone 14's prediction
//! replays the commands the server has not acknowledged yet from the server's state.

use glam::Vec2;
use rol_world::Ground;

use crate::movement::Movement;
use crate::tick::Tick;

/// What a command asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Order {
    /// Walk to this point on the ground (x, z): the new `move_goal`.
    WalkTo(Vec2),
}

/// An order and the tick it applies to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Command {
    pub tick: Tick,
    pub order: Order,
}

/// The state of the simulated world: for now one character on one cell of ground, alone and
/// without a network (the client runs it as the authority of a single player). A harness
/// for the client's single character, **not** the server's `Space` (the glossary's
/// authoritative simulation of a map, milestone 13), whose aggregates will call the same
/// rules ([`Movement`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Simulation {
    /// The tick the next step runs: also how many ticks have run.
    tick: Tick,
    character: Movement,
}

impl Simulation {
    /// The world at tick 0, with this character.
    pub fn new(character: Movement) -> Self {
        Self {
            tick: Tick::ZERO,
            character,
        }
    }

    /// The tick the next [`Self::step`] runs, which is how many ticks have run so far. A
    /// command for the next tick carries this number.
    pub fn tick(&self) -> Tick {
        self.tick
    }

    pub fn character(&self) -> &Movement {
        &self.character
    }

    /// The world one tick later: the commands for this tick ([`Self::tick`]) are applied at
    /// its start, in order, then the character takes its step on the ground. Commands for
    /// other ticks are not this tick's and change nothing.
    pub fn step(&self, commands: &[Command], ground: &(impl Ground + ?Sized)) -> Self {
        let character = commands
            .iter()
            .filter(|command| command.tick == self.tick)
            .fold(self.character, |character, command| match command.order {
                Order::WalkTo(goal) => character.walk_to(goal),
            });
        Self {
            tick: self.tick.next(),
            character: character.step(ground),
        }
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;
    use rol_world::Heightmap;

    use super::*;
    use crate::movement::PLAYER_SPEED;
    use crate::test_ground::{Hash, random_ground};

    fn walk_to(tick: u64, x: f32, z: f32) -> Command {
        Command {
            tick: Tick::new(tick),
            order: Order::WalkTo(Vec2::new(x, z)),
        }
    }

    #[test]
    fn a_command_applies_at_the_start_of_its_tick() {
        let ground = Heightmap::flat(33, 1.0, Vec2::ZERO, 0.0).expect("valid");
        let start = Simulation::new(
            Movement::standing(&ground, Vec2::new(4.0, 4.0), PLAYER_SPEED).expect("on the ground"),
        );
        assert_eq!(start.tick(), Tick::ZERO);
        // a command for tick 1 does nothing at tick 0
        let commands = [walk_to(1, 14.0, 4.0)];
        let first = start.step(&commands, &ground);
        assert_eq!(first.tick(), Tick::new(1));
        assert_eq!(first.character(), start.character());
        // at tick 1 it is applied, and the character already moves in that tick
        let second = first.step(&commands, &ground);
        assert_eq!(second.tick(), Tick::new(2));
        assert_eq!(second.character().position(), Vec3::new(4.25, 0.0, 4.0));
        assert_eq!(second.character().move_goal(), Some(Vec2::new(14.0, 4.0)));
        // later ticks without commands keep walking
        let third = second.step(&[], &ground);
        assert_eq!(third.character().position(), Vec3::new(4.5, 0.0, 4.0));
    }

    #[test]
    fn several_commands_in_one_tick_apply_in_order() {
        let ground = Heightmap::flat(33, 1.0, Vec2::ZERO, 0.0).expect("valid");
        let start = Simulation::new(
            Movement::standing(&ground, Vec2::new(4.0, 4.0), PLAYER_SPEED).expect("on the ground"),
        );
        let next = start.step(&[walk_to(0, 14.0, 4.0), walk_to(0, 4.0, 14.0)], &ground);
        assert_eq!(next.character().move_goal(), Some(Vec2::new(4.0, 14.0)));
    }

    /// The same starting state and the same commands at the same ticks give the same final
    /// state, bit for bit: a seeded list of goals over a seeded random ground, steep places
    /// and edges included, run twice.
    #[test]
    fn the_same_commands_give_the_same_world_bit_for_bit() {
        let ground = random_ground(97, 2024);
        let mut hash = Hash::new(7);
        let mut commands = Vec::new();
        let mut tick = 0;
        for _ in 0..200 {
            tick += 1 + u64::from(hash.next() % 40);
            // goals a little beyond the ground too, so some walks end at its edge
            let x = hash.next_f32() * 104.0 - 4.0;
            let z = hash.next_f32() * 104.0 - 4.0;
            commands.push(walk_to(tick, x, z));
        }
        let run = || {
            let character = Movement::standing(&ground, Vec2::new(48.0, 48.0), PLAYER_SPEED)
                .expect("on the ground");
            let mut world = Simulation::new(character);
            let (mut moved, mut stopped) = (0, 0);
            while world.tick().number() <= tick + 200 {
                let next = world.step(&commands, &ground);
                let here = world.character().position();
                if next.character().position() != here {
                    moved += 1;
                } else if next.character().move_goal().is_none()
                    && (world.character().is_walking()
                        || commands.iter().any(|command| command.tick == world.tick()))
                {
                    // told to walk, yet it did not move and its goal is gone: it stopped
                    // at steep ground or at the edge
                    stopped += 1;
                }
                world = next;
            }
            (world, moved, stopped)
        };
        let (first, moved, stopped) = run();
        let (second, _, _) = run();
        // the run walks for a good part of its ticks and stops at steep ground or at the
        // edge several times, so the test exercises every branch of the rule
        assert!(moved > 1000, "the character moved in only {moved} ticks");
        assert!(stopped >= 5, "the character stopped only {stopped} times");
        let bits = |world: &Simulation| {
            let p = world.character().position();
            let goal = world.character().move_goal().unwrap_or(Vec2::NAN);
            (
                world.tick(),
                [p.x, p.y, p.z, goal.x, goal.y].map(f32::to_bits),
            )
        };
        assert_eq!(bits(&first), bits(&second));
    }
}
