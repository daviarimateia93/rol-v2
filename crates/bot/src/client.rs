//! A predicting bot's client (milestone 14, D4 (x)): what the game client does with its own
//! character, on the same core of `rol-sim`. It keeps the client's estimate of the server's clock
//! from its pings, predicts its own walks ahead of the server by its lead, reconciles them with
//! the server's word, and wanders by itself: a new goal once its predicted walk has stood still
//! for a few ticks. Everything runs at the times the bot's driver passes ([`crate::Bot::pump`]).

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use glam::{Vec2, Vec3};
use rol_protocol::{ClientMessage, CommandOutcome, ServerMessage};
use rol_sim::{Prediction, ServerClock, TICK, Tick, check_goal};
use rol_world::Ground;

use crate::{Observed, Wanderer, walk_of};

/// The ground a predicting bot walks on: the whole region, loaded once per bot program and
/// shared by its bots (D14 (a)), or a test's small region.
pub type SharedGround = Arc<dyn Ground + Send + Sync>;

/// How often a bot pings once its clock has settled (as the game client: D3).
pub const PING_INTERVAL: Duration = Duration::from_millis(500);
/// The first pings go faster, so the clock settles soon after the welcome.
const FIRST_PING_INTERVAL: Duration = Duration::from_millis(100);
const FIRST_PINGS: u32 = 5;
const MAX_PINGS_WAITING: usize = 32;
/// Ticks a wandering bot stands still before it walks again.
pub const STILL_TICKS: u32 = 3;

/// The bot's own clock and prediction.
pub(crate) struct Client {
    fighter: Option<crate::fighter::Fighter>,
    own: u64,
    clock: ServerClock,
    ground: SharedGround,
    prediction: Prediction,
    pings: VecDeque<(u32, Duration)>,
    next_ping: u32,
    last_ping: Option<Duration>,
    wanderer: Option<Wanderer>,
    /// Ticks the prediction has stood still.
    still: u32,
    /// A restless wanderer's ticks since its last goal, and the ticks to wait for the next.
    since_goal: u32,
    wait: Option<u32>,
    /// The server's word changed since the last reconciliation.
    following: bool,
    heard: bool,
}

/// Everywhere: a bot holds the whole region (or the test's), so no ground is ever missing but
/// outside it, where "no ground" is the truth.
fn everywhere(_: Vec2) -> bool {
    true
}

impl Client {
    /// A client started from its welcome, at `now`.
    pub fn new(
        own: u64,
        tick: u64,
        observed: &Observed,
        ground: SharedGround,
        now: Duration,
    ) -> Self {
        let walk = observed
            .walk(own)
            .unwrap_or_else(|| rol_sim::Walk::standing(Tick::new(tick + 1), Vec3::ZERO, 5.0));
        Self {
            own,
            fighter: None,
            clock: ServerClock::new(now, tick),
            ground,
            prediction: Prediction::new(walk),
            pings: VecDeque::new(),
            next_ping: 0,
            last_ping: None,
            wanderer: None,
            still: 0,
            since_goal: 0,
            wait: None,
            following: false,
            heard: false,
        }
    }

    pub fn prediction(&self) -> &Prediction {
        &self.prediction
    }

    pub fn clock(&self) -> &ServerClock {
        &self.clock
    }

    pub fn fight(&mut self) {
        self.fighter = Some(crate::fighter::Fighter::default());
        self.wanderer = None;
    }

    pub fn set_wanderer(&mut self, mut wanderer: Option<Wanderer>) {
        self.wait = wanderer.as_mut().and_then(Wanderer::next_wait);
        self.since_goal = 0;
        self.wanderer = wanderer;
    }

    /// A message of the server, arrived at `now`, after `observed` recorded it.
    pub fn hear(&mut self, message: &ServerMessage, now: Duration, observed: &mut Observed) {
        if self.clock.round_trip().is_some() {
            let own = self.own;
            if let ServerMessage::CastCue { cast, phase, tick } = message {
                let clock = self.clock.now(now)
                    - if cast.caster == own {
                        0.0
                    } else {
                        self.clock.mirror_delay()
                    };
                let late = clock - *tick as f64;
                observed.cast_lateness.push(late);
                let expired = match phase {
                    rol_protocol::CastPhase::Started => clock >= cast.due as f64,
                    rol_protocol::CastPhase::Completed => {
                        late >= 2.0 * f64::from(rol_sim::TICKS_PER_SECOND)
                    }
                    rol_protocol::CastPhase::Cancelled => false,
                };
                observed.expired_cast_cues += usize::from(expired);
            }
            let subject = match message {
                ServerMessage::Strike { defender, tick, .. } => Some((*tick, *defender == own)),
                ServerMessage::Death { actor, tick, .. }
                | ServerMessage::HealthRestored { actor, tick, .. } => Some((*tick, *actor == own)),
                ServerMessage::ApproachChanged { tick, .. }
                | ServerMessage::DropAppeared { tick, .. }
                | ServerMessage::StackAppeared { tick, .. }
                | ServerMessage::DropDisappeared { tick, .. }
                | ServerMessage::MoneyChanged { tick, .. }
                | ServerMessage::PlayerRespawned { tick, .. } => Some((*tick, false)),
                _ => None,
            };
            if let Some((tick, own_vitality)) = subject {
                let drawn = self.clock.now(now)
                    + if own_vitality && !self.following {
                        self.clock.lead() - 1.0
                    } else {
                        -self.clock.mirror_delay()
                    };
                let late = drawn - tick as f64;
                observed.fight_lateness.push(late);
                if matches!(message, ServerMessage::ApproachChanged { active: true, .. }) {
                    observed
                        .visible_approaches
                        .push(now + TICK.mul_f64((-late).max(0.0)));
                }
            }
        }
        match message {
            ServerMessage::ApproachChanged { active, .. } => self.following = *active,
            ServerMessage::ActorWalked { id, walk } if *id == self.own => {
                self.prediction.server_walk(walk_of(*walk));
                self.heard = true;
            }
            ServerMessage::ActorWalked { walk, .. } => {
                // how late the walk is for a mirror drawn the delay behind (D6's measure)
                if self.clock.round_trip().is_some() {
                    let drawn = self.clock.now(now) - self.clock.mirror_delay();
                    let needed = walk.tick.saturating_sub(1) as f64;
                    observed.lateness.push((drawn - needed).max(0.0));
                }
            }
            ServerMessage::Acknowledged { tagged, outcome } => {
                if let CommandOutcome::Applied { tick } = outcome
                    && tick > tagged
                {
                    observed.late_commands += 1;
                }
                self.prediction.acknowledged(*tagged);
                self.heard = true;
            }
            ServerMessage::PlayerTeleported { id, position, tick } if *id == self.own => {
                let at = Vec3::new(position.x, position.y, position.z);
                self.prediction.teleported(at, *tick);
                self.heard = true;
            }
            ServerMessage::PlayerRespawned {
                player,
                position,
                tick,
                ..
            } if *player == self.own => {
                self.prediction
                    .teleported(Vec3::new(position.x, position.y, position.z), *tick);
                self.heard = true;
            }
            ServerMessage::Pong {
                id,
                tick,
                into_tick,
            } => {
                if let Some(index) = self.pings.iter().position(|&(sent, _)| sent == *id) {
                    let (_, sent) = self.pings[index];
                    self.pings.drain(..=index);
                    let into = Duration::from_micros(u64::from(*into_tick));
                    self.clock.pong(sent, now, *tick, into);
                }
            }
            _ => {}
        }
    }

    /// What the client does at `now`: reconciles with what it heard, moves its clock, wanders,
    /// predicts up to its tick and pings; returns what it sends.
    pub fn pump(&mut self, now: Duration, observed: &mut Observed) -> Vec<ClientMessage> {
        let mut out = Vec::new();
        let ground = Arc::clone(&self.ground);
        if self.heard {
            self.heard = false;
            if self.prediction.reconcile(&*ground, &everywhere).corrected {
                observed.corrections += 1;
            }
        }
        self.clock.update(now);
        let target = (self.clock.now(now) + self.clock.lead()).max(0.0).floor() as u64;
        let due = match self.wait {
            Some(wait) => self.since_goal >= wait,
            None => self.still >= STILL_TICKS,
        };
        if let Some(fighter) = &mut self.fighter {
            if target > self.prediction.tick() {
                let at = self.prediction.movement().position();
                out.extend(fighter.command(
                    self.prediction.tick() + 1,
                    Vec2::new(at.x, at.z),
                    self.following,
                    observed,
                ));
            }
        } else if let Some(wanderer) = &mut self.wanderer
            && due
            && target > self.prediction.tick()
        {
            let (x, z) = wanderer.next_goal();
            let goal = Vec2::new(x, z);
            let at = self.prediction.movement().position();
            // the rule the server checks (D7), before predicting: a goal it would refuse is
            // never sent, and the next pump draws another
            if check_goal(&*ground, Vec2::new(at.x, at.z), goal).is_ok() {
                let tick = self.prediction.tick() + 1;
                self.prediction.command(tick, goal);
                out.push(ClientMessage::WalkTo { tick, x, z });
                self.still = 0;
                self.since_goal = 0;
                self.wait = wanderer.next_wait();
            }
        }
        let from = self.prediction.tick();
        self.prediction.advance_to(target, &*ground, &everywhere);
        self.since_goal += (self.prediction.tick() - from) as u32;
        if self.prediction.movement().is_walking() {
            self.still = 0;
        } else {
            self.still += (self.prediction.tick() - from) as u32;
        }
        let interval = if self.next_ping < FIRST_PINGS {
            FIRST_PING_INTERVAL
        } else {
            PING_INTERVAL
        };
        if self
            .last_ping
            .is_none_or(|last| now.saturating_sub(last) >= interval)
        {
            let id = self.next_ping;
            self.next_ping = self.next_ping.wrapping_add(1);
            if self.pings.len() == MAX_PINGS_WAITING {
                self.pings.pop_front();
            }
            self.pings.push_back((id, now));
            self.last_ping = Some(now);
            out.push(ClientMessage::Ping { id });
        }
        out
    }
}
