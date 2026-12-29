//! The client online (milestone 13, D6 (a)): the connection's link, every player as a mirror,
//! the own one included, and the wiring between them. The boundary of the client: the server's
//! messages become mirrors' states here, and clicks become messages.
//!
//! Its frame, inside the session's: in the **input** phase, what arrived is drained from the
//! link (never waiting) and applied to the mirrors; in the **update**, the playback advances
//! with the fixed step and the mirrors are placed. A click sends `WalkTo` and nothing moves
//! until the server's states say so: about one tick plus the interpolation delay later, the
//! latency milestone 14's prediction removes. A lost connection is logged and shown; the world
//! stays drawn and the characters stand still (no reconnection before milestone 22).

use std::sync::Arc;
use std::time::Duration;

use glam::{Vec2, Vec3};
use rol_world::Ground;

use crate::debug::stats::NetworkOverlay;
use crate::net::{
    ClientMessage, GameMasterOrder, Link, NetEvent, Position, ServerMessage, Traffic, Welcomed,
};
use crate::render::MeshInstance;
use crate::scene::Mirrors;
use crate::scene::mirror::Mirror;

fn vec3(position: Position) -> Vec3 {
    Vec3::new(position.x, position.y, position.z)
}

/// The connection's state, as the overlay shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    Connected,
    Lost(String),
}

/// How often the overlay's bytes per second are measured.
const RATE_WINDOW: Duration = Duration::from_secs(1);

/// The client online.
pub struct Online {
    link: Box<dyn Link>,
    /// The server's address, as the overlay shows it.
    server: Arc<str>,
    pub mirrors: Mirrors,
    state: ConnectionState,
    /// Why the connection was lost, as the overlay shows it.
    lost: Option<Arc<str>>,
    /// What arrived this frame, in memory reused between frames.
    events: Vec<NetEvent>,
    /// The goal of the last click, marked on the ground until the own player stops.
    move_goal: Option<Vec2>,
    /// States since the own player last moved.
    still: u32,
    /// The bytes per second of the last window, and the window under way.
    rates: (f64, f64),
    window: (Duration, Traffic),
}

/// States without moving after which the own player's goal marker goes.
const STILL_STATES: u32 = 3;

impl Online {
    /// Online from a welcome: every player present becomes a mirror.
    pub fn new(link: Box<dyn Link>, server: String, welcomed: &Welcomed) -> Self {
        let mirrors = Mirrors::welcome(
            welcomed.player,
            welcomed.tick,
            welcomed
                .players
                .iter()
                .map(|present| (present.id, vec3(present.position))),
        );
        log::info!(
            "online at {server} as player {}, tick {}, {} player(s) present",
            welcomed.player,
            welcomed.tick,
            welcomed.players.len()
        );
        Self {
            link,
            server: server.into(),
            mirrors,
            state: ConnectionState::Connected,
            lost: None,
            events: Vec::new(),
            move_goal: None,
            still: 0,
            rates: (0.0, 0.0),
            window: (Duration::ZERO, Traffic::default()),
        }
    }

    #[cfg(test)]
    pub fn state(&self) -> &ConnectionState {
        &self.state
    }

    /// The input phase: what arrived since the last frame, applied to the mirrors.
    pub fn receive(&mut self) {
        let mut events = std::mem::take(&mut self.events);
        self.link.receive(&mut events);
        for event in events.drain(..) {
            match event {
                NetEvent::Message(message) => self.apply(message),
                NetEvent::Lost(reason) => {
                    if self.state == ConnectionState::Connected {
                        log::error!("the connection to {} is lost: {reason}", self.server);
                        self.lose(reason);
                    }
                }
            }
        }
        self.events = events;
    }

    fn lose(&mut self, reason: String) {
        self.lost = Some(reason.as_str().into());
        self.state = ConnectionState::Lost(reason);
        self.move_goal = None;
    }

    fn apply(&mut self, message: ServerMessage) {
        match message {
            ServerMessage::State { tick, players } => {
                let before = self.mirrors.own_newest();
                self.mirrors.state(
                    tick,
                    players
                        .iter()
                        .map(|player| (player.id, vec3(player.position))),
                );
                if self.mirrors.own_newest() == before {
                    self.still += 1;
                } else {
                    self.still = 0;
                }
                if self.still >= STILL_STATES {
                    self.move_goal = None;
                }
            }
            ServerMessage::PlayerEntered(present) => {
                log::info!("{} entered as player {}", present.name, present.id);
                self.mirrors.entered(present.id, vec3(present.position));
            }
            ServerMessage::PlayerLeft { id } => {
                log::info!("player {id} left");
                self.mirrors.left(id);
            }
            ServerMessage::PlayerTeleported { id, position, tick } => {
                self.mirrors.teleported(id, vec3(position), tick);
            }
            ServerMessage::Disconnected { reason } => {
                log::error!("the server disconnected this client: {reason:?}");
                self.lose(format!("disconnected: {reason:?}"));
            }
            ServerMessage::Welcome { .. } | ServerMessage::Rejected { .. } => {
                log::warn!("a second welcome or a refusal while playing, ignored");
            }
        }
    }

    /// A click: the own player walks to `goal` (x, z), once the server says so.
    pub fn walk_to(&mut self, goal: Vec2) {
        if self.state == ConnectionState::Connected {
            self.link.send(&ClientMessage::WalkTo {
                x: goal.x,
                z: goal.y,
            });
            self.move_goal = Some(goal);
            self.still = 0;
        }
    }

    /// The `T` key (D9 (iii)): asks the server to teleport the own player to `to` (x, z). The
    /// server refuses, by disconnecting, a name its configuration does not list.
    pub fn teleport(&mut self, to: Vec2) {
        if self.state == ConnectionState::Connected {
            log::info!("game master: teleport to ({}, {})", to.x, to.y);
            self.link
                .send(&ClientMessage::GameMaster(GameMasterOrder::TeleportSelf {
                    x: to.x,
                    z: to.y,
                }));
            self.move_goal = None;
        }
    }

    /// The update: the playback advances by the fixed step's `ticks` (not once the connection
    /// is lost: the characters then stand still), the mirrors are placed `alpha` past it, and
    /// the overlay's rates measured over `frame_time`.
    pub fn update(&mut self, ticks: u32, alpha: f32, frame_time: Duration, ground: &impl Ground) {
        if self.state == ConnectionState::Connected {
            self.mirrors.advance(ticks);
            self.mirrors.place(alpha, ground);
        }
        self.window.0 += frame_time;
        if self.window.0 >= RATE_WINDOW {
            let now = self.link.traffic();
            let seconds = self.window.0.as_secs_f64();
            self.rates = (
                (now.bytes_in - self.window.1.bytes_in) as f64 / seconds,
                (now.bytes_out - self.window.1.bytes_out) as f64 / seconds,
            );
            self.window = (Duration::ZERO, now);
        }
    }

    /// The own player's mirror.
    pub fn own(&self) -> Option<&Mirror> {
        self.mirrors.own()
    }

    /// The goal of the last click, while the own player has not stopped.
    pub fn move_goal(&self) -> Option<Vec2> {
        self.move_goal
    }

    /// Every player's capsule, appended to `out`.
    pub fn instances(&self, out: &mut Vec<MeshInstance>) {
        out.extend(self.mirrors.iter().map(|(_, mirror)| mirror.instance()));
    }

    /// The overlay's line.
    pub fn overlay(&self) -> NetworkOverlay {
        NetworkOverlay {
            server: Arc::clone(&self.server),
            lost: self.lost.clone(),
            tick: self.mirrors.newest_tick(),
            players: self.mirrors.iter().len(),
            bytes_in_per_second: self.rates.0,
            bytes_out_per_second: self.rates.1,
        }
    }
}

#[cfg(test)]
mod tests;
