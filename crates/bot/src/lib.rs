//! Bots (milestone 13, D12): clients without a window, driven by code. A bot connects like any
//! client, says `Hello` with a name, the data hash and the rules' version, keeps what the server
//! tells it (the players, their walks, teleports, the answers to its walks) for the tests to
//! assert on, and may wander around the spawn on its own. Where a player is at a tick follows
//! from its walks, by `rol-sim`'s arithmetic, as a client's mirrors follow them (milestone 14,
//! D1 (b)). The end-to-end test runs them against a real server; the
//! program (`cargo run -p rol-bot -- --count 20`) shows the owner a crowd.
//!
//! A bot is a client like any other: it never links the server's code (an architecture rule),
//! so it can only do what the protocol lets any client do.

mod client;
mod fighter;
mod ground;
mod wanderer;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rol_protocol::{
    ActorKind, ActorPresent, ClientMessage, CommandOutcome, Conditioner, Conditions,
    DisconnectReason, HandshakeError, MessageReader, Position, RejectReason, ServerMessage,
    WalkState, encode_to_vec,
};
use rol_sim::{Movement, RULES_VERSION, Tick, Walk};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::Notify;
use tokio::time::Instant;

use client::Client;
pub use client::{PING_INTERVAL, STILL_TICKS, SharedGround};
pub use ground::load_ground;
pub use wanderer::Wanderer;

/// A bot's clock (milestone 14, D14 (i)): its time since some start, never going back. The
/// program runs on the system's; the end-to-end tests on their manual clock, so the bots, the
/// conditioner and the server share one time and a run under latency and loss is
/// deterministic.
pub trait Clock: Send + Sync + 'static {
    fn now(&self) -> Duration;
}

/// The system's monotonic clock, from when it was made.
#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    start: std::time::Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        Self {
            start: std::time::Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.start.elapsed()
    }
}

/// How a bot joins: its rules, the conditions of its connection, the ground it predicts on, and
/// its clock.
#[derive(Clone)]
pub struct Setup {
    /// The rules' version it says in `Hello` (another one, for the test of a refusal).
    pub rules_version: u64,
    /// The conditions of its connection, each way (D9): none, a direct connection.
    pub conditions: Option<Conditions>,
    /// The ground it predicts its own walks on (D4 (x)); without, it predicts nothing.
    pub ground: Option<SharedGround>,
    pub clock: Arc<dyn Clock>,
}

impl Setup {
    /// A direct connection, this build's rules, no prediction, the system's clock.
    pub fn direct() -> Self {
        Self {
            rules_version: RULES_VERSION,
            conditions: None,
            ground: None,
            clock: Arc::new(SystemClock::new()),
        }
    }
}

/// The data hash a client says in its `Hello`: the `source` stamp of the region's manifest under
/// the cooked root `cooked_root` (milestone 13, D8 (a)), read as the client finds it.
pub fn read_data_hash(cooked_root: &std::path::Path) -> Result<u64, String> {
    use rol_cooked::keys::{REGION, manifest_key, resolve};
    let key = manifest_key(REGION);
    let path = resolve(cooked_root, &key).map_err(|error| format!("{key}: {error}"))?;
    let bytes = std::fs::read(&path).map_err(|error| {
        format!(
            "{}: {error} (cook the region with `cargo xtask cook`)",
            path.display()
        )
    })?;
    rol_world::RegionManifest::decode(&bytes)
        .map(|manifest| manifest.source)
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// The longest message a bot accepts from the server (the welcome of a full space).
const MAX_SERVER_MESSAGE: u32 = 1 << 20;

/// A walk as the protocol tells it, as `rol-sim` follows it.
pub fn walk_of(walk: WalkState) -> Walk {
    Walk {
        start: Tick::new(walk.tick),
        from: glam::Vec3::new(walk.from.x, walk.from.y, walk.from.z),
        move_goal: walk.goal.map(|goal| glam::Vec2::new(goal.x, goal.z)),
        speed: walk.speed,
    }
}

/// What a bot was told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub attacker: u64,
    pub defender: u64,
    pub damage: u32,
    pub health: u32,
    pub tick: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heal {
    pub caster: u64,
    pub target: u64,
    pub applied: u32,
    pub health: u32,
    pub tick: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeleeAttempt {
    pub attacker: u64,
    pub defender: u64,
    pub outcome: rol_protocol::MeleeOutcome,
    pub presentation: rol_protocol::MeleePresentation,
    pub tick: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Observed {
    /// Its own player's id.
    pub player: u64,
    /// The tick of its welcome.
    pub welcome_tick: u64,
    /// The radius of the area of interest its welcome named.
    pub area_of_interest: f32,
    /// The players it knows, by id: their names.
    pub names: BTreeMap<u64, String>,
    /// Monster kind ids and the health last received for the actors in view.
    pub monsters: BTreeMap<u64, u16>,
    pub health: BTreeMap<u64, u32>,
    pub strikes: Vec<Hit>,
    pub melee_attempts: Vec<MeleeAttempt>,
    pub maximum_health: BTreeMap<u64, u32>,
    appearance_ticks: BTreeMap<u64, u64>,
    pub progression_cues: Vec<(Option<u8>, Option<u16>, u64)>,
    /// Arrival relative to each fight event's drawn time, in ticks (negative is early).
    pub fight_lateness: Vec<f64>,
    /// When each confirmed approach would first be drawn by the online client.
    pub visible_approaches: Vec<Duration>,
    pub deaths: Vec<(u64, u64)>,
    pub drops: BTreeMap<u64, Position>,
    pub money: u64,
    pub equipment: BTreeMap<u64, u16>,
    pub equipment_drops: BTreeMap<u64, u16>,
    pub stack_drops: BTreeMap<u64, (u16, u16)>,
    pub inventory: Vec<rol_protocol::InventoryState>,
    pub actions: Vec<(u64, CommandOutcome)>,
    pub casts: Vec<(rol_protocol::CastState, rol_protocol::CastPhase, u64)>,
    pub skill_hits: Vec<Hit>,
    pub skill_heals: Vec<Heal>,
    pub poison_hits: Vec<Hit>,
    pub projectile_launches: Vec<rol_protocol::ProjectileLaunch>,
    pub projectile_ends: Vec<rol_protocol::ProjectileEnd>,
    pub ranged_blocks: Vec<(u64, u64)>,
    pub skill_state: Option<rol_protocol::SkillState>,
    pub cast_results: Vec<(u64, u64, rol_protocol::CastOutcome, u64)>,
    pub effect_changes: Vec<(u64, rol_protocol::EffectState, bool, u64)>,
    pub cast_lateness: Vec<f64>,
    pub expired_cast_cues: usize,
    /// Length-prefixed payload received per message kind after the welcome.
    pub bytes_by_kind: BTreeMap<&'static str, u64>,

    pub respawned: Vec<(u64, u64)>,
    /// Every walk it was told of each player, oldest first (a teleport is a walk standing where
    /// it landed, from the tick after it): where the player is at any tick follows from them.
    pub walks: BTreeMap<u64, Vec<Walk>>,
    /// The newest tick it heard of (a welcome, a walk, an answer, a pong).
    pub last_tick: u64,
    /// Players that came into view after the welcome, and players that went out of it, in order.
    pub entered: Vec<u64>,
    pub left: Vec<u64>,
    /// Teleports: (id, position, tick).
    pub teleported: Vec<(u64, Position, u64)>,
    /// The answers to its walks: (the tick tagged, what became of it).
    pub acknowledged: Vec<(u64, CommandOutcome)>,
    /// Pongs: (id, tick, microseconds into it).
    pub pongs: Vec<(u32, u64, u32)>,
    /// Its walks the server applied after their tick (late commands).
    pub late_commands: u64,
    /// The corrections of its prediction.
    pub corrections: u64,
    /// How late, in ticks, each walk of another player arrived for a mirror drawn the delay
    /// behind the server (0: in time): D6's measure.
    pub lateness: Vec<f64>,
    /// Messages received since the welcome.
    pub messages: u64,
    /// Why the server closed the connection, if it said so.
    pub disconnected: Option<DisconnectReason>,
    /// The connection is closed.
    pub closed: bool,
}

impl Observed {
    /// Where player `id` is (x, z) at `tick`, by the walks it was told: the newest walk that has
    /// begun by then (a walk stands at its `from` from the tick before its start).
    pub fn horizontal_at(&self, id: u64, tick: u64) -> Option<glam::Vec2> {
        let walks = self.walks.get(&id)?;
        let walk = walks
            .iter()
            .rev()
            .find(|walk| walk.start.number().saturating_sub(1) <= tick)
            .or_else(|| walks.first())?;
        Some(walk.horizontal_at(tick))
    }

    /// Player `id`'s newest walk.
    pub fn walk(&self, id: u64) -> Option<Walk> {
        self.walks.get(&id).and_then(|walks| walks.last()).copied()
    }

    /// Its own newest walk.
    pub fn own_walk(&self) -> Option<Walk> {
        self.walk(self.player)
    }

    fn update_health_at(&mut self, actor: u64, health: u32, tick: u64) {
        if self
            .appearance_ticks
            .get(&actor)
            .is_none_or(|&start| tick >= start)
            && let Some(known) = self.health.get_mut(&actor)
        {
            *known = health;
        }
    }

    fn heard(&mut self, tick: u64) {
        self.last_tick = self.last_tick.max(tick);
    }

    fn walked(&mut self, id: u64, walk: Walk) {
        self.heard(walk.start.number().saturating_sub(1));
        self.walks.entry(id).or_default().push(walk);
    }

    fn present(&mut self, present: ActorPresent) {
        match present.what {
            ActorKind::Player { name } => {
                self.names.insert(present.id, name);
            }
            ActorKind::Monster { kind } => {
                self.monsters.insert(present.id, kind);
            }
        }
        if let Some(visual) = present.equipment {
            self.equipment.insert(present.id, visual);
        } else {
            self.equipment.remove(&present.id);
        }
        self.appearance_ticks.insert(present.id, present.walk.tick);
        self.health.insert(present.id, present.health);
        self.maximum_health
            .insert(present.id, present.maximum_health);
        self.walks.remove(&present.id);
        self.walked(present.id, walk_of(present.walk));
    }

    fn apply(&mut self, message: ServerMessage) {
        self.messages += 1;
        let kind = match &message {
            ServerMessage::CastCue { phase, .. } => match phase {
                rol_protocol::CastPhase::Started => "cast start",
                rol_protocol::CastPhase::Cancelled => "cast cancel",
                rol_protocol::CastPhase::Completed => "cast completion",
            },
            ServerMessage::SkillHit { .. } => "skill damage",
            ServerMessage::SkillHeal { .. } => "skill healing",
            ServerMessage::PoisonPulse { .. } => "poison pulse",
            ServerMessage::EffectChanged { .. } => "timed effect",
            ServerMessage::SkillState(_) => "skill state",
            ServerMessage::CastFinished { .. } => "cast result",
            ServerMessage::Strike { .. } => "melee result",
            ServerMessage::ProjectileLaunched(_) => "projectile launch",
            ServerMessage::ProjectileEnded(_) => "projectile result",
            ServerMessage::Inventory(_) => "inventory",
            ServerMessage::EquipmentWorn { .. } => "equipment wear",
            ServerMessage::AmmunitionSpent { .. } => "ammunition",
            ServerMessage::RangedAttackEmpty { .. } => "ammunition denial",
            ServerMessage::ProgressionCue { .. } => "progression cue",
            ServerMessage::VitalityChanged { .. } => "vitality",
            ServerMessage::EquipmentChanged { .. } => "appearance",
            ServerMessage::DropAppeared {
                equipment: Some(_), ..
            } => "item drop",
            ServerMessage::ActionResult { .. } => "action result",
            _ => "other",
        };
        *self.bytes_by_kind.entry(kind).or_default() +=
            rol_protocol::encode_to_vec(&message).len() as u64;
        match message {
            ServerMessage::ActorAppeared(present) => {
                self.entered.push(present.id);
                self.present(present);
            }
            ServerMessage::ActorDisappeared { id } => {
                self.left.push(id);
                self.names.remove(&id);
                self.monsters.remove(&id);
                self.health.remove(&id);
                self.appearance_ticks.remove(&id);
                self.maximum_health.remove(&id);
                self.equipment.remove(&id);
                self.walks.remove(&id);
            }
            ServerMessage::ActorWalked { id, walk } => {
                // A walk of an actor never announced is ignored (milestone 13, D7).
                if self.walks.contains_key(&id) {
                    self.walked(id, walk_of(walk));
                }
            }
            ServerMessage::PlayerTeleported { id, position, tick } => {
                self.teleported.push((id, position, tick));
                if let Some(walk) = self.walk(id) {
                    let at = glam::Vec3::new(position.x, position.y, position.z);
                    self.walked(id, Walk::standing(Tick::new(tick + 1), at, walk.speed));
                }
            }
            ServerMessage::Acknowledged { tagged, outcome } => {
                if let CommandOutcome::Applied { tick } = outcome {
                    self.heard(tick.saturating_sub(1));
                }
                self.acknowledged.push((tagged, outcome));
            }
            ServerMessage::ApproachChanged { tick, .. }
            | ServerMessage::ActorTurned { tick, .. } => self.heard(tick),
            ServerMessage::Strike {
                attacker,
                defender,
                outcome,
                presentation,
                tick,
            } => {
                self.heard(tick);
                self.melee_attempts.push(MeleeAttempt {
                    attacker,
                    defender,
                    outcome,
                    presentation,
                    tick,
                });
                match outcome {
                    rol_protocol::MeleeOutcome::Miss => {}
                    rol_protocol::MeleeOutcome::Hit { damage, health }
                    | rol_protocol::MeleeOutcome::Critical { damage, health } => {
                        if self
                            .appearance_ticks
                            .get(&defender)
                            .is_none_or(|&start| tick >= start)
                            && let Some(known) = self.health.get_mut(&defender)
                        {
                            *known = health;
                        }
                        self.strikes.push(Hit {
                            attacker,
                            defender,
                            damage,
                            health,
                            tick,
                        });
                    }
                }
            }
            ServerMessage::ProjectileLaunched(shot) => {
                self.heard(shot.release);
                self.projectile_launches.push(shot);
            }
            ServerMessage::ProjectileEnded(shot) => {
                self.heard(shot.tick);
                if let rol_protocol::ProjectileResult::Attack(
                    rol_protocol::MeleeOutcome::Hit { health, .. }
                    | rol_protocol::MeleeOutcome::Critical { health, .. },
                ) = shot.result
                {
                    self.update_health_at(shot.defender, health, shot.tick);
                }
                self.projectile_ends.push(shot);
            }
            ServerMessage::RangedAttackBlocked { defender, tick } => {
                self.heard(tick);
                self.ranged_blocks.push((defender, tick));
            }
            ServerMessage::RangedAttackEmpty { tick } => self.heard(tick),
            ServerMessage::AmmunitionSpent {
                revision,
                category,
                quantity,
                attack,
                wear,
            } => {
                if let Some(mut state) = self.inventory.last().copied()
                    && state.ammunition_spent(revision, category, quantity, attack, wear)
                {
                    self.inventory.push(state);
                }
            }
            ServerMessage::EquipmentWorn { revision, wear } => {
                if let Some(mut state) = self.inventory.last().copied()
                    && state.equipment_worn(revision, wear)
                {
                    self.inventory.push(state);
                }
            }
            ServerMessage::Death {
                actor,
                position,
                tick,
            } => {
                self.heard(tick);
                self.deaths.push((actor, tick));
                if let Some(walk) = self.walk(actor) {
                    self.walked(
                        actor,
                        Walk::standing(
                            Tick::new(tick + 1),
                            glam::Vec3::new(position.x, position.y, position.z),
                            walk.speed,
                        ),
                    );
                }
            }
            ServerMessage::HealthRestored {
                actor,
                health,
                tick,
            } => {
                self.heard(tick);
                if let Some(current) = self.health.get_mut(&actor) {
                    *current = health;
                }
            }
            ServerMessage::PlayerRespawned {
                player,
                position,
                health,
                tick,
            } => {
                self.heard(tick);
                self.respawned.push((player, tick));
                if let Some(current) = self.health.get_mut(&player) {
                    *current = health;
                }
                if let Some(walk) = self.walk(player) {
                    let at = glam::Vec3::new(position.x, position.y, position.z);
                    self.walked(player, Walk::standing(Tick::new(tick + 1), at, walk.speed));
                }
            }
            ServerMessage::DropAppeared {
                id,
                position,
                tick,
                equipment,
            } => {
                self.heard(tick);
                self.drops.insert(id, position);
                if let Some(visual) = equipment {
                    self.equipment_drops.insert(id, visual);
                }
            }
            ServerMessage::DropDisappeared { id, tick } => {
                self.heard(tick);
                self.drops.remove(&id);
                self.equipment_drops.remove(&id);
                self.stack_drops.remove(&id);
            }
            ServerMessage::StackAppeared {
                id,
                position,
                tick,
                definition,
                quantity,
            } => {
                self.heard(tick);
                self.drops.insert(id, position);
                self.stack_drops.insert(id, (definition, quantity));
            }
            ServerMessage::MoneyChanged { money, tick } => {
                self.heard(tick);
                self.money = money;
            }
            ServerMessage::Pong {
                id,
                tick,
                into_tick,
            } => {
                self.heard(tick);
                self.pongs.push((id, tick, into_tick));
            }
            ServerMessage::ActionResult { request, outcome } => {
                self.actions.push((request, outcome));
            }
            ServerMessage::CastCue { cast, phase, tick } => {
                self.heard(tick);
                self.casts.push((cast, phase, tick));
            }
            ServerMessage::SkillHit {
                caster,
                defender,
                damage,
                health,
                tick,
                ..
            } => {
                self.heard(tick);
                self.update_health_at(defender, health, tick);
                self.skill_hits.push(Hit {
                    attacker: caster,
                    defender,
                    damage,
                    health,
                    tick,
                });
            }
            ServerMessage::SkillState(state) => self.skill_state = Some(state),
            ServerMessage::CastFinished {
                request,
                execution,
                outcome,
                tick,
            } => {
                self.heard(tick);
                self.cast_results.push((request, execution, outcome, tick));
            }
            ServerMessage::SkillHeal {
                caster,
                target,
                applied,
                health,
                tick,
                ..
            } => {
                self.heard(tick);
                self.update_health_at(target, health, tick);
                self.skill_heals.push(Heal {
                    caster,
                    target,
                    applied,
                    health,
                    tick,
                });
            }
            ServerMessage::PoisonPulse {
                source,
                target,
                damage,
                health,
                tick,
            } => {
                self.heard(tick);
                self.update_health_at(target, health, tick);
                self.poison_hits.push(Hit {
                    attacker: source,
                    defender: target,
                    damage,
                    health,
                    tick,
                });
            }
            ServerMessage::EffectChanged {
                actor,
                effect,
                active,
                tick,
            } => {
                self.heard(tick);
                self.effect_changes.push((actor, effect, active, tick));
            }
            ServerMessage::Inventory(state) => {
                if let Some(wallet) = state.wallet {
                    self.money = wallet;
                }
                self.inventory.push(*state);
            }
            ServerMessage::ProgressionCue { level, class, tick } => {
                self.heard(tick);
                self.progression_cues.push((level, class, tick));
            }
            ServerMessage::VitalityChanged {
                actor,
                health,
                maximum_health,
                tick,
            } => {
                self.heard(tick);
                if self
                    .appearance_ticks
                    .get(&actor)
                    .is_none_or(|&start| tick >= start)
                    && let Some(current) = self.health.get_mut(&actor)
                {
                    *current = health;
                    self.maximum_health.insert(actor, maximum_health);
                }
            }
            ServerMessage::EquipmentChanged {
                actor,
                visual,
                tick,
            } => {
                self.heard(tick);
                if let Some(visual) = visual {
                    self.equipment.insert(actor, visual);
                } else {
                    self.equipment.remove(&actor);
                }
            }
            ServerMessage::Disconnected { reason } => self.disconnected = Some(reason),
            // only before the welcome, handled by `connect`
            ServerMessage::Welcome { .. } | ServerMessage::Rejected { .. } => {}
        }
    }
}

/// Why a bot could not join.
#[derive(Debug, Clone, PartialEq)]
pub enum JoinError {
    /// The connection failed or closed before an answer.
    Io(String),
    /// The server's answer: another version, a refusal, a disconnection, not the protocol
    /// (`rol-protocol`'s handshake, the same the game client reads).
    Handshake(HandshakeError),
    /// No answer in time.
    TimedOut,
}

impl JoinError {
    /// The refusal, if the server refused the `Hello`.
    pub fn rejected(&self) -> Option<RejectReason> {
        match self {
            Self::Handshake(HandshakeError::Rejected(reason)) => Some(*reason),
            _ => None,
        }
    }
}

impl std::fmt::Display for JoinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "the connection failed: {error}"),
            Self::Handshake(error) => write!(f, "{error}"),
            Self::TimedOut => write!(f, "no answer in time"),
        }
    }
}

impl std::error::Error for JoinError {}

/// How long a bot waits for the server to answer its `Hello`.
const JOIN_TIMEOUT: Duration = Duration::from_secs(10);

/// A bot's connection between its tasks and its driver: the conditioner each way, and its
/// client when it predicts.
struct Link {
    clock: Arc<dyn Clock>,
    /// The server's messages on their way (D9), when conditioned.
    down: Option<Conditioner<ServerMessage>>,
    /// The bot's messages on their way, when conditioned.
    up: Option<Conditioner<Vec<u8>>>,
    client: Option<Client>,
}

impl Link {
    /// A message of the server arrived at `now`: recorded, and heard by the client.
    fn deliver(&mut self, message: ServerMessage, now: Duration, observed: &mut Observed) {
        let heard = message.clone();
        observed.apply(message);
        if let Some(client) = &mut self.client {
            client.hear(&heard, now, observed);
        }
    }
}

struct Shared {
    observed: Mutex<Observed>,
    changed: Notify,
    link: Mutex<Link>,
    /// Bytes written to the server, and bytes read from it and passed on (for a deterministic
    /// test's quiescence).
    written: AtomicU64,
    read: AtomicU64,
}

impl Shared {
    fn observed(&self) -> MutexGuard<'_, Observed> {
        self.observed
            .lock()
            .expect("a bot's lock is never poisoned")
    }

    fn link(&self) -> MutexGuard<'_, Link> {
        self.link.lock().expect("a bot's lock is never poisoned")
    }
}

/// A connected bot.
pub struct Bot {
    name: String,
    write: tokio::sync::Mutex<OwnedWriteHalf>,
    shared: Arc<Shared>,
    reader: tokio::task::JoinHandle<()>,
}

impl std::fmt::Debug for Bot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bot")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl Drop for Bot {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl Bot {
    /// Connects to `server` as `name` with this `data_hash`, directly (no conditions, no
    /// prediction), and waits for the welcome.
    pub async fn join(
        server: SocketAddr,
        name: &str,
        data_hash: u64,
        tables_hash: u64,
    ) -> Result<Self, JoinError> {
        Self::join_with(server, name, data_hash, tables_hash, Setup::direct()).await
    }

    /// [`Self::join`] with another rules' version: for the test of a client of other rules.
    pub async fn join_with_rules(
        server: SocketAddr,
        name: &str,
        data_hash: u64,
        tables_hash: u64,
        rules_version: u64,
    ) -> Result<Self, JoinError> {
        let setup = Setup {
            rules_version,
            ..Setup::direct()
        };
        Self::join_with(server, name, data_hash, tables_hash, setup).await
    }

    /// Connects as `setup` says and waits for the welcome (the handshake is never conditioned).
    /// A conditioned or predicting bot must then be driven: [`Self::pump`] at its clock's times.
    pub async fn join_with(
        server: SocketAddr,
        name: &str,
        data_hash: u64,
        tables_hash: u64,
        setup: Setup,
    ) -> Result<Self, JoinError> {
        let io = |error: std::io::Error| JoinError::Io(error.to_string());
        let stream = TcpStream::connect(server).await.map_err(io)?;
        stream.set_nodelay(true).map_err(io)?;
        let (mut read, mut write) = stream.into_split();
        let hello = rol_protocol::hello(name, data_hash, tables_hash, setup.rules_version);
        write.write_all(&hello).await.map_err(io)?;

        let mut reader = MessageReader::new(MAX_SERVER_MESSAGE);
        let deadline = Instant::now() + JOIN_TIMEOUT;
        let mut preamble_read = false;
        let mut filled = 0;
        let welcome = loop {
            match rol_protocol::read_answer(&mut reader, &mut preamble_read) {
                Ok(Some(welcome)) => break welcome,
                Ok(None) => filled += fill(&mut read, &mut reader, deadline).await?,
                Err(error) => return Err(JoinError::Handshake(error)),
            }
        };
        let mut observed = Observed {
            player: welcome.player,
            welcome_tick: welcome.tick,
            area_of_interest: welcome.area_of_interest,
            last_tick: welcome.tick,
            ..Observed::default()
        };
        for present in welcome.actors {
            observed.present(present);
        }
        let now = setup.clock.now();
        let client = setup
            .ground
            .map(|ground| Client::new(welcome.player, welcome.tick, &observed, ground, now));
        let link = Link {
            clock: Arc::clone(&setup.clock),
            down: setup
                .conditions
                .map(|conditions| Conditioner::new(conditions.with_seed(conditions.seed ^ 0xD0))),
            up: setup.conditions.map(Conditioner::new),
            client,
        };
        let shared = Arc::new(Shared {
            observed: Mutex::new(observed),
            changed: Notify::new(),
            link: Mutex::new(link),
            written: AtomicU64::new(hello.len() as u64),
            read: AtomicU64::new(0),
        });
        let reader = tokio::spawn(read_messages(read, reader, filled, Arc::clone(&shared)));
        Ok(Self {
            name: name.to_owned(),
            write: tokio::sync::Mutex::new(write),
            shared,
            reader,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its own player's id.
    pub fn id(&self) -> u64 {
        self.observed().player
    }

    /// What it was told so far.
    pub fn observed(&self) -> MutexGuard<'_, Observed> {
        self.shared.observed()
    }

    /// (bytes written to the server, bytes read from it and passed on) so far.
    pub fn traffic(&self) -> (u64, u64) {
        (
            self.shared.written.load(Ordering::Relaxed),
            self.shared.read.load(Ordering::Relaxed),
        )
    }

    /// Its predicted tick and own character, when it predicts.
    pub fn predicted(&self) -> Option<(u64, Movement)> {
        self.shared
            .link()
            .client
            .as_ref()
            .map(|client| (client.prediction().tick(), client.prediction().movement()))
    }

    /// Its estimate of the server's tick at its clock's now, and its lead, when it predicts.
    pub fn clock_estimate(&self) -> Option<(f64, f64)> {
        let link = self.shared.link();
        let now = link.clock.now();
        link.client
            .as_ref()
            .map(|client| (client.clock().now(now), client.clock().lead()))
    }

    /// Sets it wandering by `wanderer`'s goals, or still (`None`), when it predicts.
    pub fn set_wanderer(&self, wanderer: Option<Wanderer>) {
        if let Some(client) = &mut self.shared.link().client {
            client.set_wanderer(wanderer);
        }
    }

    /// Fight the nearest visible monster and try to collect the drop from its death.
    pub fn fight(&self) {
        if let Some(client) = &mut self.shared.link().client {
            client.fight();
        }
    }

    /// Writes bytes to the server, counting them.
    async fn write_now(&self, bytes: &[u8]) -> std::io::Result<()> {
        self.write.lock().await.write_all(bytes).await?;
        self.shared
            .written
            .fetch_add(bytes.len() as u64, Ordering::Relaxed);
        Ok(())
    }

    /// Sends a message: at once, or through the conditioner (released by [`Self::pump`]).
    pub async fn send(&self, message: &ClientMessage) -> std::io::Result<()> {
        self.send_bytes(&encode_to_vec(message)).await
    }

    /// Sends raw bytes: for the tests of a misbehaving client.
    pub async fn send_bytes(&self, bytes: &[u8]) -> std::io::Result<()> {
        {
            let mut link = self.shared.link();
            let now = link.clock.now();
            if let Some(up) = &mut link.up {
                up.send(now, bytes.to_vec());
                return Ok(());
            }
        }
        self.write_now(bytes).await
    }

    /// Walks to (x, z), tagged with the tick after the newest it heard of; returns the tag. (A
    /// predicting bot walks by its wanderer instead, tagging with its own tick.)
    pub async fn walk_to(&self, x: f32, z: f32) -> std::io::Result<u64> {
        let tick = self.observed().last_tick + 1;
        self.send(&ClientMessage::WalkTo { tick, x, z }).await?;
        Ok(tick)
    }

    /// The bot at its clock's now: the server's messages that have arrived are delivered, its
    /// client (when it predicts) reconciles, moves its clock, wanders, predicts and pings, and
    /// its messages that have arrived at the server are written.
    pub async fn pump(&self) -> std::io::Result<()> {
        let mut to_write = Vec::new();
        {
            let mut link = self.shared.link();
            let now = link.clock.now();
            let mut observed = self.shared.observed();
            let mut arrived = Vec::new();
            if let Some(down) = &mut link.down {
                down.receive(now, &mut arrived);
            }
            for message in arrived {
                link.deliver(message, now, &mut observed);
            }
            let outgoing = link
                .client
                .as_mut()
                .map(|client| client.pump(now, &mut observed))
                .unwrap_or_default();
            for message in outgoing {
                let bytes = encode_to_vec(&message);
                match &mut link.up {
                    Some(up) => up.send(now, bytes),
                    None => to_write.push(bytes),
                }
            }
            if let Some(up) = &mut link.up {
                up.receive(now, &mut to_write);
            }
        }
        self.shared.changed.notify_waiters();
        for bytes in to_write {
            self.write_now(&bytes).await?;
        }
        Ok(())
    }

    /// Drives the bot on its clock until the connection closes: a pump every few milliseconds
    /// (the program's loop; the tests pump by hand).
    pub async fn drive(&self) {
        const EVERY: Duration = Duration::from_millis(5);
        while !self.observed().closed {
            if self.pump().await.is_err() {
                return;
            }
            tokio::time::sleep(EVERY).await;
        }
    }

    /// Waits until `condition` holds on what it was told, for at most `timeout`: whether it
    /// does. Woken by every message, never sleeping a fixed time.
    pub async fn wait_until(
        &self,
        timeout: Duration,
        mut condition: impl FnMut(&Observed) -> bool,
    ) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            let changed = self.shared.changed.notified();
            let mut changed = std::pin::pin!(changed);
            changed.as_mut().enable();
            if condition(&self.observed()) {
                return true;
            }
            if tokio::time::timeout_at(deadline, changed).await.is_err() {
                return condition(&self.observed());
            }
        }
    }
}

/// Reads more bytes before `deadline`: how many.
async fn fill(
    read: &mut OwnedReadHalf,
    reader: &mut MessageReader,
    deadline: Instant,
) -> Result<u64, JoinError> {
    let mut buffer = [0; 4096];
    match tokio::time::timeout_at(deadline, read.read(&mut buffer)).await {
        Err(_) => Err(JoinError::TimedOut),
        Ok(Ok(0)) => Err(JoinError::Io("closed by the server".into())),
        Ok(Err(error)) => Err(JoinError::Io(error.to_string())),
        Ok(Ok(count)) => {
            reader.push(&buffer[..count]);
            Ok(count as u64)
        }
    }
}

/// The reading task: every message to the bot, at its clock's now (through the conditioner when
/// conditioned), until the connection closes.
async fn read_messages(
    mut read: OwnedReadHalf,
    mut reader: MessageReader,
    filled: u64,
    shared: Arc<Shared>,
) {
    let mut buffer = vec![0; 16 * 1024];
    // what the handshake read, the welcome and whatever came with it
    let mut pushed = filled;
    loop {
        let mut ended = false;
        {
            let mut link = shared.link();
            let now = link.clock.now();
            loop {
                match reader.read_message::<ServerMessage>() {
                    Ok(Some(message)) => match &mut link.down {
                        Some(down) => down.send(now, message),
                        None => link.deliver(message, now, &mut shared.observed()),
                    },
                    Ok(None) => break,
                    Err(_) => {
                        ended = true;
                        break;
                    }
                }
            }
            let handled = pushed - reader.buffered() as u64;
            shared.read.store(handled, Ordering::Relaxed);
        }
        shared.changed.notify_waiters();
        if ended {
            break;
        }
        match read.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(count) => {
                reader.push(&buffer[..count]);
                pushed += count as u64;
            }
        }
    }
    shared.observed().closed = true;
    shared.changed.notify_waiters();
}

#[cfg(test)]
mod tests;
