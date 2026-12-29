//! Layer 1, platform: the network adapter (milestone 13; docs/CONVENTIONS.md, section 7.1). The
//! only module of the client that knows sockets.
//!
//! The rest of the client reaches the server through a **seam**, [`Link`]: messages to send, and
//! what arrived since the last frame, taken without ever waiting. Two links stand behind it:
//!
//! - [`TcpLink`], the real one: a connection to the server on **two plain threads** of its own
//!   (milestone 13, D3 (a): no async runtime in the game for one socket), one reading messages
//!   into a channel, one writing what the frame thread queues; the frame thread only drains the
//!   channel (`try_recv`), so a frame never waits for the network;
//! - [`ScriptedLink`], fed by code: the tests and the captures give it the server's messages,
//!   since the client may not start a real server (docs/CONVENTIONS.md, section 4).
//!
//! The reading of bytes into messages is `rol-protocol`'s, the same the server and the bots use.

mod scripted;
mod tcp;

pub use rol_protocol::{
    ClientMessage, GameMasterOrder, PlayerPresent, PlayerState, Position, ServerMessage,
};
pub use scripted::{Script, ScriptedLink};
pub use tcp::TcpLink;

/// What arrived from the network.
#[derive(Debug, Clone, PartialEq)]
pub enum NetEvent {
    /// A message from the server.
    Message(ServerMessage),
    /// The connection is lost, and why. Nothing arrives after it.
    Lost(String),
}

/// What the server said when it let the client in.
#[derive(Debug, Clone, PartialEq)]
pub struct Welcomed {
    /// The client's own player.
    pub player: u64,
    /// The server's tick.
    pub tick: u64,
    /// Who is there, the client's own player included.
    pub players: Vec<PlayerPresent>,
}

/// Bytes read from and written to the connection since it opened.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Traffic {
    pub bytes_in: u64,
    pub bytes_out: u64,
}

/// The seam between the client and its connection to the server.
pub trait Link {
    /// Appends to `into` what arrived since the last call; never waits.
    fn receive(&mut self, into: &mut Vec<NetEvent>);
    /// Queues a message for the server; never waits.
    fn send(&mut self, message: &ClientMessage);
    /// The bytes so far.
    fn traffic(&self) -> Traffic;
}
