//! The game's domain (milestone 13): the authoritative rules of a space, in **DDD with a rich
//! model** (docs/CONVENTIONS.md, section 5). Pure and deterministic: no clock (time is the
//! [`rol_sim::Tick`], advanced by whoever runs the loop), no IO, no threads, no network and no
//! wire format. `rol-infrastructure` turns messages into calls on the [`Space`] and the
//! [`DomainEvent`]s it records into messages, at its boundary (docs/PLAN.md, section 2).
//!
//! The modules are layers (D11 (c); docs/CONVENTIONS.md, section 5.1, checked by
//! `cargo xtask arch`), lowest first: ids and value types (`id`, `name`), then rule contexts
//! (none yet: the walking rule lives in `rol-sim`), then aggregates (`player`), then the
//! [`Space`] on top, which owns every aggregate and orchestrates the operations between them.

mod id;
mod name;
mod player;
mod space;

pub use id::PlayerId;
pub use name::{InvalidName, MAX_NAME_LENGTH, PlayerName};
pub use player::{Player, PlayerFactory, SPAWN_POINT, TeleportDenial};
pub use space::{Area, DomainEvent, EnterDenial, LeaveDenial, Space, SpaceError, WalkToDenial};
