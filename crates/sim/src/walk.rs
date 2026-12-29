//! A walk as the server tells it (milestone 14, D1 (b)): instead of every player's position every
//! tick, the server says once "from tick T, this player walks from here to there at this speed",
//! and every client computes the walk itself, tick by tick, with the walking rule's own
//! arithmetic ([`stride_toward`]). A walk is a straight line at a constant speed, so where it is
//! at any tick follows from these few numbers **without the ground**: the ground only stops a
//! walk short of its goal, and the server tells that as a new walk without a goal.
//!
//! **The convention** (the expert review of D1): a walk's `start` is the tick whose step it
//! begins with, and `from` is where the character stands **before** that step. So the walk is at
//! `from` at tick `start - 1` and has taken its first stride at tick `start`. A command applied
//! at tick T (milestone 14, D3) changes the walk from tick T; a walk without a goal stands at
//! `from` from tick `start - 1` on.

use glam::{Vec2, Vec3};

use crate::movement::stride_toward;
use crate::tick::Tick;

/// A walk: from tick `start`, a character standing at `from` walks to `move_goal` (none: it
/// stands) at `speed` meters per second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Walk {
    /// The first tick whose step the walk takes.
    pub start: Tick,
    /// Where it stands before that step, on the ground (the server's height).
    pub from: Vec3,
    /// The point (x, z) it walks to; none when it stands.
    pub move_goal: Option<Vec2>,
    /// Meters per second, horizontally.
    pub speed: f32,
}

impl Walk {
    /// Standing still at `at` from tick `start` on.
    pub fn standing(start: Tick, at: Vec3, speed: f32) -> Self {
        Self {
            start,
            from: at,
            move_goal: None,
            speed,
        }
    }

    /// Follows the walk from its start: a cursor at tick `start - 1`, standing at `from`.
    pub fn follow(self) -> WalkCursor {
        WalkCursor {
            walk: self,
            tick: self.start.number().saturating_sub(1),
            here: Vec2::new(self.from.x, self.from.z),
            arrived: self.move_goal.is_none(),
        }
    }

    /// Where the walk is at `tick` (x, z), computed from its start. Before its start it is at
    /// `from`.
    pub fn horizontal_at(self, tick: u64) -> Vec2 {
        let mut cursor = self.follow();
        cursor.advance_to(tick);
        cursor.here()
    }
}

/// A walk followed tick by tick, for a mirror that draws it every frame: advancing it costs only
/// the ticks since the last call, never the whole walk again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WalkCursor {
    walk: Walk,
    /// The tick `here` is the walk's position at.
    tick: u64,
    here: Vec2,
    /// It stands on its goal (or has none): later ticks do not move it.
    arrived: bool,
}

impl WalkCursor {
    /// The walk followed.
    pub fn walk(&self) -> Walk {
        self.walk
    }

    /// The tick the cursor is at.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// Where the walk is at [`Self::tick`] (x, z).
    pub fn here(&self) -> Vec2 {
        self.here
    }

    /// Whether the walk has reached its goal (or stands).
    pub fn arrived(&self) -> bool {
        self.arrived
    }

    /// Moves the cursor forward to `tick`, one stride a tick by the walking rule's arithmetic;
    /// a tick before the cursor's leaves it where it is (a cursor never goes back: follow the
    /// walk again for an earlier tick).
    pub fn advance_to(&mut self, tick: u64) {
        while self.tick < tick && !self.arrived {
            let goal = self
                .walk
                .move_goal
                .expect("a walk that has not arrived has a goal");
            let (next, arrives) = stride_toward(self.here, goal, self.walk.speed);
            self.here = next;
            self.arrived = arrives;
            self.tick += 1;
        }
        self.tick = self.tick.max(tick);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movement::{Movement, PLAYER_SPEED};
    use crate::test_ground::{Hash, from_function, random_ground};

    /// The walk's arithmetic is the walking rule's: on flat and uneven ground, wherever the rule
    /// does not stop the walk, following the walk gives the same (x, z), tick by tick and bit for
    /// bit, as stepping a `Movement` (milestone 14, D1 (b)).
    #[test]
    fn the_walks_arithmetic_matches_the_servers_step() {
        let flat = from_function(97, Vec2::ZERO, |_, _| 3.0);
        let uneven = random_ground(97, 77);
        let mut hash = Hash::new(19);
        let mut compared = 0;
        for ground in [&flat, &uneven] {
            for _ in 0..40 {
                let start = Vec2::new(10.0 + hash.next_f32() * 76.0, 10.0 + hash.next_f32() * 76.0);
                let goal = Vec2::new(10.0 + hash.next_f32() * 76.0, 10.0 + hash.next_f32() * 76.0);
                let Some(standing) = Movement::standing(ground, start, PLAYER_SPEED) else {
                    continue;
                };
                let mut movement = standing.walk_to(goal);
                let walk = Walk {
                    start: Tick::new(100),
                    from: movement.position(),
                    move_goal: movement.move_goal(),
                    speed: PLAYER_SPEED,
                };
                let mut cursor = walk.follow();
                assert_eq!(cursor.tick(), 99);
                let mut tick = 99;
                while movement.is_walking() {
                    let before = movement;
                    movement = movement.step(ground);
                    tick += 1;
                    if movement.position() == before.position() {
                        // stopped short by the ground: the server would tell a new walk
                        break;
                    }
                    cursor.advance_to(tick);
                    let p = movement.position();
                    let bits = |v: Vec2| [v.x.to_bits(), v.y.to_bits()];
                    assert_eq!(
                        bits(cursor.here()),
                        bits(Vec2::new(p.x, p.z)),
                        "tick {tick}"
                    );
                    assert_eq!(walk.horizontal_at(tick), cursor.here());
                    compared += 1;
                }
                if !movement.is_walking() && movement.position().x == goal.x {
                    assert!(cursor.arrived());
                }
            }
        }
        assert!(compared > 2000, "only {compared} ticks compared");
    }

    #[test]
    fn a_walk_without_a_goal_stands_and_a_cursor_never_goes_back() {
        let standing = Walk::standing(Tick::new(5), Vec3::new(1.0, 2.0, 3.0), PLAYER_SPEED);
        assert_eq!(standing.horizontal_at(0), Vec2::new(1.0, 3.0));
        assert_eq!(standing.horizontal_at(500), Vec2::new(1.0, 3.0));
        let walk = Walk {
            move_goal: Some(Vec2::new(11.0, 3.0)),
            ..standing
        };
        // at its start minus one it stands at `from`; each tick after, one stride of 0.25 m
        assert_eq!(walk.horizontal_at(4), Vec2::new(1.0, 3.0));
        assert_eq!(walk.horizontal_at(5), Vec2::new(1.25, 3.0));
        assert_eq!(walk.horizontal_at(8), Vec2::new(2.0, 3.0));
        // 10 m: 40 strides, arriving at tick 44 and staying there
        assert_eq!(walk.horizontal_at(44), Vec2::new(11.0, 3.0));
        assert_eq!(walk.horizontal_at(1000), Vec2::new(11.0, 3.0));
        let mut cursor = walk.follow();
        cursor.advance_to(10);
        let at_ten = cursor.here();
        cursor.advance_to(7);
        assert_eq!((cursor.tick(), cursor.here()), (10, at_ten));
        assert!(!cursor.arrived());
        cursor.advance_to(44);
        assert!(cursor.arrived());
    }
}
