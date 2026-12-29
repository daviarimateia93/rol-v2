//! The client online (milestone 13, D6 (a)): the connection's link, every player as a mirror,
//! the own one included, the client's clock, and the wiring between them. The boundary of the
//! client: the server's messages become mirrors' walks here, and clicks become messages.
//!
//! Its frame, inside the session's: in the **input** phase ([`Online::receive`]), what arrived is
//! drained from the link (never waiting) and applied: walks to the mirrors, pongs to the clock;
//! in the **update** ([`Online::update`]), the clock moves towards the server's (milestone 14,
//! D3), a ping goes when one is due, the click of the tick goes as `WalkTo` tagged with the tick
//! it should apply at, and the mirrors are placed at the clock minus their delay (D1 (ii)). A
//! lost connection is logged and shown; the world stays drawn and the characters stand still (no
//! reconnection before milestone 22).

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use glam::{Vec2, Vec3};
use rol_sim::{ServerClock, Tick, Walk, check_goal};
use rol_world::Ground;

use crate::debug::stats::NetworkOverlay;
use crate::net::{
    ClientMessage, CommandOutcome, GameMasterOrder, Link, NetEvent, Position, ServerMessage,
    Traffic, WalkState, Welcomed,
};
use crate::render::MeshInstance;
use crate::scene::Mirrors;
use crate::scene::mirror::Mirror;

fn vec3(position: Position) -> Vec3 {
    Vec3::new(position.x, position.y, position.z)
}

/// A walk as the protocol tells it, as `rol-sim` follows it.
pub fn walk_of(walk: WalkState) -> Walk {
    Walk {
        start: Tick::new(walk.tick),
        from: vec3(walk.from),
        move_goal: walk.goal.map(|goal| Vec2::new(goal.x, goal.z)),
        speed: walk.speed,
    }
}

/// The connection's state, as the overlay shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectionState {
    Connected,
    Lost(String),
}

/// How often the overlay's bytes per second are measured.
const RATE_WINDOW: Duration = Duration::from_secs(1);
/// How often a ping goes once the clock has settled: twice a second (D3).
pub const PING_INTERVAL: Duration = Duration::from_millis(500);
/// The first pings go faster, so the clock settles within half a second of the welcome.
const FIRST_PING_INTERVAL: Duration = Duration::from_millis(100);
const FIRST_PINGS: u32 = 5;
/// Pings older than this are forgotten unanswered.
const MAX_PINGS_WAITING: usize = 32;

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
    /// The client's own time since it went online: the frames' times added up.
    local: Duration,
    /// The client's estimate of the server's clock (D3).
    clock: ServerClock,
    /// Pings waiting for their pong: (id, when sent).
    pings: VecDeque<(u32, Duration)>,
    next_ping: u32,
    last_ping: Option<Duration>,
    /// The goal of the last click not sent yet: at most one `WalkTo` leaves a tick (D12 (a)).
    click: Option<Vec2>,
    /// The clock's tick at the last update.
    tick: u64,
    /// The last click sent: its tag and its goal, marked on the ground until the own player
    /// stops or the server refuses it.
    requested: Option<(u64, Vec2)>,
    /// The bytes per second of the last window, and the window under way.
    rates: (f64, f64),
    window: (Duration, Traffic),
}

impl Online {
    /// Online from a welcome: every player in view becomes a mirror, and the clock starts at the
    /// welcome's tick.
    pub fn new(link: Box<dyn Link>, server: String, welcomed: &Welcomed) -> Self {
        let clock = ServerClock::new(Duration::ZERO, welcomed.tick);
        let mirrors = Mirrors::welcome(
            welcomed.player,
            welcomed.tick as f64 - clock.mirror_delay(),
            welcomed
                .players
                .iter()
                .map(|present| (present.id, walk_of(present.walk))),
        );
        log::info!(
            "online at {server} as player {}, tick {}, {} player(s) in view",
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
            local: Duration::ZERO,
            clock,
            pings: VecDeque::new(),
            next_ping: 0,
            last_ping: None,
            click: None,
            tick: welcomed.tick,
            requested: None,
            rates: (0.0, 0.0),
            window: (Duration::ZERO, Traffic::default()),
        }
    }

    #[cfg(test)]
    pub fn state(&self) -> &ConnectionState {
        &self.state
    }

    /// The input phase: `frame_time` passed since the last frame, and what arrived since is
    /// applied.
    pub fn receive(&mut self, frame_time: Duration) {
        self.local += frame_time;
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
        self.requested = None;
        self.click = None;
    }

    fn apply(&mut self, message: ServerMessage) {
        match message {
            ServerMessage::PlayerWalked { id, walk } => self.mirrors.walked(id, walk_of(walk)),
            ServerMessage::PlayerAppeared(present) => {
                log::info!("{} came into view as player {}", present.name, present.id);
                self.mirrors.appeared(present.id, walk_of(present.walk));
            }
            ServerMessage::PlayerDisappeared { id } => {
                log::info!("player {id} went out of view");
                self.mirrors.disappeared(id);
            }
            ServerMessage::PlayerTeleported { id, position, tick } => {
                self.mirrors.teleported(id, vec3(position), tick);
                if id == self.own_id() {
                    self.requested = None;
                }
            }
            ServerMessage::Acknowledged { tagged, outcome } => {
                if let CommandOutcome::Refused(refusal) = outcome {
                    log::info!("the walk of tick {tagged} was refused: {refusal:?}");
                    if self.requested.is_some_and(|(tag, _)| tag <= tagged) {
                        self.requested = None;
                    }
                }
            }
            ServerMessage::Pong {
                id,
                tick,
                into_tick,
            } => {
                if let Some(index) = self.pings.iter().position(|&(sent, _)| sent == id) {
                    let (_, sent) = self.pings[index];
                    self.pings.drain(..=index);
                    let into = Duration::from_micros(u64::from(into_tick));
                    self.clock.pong(sent, self.local, tick, into);
                }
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

    fn own_id(&self) -> u64 {
        self.mirrors.own_id()
    }

    /// A click: the own player walks to `goal` (x, z), once the server says so. The goal is
    /// checked first with the rule the server checks (D7), on the ground the client has: a goal
    /// the server would refuse is not sent. The last click of a tick is the one sent (D12 (a)).
    pub fn walk_to(&mut self, goal: Vec2, ground: &(impl Ground + ?Sized)) {
        if self.state != ConnectionState::Connected {
            return;
        }
        let Some(here) = self.own_now() else {
            return;
        };
        match check_goal(ground, here, goal) {
            Ok(()) => self.click = Some(goal),
            Err(refusal) => log::info!("walk to ({}, {}) refused: {refusal:?}", goal.x, goal.y),
        }
    }

    /// The `T` key (milestone 13, D9): asks the server to teleport the own player to `to`
    /// (x, z). The server refuses, by disconnecting, a name its configuration does not list.
    pub fn teleport(&mut self, to: Vec2) {
        if self.state == ConnectionState::Connected {
            log::info!("game master: teleport to ({}, {})", to.x, to.y);
            self.link
                .send(&ClientMessage::GameMaster(GameMasterOrder::TeleportSelf {
                    x: to.x,
                    z: to.y,
                }));
            self.requested = None;
            self.click = None;
        }
    }

    /// The update: the clock moves towards the server's, a ping and the tick's click go, the
    /// mirrors are placed at the clock minus their delay (not once the connection is lost: the
    /// characters then stand still), and the overlay's rates are measured over `frame_time`.
    pub fn update(&mut self, frame_time: Duration, ground: &(impl Ground + ?Sized)) {
        if self.state == ConnectionState::Connected {
            if self.clock.update(self.local) {
                log::debug!("the clock snapped to the server's tick");
            }
            self.ping_if_due();
            let now = self.clock.now(self.local);
            let tick = now.max(0.0).floor() as u64;
            if tick > self.tick {
                self.tick = tick;
                if let Some(goal) = self.click.take() {
                    let tag = tick + 1;
                    self.link.send(&ClientMessage::WalkTo {
                        tick: tag,
                        x: goal.x,
                        z: goal.y,
                    });
                    self.requested = Some((tag, goal));
                }
            }
            self.mirrors.place(now - self.clock.mirror_delay(), ground);
            self.forget_reached_goal();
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

    fn ping_if_due(&mut self) {
        let interval = if self.next_ping < FIRST_PINGS {
            FIRST_PING_INTERVAL
        } else {
            PING_INTERVAL
        };
        if self
            .last_ping
            .is_some_and(|last| self.local.saturating_sub(last) < interval)
        {
            return;
        }
        let id = self.next_ping;
        self.next_ping = self.next_ping.wrapping_add(1);
        self.link.send(&ClientMessage::Ping { id });
        if self.pings.len() == MAX_PINGS_WAITING {
            self.pings.pop_front();
        }
        self.pings.push_back((id, self.local));
        self.last_ping = Some(self.local);
    }

    /// The goal's marker goes once the own player stands on it, or its newest walk stopped short.
    fn forget_reached_goal(&mut self) {
        let Some((_, goal)) = self.requested else {
            return;
        };
        if let Some(own) = self.mirrors.own() {
            let walk = own.walk();
            let at = own.placed();
            let stopped = walk.move_goal != Some(goal);
            if Vec2::new(at.x, at.z) == goal || (stopped && self.walk_answered(walk)) {
                self.requested = None;
            }
        }
    }

    /// Whether `walk` is the server's word after the last click sent: it starts at or after the
    /// tick the click was tagged for.
    fn walk_answered(&self, walk: Walk) -> bool {
        self.requested
            .is_some_and(|(tag, _)| walk.start.number() >= tag)
    }

    /// The own player's mirror.
    pub fn own(&self) -> Option<&Mirror> {
        self.mirrors.own()
    }

    /// Where the own player is now on the server's clock (x, z): the streaming's center.
    pub fn own_now(&self) -> Option<Vec2> {
        self.mirrors
            .horizontal_at(self.own_id(), self.clock.now(self.local))
    }

    /// The goal of the last click, while the own player has not reached it.
    pub fn move_goal(&self) -> Option<Vec2> {
        self.requested.map(|(_, goal)| goal)
    }

    /// The client's estimate of the server's tick now.
    pub fn server_tick(&self) -> u64 {
        self.clock.now(self.local).max(0.0).floor() as u64
    }

    /// Every player's capsule, appended to `out`.
    pub fn instances(&self, out: &mut Vec<MeshInstance>) {
        out.extend(self.mirrors.iter().map(|(_, mirror)| mirror.instance()));
    }

    /// The overlay's lines.
    pub fn overlay(&self) -> NetworkOverlay {
        NetworkOverlay {
            server: Arc::clone(&self.server),
            lost: self.lost.clone(),
            tick: self.server_tick(),
            players: self.mirrors.iter().len(),
            bytes_in_per_second: self.rates.0,
            bytes_out_per_second: self.rates.1,
            round_trip: self.clock.round_trip(),
            lead: self.clock.lead(),
            mirror_delay: self.clock.mirror_delay(),
            corrections: 0,
        }
    }
}

#[cfg(test)]
mod tests;
