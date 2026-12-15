//! Wire protocol shared by the client and the server.
//!
//! This crate only describes messages. It knows nothing about rendering, sockets
//! or game rules, so the server can depend on it without pulling in the client.
//! The codec (how these types become bytes) is deliberately not chosen yet.

use serde::{Deserialize, Serialize};

/// Bumped on every incompatible change to the messages below.
pub const PROTOCOL_VERSION: u32 = 1;

pub type EntityId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// Messages sent by the client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ClientMessage {
    Hello {
        protocol_version: u32,
        name: String,
    },
    /// Movement intent, not position: the server stays authoritative.
    MoveInput {
        sequence: u32,
        direction_x: f32,
        direction_z: f32,
    },
}

/// Messages sent by the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ServerMessage {
    Welcome {
        protocol_version: u32,
        entity_id: EntityId,
    },
    Rejected {
        reason: RejectReason,
    },
    Snapshot {
        tick: u64,
        entities: Vec<EntityState>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RejectReason {
    ProtocolMismatch { server_version: u32 },
    ServerFull,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EntityState {
    pub id: EntityId,
    pub position: Vec3,
    pub yaw: f32,
}
