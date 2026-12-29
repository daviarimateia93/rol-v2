//! The game's deterministic rules, shared by the client (which predicts with them,
//! milestone 14) and the server (which is the authority, milestone 13): walking on the ground,
//! one tick at a time; the walks the server tells and the clients follow; what a move goal may
//! be; the rules' version both sides compare; and a client's estimate of the server's clock,
//! which its predictions run on.
//!
//! A **functional core** (docs/CONVENTIONS.md, section 4): plain data and pure functions,
//! the next state computed from the previous one. No IO, threads, clock or global state
//! (section 6): time is the [`Tick`], a fixed step of 50 ms, never the system clock, and the
//! same state with the same commands gives the same next state. Nothing here is DDD: the
//! server's aggregates (milestone 13) will call these rules.
//!
//! **Floating-point practice.** Only glam's scalar types (`Vec2`, `Vec3`, never the SIMD
//! `Vec3A` or `Vec4`) and only `+`, `-`, `*`, `/` and `sqrt`, which IEEE 754 rounds
//! correctly, so every platform computes the same bits in practice; Rust never fuses a
//! multiply and an add on its own. No `sin`, `acos` or `powf`, whose last bit may differ
//! between platforms: the walkable slope is a tangent written as a literal and compared
//! with a squared gradient. This makes the client and the server agree in practice;
//! docs/CONVENTIONS.md, section 6, still promises nothing across platforms (the server is
//! the authority and corrects the client).

mod chase;
mod clock;
mod goal;
mod movement;
mod path;
mod prediction;
mod rules;
mod simulation;
mod tick;
mod walk;

pub use chase::{Chase, ChaseWalk};
pub use clock::{LEAD_MARGIN, MIRROR_MARGIN, ServerClock};
pub use goal::{GoalRefusal, MAX_GOAL_DISTANCE, check_goal};
pub use movement::{
    Movement, PLAYER_SPEED, StandRefusal, WALKABLE_SLOPE, is_walkable, stride_toward,
};
pub use path::monster_path;
pub use prediction::{Prediction, Reconciled, TOLERANCE};
pub use rules::RULES_VERSION;
pub use simulation::{Command, Order, Simulation};
pub use tick::{TICK, TICKS_PER_SECOND, Tick};
pub use walk::{Walk, WalkCursor};

#[cfg(test)]
mod test_ground;
