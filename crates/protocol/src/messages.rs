//! The messages, version 2 (milestone 13). Plain data with primitives and ids only: the server
//! translates them into domain commands, and domain events and state into them, at its boundary
//! (docs/PLAN.md, section 2); nothing here is a rule.
//!
//! **Changing a message changes the wire format**: bump [`crate::PROTOCOL_VERSION`], and the
//! fixed-bytes test (`messages_encode_to_their_recorded_bytes`) fails until its recorded bytes
//! are updated on purpose. `postcard` writes an enum's variant as its index, so variants are
//! only ever added at the end within one version.

use serde::{Deserialize, Serialize};

/// A player's id on the wire: the server's ids only go up and are never reused, so a late
/// message about a player who left never reaches another one.
pub type PlayerId = u64;

/// A point in the region, in meters (positions are `f32` until milestone 14 quantizes them).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// Messages sent by a client (the game or a bot).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ClientMessage {
    /// The first message, after the preamble: who the client is and which data it has. The
    /// server answers `Welcome` or `Rejected`.
    Hello {
        /// The cooked region's `source` stamp (milestone 13, D8 (a)): both sides must walk on
        /// the same ground.
        data_hash: u64,
        name: String,
    },
    /// Walk to this point on the ground (x, z): the `move_goal`, movement as intent, never a
    /// position. The server applies it at its next tick.
    WalkTo { x: f32, z: f32 },
    /// A game master's order, accepted only from a name the server lists (D9 (iii)).
    GameMaster(GameMasterOrder),
    /// Nothing to say, but still here: sent after a while without any other message, so the
    /// server's idle limit tells a silent client from a lost one (D8).
    KeepAlive,
}

/// What a game master may order from the game (D9 (iii)); the server's console has more.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum GameMasterOrder {
    /// Teleport oneself to this point (x, z), on walkable ground.
    TeleportSelf { x: f32, z: f32 },
}

/// A player as others are told about it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerPresent {
    pub id: PlayerId,
    pub name: String,
    pub position: Position,
}

/// A player's part of the state: where it stands at the state's tick.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlayerState {
    pub id: PlayerId,
    pub position: Position,
}

/// Messages sent by the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ServerMessage {
    /// The answer to an accepted `Hello`: the client's own player, the server's tick and who is
    /// already there (the newcomer included).
    Welcome {
        player: PlayerId,
        tick: u64,
        players: Vec<PlayerPresent>,
    },
    /// The answer to a refused `Hello`; the server closes the connection after it.
    Rejected { reason: RejectReason },
    /// Someone entered the space.
    PlayerEntered(PlayerPresent),
    /// Someone left the space.
    PlayerLeft { id: PlayerId },
    /// Someone was teleported (D17): a discontinuity, so a mirror drops the states before
    /// `tick` and starts again at `position` instead of flying across the map.
    PlayerTeleported {
        id: PlayerId,
        position: Position,
        tick: u64,
    },
    /// Every player's position after a tick (D7 (a)): self-contained, the newest replaces the
    /// older ones.
    State {
        tick: u64,
        players: Vec<PlayerState>,
    },
    /// The server is closing this connection, and why.
    Disconnected { reason: DisconnectReason },
}

/// Why a `Hello` was refused. (A client of another protocol version is told so by the server's
/// preamble, before any message: D15.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RejectReason {
    /// The client's data hash is not the server's: another cooked region.
    DataMismatch { server_data_hash: u64 },
    /// The space has no room left.
    ServerFull,
    /// Someone online already has this name (letters compared regardless of case).
    NameTaken,
    /// The name is not 1 to 24 ASCII letters, digits, `_` or `-`.
    InvalidName,
}

/// Why the server closes a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DisconnectReason {
    /// A game master kicked the player.
    Kicked,
    /// A message that does not decode, or a length over the limit.
    MalformedMessage,
    /// A message not allowed in the connection's state (for example `WalkTo` before `Hello`).
    UnexpectedMessage,
    /// More messages than the rate allows.
    TooManyMessages,
    /// No `Hello` within the handshake's time limit.
    HandshakeTimedOut,
    /// No message within the idle limit.
    Idle,
    /// A game master's order from a name the server does not list.
    NotAGameMaster,
}
