//! The client online (milestone 13, D6 (a)): the connection's link, every player as a mirror,
//! the own one included, the client's clock, and the wiring between them. The boundary of the
//! client: the server's messages become mirrors' walks here, and clicks become messages.
//!
//! Its frame, inside the session's: in the **input** phase ([`Online::receive`]), what arrived is
//! drained from the link (never waiting) and applied: walks to the mirrors and the own
//! prediction, pongs to the clock; in the **update** ([`Online::update`]), the own prediction is
//! reconciled with the server's word (milestone 14, D4), the clock moves towards the server's
//! (D3), a ping goes when one is due, the click of the tick is applied **at once** to the own
//! prediction and sent as `WalkTo` tagged with the tick it applies at, the prediction steps up to
//! the clock plus the lead, and the mirrors are placed at the clock minus their delay (D1 (ii)):
//! the own character in the future, the others in the past. A lost connection is logged and
//! shown; the world stays drawn and the characters stand still (no reconnection before
//! milestone 22).

use std::collections::{BTreeMap, VecDeque};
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
use crate::render::{MeshInstance, TerrainRing};
use crate::scene::predicted::PredictedCharacter;
use crate::scene::{Mirrors, MonsterLook};
use crate::scene::{
    actor_hit,
    character::{CHARACTER_HEIGHT, CHARACTER_RADIUS},
};
use crate::ui::{Catalogs, Language, Target};
use rol_protocol::ActorKind;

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

struct MonsterVisual {
    look: MonsterLook,
    name: String,
    health: u32,
}

#[derive(Clone, Copy)]
enum Intent {
    Walk(Vec2),
    Attack(u64),
    CancelApproach,
}

enum FightEvent {
    Approach(bool),
    Strike {
        defender: u64,
        damage: u32,
        health: u32,
    },
    Death {
        actor: u64,
        position: Vec3,
    },
}

struct DamageNumber {
    actor: u64,
    damage: u32,
    shown_at: Duration,
}

/// The client online.
pub struct Online {
    link: Box<dyn Link>,
    /// The server's address, as the overlay shows it.
    server: Arc<str>,
    pub mirrors: Mirrors,
    actors: BTreeMap<u64, (ActorKind, u32)>,
    monster_visuals: BTreeMap<u16, MonsterVisual>,
    player_health: u32,
    selected: Option<u64>,
    /// The own character, predicted (D4).
    own: PredictedCharacter,
    /// The server's word about the own character changed: reconcile at the next update.
    heard: bool,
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
    click: Option<Intent>,
    following: bool,
    fight_events: VecDeque<(u64, FightEvent)>,
    damage_numbers: Vec<DamageNumber>,
    /// The last click sent: its tag and its goal, marked on the ground until the own player
    /// stops or the server refuses it.
    requested: Option<(u64, Vec2)>,
    /// The radius of the area of interest, from the welcome (D2): `I` draws it.
    area_of_interest: f32,
    /// The bytes per second of the last window, and the window under way.
    rates: (f64, f64),
    window: (Duration, Traffic),
}

impl Online {
    /// Online from a welcome: every player in view becomes a mirror, and the clock starts at the
    /// welcome's tick.
    pub fn new(link: Box<dyn Link>, server: String, welcomed: &Welcomed) -> Self {
        let clock = ServerClock::new(Duration::ZERO, welcomed.tick);
        let own_walk = welcomed
            .actors
            .iter()
            .find(|present| present.id == welcomed.player)
            .map_or_else(
                || {
                    Walk::standing(
                        Tick::new(welcomed.tick + 1),
                        Vec3::ZERO,
                        rol_sim::PLAYER_SPEED,
                    )
                },
                |present| walk_of(present.walk),
            );
        let mirrors = Mirrors::welcome(
            welcomed.player,
            welcomed.tick as f64 - clock.mirror_delay(),
            welcomed
                .actors
                .iter()
                .map(|present| (present.id, walk_of(present.walk))),
        );
        log::info!(
            "online at {server} as player {}, tick {}, {} actor(s) in view",
            welcomed.player,
            welcomed.tick,
            welcomed.actors.len()
        );
        Self {
            link,
            server: server.into(),
            mirrors,
            actors: welcomed
                .actors
                .iter()
                .map(|actor| (actor.id, (actor.what.clone(), actor.health)))
                .collect(),
            monster_visuals: BTreeMap::new(),
            player_health: welcomed
                .actors
                .iter()
                .find(|actor| actor.id == welcomed.player)
                .map_or(1, |actor| actor.health),
            selected: None,
            own: PredictedCharacter::new(own_walk),
            heard: false,
            state: ConnectionState::Connected,
            lost: None,
            events: Vec::new(),
            local: Duration::ZERO,
            clock,
            pings: VecDeque::new(),
            next_ping: 0,
            last_ping: None,
            click: None,
            following: false,
            fight_events: VecDeque::new(),
            damage_numbers: Vec::new(),
            requested: None,
            area_of_interest: welcomed.area_of_interest,
            rates: (0.0, 0.0),
            window: (Duration::ZERO, Traffic::default()),
        }
    }

    pub fn set_combat_presentation(
        &mut self,
        tables: &rol_data::Tables,
        catalogs: &Catalogs,
        language: Language,
    ) -> Result<(), String> {
        self.player_health = tables.player().combat.health;
        for kind in tables.monsters() {
            let name = catalogs.text(language, &kind.name, &[])?;
            let look = MonsterLook::new(kind.visual_id, kind.combat.radius).ok_or_else(|| {
                format!(
                    "unknown monster visual {} for kind {}",
                    kind.visual_id, kind.id
                )
            })?;
            self.monster_visuals.insert(
                kind.id,
                MonsterVisual {
                    look,
                    name,
                    health: kind.combat.health,
                },
            );
        }
        Ok(())
    }

    pub fn pointed_actor(&self, eye: Vec3, ray: Vec3, ground_distance: f32) -> Option<u64> {
        self.mirrors
            .iter()
            .filter(|&(id, _)| id != self.own_id())
            .filter_map(|(id, mirror)| {
                let (radius, height) = self.actor_shape(id)?;
                let distance = actor_hit(eye, ray, mirror.drawn(), radius, height)?;
                (distance <= ground_distance).then_some((id, distance))
            })
            .min_by(|(left, distance), (right, other)| {
                distance.total_cmp(other).then(left.cmp(right))
            })
            .map(|(id, _)| id)
    }

    fn actor_shape(&self, id: u64) -> Option<(f32, f32)> {
        match &self.actors.get(&id)?.0 {
            ActorKind::Player { .. } => Some((CHARACTER_RADIUS, CHARACTER_HEIGHT)),
            ActorKind::Monster { kind } => Some(self.monster_visuals.get(kind)?.look.shape()),
        }
    }

    pub fn select(&mut self, actor: Option<u64>) {
        self.selected = actor.filter(|id| self.actors.contains_key(id));
    }

    pub fn click_actor(&mut self, id: u64) {
        if self.state != ConnectionState::Connected {
            return;
        }
        if self.selected == Some(id) {
            if matches!(self.actors.get(&id), Some((ActorKind::Monster { .. }, _))) {
                self.click = Some(Intent::Attack(id));
            }
        } else {
            self.select(Some(id));
            if self.following || matches!(self.click, Some(Intent::Attack(_))) {
                self.click = Some(Intent::CancelApproach);
            }
        }
    }

    pub fn selected_ring(&self) -> Option<TerrainRing> {
        let id = self.selected?;
        let at = self.mirrors.get(id)?.drawn();
        let (radius, _) = self.actor_shape(id)?;
        Some(TerrainRing {
            center: Vec2::new(at.x, at.z),
            radius,
            half_width: 0.045,
        })
    }

    pub fn selected_target(&self) -> Option<Target<'_>> {
        let (what, health) = self.actors.get(&self.selected?)?;
        let (name, maximum) = match what {
            ActorKind::Player { name } => (name.as_str(), self.player_health),
            ActorKind::Monster { kind } => {
                let visual = self.monster_visuals.get(kind)?;
                (visual.name.as_str(), visual.health)
            }
        };
        Some(Target {
            name,
            health: *health,
            maximum,
        })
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
            ServerMessage::ActorWalked { id, walk } => {
                let walk = walk_of(walk);
                if id == self.own_id() {
                    self.own.server_walk(walk);
                    self.heard = true;
                }
                self.mirrors.walked(id, walk);
            }
            ServerMessage::ActorAppeared(present) => {
                log::info!("actor {} came into view: {:?}", present.id, present.what);
                self.actors
                    .insert(present.id, (present.what, present.health));
                self.mirrors.appeared(present.id, walk_of(present.walk));
            }
            ServerMessage::ActorDisappeared { id } => {
                log::info!("actor {id} went out of view");
                self.mirrors.disappeared(id);
                self.actors.remove(&id);
                if self.selected == Some(id) {
                    self.select(None);
                }
            }
            ServerMessage::PlayerTeleported { id, position, tick } => {
                self.mirrors.teleported(id, vec3(position), tick);
                if id == self.own_id() {
                    // never predicted: the prediction restarts where the server put it, and the
                    // commands tagged after it are replayed on it at the next update
                    self.own.teleported(vec3(position), tick);
                    self.heard = true;
                    self.requested = None;
                }
            }
            ServerMessage::Acknowledged { tagged, outcome } => {
                if let CommandOutcome::Refused(refusal) = outcome {
                    log::info!("the command of tick {tagged} was refused: {refusal:?}");
                }
                self.own.acknowledged(tagged);
                self.heard = true;
            }
            ServerMessage::ApproachChanged { active, tick } => {
                self.queue_fight(tick, FightEvent::Approach(active));
            }
            ServerMessage::Strike {
                defender,
                damage,
                health,
                tick,
                ..
            } => {
                self.queue_fight(
                    tick,
                    FightEvent::Strike {
                        defender,
                        damage,
                        health,
                    },
                );
            }
            ServerMessage::Death {
                actor,
                position,
                tick,
            } => {
                self.queue_fight(
                    tick,
                    FightEvent::Death {
                        actor,
                        position: vec3(position),
                    },
                );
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

    fn queue_fight(&mut self, tick: u64, event: FightEvent) {
        let index = self
            .fight_events
            .partition_point(|(queued, _)| *queued <= tick);
        self.fight_events.insert(index, (tick, event));
    }

    fn show_fight_through(&mut self, drawn: f64) {
        while self
            .fight_events
            .front()
            .is_some_and(|(tick, _)| *tick as f64 <= drawn)
        {
            let (tick, event) = self.fight_events.pop_front().expect("a due event");
            match event {
                FightEvent::Approach(active) => self.following = active,
                FightEvent::Strike {
                    defender,
                    damage,
                    health,
                } => {
                    if let Some((_, current)) = self.actors.get_mut(&defender) {
                        *current = health;
                        self.damage_numbers.push(DamageNumber {
                            actor: defender,
                            damage,
                            shown_at: self.local,
                        });
                    }
                }
                FightEvent::Death { actor, position } => {
                    self.mirrors.teleported(actor, position, tick);
                }
            }
        }
        self.damage_numbers
            .retain(|number| self.local - number.shown_at < Duration::from_secs(1));
    }

    /// Damage numbers at the drawn positions of the actors they follow.
    pub fn damage_numbers(&self) -> impl Iterator<Item = (Vec3, u32, f32)> + '_ {
        self.damage_numbers.iter().filter_map(|number| {
            let mirror = self.mirrors.get(number.actor)?;
            let (_, height) = self.actor_shape(number.actor)?;
            let age = (self.local - number.shown_at).as_secs_f32().min(1.0);
            let feet = if number.actor == self.own_id() {
                self.own_drawn()
            } else {
                mirror.drawn()
            };
            Some((
                feet + Vec3::Y * (height + 0.25 + age * 0.5),
                number.damage,
                age,
            ))
        })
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
        let here = self.own_now();
        match check_goal(ground, here, goal) {
            Ok(()) => self.click = Some(Intent::Walk(goal)),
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

    /// The update: the own prediction reconciles with what was heard, the clock moves towards the
    /// server's, a ping goes when due, the tick's click is applied to the prediction and sent,
    /// the prediction steps up to the clock plus the lead on the loaded ground (`loaded` says
    /// whether a point is on a loaded cell), and every character is placed (not once the
    /// connection is lost: the characters then stand still); the overlay's rates are measured
    /// over `frame_time`.
    pub fn update(
        &mut self,
        frame_time: Duration,
        ground: &(impl Ground + ?Sized),
        loaded: &impl Fn(Vec2) -> bool,
    ) {
        if self.state == ConnectionState::Connected {
            if std::mem::take(&mut self.heard) && self.own.reconcile(ground, loaded) {
                log::debug!(
                    "the own prediction was corrected ({} so far)",
                    self.own.prediction().corrections()
                );
            }
            if self.clock.update(self.local) {
                log::debug!("the clock snapped to the server's tick");
            }
            self.ping_if_due();
            let now = self.clock.now(self.local);
            let own_time = now + self.clock.lead();
            let target = own_time.max(0.0).floor() as u64;
            let predicted = self.own.prediction().tick();
            if target > predicted
                && let Some(intent) = self.click.take()
            {
                // at most one a tick: the tick after the predicted one (D12 (a))
                let tag = predicted + 1;
                let message = match intent {
                    Intent::Walk(goal) => {
                        self.own.command(tag, goal);
                        self.following = false;
                        self.requested = Some((tag, goal));
                        ClientMessage::WalkTo {
                            tick: tag,
                            x: goal.x,
                            z: goal.y,
                        }
                    }
                    Intent::Attack(target) => {
                        self.requested = None;
                        ClientMessage::Attack { tick: tag, target }
                    }
                    Intent::CancelApproach => ClientMessage::CancelApproach { tick: tag },
                };
                self.link.send(&message);
            }
            self.own.advance_to(target, ground, loaded);
            let drawn = now - self.clock.mirror_delay();
            self.show_fight_through(drawn);
            self.mirrors.place(drawn, ground);
            let held_at = self.mirrors.own().map(|mirror| mirror.drawn());
            self.own.place(own_time, ground, held_at, self.following);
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

    /// The goal's marker goes once the prediction no longer walks to it: arrived, stopped short,
    /// refused by the server (the reconciliation then put it back), or replaced by a new click.
    fn forget_reached_goal(&mut self) {
        if let Some((tag, goal)) = self.requested {
            let prediction = self.own.prediction();
            if prediction.tick() >= tag && prediction.movement().move_goal() != Some(goal) {
                self.requested = None;
            }
        }
    }

    /// Where the own character is drawn.
    pub fn own_drawn(&self) -> Vec3 {
        self.own.drawn()
    }

    /// The point the chase camera aims at: the own character's head, as drawn.
    pub fn own_aim_point(&self) -> Vec3 {
        self.own.aim_point()
    }

    /// Where the own character is predicted now (x, z): the streaming's center.
    pub fn own_now(&self) -> Vec2 {
        let at = self.own.position();
        Vec2::new(at.x, at.z)
    }

    /// The own character's prediction.
    #[cfg(test)]
    pub fn predicted(&self) -> &PredictedCharacter {
        &self.own
    }

    /// The radius of the area of interest (D2), from the welcome.
    pub fn area_of_interest(&self) -> f32 {
        self.area_of_interest
    }

    /// The goal of the last click, while the own player has not reached it.
    pub fn move_goal(&self) -> Option<Vec2> {
        self.requested.map(|(_, goal)| goal)
    }

    /// The client's clock now, in ticks (a fraction into the server's tick).
    #[cfg(test)]
    pub fn clock_now(&self) -> f64 {
        self.clock.now(self.local)
    }

    /// The client's estimate of the server's tick now.
    pub fn server_tick(&self) -> u64 {
        self.clock.now(self.local).max(0.0).floor() as u64
    }

    /// Every player's capsule, appended to `out`: the others' mirrors and the own prediction.
    pub fn instances(&self, out: &mut Vec<MeshInstance>) {
        let own = self.own_id();
        out.extend(
            self.mirrors
                .iter()
                .filter(|&(id, _)| id != own)
                .filter_map(|(id, mirror)| match &self.actors.get(&id)?.0 {
                    ActorKind::Monster { kind } => self
                        .monster_visuals
                        .get(kind)
                        .map(|visual| visual.look.instance(mirror.drawn())),
                    ActorKind::Player { .. } => Some(mirror.instance()),
                }),
        );
        out.push(self.own.instance());
    }

    /// The overlay's lines.
    pub fn overlay(&self) -> NetworkOverlay {
        NetworkOverlay {
            server: Arc::clone(&self.server),
            lost: self.lost.clone(),
            tick: self.server_tick(),
            actors: self.mirrors.iter().len(),
            bytes_in_per_second: self.rates.0,
            bytes_out_per_second: self.rates.1,
            round_trip: self.clock.round_trip(),
            lead: self.clock.lead(),
            mirror_delay: self.clock.mirror_delay(),
            corrections: self.own.prediction().corrections(),
        }
    }
}

#[cfg(test)]
mod tests;
