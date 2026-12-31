//! Wire protocol shared by the client, the bot and the server (milestone 13).
//!
//! This crate describes what travels on a connection and turns it into bytes and back, as
//! **pure functions over bytes**: no socket, no thread, no game rule. The server
//! (`rol-infrastructure`), the bot (`rol-bot`) and the client (`rol-client`'s `net`) all read
//! and write through the same code, so the end-to-end test, which runs the server and bots,
//! also runs the reading the client does.
//!
//! A connection carries, in order:
//!
//! 1. a [`Preamble`] each way: magic bytes and the protocol's version in a layout that never
//!    changes (D15), so two programs of different versions can always tell each other so;
//! 2. then **messages** ([`ClientMessage`], [`ServerMessage`]), each behind a length prefix
//!    (D16: "message" is the network's unit; "frame" means only the render frame), encoded with
//!    `postcard` (D2): [`encode`] writes one, a [`MessageReader`] takes the bytes as they arrive
//!    and gives whole messages back, whatever the split of the reads.
//!
//! It also holds a **network conditioner** (milestone 14, D9): a pure model of a connection's
//! latency, jitter and loss, which the client, the bots and the tests put around their links.
//!
//! The server never trusts what it reads (docs/CONVENTIONS.md, section 10): a length over the
//! reader's limit is refused before the message is read, a message that does not decode, or
//! leaves bytes over, is an error, never a panic.

mod codec;
mod conditioner;
mod handshake;
mod messages;
mod preamble;

pub use codec::{LENGTH_PREFIX_SIZE, MessageReader, ReadError, encode, encode_to_vec};
pub use conditioner::{Conditioner, Conditions};
pub use handshake::{HandshakeError, Welcome, hello, read_answer};
pub use messages::{
    ACTIVE_SKILL_SLOTS, Action, ActorId, ActorKind, ActorPresent, AmmoCategory, Attribute,
    BAG_SLOTS, BagEntry, BagEntryIdentity, CastOutcome, CastPhase, CastState, ClientMessage,
    CommandOutcome, CommandRefusal, DisconnectReason, DropId, EffectKind, EffectState,
    EquipmentAction, EquipmentOutcome, EquipmentWear, GameMasterOrder, HandStats, InventoryState,
    ItemState, MeleeOutcome, MeleePresentation, PASSIVE_SLOTS, PassiveState, Point, Position,
    ProgressionState, ProjectileEnd, ProjectileId, ProjectileLaunch, ProjectileResult,
    RejectReason, ServerMessage, SkillCooldown, SkillState, SocketState, StackState, WalkState,
};
pub use preamble::{PREAMBLE_MAGIC, PREAMBLE_SIZE, Preamble, PreambleError};

/// The protocol's version, carried by the [`Preamble`]. Bumped on every incompatible change to
/// the messages: 1 was the skeleton before a codec; 2 is milestone 13's; 3 is milestone 14's
/// (walks instead of states, commands tagged with their tick, pings, the rules' version);
/// 4 checks the combat tables during the handshake; 5 adds character facing; 6 adds skill
/// executions, explicit actions and equipment; 7 adds explicit melee outcomes and maximum health;
/// 8 adds resolved strike presentation and revisioned hand stats; 9 adds owner progression,
/// allocation and promotion intents, and public vitality changes.
/// 10 adds passive purchases and private passive rank and activation state.
/// 11 adds actor and self casts, private readiness and outcomes, and public timed effects.
/// 12 adds ranged attack release, flight resolution and a private terrain denial.
/// 13 adds stackable items, consumable intents and loaded ammunition.
pub const PROTOCOL_VERSION: u32 = 14;
