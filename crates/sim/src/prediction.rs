//! A client's prediction of its own character, and its reconciliation with the server's word
//! (milestone 14, D4 (x)): the pure, deterministic core the game client and the bots share, so the
//! end-to-end tests run the very reconciliation the client runs.
//!
//! **Prediction.** A click does not wait for the server: the client tags it with the tick it will
//! apply at (D3), sends it, and applies it **at once** to its own `Movement`, which it steps with
//! the same walking rule on its own ground, ahead of the server by its lead. The commands the
//! server has not acknowledged yet are kept by tick.
//!
//! **Reconciliation.** The server's word about the own character arrives later: its walk from a
//! tick (a walk it started, a stop, a teleport). The client takes that state, **replays** the
//! commands not yet acknowledged from it, with the same functions, up to its own tick, and
//! compares the result with what it had predicted. Same rule, same ground, same ticks: usually the
//! same bits, and nothing shows. Otherwise (a command that arrived late, a goal refused where the
//! ground differs) the prediction takes the replayed state, and the correction is counted; a
//! difference within [`TOLERANCE`] is not one (docs/CONVENTIONS.md, section 6: an ARM client and
//! an x86 server may differ in a last bit).
//!
//! **Ground not loaded** (D4 (α)): a client walks on the cells it has loaded. A step that would
//! need ground it has not loaded does not happen in the prediction: it is **held** there, the
//! client draws the server's word instead, and the next reconciliation tries again once the ground
//! is there. A teleport is never predicted: it resets the prediction to where the server put the
//! character, the commands tagged before it dropped.

use std::collections::VecDeque;

use glam::{Vec2, Vec3};
use rol_world::Ground;

use crate::movement::{Movement, stride_toward};
use crate::walk::Walk;

/// A difference between the replayed and the predicted position, in meters, that is not a
/// correction (D4 (2)): far above a last bit's, far below what can be seen.
pub const TOLERANCE: f32 = 0.001;

/// What a reconciliation did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reconciled {
    /// Whether the prediction was wrong: it now holds the replayed state.
    pub corrected: bool,
    /// The predicted position before and after.
    pub before: Vec3,
    pub after: Vec3,
}

/// One step of the walking rule, unless it needs ground the client has not loaded (`loaded` says
/// whether a point (x, z) is on a loaded cell, or outside the region, where "no ground" is the
/// truth): then `None`, the prediction holding.
fn step_on_loaded(
    movement: Movement,
    ground: &(impl Ground + ?Sized),
    loaded: &impl Fn(Vec2) -> bool,
) -> Option<Movement> {
    let Some(goal) = movement.move_goal() else {
        return Some(movement);
    };
    let at = movement.position();
    let here = Vec2::new(at.x, at.z);
    let (next, _) = stride_toward(here, goal, movement.speed());
    (loaded(here) && loaded(next)).then(|| movement.step(ground))
}

/// The own character as the client predicts it.
#[derive(Debug, Clone, PartialEq)]
pub struct Prediction {
    /// The server's word: its walk, the state before its `start` tick's step.
    base: Walk,
    /// The commands not acknowledged yet, by the tick they are tagged with: (tick, goal).
    pending: VecDeque<(u64, Vec2)>,
    /// The predicted state at `tick` (after that tick's step), and at the tick before.
    tick: u64,
    predicted: Movement,
    previous: Movement,
    /// A step needed ground not loaded: the prediction stands still where it was.
    held: bool,
    corrections: u64,
}

impl Prediction {
    /// The prediction from the server's word about the own character (the welcome's walk),
    /// standing at the walk's start, at the tick before it.
    pub fn new(walk: Walk) -> Self {
        let movement = Movement::described(walk.from, walk.move_goal, walk.speed);
        Self {
            base: walk,
            pending: VecDeque::new(),
            tick: walk.start.number().saturating_sub(1),
            predicted: movement,
            previous: movement,
            held: false,
            corrections: 0,
        }
    }

    /// The tick of the predicted state.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// The predicted state at [`Self::tick`].
    pub fn movement(&self) -> Movement {
        self.predicted
    }

    /// The predicted state at the tick before, for drawing between the two.
    pub fn previous(&self) -> Movement {
        self.previous
    }

    /// Whether the prediction is held at ground not loaded (D4 (α)).
    pub fn held(&self) -> bool {
        self.held
    }

    /// The corrections so far.
    pub fn corrections(&self) -> u64 {
        self.corrections
    }

    /// The commands not acknowledged yet: (tick, goal).
    pub fn pending(&self) -> impl ExactSizeIterator<Item = (u64, Vec2)> + '_ {
        self.pending.iter().copied()
    }

    /// The server's word the prediction replays from.
    pub fn base(&self) -> Walk {
        self.base
    }

    /// A command: walk to `goal` from tick `tick`, which must be after the predicted tick (it is
    /// applied when the prediction steps that tick: the client tags a click with the next tick).
    pub fn command(&mut self, tick: u64, goal: Vec2) {
        debug_assert!(tick > self.tick, "a command for a tick already predicted");
        self.pending.push_back((tick, goal));
    }

    /// `movement` with the commands of tick `tick` applied, in order; commands tagged before
    /// `first` (the base's start), which the server has not acknowledged, apply at it.
    fn with_commands(&self, mut movement: Movement, tick: u64, first: u64) -> Movement {
        for &(tagged, goal) in &self.pending {
            if tagged == tick || (tick == first && tagged < first) {
                movement = movement.walk_to(goal);
            }
        }
        movement
    }

    /// Steps the prediction up to `tick`, applying each tick's commands first. Never goes back.
    pub fn advance_to(
        &mut self,
        tick: u64,
        ground: &(impl Ground + ?Sized),
        loaded: &impl Fn(Vec2) -> bool,
    ) {
        while self.tick < tick {
            let next = self.tick + 1;
            let commanded = self.with_commands(self.predicted, next, self.base.start.number());
            match step_on_loaded(commanded, ground, loaded) {
                Some(stepped) => {
                    self.previous = self.predicted;
                    self.predicted = stepped;
                    self.held = false;
                }
                None => {
                    // held: it stands where it is, its goal kept for when the ground arrives
                    self.previous = commanded;
                    self.predicted = commanded;
                    self.held = true;
                }
            }
            self.tick = next;
        }
    }

    /// The server's word changed: the own character's walk from its start tick (D1 (b)).
    pub fn server_speed(&self) -> f32 {
        self.base.speed
    }

    pub fn server_walk(&mut self, walk: Walk) {
        self.base = walk;
    }

    /// The server acknowledged the commands tagged up to `tagged` (applied or refused): they are
    /// part of its word now, or never will be.
    pub fn acknowledged(&mut self, tagged: u64) {
        self.pending.retain(|&(tick, _)| tick > tagged);
    }

    /// The server teleported the own character to `position` at `tick` (never predicted): the
    /// prediction stands there from then on, the commands tagged before it dropped.
    pub fn teleported(&mut self, position: Vec3, tick: u64) {
        let speed = self.base.speed;
        self.base = Walk::standing(crate::Tick::new(tick + 1), position, speed);
        self.pending.retain(|&(tagged, _)| tagged > tick);
        let standing = Movement::described(position, None, speed);
        self.predicted = standing;
        self.previous = standing;
        self.held = false;
        self.tick = self.tick.max(tick);
    }

    /// Replays the server's word and the commands not acknowledged up to the predicted tick, and
    /// takes the result if the prediction was wrong (beyond [`TOLERANCE`], or another goal).
    pub fn reconcile(
        &mut self,
        ground: &(impl Ground + ?Sized),
        loaded: &impl Fn(Vec2) -> bool,
    ) -> Reconciled {
        let before = self.predicted.position();
        let first = self.base.start.number();
        let mut replayed =
            Movement::described(self.base.from, self.base.move_goal, self.base.speed);
        // the base is the state before its start's step: its start's commands are in it, but
        // a command of that tick not acknowledged yet is applied again (the same goal: no change)
        let mut previous = replayed;
        let mut held = false;
        let target = self.tick.max(first.saturating_sub(1));
        let mut tick = first.saturating_sub(1);
        while tick < target {
            let next = tick + 1;
            let commanded = self.with_commands(replayed, next, first);
            previous = replayed;
            replayed = match step_on_loaded(commanded, ground, loaded) {
                Some(stepped) => stepped,
                None => {
                    held = true;
                    commanded
                }
            };
            tick = next;
        }
        let moved = replayed.position().distance(before);
        let corrected = moved > TOLERANCE || replayed.move_goal() != self.predicted.move_goal();
        if corrected {
            self.corrections += 1;
        }
        if corrected || replayed.speed() != self.predicted.speed() {
            self.predicted = replayed;
            self.previous = previous;
        }
        self.held = held;
        self.tick = target;
        Reconciled {
            corrected,
            before,
            after: self.predicted.position(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::movement::PLAYER_SPEED;
    use crate::test_ground::{Hash, from_function, random_ground};
    use crate::tick::Tick;

    fn everywhere(_: Vec2) -> bool {
        true
    }

    /// A server of one player, as the domain runs it: commands applied at their tick (or later),
    /// one step a tick, and its walk told from the state after the tick's commands (D12 (a)).
    struct Server {
        movement: Movement,
        tick: u64,
    }

    impl Server {
        /// Runs tick `tick + 1` with `commands`, returning its walk if it changed.
        fn step(&mut self, commands: &[Vec2], ground: &(impl Ground + ?Sized)) -> Option<Walk> {
            let start = self.tick + 1;
            for &goal in commands {
                self.movement = self.movement.walk_to(goal);
            }
            let before = self.movement;
            self.movement = self.movement.step(ground);
            self.tick = start;
            let stopped = before.move_goal().is_some_and(|goal| {
                let p = self.movement.position();
                self.movement.move_goal().is_none() && Vec2::new(p.x, p.z) != goal
            });
            let walk = |move_goal| Walk {
                start: Tick::new(start),
                from: before.position(),
                move_goal,
                speed: PLAYER_SPEED,
            };
            if stopped {
                Some(walk(None))
            } else if !commands.is_empty() {
                Some(walk(before.move_goal()))
            } else {
                None
            }
        }
    }

    /// The scenario of the reconciliation tests: seeded hills, a seeded list of clicks a few ticks
    /// apart, and a network that delivers each click `delay(k)` ticks after its tag (0: in time)
    /// and the server's word `lag` ticks after it happened. Returns the client's prediction and
    /// the server at the end, and the commands that arrived late.
    fn play(delay: impl Fn(usize) -> u64, lag: u64) -> (Prediction, Server, usize) {
        let ground = random_ground(97, 404);
        let start = Vec2::new(48.0, 48.0);
        let standing = Movement::standing(&ground, start, PLAYER_SPEED).expect("ground");
        let mut server = Server {
            movement: standing,
            tick: 10,
        };
        let mut prediction = Prediction::new(Walk::standing(
            Tick::new(11),
            standing.position(),
            PLAYER_SPEED,
        ));
        let mut hash = Hash::new(31);
        // the client is `lead` ticks ahead of the server
        let lead = 4;
        let mut clicks = Vec::new();
        let mut tag = 11 + lead;
        for k in 0..40 {
            tag += 3 + u64::from(hash.next() % 12);
            let goal = Vec2::new(hash.next_f32() * 90.0 + 3.0, hash.next_f32() * 90.0 + 3.0);
            // sent when the client steps its tag, `lead` server ticks before it, and arriving
            // `delay(k)` ticks later
            clicks.push((tag, tag - lead + delay(k), goal));
        }
        let mut late = 0;
        // (the tick the server's word reaches the client, the walk, the acknowledged tag)
        let mut on_the_wire: VecDeque<(u64, Option<Walk>, Option<u64>)> = VecDeque::new();
        for server_tick in 11..(tag + 200) {
            // the client, `lead` ticks ahead: clicks of its next tick, then its step
            let client_tick = server_tick + lead;
            for &(tagged, _, goal) in clicks.iter().filter(|click| click.0 == client_tick) {
                prediction.command(tagged, goal);
            }
            prediction.advance_to(client_tick, &ground, &everywhere);
            // the server: each click at its tick, or at the tick after it arrived if late
            let applied: Vec<(u64, Vec2)> = clicks
                .iter()
                .filter(|&&(tagged, reached, _)| tagged.max(reached) == server_tick)
                .map(|&(tagged, _, goal)| (tagged, goal))
                .collect();
            late += applied
                .iter()
                .filter(|&&(tagged, _)| tagged < server_tick)
                .count();
            let goals: Vec<Vec2> = applied.iter().map(|&(_, goal)| goal).collect();
            let walk = server.step(&goals, &ground);
            let acknowledged = applied.iter().map(|&(tagged, _)| tagged).max();
            if walk.is_some() || acknowledged.is_some() {
                on_the_wire.push_back((server_tick + lag, walk, acknowledged));
            }
            // the client reads what reached it by now: the walk, then the acknowledgement
            let mut heard = false;
            while on_the_wire
                .front()
                .is_some_and(|&(reaches, ..)| reaches <= server_tick)
            {
                let (_, walk, acknowledged) = on_the_wire.pop_front().expect("on the wire");
                if let Some(walk) = walk {
                    prediction.server_walk(walk);
                }
                if let Some(tagged) = acknowledged {
                    prediction.acknowledged(tagged);
                }
                heard = true;
            }
            if heard {
                prediction.reconcile(&ground, &everywhere);
            }
        }
        (prediction, server, late)
    }

    fn bits(movement: Movement) -> [u32; 3] {
        movement.position().to_array().map(f32::to_bits)
    }

    /// When every command reaches the server in time, the prediction is the server's word bit for
    /// bit at every reconciliation, and nothing is ever corrected (D4).
    #[test]
    fn an_authoritative_standing_walk_changes_the_speed_of_the_next_prediction() {
        let ground = from_function(33, Vec2::ZERO, |_, _| 0.0);
        let feet = Vec3::new(10.0, 0.0, 10.0);
        let mut prediction = Prediction::new(Walk::standing(Tick::new(1), feet, 4.8));
        prediction.server_walk(Walk::standing(Tick::new(1), feet, 5.2));
        assert!(!prediction.reconcile(&ground, &|_| true).corrected);
        assert_eq!(prediction.movement().speed(), 5.2);
        prediction.command(1, Vec2::new(20.0, 10.0));
        prediction.advance_to(1, &ground, &|_| true);
        assert_eq!(prediction.movement().position().x, 10.0 + 5.2 / 20.0);
    }

    #[test]
    fn a_prediction_in_time_is_never_corrected() {
        let (prediction, server, late) = play(|_| 2, 3);
        assert_eq!(late, 0);
        assert_eq!(prediction.corrections(), 0);
        // the client is ahead: replay the server to the client's tick by stepping it alone
        let mut caught_up = server.movement;
        for _ in server.tick..prediction.tick() {
            caught_up = caught_up.step(&random_ground(97, 404));
        }
        assert_eq!(bits(prediction.movement()), bits(caught_up));
        assert_eq!(prediction.pending().len(), 0);
    }

    /// A command that reaches the server after its tick is applied later there: the client's
    /// prediction was wrong, the replay from the server's word puts it where the server is, and
    /// the correction is counted, every correction explained by a late command.
    #[test]
    fn a_late_command_is_replayed_from_the_servers_state() {
        let (prediction, server, late) = play(|k| if k % 5 == 2 { 9 } else { 2 }, 3);
        assert!(late >= 5, "{late} late commands");
        assert!(prediction.corrections() >= 1, "corrected");
        // a late command is corrected when its walk arrives, and at most once more if another
        // word of the server came first (the replay then guessed it at that word's tick)
        assert!(
            prediction.corrections() <= 2 * late as u64,
            "{} corrections for {late} late commands",
            prediction.corrections()
        );
        let mut caught_up = server.movement;
        for _ in server.tick..prediction.tick() {
            caught_up = caught_up.step(&random_ground(97, 404));
        }
        assert_eq!(bits(prediction.movement()), bits(caught_up));
    }

    /// A difference within the tolerance (a last bit, across platforms) is not a correction; one
    /// beyond it is.
    #[test]
    fn a_difference_within_the_tolerance_is_not_a_correction() {
        let ground = from_function(65, Vec2::ZERO, |_, _| 0.0);
        let walk = Walk::standing(Tick::new(5), Vec3::new(10.0, 0.0, 10.0), PLAYER_SPEED);
        let mut prediction = Prediction::new(walk);
        prediction.advance_to(20, &ground, &everywhere);
        // the server says it stood half a millimeter away
        prediction.server_walk(Walk {
            from: Vec3::new(10.0005, 0.0, 10.0),
            ..walk
        });
        assert!(!prediction.reconcile(&ground, &everywhere).corrected);
        assert_eq!(prediction.movement().position(), Vec3::new(10.0, 0.0, 10.0));
        // and then a centimeter
        prediction.server_walk(Walk {
            from: Vec3::new(10.01, 0.0, 10.0),
            ..walk
        });
        let reconciled = prediction.reconcile(&ground, &everywhere);
        assert!(reconciled.corrected);
        assert_eq!(reconciled.after, Vec3::new(10.01, 0.0, 10.0));
        assert_eq!(prediction.corrections(), 1);
    }

    /// A goal the server refused (where the client's ground differs) is corrected: the refusal
    /// acknowledges the command, the replay walks without it, and the prediction stands where the
    /// server's word has it.
    #[test]
    fn a_refused_goal_is_corrected() {
        let ground = from_function(65, Vec2::ZERO, |_, _| 0.0);
        let walk = Walk::standing(Tick::new(5), Vec3::new(10.0, 0.0, 10.0), PLAYER_SPEED);
        let mut prediction = Prediction::new(walk);
        prediction.command(6, Vec2::new(30.0, 10.0));
        prediction.advance_to(12, &ground, &everywhere);
        assert_ne!(prediction.movement().position(), walk.from);
        // refused: no walk from the server, the command acknowledged
        prediction.acknowledged(6);
        let reconciled = prediction.reconcile(&ground, &everywhere);
        assert!(reconciled.corrected);
        assert_eq!(reconciled.after, walk.from);
        assert_eq!(prediction.movement().move_goal(), None);
        assert_eq!(prediction.corrections(), 1);
    }

    /// A teleport is never predicted: it drops the commands tagged before it and puts the
    /// prediction where the server says, standing; a command after it is kept.
    #[test]
    fn a_teleport_drops_the_pending_commands() {
        let ground = from_function(65, Vec2::ZERO, |_, _| 0.0);
        let walk = Walk::standing(Tick::new(5), Vec3::new(10.0, 0.0, 10.0), PLAYER_SPEED);
        let mut prediction = Prediction::new(walk);
        prediction.command(6, Vec2::new(30.0, 10.0));
        prediction.command(12, Vec2::new(10.0, 30.0));
        prediction.advance_to(8, &ground, &everywhere);
        prediction.command(20, Vec2::new(40.0, 40.0));
        prediction.teleported(Vec3::new(50.0, 0.0, 50.0), 15);
        assert_eq!(
            prediction.pending().collect::<Vec<_>>(),
            [(20, Vec2::new(40.0, 40.0))]
        );
        assert_eq!(prediction.movement().position(), Vec3::new(50.0, 0.0, 50.0));
        assert_eq!(prediction.movement().move_goal(), None);
        assert_eq!(prediction.tick(), 15);
        prediction.advance_to(19, &ground, &everywhere);
        assert_eq!(prediction.movement().position(), Vec3::new(50.0, 0.0, 50.0));
        // the command of tick 20 applies at its step
        prediction.advance_to(20, &ground, &everywhere);
        assert_eq!(
            prediction.movement().move_goal(),
            Some(Vec2::new(40.0, 40.0))
        );
        assert_ne!(prediction.movement().position(), Vec3::new(50.0, 0.0, 50.0));
        // nothing to correct: the server's word is the teleport, the command replayed on it
        assert!(!prediction.reconcile(&ground, &everywhere).corrected);
    }

    /// A step onto ground not loaded is held (D4 (α)); with the ground loaded, the next
    /// reconciliation walks on.
    #[test]
    fn prediction_holds_at_ground_not_loaded() {
        let ground = from_function(65, Vec2::ZERO, |_, _| 0.0);
        let walk = Walk {
            move_goal: Some(Vec2::new(40.0, 10.0)),
            ..Walk::standing(Tick::new(5), Vec3::new(10.0, 0.0, 10.0), PLAYER_SPEED)
        };
        let mut prediction = Prediction::new(walk);
        let below_20 = |at: Vec2| at.x < 20.0;
        // 30 m at 0.25 m a tick: 120 ticks from tick 5, so tick 200 is past the arrival
        prediction.advance_to(200, &ground, &below_20);
        assert!(prediction.held());
        let at = prediction.movement().position();
        assert!(at.x < 20.0 && at.x >= 19.75, "{at}");
        assert_eq!(
            prediction.movement().move_goal(),
            Some(Vec2::new(40.0, 10.0))
        );
        // the ground arrives: the replay walks the whole way, the server's walk
        let reconciled = prediction.reconcile(&ground, &everywhere);
        assert!(!prediction.held());
        assert!(reconciled.corrected);
        assert_eq!(reconciled.after, Vec3::new(40.0, 0.0, 10.0));
    }

    /// The same inputs give the same prediction, bit for bit (docs/CONVENTIONS.md, section 6).
    #[test]
    fn the_same_inputs_give_the_same_prediction() {
        let delay = |k: usize| [2, 9, 2, 2, 14][k % 5];
        let (first, ..) = play(delay, 3);
        let (second, ..) = play(delay, 3);
        assert_eq!(first, second);
    }
}
