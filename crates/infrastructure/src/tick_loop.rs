//! The tick loop (milestone 13, D5): a thread of its own, the **only owner of the space**. The
//! network tasks never touch the space; they send what clients ask through a channel, and the
//! loop answers through each connection's outbox.
//!
//! Each tick, in order: the connections that broke their outbox's bound leave; what arrived
//! since the last tick is applied in arrival order (entering, walking, teleporting, leaving);
//! the space steps; its domain events become messages, each encoded **once** and its bytes
//! shared by every connection told (`Welcome` to a newcomer, `ActorAppeared`,
//! `ActorDisappeared`, `ActorWalked` and `PlayerTeleported` to the others); then each client's
//! walks are acknowledged, after the walk they changed so a client reads the walk first. Nothing
//! is sent every tick (milestone 14, D1 (b)): only what changed. This is the boundary of PLAN 2:
//! messages become domain operations, and domain events become messages, here and nowhere else.
//!
//! When it runs is the [`Scheduler`]'s, from the injected [`Clock`]; how long each tick takes is
//! measured and logged once per window ([`TickMetrics`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use std::time::{Duration, Instant};

use glam::{Vec2, Vec3};
use log::{debug, info, warn};
use rol_protocol::{
    Action, ActorId, ActorKind, ActorPresent, CastOutcome, CastPhase, CastState, CommandOutcome,
    CommandRefusal, Point, Position, RejectReason, ServerMessage, WalkState, encode_to_vec,
};
use rol_server::{
    AttackDenial, CastDenial, CastId, CastTarget, DomainEvent, DropContents, DropId, EnterDenial,
    EquipmentDenial, ItemInstanceId, MonsterFactory, PickupDenial, PlayerId, PlayerProfile, Space,
    WalkToDenial,
};
use rol_sim::Walk;
use rol_world::LoadedCells;

use crate::clock::Clock;
use crate::config::AreaOfInterest;
use crate::connection::{ConnectionId, Inbound};
use crate::console::{CONSOLE_HELP, ConsoleCommand};
use crate::metrics::{ClientBytes, TickMetrics, TickSignal, Traffic, WindowReport, metrics_line};
use crate::outbox::{Bytes, Outbox, Overflow};
use crate::scheduler::Scheduler;

/// A connection whose player is in the space.
#[derive(Debug)]
struct Registered {
    player: PlayerId,
    outbox: Arc<Outbox>,
    /// Told `Welcome`: from then on it receives the others' events.
    welcomed: bool,
    /// Bytes written to it when the metrics' window started.
    written_at_window: u64,
    /// The players its client sees: its area of interest (D2).
    in_view: BTreeSet<ActorId>,
    drops_in_view: BTreeSet<DropId>,
}

/// The most ticks ahead of the server a command is held for (milestone 14, D3 (a)): 500 ms, far
/// beyond any honest client's lead (its one-way latency, jitter and a tick).
pub const MAX_TICKS_AHEAD: u64 = 10;
/// A command tagged further ahead than this (a minute) is not a clock that ran ahead for a
/// moment: the connection is closed (D3 (2); docs/CONVENTIONS.md, section 10).
pub const ABSURD_TICKS_AHEAD: u64 = 60 * rol_sim::TICKS_PER_SECOND as u64;

const ACTIONS_PER_TICK: usize = 8;
const _: () = assert!(rol_server::BAG_SLOTS == rol_protocol::BAG_SLOTS);

/// A command waiting in the jitter buffer for its application tick.
#[derive(Debug, Clone, Copy)]
struct Waiting {
    connection: ConnectionId,
    tagged: u64,
    intent: Intent,
}

#[derive(Debug, Clone, Copy)]
enum Intent {
    Walk(Vec2),
    Action { request: u64, action: Action },
}

impl Intent {
    fn reply(self, tagged: u64, outcome: CommandOutcome) -> ServerMessage {
        match self {
            Self::Walk(_) => ServerMessage::Acknowledged { tagged, outcome },
            Self::Action { request, .. } => ServerMessage::ActionResult { request, outcome },
        }
    }
}

#[derive(Clone, Copy)]
enum Audience {
    Actor(ActorId),
    Fight(ActorId, ActorId),
    Owner(ActorId),
    Cast(ActorId, CastPhase),
}

/// The loop's state: the space and who is connected to it.
pub struct TickLoop<C> {
    space: Space<LoadedCells>,
    monster_kinds: BTreeMap<u16, MonsterFactory>,
    test_profiles: BTreeMap<String, PlayerProfile>,
    connections: BTreeMap<ConnectionId, Registered>,
    by_player: BTreeMap<PlayerId, ConnectionId>,
    inbox: mpsc::Receiver<Inbound>,
    /// Connections dropped for not reading: their players leave at the next tick.
    overflowed: Vec<ConnectionId>,
    clock: C,
    metrics: TickMetrics,
    traffic: Arc<Traffic>,
    open: Arc<AtomicUsize>,
    signal: Arc<TickSignal>,
    /// When the tick under way started, on the clock.
    tick_started: Duration,
    /// This tick's answers to `WalkTo`, sent after its events.
    acknowledgements: Vec<(ConnectionId, ServerMessage)>,
    /// Each client's area of interest (D2).
    area_of_interest: AreaOfInterest,
    /// The **jitter buffer** (D3 (a), D13 (a)): walks held until the tick they are tagged with,
    /// by tick, each tick's in the order they arrived. The domain never sees a tag: the tick
    /// loop calls the space's operation when the tick comes.
    waiting: BTreeMap<u64, BTreeMap<ConnectionId, Vec<Waiting>>>,
    pickups: BTreeMap<(PlayerId, DropId), u64>,
    cast_requests: BTreeMap<CastId, (ConnectionId, u64)>,
}

fn position(at: Vec3) -> Position {
    Position {
        x: at.x,
        y: at.y,
        z: at.z,
    }
}

fn physical_outcome(outcome: rol_server::MeleeOutcome) -> rol_protocol::MeleeOutcome {
    match outcome {
        rol_server::MeleeOutcome::Miss => rol_protocol::MeleeOutcome::Miss,
        rol_server::MeleeOutcome::Hit { damage, health } => {
            rol_protocol::MeleeOutcome::Hit { damage, health }
        }
        rol_server::MeleeOutcome::Critical { damage, health } => {
            rol_protocol::MeleeOutcome::Critical { damage, health }
        }
    }
}

fn bytes(message: &ServerMessage) -> Bytes {
    encode_to_vec(message).into()
}

/// A domain walk as the protocol tells it.
fn walk_state(walk: Walk) -> WalkState {
    WalkState {
        tick: walk.start.number(),
        from: position(walk.from),
        goal: walk.move_goal.map(|goal| Point {
            x: goal.x,
            z: goal.y,
        }),
        speed: walk.speed,
    }
}

/// Why a walk was refused, as the client is told.
fn refusal(denial: WalkToDenial) -> Option<CommandRefusal> {
    match denial {
        // the connection's player is always in the space: nothing to answer
        WalkToDenial::UnknownPlayer => None,
        WalkToDenial::GoalOutsideRegion => Some(CommandRefusal::GoalOutsideRegion),
        WalkToDenial::GoalWithoutGround => Some(CommandRefusal::GoalWithoutGround),
        WalkToDenial::GoalTooFar => Some(CommandRefusal::GoalTooFar),
        WalkToDenial::Dead => Some(CommandRefusal::Dead),
    }
}

fn attack_refusal(denial: AttackDenial) -> Option<CommandRefusal> {
    match denial {
        AttackDenial::UnknownAttacker => None,
        AttackDenial::BrokenWeapon => Some(CommandRefusal::BrokenWeapon),
        AttackDenial::Dead => Some(CommandRefusal::Dead),
        AttackDenial::Casting => Some(CommandRefusal::Casting),
        AttackDenial::UnknownTarget => Some(CommandRefusal::UnknownTarget),
        AttackDenial::TargetDead => Some(CommandRefusal::TargetDead),
        AttackDenial::NotHostile => Some(CommandRefusal::NotHostile),
        AttackDenial::TargetTooFar => Some(CommandRefusal::TargetTooFar),
    }
}

fn pickup_refusal(denial: PickupDenial) -> Option<CommandRefusal> {
    match denial {
        PickupDenial::UnknownPlayer => None,
        PickupDenial::Dead => Some(CommandRefusal::Dead),
        PickupDenial::UnknownDrop => Some(CommandRefusal::UnknownDrop),
        PickupDenial::NotOwner => Some(CommandRefusal::NotDropOwner),
        PickupDenial::MoneyLimit => Some(CommandRefusal::MoneyLimit),
        PickupDenial::Casting => Some(CommandRefusal::Casting),
        PickupDenial::BagFull => Some(CommandRefusal::BagFull),
        PickupDenial::Interrupted => Some(CommandRefusal::PickupInterrupted),
    }
}

fn cast_refusal(denial: CastDenial) -> Option<CommandRefusal> {
    Some(match denial {
        CastDenial::UnknownPlayer => return None,
        CastDenial::Dead => CommandRefusal::Dead,
        CastDenial::AlreadyCasting => CommandRefusal::Casting,
        CastDenial::UnknownSkill => CommandRefusal::UnknownSkill,
        CastDenial::NoCast => CommandRefusal::NoCast,
        CastDenial::CoolingDown => CommandRefusal::CoolingDown,
        CastDenial::GlobalCooldown => CommandRefusal::GlobalCooldown,
        CastDenial::InsufficientMana => CommandRefusal::InsufficientMana,
        CastDenial::InvalidTarget => CommandRefusal::InvalidSkillTarget,
        CastDenial::UnknownTarget => CommandRefusal::UnknownTarget,
        CastDenial::TargetDead => CommandRefusal::TargetDead,
        CastDenial::TargetInvulnerable => CommandRefusal::TargetInvulnerable,
        CastDenial::InvalidGround => CommandRefusal::InvalidGround,
        CastDenial::OutOfReach => CommandRefusal::CastOutOfReach,
    })
}

fn equipment_refusal(denial: EquipmentDenial) -> Option<CommandRefusal> {
    Some(match denial {
        EquipmentDenial::UnknownPlayer => return None,
        EquipmentDenial::Dead => CommandRefusal::Dead,
        EquipmentDenial::Casting => CommandRefusal::Casting,
        EquipmentDenial::ItemNotInBag => CommandRefusal::ItemNotInBag,
        EquipmentDenial::ItemNotInHand => CommandRefusal::ItemNotInHand,
        EquipmentDenial::BagFull => CommandRefusal::BagFull,
        EquipmentDenial::InvalidCombatProfile => CommandRefusal::InvalidEquipmentProfile,
        EquipmentDenial::Requirements => CommandRefusal::EquipmentRequirements,
        EquipmentDenial::Broken => CommandRefusal::BrokenWeapon,
        EquipmentDenial::StaleEquipment => CommandRefusal::StaleEquipment,
        EquipmentDenial::GradeCap => CommandRefusal::GradeCap,
        EquipmentDenial::InsufficientMaterial => CommandRefusal::InsufficientMaterial,
        EquipmentDenial::InsufficientCoins => CommandRefusal::InsufficientCoins,
        EquipmentDenial::SocketUnavailable => CommandRefusal::SocketUnavailable,
        EquipmentDenial::IncompatibleGem => CommandRefusal::IncompatibleGem,
        EquipmentDenial::FullCondition => CommandRefusal::FullCondition,
    })
}

fn inventory_refusal(denial: rol_server::InventoryDenial) -> Option<CommandRefusal> {
    use rol_server::InventoryDenial as Denial;
    Some(match denial {
        Denial::UnknownPlayer => return None,
        Denial::Dead => CommandRefusal::Dead,
        Denial::Casting => CommandRefusal::Casting,
        Denial::BagFull => CommandRefusal::BagFull,
        Denial::StaleEntry => CommandRefusal::StaleBagEntry,
        Denial::NotAmmunition => CommandRefusal::NotAmmunition,
        Denial::NoAmmunition => CommandRefusal::NoAmmunition,
        Denial::AmmunitionFull => CommandRefusal::AmmunitionFull,
        Denial::NotConsumable => CommandRefusal::NotConsumable,
        Denial::Cooldown => CommandRefusal::ItemCoolingDown,
        Denial::LevelTooLow => CommandRefusal::LevelRequired,
        Denial::ResourceFull => CommandRefusal::ResourceFull,
        Denial::AlreadyRecovering => CommandRefusal::AlreadyRecovering,
    })
}

fn stack_state(stack: rol_server::ItemStack, ready: u64) -> rol_protocol::StackState {
    rol_protocol::StackState {
        definition: stack.definition.id,
        quantity: stack.quantity(),
        ready,
    }
}

fn progression_refusal(denial: rol_server::ProgressionDenial) -> Option<CommandRefusal> {
    use rol_server::ProgressionDenial;
    Some(match denial {
        ProgressionDenial::UnknownPlayer => return None,
        ProgressionDenial::Dead => CommandRefusal::Dead,
        ProgressionDenial::Casting => CommandRefusal::Casting,
        ProgressionDenial::UnknownClass => CommandRefusal::UnknownClass,
        ProgressionDenial::InvalidPromotion => CommandRefusal::InvalidPromotion,
        ProgressionDenial::LevelRequired => CommandRefusal::LevelRequired,
        ProgressionDenial::ReadOnlyAttribute => CommandRefusal::ReadOnlyAttribute,
        ProgressionDenial::NoAttributePoints => CommandRefusal::NoAttributePoints,
        ProgressionDenial::IneligibleHand => CommandRefusal::IneligibleHand,
        ProgressionDenial::InvalidCombatProfile => CommandRefusal::InvalidProgressionProfile,
        ProgressionDenial::UnknownPassive => CommandRefusal::UnknownPassive,
        ProgressionDenial::InvalidPassiveRank => CommandRefusal::InvalidPassiveRank,
        ProgressionDenial::PassiveAlreadyLearned => CommandRefusal::PassiveAlreadyLearned,
        ProgressionDenial::PassiveClassRequired => CommandRefusal::PassiveClassRequired,
        ProgressionDenial::NoSkillPoints => CommandRefusal::NoSkillPoints,
    })
}

fn inventory(
    state: rol_server::InventoryState,
    hand: rol_server::HandStats,
    progression: Option<rol_server::ProgressionView>,
    wallet: Option<u64>,
) -> ServerMessage {
    let item = |entry: rol_server::ItemInstance| rol_protocol::ItemState {
        instance: entry.id.number(),
        definition: entry.equipment.definition,
        condition: entry.condition(),
        repair_quote: entry.repair_quote(),
        grade: entry.grade(),
        socket: match entry.socket() {
            rol_server::Socket::Absent => rol_protocol::SocketState::Absent,
            rol_server::Socket::Empty => rol_protocol::SocketState::Empty,
            rol_server::Socket::Filled { definition, .. } => {
                rol_protocol::SocketState::Filled(definition)
            }
        },
    };
    ServerMessage::Inventory(Box::new(rol_protocol::InventoryState {
        revision: state.revision,
        wallet,
        bag: std::array::from_fn(|index| {
            state.bag[index].map(|entry| match entry {
                rol_server::BagEntry::Equipment(equipment) => {
                    rol_protocol::BagEntry::Equipment(item(equipment))
                }
                rol_server::BagEntry::Stack(stack) => {
                    rol_protocol::BagEntry::Stack(stack_state(stack, state.ready[index]))
                }
            })
        }),
        main_hand: state.main_hand.map(item),
        loaded: state
            .loaded
            .map(|entry| entry.map(|stack| stack_state(stack, 0))),
        progression: progression.map(|view| rol_protocol::ProgressionState {
            level: view.state.level,
            class: view.state.class,
            experience: view.state.experience,
            threshold: view.state.threshold,
            attribute_points: view.state.attribute_points,
            skill_points: view.state.skill_points,
            attributes: view.attributes.values(),
            destinations: view.state.destinations,
            maximum_health: view.maximum_health,
            defence: view.melee.defence,
            hit: view.melee.hit,
            dodge: view.melee.dodge,
            critical_chance: view.melee.critical_chance,
            speed: view.speed,
            passives: view.passives.map(|passive| {
                passive.map(|state| rol_protocol::PassiveState {
                    skill: state.skill,
                    rank: state.rank,
                    active: state.active,
                    can_buy: state.can_buy,
                })
            }),
        }),
        hand: rol_protocol::HandStats {
            attack: hand.attack,
            interval_ticks: hand.interval_ticks,
            edge_reach: hand.edge_reach,
        },
    }))
}

fn cast_cue(caster: ActorId, cast: rol_server::Cast, phase: CastPhase, tick: u64) -> ServerMessage {
    ServerMessage::CastCue {
        cast: CastState {
            execution: cast.execution.number(),
            caster,
            skill: cast.skill.id,
            epicenter: position(cast.epicenter),
            start: cast.start.number(),
            due: cast.due.number(),
        },
        phase,
        tick,
    }
}

fn effect_message(
    actor: ActorId,
    effect: rol_server::TimedEffect,
    active: bool,
    tick: u64,
) -> ServerMessage {
    ServerMessage::EffectChanged {
        actor,
        effect: rol_protocol::EffectState {
            kind: match effect.kind {
                rol_server::EffectKind::Haste => rol_protocol::EffectKind::Haste,
                rol_server::EffectKind::Slow => rol_protocol::EffectKind::Slow,
                rol_server::EffectKind::Poison => rol_protocol::EffectKind::Poison,
            },
            source: effect.source.number(),
            start: effect.start.number(),
            expiry: effect.expiry.number(),
        },
        active,
        tick,
    }
}

fn skill_state(player: &rol_server::Player, tick: u64) -> ServerMessage {
    let mut cooldowns = player
        .skill_cooldowns()
        .filter(|&(_, ready)| ready.number() > tick);
    ServerMessage::SkillState(rol_protocol::SkillState {
        mana: player.mana(),
        maximum_mana: player.maximum_mana(),
        global_ready: player.global_cooldown().number(),
        cooldowns: std::array::from_fn(|_| {
            cooldowns
                .next()
                .map(|(skill, ready)| rol_protocol::SkillCooldown {
                    skill,
                    ready: ready.number(),
                })
        }),
    })
}

impl<C: Clock> TickLoop<C> {
    pub fn new(
        space: Space<LoadedCells>,
        inbox: mpsc::Receiver<Inbound>,
        clock: C,
        traffic: Arc<Traffic>,
        open: Arc<AtomicUsize>,
        signal: Arc<TickSignal>,
        area_of_interest: AreaOfInterest,
    ) -> Self {
        Self {
            space,
            monster_kinds: BTreeMap::new(),
            test_profiles: BTreeMap::new(),
            connections: BTreeMap::new(),
            by_player: BTreeMap::new(),
            inbox,
            overflowed: Vec::new(),
            clock,
            metrics: TickMetrics::new(),
            traffic,
            open,
            signal,
            tick_started: Duration::ZERO,
            acknowledgements: Vec::new(),
            waiting: BTreeMap::new(),
            pickups: BTreeMap::new(),
            cast_requests: BTreeMap::new(),
            area_of_interest,
        }
    }

    pub fn with_monster_kinds(mut self, kinds: BTreeMap<u16, MonsterFactory>) -> Self {
        self.monster_kinds = kinds;
        self
    }

    pub fn with_test_profiles(mut self, profiles: BTreeMap<String, PlayerProfile>) -> Self {
        self.test_profiles = profiles;
        self
    }

    /// Runs ticks as the scheduler says until `stop` is set.
    pub fn run(mut self, stop: &AtomicBool) {
        let mut scheduler = Scheduler::new(self.clock.now());
        while !stop.load(Ordering::Relaxed) {
            let plan = scheduler.plan(self.clock.now());
            if plan.dropped > 0 {
                warn!(
                    "the tick loop fell behind: {} ticks dropped ({:.2} s)",
                    plan.dropped,
                    plan.dropped as f64 / f64::from(rol_sim::TICKS_PER_SECOND)
                );
                self.metrics.record_dropped(plan.dropped);
            }
            for _ in 0..plan.run {
                self.tick_started = self.clock.now();
                let start = Instant::now();
                self.tick();
                let took = start.elapsed();
                if self.metrics.record_tick(took) {
                    warn!(
                        tick = self.space.tick().number();
                        "a tick took {:.1} ms, over its budget of 50 ms",
                        took.as_secs_f64() * 1000.0
                    );
                }
                if self.metrics.window_is_full() {
                    self.log_window();
                }
            }
            if plan.run == 0 {
                self.clock.wait_until(scheduler.next_due(), stop);
            }
        }
    }

    /// One line per window (milestone 13, D10 (i)): the tick's measures, the players and
    /// connections, the bytes per second, and each client's (milestone 14, D10).
    fn log_window(&mut self) {
        let report = self.metrics.take_window();
        let traffic = self.traffic.take();
        let clients = self.client_bytes(true);
        info!("{}", self.metrics_line(&report, traffic, clients));
    }

    /// What every welcomed client received since the window started; `restart` starts a new
    /// window.
    fn client_bytes(&mut self, restart: bool) -> ClientBytes {
        let mut clients = ClientBytes::default();
        for known in self.connections.values_mut().filter(|known| known.welcomed) {
            let written = known.outbox.written();
            let received = written.saturating_sub(known.written_at_window);
            clients.add(received);
            if restart {
                known.written_at_window = written;
            }
        }
        clients
    }

    fn metrics_line(
        &self,
        report: &WindowReport,
        traffic: (u64, u64),
        clients: ClientBytes,
    ) -> String {
        metrics_line(
            self.space.tick().number(),
            report,
            traffic,
            (
                self.space.players().len(),
                self.open.load(Ordering::Relaxed),
            ),
            clients,
        )
    }

    /// A game master's command from the console, each logged naming who, what and the target;
    /// its answer goes back line by line.
    fn console(&mut self, command: &ConsoleCommand, reply: &mpsc::Sender<String>) {
        let answer = |line: String| {
            info!("console: {line}");
            let _ = reply.send(line);
        };
        info!("game master console: {command}");
        match command {
            ConsoleCommand::Teleport { name, x, z } => {
                let Some(player) = self.space.player_named(name).map(|found| found.id()) else {
                    return answer(format!("teleport {name}: no such player online"));
                };
                match self.space.teleport(player, Vec2::new(*x, *z)) {
                    Ok(()) => answer(format!("teleported {name} to ({x}, {z})")),
                    Err(denial) => answer(format!("teleport {name} refused: {denial:?}")),
                }
            }
            ConsoleCommand::Spawn { kind, x, z } => {
                let Some(&factory) = self.monster_kinds.get(kind) else {
                    return answer(format!("spawn {kind}: no such monster kind"));
                };
                match self.space.spawn_monster(factory, Vec2::new(*x, *z)) {
                    Ok(id) => answer(format!(
                        "spawned monster {} of kind {kind} at ({x}, {z})",
                        id.number()
                    )),
                    Err(denial) => answer(format!("spawn {kind} refused: {denial:?}")),
                }
            }
            ConsoleCommand::Heal { name } => {
                let Some(player) = self.space.player_named(name).map(|found| found.id()) else {
                    return answer(format!("heal {name}: no such player online"));
                };
                match self.space.heal_player(player) {
                    Ok(health) => answer(format!("healed {name} to {health} health")),
                    Err(denial) => answer(format!("heal {name} refused: {denial:?}")),
                }
            }
            ConsoleCommand::Kick { name } => {
                let found = self
                    .space
                    .player_named(name)
                    .and_then(|found| self.by_player.get(&found.id()).copied());
                let Some(connection) = found else {
                    return answer(format!("kick {name}: no such player online"));
                };
                if let Some(known) = self.connections.get(&connection) {
                    let kicked = ServerMessage::Disconnected {
                        reason: rol_protocol::DisconnectReason::Kicked,
                    };
                    let _ = known.outbox.send_event(bytes(&kicked));
                    known.outbox.finish();
                }
                self.leave(connection);
                answer(format!("kicked {name}"));
            }
            ConsoleCommand::List => {
                answer(format!("{} player(s) online", self.space.players().len()));
                let lines: Vec<String> = self
                    .space
                    .players()
                    .map(|player| {
                        let at = player.position();
                        format!(
                            "player {} {}: ({:.2}, {:.2}, {:.2})",
                            player.id(),
                            player.name(),
                            at.x,
                            at.y,
                            at.z
                        )
                    })
                    .collect();
                for line in lines {
                    answer(line);
                }
            }
            ConsoleCommand::Metrics => {
                let clients = self.client_bytes(false);
                let line = self.metrics_line(&self.metrics.current(), self.traffic.peek(), clients);
                answer(line);
            }
            ConsoleCommand::Help => answer(CONSOLE_HELP.to_owned()),
        }
    }

    /// One tick.
    pub fn tick(&mut self) {
        self.space.prepare_tick();
        for connection in std::mem::take(&mut self.overflowed) {
            self.leave(connection);
        }
        while let Ok(inbound) = self.inbox.try_recv() {
            self.apply(inbound);
        }
        self.apply_due_commands();
        self.space.step();
        let events = self.space.take_events();
        self.send_events(&events);
        self.send_acknowledgements();
        self.signal
            .publish(self.space.tick().number(), self.tick_started);
    }

    fn apply(&mut self, inbound: Inbound) {
        match inbound {
            Inbound::Hello {
                connection,
                name,
                outbox,
                verdict,
            } => match self.space.enter_with_profile(
                &name,
                self.test_profiles.get(&name.to_ascii_lowercase()).copied(),
            ) {
                Ok(player) => {
                    self.connections.insert(
                        connection,
                        Registered {
                            player,
                            outbox,
                            welcomed: false,
                            written_at_window: 0,
                            in_view: BTreeSet::new(),
                            drops_in_view: BTreeSet::new(),
                        },
                    );
                    self.by_player.insert(player, connection);
                    let _ = verdict.send(Some(player.number()));
                }
                Err(denial) => {
                    let reason = match denial {
                        EnterDenial::InvalidName => RejectReason::InvalidName,
                        EnterDenial::SpaceFull => RejectReason::ServerFull,
                        EnterDenial::NameTaken => RejectReason::NameTaken,
                    };
                    info!(conn = connection; "refused {name:?}: {denial:?}");
                    let _ = outbox.send_event(bytes(&ServerMessage::Rejected { reason }));
                    outbox.finish();
                    let _ = verdict.send(None);
                }
            },
            Inbound::WalkTo {
                connection,
                tick: tagged,
                x,
                z,
            } => self.hold(connection, tagged, Intent::Walk(Vec2::new(x, z))),
            Inbound::Action {
                connection,
                tick,
                request,
                action,
            } => self.hold(connection, tick, Intent::Action { request, action }),
            Inbound::TeleportSelf { connection, x, z } => {
                if let Some(player) = self.player_of(connection)
                    && let Err(denial) = self.space.teleport(player, Vec2::new(x, z))
                {
                    info!(
                        conn = connection, player = player.number();
                        "teleport to ({x}, {z}) refused: {denial:?}"
                    );
                }
            }
            Inbound::Closed { connection } => self.leave(connection),
            Inbound::Console { command, reply } => self.console(&command, &reply),
        }
    }

    /// A `WalkTo` into the jitter buffer: held until its tick, or the next tick if that has run
    /// (a late command); refused when tagged too far ahead, the connection closed when absurdly
    /// far.
    fn hold(&mut self, connection: ConnectionId, tagged: u64, intent: Intent) {
        let next = self.space.tick().next().number();
        let ahead = tagged.saturating_sub(next);
        if ahead > ABSURD_TICKS_AHEAD {
            warn!(conn = connection; "disconnected: a command tagged for tick {tagged}, {ahead} ticks ahead");
            if let Some(known) = self.connections.get(&connection) {
                let absurd = ServerMessage::Disconnected {
                    reason: rol_protocol::DisconnectReason::AbsurdTick,
                };
                let _ = known.outbox.send_event(bytes(&absurd));
                known.outbox.finish();
            }
            self.leave(connection);
        } else if ahead > MAX_TICKS_AHEAD {
            debug!(conn = connection; "command refused: tagged {ahead} ticks ahead");
            let outcome = CommandOutcome::Refused(CommandRefusal::TickTooFarAhead);
            self.acknowledgements
                .push((connection, intent.reply(tagged, outcome)));
        } else {
            let commands = self
                .waiting
                .entry(tagged.max(next))
                .or_default()
                .entry(connection)
                .or_default();
            match intent {
                Intent::Walk(_) => {
                    commands.retain(|command| matches!(command.intent, Intent::Action { .. }))
                }
                Intent::Action { .. }
                    if commands
                        .iter()
                        .filter(|command| matches!(command.intent, Intent::Action { .. }))
                        .count()
                        >= ACTIONS_PER_TICK =>
                {
                    let outcome = CommandOutcome::Refused(CommandRefusal::ActionQueueFull);
                    self.acknowledgements
                        .push((connection, intent.reply(tagged, outcome)));
                    return;
                }
                Intent::Action { .. } => {}
            }
            commands.push(Waiting {
                connection,
                tagged,
                intent,
            });
        }
    }

    /// Apply the surviving walk and ordered actions for each connection at the due tick.
    fn apply_due_commands(&mut self) {
        let next = self.space.tick().next().number();
        while let Some(entry) = self.waiting.first_entry() {
            if *entry.key() > next {
                break;
            }
            for commands in entry.remove().into_values() {
                for command in commands {
                    self.apply_command(command);
                }
            }
        }
    }

    fn apply_command(
        &mut self,
        Waiting {
            connection,
            tagged,
            intent,
        }: Waiting,
    ) {
        let Some(player) = self.player_of(connection) else {
            return;
        };
        if let Intent::Action {
            action: Action::ModifyEquipment { item, action },
            ..
        } = intent
        {
            let action = match action {
                rol_protocol::EquipmentAction::Refine { grade } => {
                    rol_server::EquipmentAction::Refine { grade }
                }
                rol_protocol::EquipmentAction::Socket { slot, definition } => {
                    rol_server::EquipmentAction::Socket {
                        slot: usize::from(slot),
                        definition,
                    }
                }
                rol_protocol::EquipmentAction::Repair { quote } => {
                    rol_server::EquipmentAction::Repair { quote }
                }
            };
            let outcome =
                match self
                    .space
                    .modify_equipment(player, ItemInstanceId::new(item), action)
                {
                    Ok(outcome) => CommandOutcome::Equipment {
                        tick: self.space.tick().next().number(),
                        outcome: match outcome {
                            rol_server::EquipmentOutcome::Refined => {
                                rol_protocol::EquipmentOutcome::Refined
                            }
                            rol_server::EquipmentOutcome::RefinementFailed => {
                                rol_protocol::EquipmentOutcome::RefinementFailed
                            }
                            rol_server::EquipmentOutcome::Socketed => {
                                rol_protocol::EquipmentOutcome::Socketed
                            }
                            rol_server::EquipmentOutcome::Repaired => {
                                rol_protocol::EquipmentOutcome::Repaired
                            }
                        },
                    },
                    Err(denial) => {
                        let Some(reason) = equipment_refusal(denial) else {
                            return;
                        };
                        CommandOutcome::Refused(reason)
                    }
                };
            self.acknowledgements
                .push((connection, intent.reply(tagged, outcome)));
            return;
        }
        let result = match intent {
            Intent::Walk(goal) => self.space.walk_to(player, goal).map_err(refusal),
            Intent::Action {
                request,
                action: Action::PickUp { drop },
            } => {
                let drop = DropId::new(drop);
                if self.pickups.contains_key(&(player, drop)) {
                    Err(Some(CommandRefusal::PickupPending))
                } else {
                    match self.space.pick_up(player, drop) {
                        Ok(()) => {
                            self.pickups.insert((player, drop), request);
                            return;
                        }
                        Err(denial) => Err(pickup_refusal(denial)),
                    }
                }
            }
            Intent::Action { request, action } => {
                let cast = match action {
                    Action::Cast { skill, at } => {
                        Some((skill, CastTarget::Ground(Vec2::new(at.x, at.z))))
                    }
                    Action::CastOn { skill, target } => Some((
                        skill,
                        target.map_or(CastTarget::SelfTarget, |id| {
                            CastTarget::Actor(rol_server::ActorId::new(id))
                        }),
                    )),
                    _ => None,
                };
                if let Some((skill, target)) = cast {
                    self.space
                        .cast_skill(player, skill, target)
                        .map(|cast| {
                            self.cast_requests.insert(cast, (connection, request));
                        })
                        .map_err(cast_refusal)
                } else {
                    self.apply_action(player, action)
                }
            }
        };
        let outcome = match result {
            Ok(()) => CommandOutcome::Applied {
                tick: self.space.tick().next().number(),
            },
            Err(Some(reason)) => {
                debug!(conn = connection, player = player.number(); "command refused: {reason:?}");
                CommandOutcome::Refused(reason)
            }
            Err(None) => return,
        };
        self.acknowledgements
            .push((connection, intent.reply(tagged, outcome)));
    }

    fn apply_action(
        &mut self,
        player: PlayerId,
        action: Action,
    ) -> Result<(), Option<CommandRefusal>> {
        match action {
            Action::Attack { target } => self
                .space
                .attack(player, rol_server::ActorId::new(target))
                .map_err(attack_refusal),
            Action::CancelApproach => self.space.cancel_approach(player).map_err(attack_refusal),
            Action::CancelCast => self.space.cancel_cast(player).map_err(cast_refusal),
            Action::Equip { item } => self
                .space
                .equip(player, ItemInstanceId::new(item))
                .map_err(equipment_refusal),
            Action::Unequip { item } => self
                .space
                .unequip(player, ItemInstanceId::new(item))
                .map_err(equipment_refusal),
            Action::UseConsumable { slot, definition } => self
                .space
                .use_consumable(player, usize::from(slot), definition)
                .map_err(inventory_refusal),
            Action::LoadAmmunition { slot, definition } => self
                .space
                .load_ammunition(player, usize::from(slot), definition)
                .map_err(inventory_refusal),
            Action::UnloadAmmunition {
                category,
                definition,
            } => {
                let category = match category {
                    rol_protocol::AmmoCategory::Arrow => rol_server::AmmoCategory::Arrow,
                    rol_protocol::AmmoCategory::Shell => rol_server::AmmoCategory::Shell,
                };
                self.space
                    .unload_ammunition(player, category, definition)
                    .map_err(inventory_refusal)
            }
            Action::Discard { slot, entry } => {
                let entry = match entry {
                    rol_protocol::BagEntryIdentity::Equipment(instance) => {
                        rol_server::BagEntryIdentity::Equipment(ItemInstanceId::new(instance))
                    }
                    rol_protocol::BagEntryIdentity::Stack {
                        definition,
                        quantity,
                    } => rol_server::BagEntryIdentity::Stack {
                        definition,
                        quantity,
                    },
                };
                self.space
                    .discard_bag_entry(player, usize::from(slot), entry)
                    .map_err(inventory_refusal)
            }
            Action::Allocate { attribute } => {
                let attribute = match attribute {
                    rol_protocol::Attribute::Strength => rol_server::Attribute::Strength,
                    rol_protocol::Attribute::Dexterity => rol_server::Attribute::Dexterity,
                    rol_protocol::Attribute::Intelligence => rol_server::Attribute::Intelligence,
                    rol_protocol::Attribute::Concentration => rol_server::Attribute::Concentration,
                    rol_protocol::Attribute::Charm => rol_server::Attribute::Charm,
                    rol_protocol::Attribute::Sense => rol_server::Attribute::Sense,
                };
                self.space
                    .allocate(player, attribute)
                    .map_err(progression_refusal)
            }
            Action::Promote { class } => self
                .space
                .promote(player, class)
                .map_err(progression_refusal),
            Action::LearnPassive { skill, rank } => self
                .space
                .learn_passive(player, skill, rank)
                .map_err(progression_refusal),
            Action::PickUp { .. }
            | Action::Cast { .. }
            | Action::CastOn { .. }
            | Action::ModifyEquipment { .. } => {
                unreachable!("requests with a correlated completion are handled by apply_command")
            }
        }
    }

    fn player_of(&self, connection: ConnectionId) -> Option<PlayerId> {
        self.connections.get(&connection).map(|known| known.player)
    }

    /// The connection's player leaves the space, if it is in it.
    fn leave(&mut self, connection: ConnectionId) {
        if let Some(known) = self.connections.remove(&connection) {
            self.by_player.remove(&known.player);
            self.cast_requests
                .retain(|_, (owner, _)| *owner != connection);
            self.pickups
                .retain(|(player, _), _| *player != known.player);
            let _ = self.space.leave(known.player);
        }
    }

    /// A player as a client coming to see it is told: its walk from the next tick on.
    fn present(&self, id: ActorId) -> Option<ActorPresent> {
        let tick = self.space.tick().next();
        if let Some(player) = self.space.player(PlayerId::new(id)) {
            return Some(ActorPresent {
                id,
                what: ActorKind::Player {
                    name: player.name().to_string(),
                },
                walk: walk_state(player.walk(tick)),
                health: player.health(),
                maximum_health: player.maximum_health(),
                facing: player.facing().to_array(),
                equipment: player.equipment_visual(),
            });
        }
        let monster = self.space.monster(rol_server::MonsterId::new(id))?;
        Some(ActorPresent {
            id,
            what: ActorKind::Monster {
                kind: monster.kind(),
            },
            walk: walk_state(monster.walk(tick)),
            health: monster.health(),
            maximum_health: monster.maximum_health(),
            facing: monster.facing().to_array(),
            equipment: None,
        })
    }

    fn drop_overflowed(&mut self, broken: Vec<ConnectionId>) {
        for connection in broken {
            warn!(conn = connection; "disconnected: it does not read what it is sent (its outgoing queue is full)");
            self.overflowed.push(connection);
        }
    }

    fn finish_cast_request(&mut self, cast: CastId, outcome: CastOutcome, tick: u64) {
        if let Some((connection, request)) = self.cast_requests.remove(&cast) {
            self.acknowledgements.push((
                connection,
                ServerMessage::CastFinished {
                    request,
                    execution: cast.number(),
                    outcome,
                    tick,
                },
            ));
        }
    }

    /// The tick's events, as messages, to the connections that see them (D2): every
    /// connection's area of interest is recomputed from where the players now stand; a newcomer
    /// is welcomed with the players in its view; to the others, the players gone out of view are
    /// told gone and those come into view described in full; then the tick's walks and teleports
    /// go to the connections that see the player (and did not just have it described).
    fn send_events(&mut self, events: &[DomainEvent]) {
        let tick = self.space.tick().number();
        let mut broken = Vec::new();
        // each player's description and each walk or teleport, encoded once for everyone
        let mut presents: BTreeMap<ActorId, Bytes> = BTreeMap::new();
        let mut equipment = Vec::new();
        let mut skills_changed = BTreeSet::new();
        let mut told: Vec<(Audience, Bytes)> = events
            .iter()
            .filter_map(|event| match event {
                DomainEvent::WalkChanged { player, walk } => Some((
                    Audience::Actor(player.number()),
                    bytes(&ServerMessage::ActorWalked {
                        id: player.number(),
                        walk: walk_state(*walk),
                    }),
                )),
                DomainEvent::MonsterWalkChanged { monster, walk } => Some((
                    Audience::Actor(monster.number()),
                    bytes(&ServerMessage::ActorWalked {
                        id: monster.number(),
                        walk: walk_state(*walk),
                    }),
                )),
                DomainEvent::PlayerTeleported {
                    player,
                    position: at,
                    tick,
                } => Some((
                    Audience::Actor(player.number()),
                    bytes(&ServerMessage::PlayerTeleported {
                        id: player.number(),
                        position: position(*at),
                        tick: tick.number(),
                    }),
                )),
                DomainEvent::ApproachChanged {
                    player,
                    active,
                    tick,
                } => Some((
                    Audience::Owner(player.number()),
                    bytes(&ServerMessage::ApproachChanged {
                        active: *active,
                        tick: tick.number(),
                    }),
                )),
                DomainEvent::Strike {
                    attacker,
                    defender,
                    outcome,
                    presentation,
                    tick,
                } => Some((
                    Audience::Fight(attacker.number(), defender.number()),
                    bytes(&ServerMessage::Strike {
                        attacker: attacker.number(),
                        defender: defender.number(),
                        outcome: physical_outcome(*outcome),
                        presentation: rol_protocol::MeleePresentation {
                            visual: presentation.visual,
                            interval_ticks: presentation.interval_ticks,
                        },
                        tick: tick.number(),
                    }),
                )),
                DomainEvent::ProjectileLaunched(shot) => {
                    let attacker = shot.attacker.number();
                    let defender = shot.defender.number();
                    Some((Audience::Fight(attacker, defender), bytes(&ServerMessage::ProjectileLaunched(
                        rol_protocol::ProjectileLaunch {
                            id: shot.id.number(),
                            attacker,
                            defender,
                            origin: position(shot.origin),
                            aim: position(shot.aim),
                            release: shot.release.number(),
                            due: shot.due.number(),
                            visual: shot.visual,
                            interval_ticks: shot.interval_ticks,
                        },
                    ))))
                }
                DomainEvent::ProjectileEnded(shot) => {
                    let attacker = shot.attacker.number();
                    let defender = shot.defender.number();
                    let result = match shot.result {
                        rol_server::ProjectileResult::Attack(outcome) => rol_protocol::ProjectileResult::Attack(physical_outcome(outcome)),
                        rol_server::ProjectileResult::Blocked => rol_protocol::ProjectileResult::Blocked,
                        rol_server::ProjectileResult::Cancelled => rol_protocol::ProjectileResult::Cancelled,
                    };
                    Some((Audience::Fight(attacker, defender), bytes(&ServerMessage::ProjectileEnded(
                        rol_protocol::ProjectileEnd {
                            id: shot.id.number(),
                            attacker,
                            defender,
                            position: position(shot.position),
                            tick: shot.tick.number(),
                            result,
                        },
                    ))))
                }
                DomainEvent::RangedAttackBlocked { attacker, defender, tick } => Some((
                    Audience::Owner(attacker.number()),
                    bytes(&ServerMessage::RangedAttackBlocked {
                        defender: defender.number(),
                        tick: tick.number(),
                    }),
                )),
                DomainEvent::CastChanged { caster, cast, phase, tick } => {
                    let phase = match phase {
                        rol_server::CastPhase::Started => CastPhase::Started,
                        rol_server::CastPhase::Cancelled => CastPhase::Cancelled,
                        rol_server::CastPhase::Completed => CastPhase::Completed,
                    };
                    match phase {
                        CastPhase::Started => {}
                        CastPhase::Cancelled => self.finish_cast_request(cast.execution, CastOutcome::Cancelled, tick.number()),
                        CastPhase::Completed => self.finish_cast_request(cast.execution, CastOutcome::Completed, tick.number()),
                    }
                    let caster = caster.number();
                    Some((Audience::Cast(caster, phase), bytes(&cast_cue(caster, *cast, phase, tick.number()))))
                }
                DomainEvent::CastRevalidationFailed { execution, reason, tick, .. } => {
                    if let Some(reason) = cast_refusal(*reason) {
                        self.finish_cast_request(*execution, CastOutcome::Failed(reason), tick.number());
                    }
                    None
                }
                DomainEvent::SkillStateChanged { player } => {
                    skills_changed.insert(*player);
                    None
                }
                DomainEvent::EffectChanged { actor, effect, active, tick } => Some((
                    Audience::Actor(actor.number()),
                    bytes(&effect_message(actor.number(), *effect, *active, tick.number())),
                )),
                DomainEvent::SkillHeal { execution, caster, target, applied, health, tick } => {
                    let (caster, target) = (caster.number(), target.number());
                    Some((Audience::Fight(caster, target), bytes(&ServerMessage::SkillHeal {
                        execution: execution.number(), caster, target, applied: *applied, health: *health, tick: tick.number(),
                    })))
                }
                DomainEvent::PoisonPulse { source, target, damage, health, tick } => {
                    let (source, target) = (source.number(), target.number());
                    Some((Audience::Fight(source, target), bytes(&ServerMessage::PoisonPulse {
                        source, target, damage: *damage, health: *health, tick: tick.number(),
                    })))
                }
                DomainEvent::SkillHit { execution, caster, defender, damage, health, tick } => {
                    let (caster, defender) = (caster.number(), defender.number());
                    Some((Audience::Fight(caster, defender), bytes(&ServerMessage::SkillHit {
                        execution: execution.number(), caster, defender, damage: *damage,
                        health: *health, tick: tick.number(),
                    })))
                }
                DomainEvent::InventoryChanged { player, inventory: state, hand, progression, appearance_changed, wallet, tick } => {
                    let actor = player.number();
                    if *appearance_changed {
                        let visual = state.main_hand.map(|item| item.equipment.visual);
                        equipment.push((Audience::Actor(actor), bytes(&ServerMessage::EquipmentChanged {
                            actor, visual, tick: tick.number(),
                        })));
                    }
                    Some((Audience::Owner(actor), bytes(&inventory(**state, *hand, *progression, *wallet))))
                }
                DomainEvent::AmmunitionSpent { player, revision, category, quantity, attack, wear } => Some((
                    Audience::Owner(player.number()),
                    bytes(&ServerMessage::AmmunitionSpent { revision: *revision,
                        category: match category {
                            rol_server::AmmoCategory::Arrow => rol_protocol::AmmoCategory::Arrow,
                            rol_server::AmmoCategory::Shell => rol_protocol::AmmoCategory::Shell,
                        }, quantity: *quantity, attack: *attack,
                        wear: wear.map(|(condition, repair_quote)| rol_protocol::EquipmentWear { condition, repair_quote }),
                    }),
                )),
                DomainEvent::EquipmentWorn { player, revision, condition, repair_quote } => Some((
                    Audience::Owner(player.number()),
                    bytes(&ServerMessage::EquipmentWorn { revision: *revision,
                        wear: rol_protocol::EquipmentWear { condition: *condition, repair_quote: *repair_quote } }),
                )),
                DomainEvent::EquipmentModified { player, change, money, tick } => {
                    info!(player = player.number(), item = change.after.id.number(), tick = tick.number();
                        "equipment {:?}: attempted grade {:?}, grade {} -> {}, condition {} -> {}, socket {:?} -> {:?}, material {:?}, coins {}, balance {money}",
                        change.outcome, change.attempted_grade, change.before.grade(), change.after.grade(), change.before.condition(), change.after.condition(),
                        change.before.socket(), change.after.socket(), change.material, change.coins);
                    None
                }
                DomainEvent::RangedAttackEmpty { attacker, tick } => Some((
                    Audience::Owner(attacker.number()),
                    bytes(&ServerMessage::RangedAttackEmpty { tick: tick.number() }),
                )),
                DomainEvent::ProgressionChanged { player, state, change, tick } => {
                    use rol_server::ProgressionChange;
                    let (level, class) = match change {
                        ProgressionChange::Experience { levels, .. } if *levels != 0 => (Some(state.state.level), None),
                        ProgressionChange::Promoted => (None, Some(state.state.class)),
                        _ => return None,
                    };
                    Some((Audience::Owner(player.number()), bytes(&ServerMessage::ProgressionCue { level, class, tick: tick.number() })))
                }
                DomainEvent::VitalityChanged { player, health, maximum_health, tick } => Some((
                    Audience::Actor(player.number()), bytes(&ServerMessage::VitalityChanged {
                        actor: player.number(), health: *health, maximum_health: *maximum_health, tick: tick.number(),
                    }),
                )),
                DomainEvent::ItemMoved { item, from, to, tick } => {
                    info!(item = item.id.number(), definition = item.equipment.definition, tick = tick.number();
                        "item moved {from:?} -> {to:?}");
                    None
                }
                DomainEvent::StackPickedUp { drop, source, player, stack, tick } => {
                    info!(drop = drop.number(), source = source.number(), player = player.number(),
                        definition = stack.definition.id, quantity = stack.quantity(), tick = tick.number();
                        "stack picked up");
                    None
                }
                DomainEvent::StackDiscarded { player, stack, tick } => {
                    info!(player = player.number(), definition = stack.definition.id,
                        quantity = stack.quantity(), tick = tick.number(); "stack discarded");
                    None
                }
                DomainEvent::PickupFinished { player, drop, result, tick } => {
                    if let Some(request) = self.pickups.remove(&(*player, *drop))
                        && let Some(&connection) = self.by_player.get(player)
                    {
                        let outcome = match result {
                            Ok(()) => Some(CommandOutcome::Applied { tick: tick.number() }),
                            Err(denial) => pickup_refusal(*denial).map(CommandOutcome::Refused),
                        };
                        if let Some(outcome) = outcome {
                            self.acknowledgements.push((connection, ServerMessage::ActionResult { request, outcome }));
                        }
                    }
                    None
                }
                DomainEvent::ActorTurned { actor, facing, tick } => Some((
                    Audience::Actor(actor.number()),
                    bytes(&ServerMessage::ActorTurned { id: actor.number(), facing: facing.to_array(), tick: tick.number() }),
                )),
                DomainEvent::Death {
                    actor,
                    position: at,
                    tick,
                } => Some((
                    Audience::Actor(actor.number()),
                    bytes(&ServerMessage::Death {
                        actor: actor.number(),
                        position: position(*at),
                        tick: tick.number(),
                    }),
                )),
                DomainEvent::HealthRestored { actor, health, tick } => Some((
                    Audience::Actor(actor.number()),
                    bytes(&ServerMessage::HealthRestored {
                        actor: actor.number(), health: *health, tick: tick.number(),
                    }),
                )),
                DomainEvent::PlayerRespawned { player, position: at, health, tick } => Some((
                    Audience::Actor(player.number()),
                    bytes(&ServerMessage::PlayerRespawned {
                        player: player.number(), position: position(*at), health: *health, tick: tick.number(),
                    }),
                )),
                DomainEvent::CoinsPickedUp { player, source, coins, money, tick, .. } => {
                    let who = self.space.player(*player).map(|actor| actor.name().as_str()).unwrap_or("?");
                    info!(player = player.number(), monster = source.number(); "{who} picked up {coins} coins");
                    Some((Audience::Owner(player.number()), bytes(&ServerMessage::MoneyChanged {
                        money: *money, tick: tick.number(),
                    })))
                }
                _ => None,
            })
            .collect();
        told.extend(equipment);
        told.extend(skills_changed.iter().filter_map(|id| {
            self.space.player(*id).map(|player| {
                (
                    Audience::Owner(id.number()),
                    bytes(&skill_state(player, tick)),
                )
            })
        }));
        let connections: Vec<ConnectionId> = self.connections.keys().copied().collect();
        for connection in connections {
            let known = &self.connections[&connection];
            let Some(here) = self
                .space
                .player(known.player)
                .map(|player| player.position())
            else {
                continue;
            };
            let horizontal = Vec2::new(here.x, here.z);
            let view = self.view_of(known, horizontal);
            let AreaOfInterest { radius, hysteresis } = self.area_of_interest;
            let drops: BTreeSet<_> = self
                .space
                .drops_within(horizontal, radius + hysteresis)
                .into_iter()
                .filter(|(id, gap)| *gap <= radius || known.drops_in_view.contains(id))
                .map(|(id, _)| id)
                .collect();
            let own = known.player.number();
            let known = self
                .connections
                .get_mut(&connection)
                .expect("a connection listed now");
            let outbox = Arc::clone(&known.outbox);
            let old = std::mem::replace(&mut known.in_view, view.clone());
            let old_drops = std::mem::replace(&mut known.drops_in_view, drops.clone());
            if !known.welcomed {
                known.welcomed = true;
                let actors = view
                    .iter()
                    .filter_map(|&player| self.present(player))
                    .collect();
                let welcome = ServerMessage::Welcome {
                    player: self.connections[&connection].player.number(),
                    tick,
                    area_of_interest: self.area_of_interest.radius,
                    actors,
                };
                let mut sent = outbox.send_event(bytes(&welcome));
                if let Some(player) = self.space.player(PlayerId::new(own)) {
                    sent = sent.and(outbox.send_event(bytes(&inventory(
                        player.inventory(),
                        player.hand_stats(),
                        self.space.progression_view(player.id()),
                        None,
                    ))));
                    if skills_changed.contains(&player.id()) {
                        sent = sent.and(outbox.send_event(bytes(&skill_state(player, tick))));
                    }
                }
                for &actor in &view {
                    sent = sent.and(self.send_active_state(&outbox, actor, tick));
                }
                for (audience, message) in &told {
                    if matches!(audience, Audience::Cast(actor, CastPhase::Completed) if view.contains(actor))
                        || matches!(audience, Audience::Fight(first, second) if view.contains(first) || view.contains(second))
                    {
                        sent = sent.and(outbox.send_event(Arc::clone(message)));
                    }
                }
                if sent.is_err()
                    || self
                        .send_drop_changes(&outbox, &old_drops, &drops, tick)
                        .is_err()
                {
                    broken.push(connection);
                }
                continue;
            }
            let mut sent = Ok(());
            for gone in old.difference(&view) {
                let message = ServerMessage::ActorDisappeared { id: *gone };
                sent = sent.and(outbox.send_event(bytes(&message)));
            }
            let came: BTreeSet<ActorId> = view.difference(&old).copied().collect();
            for &player in &came {
                if !presents.contains_key(&player)
                    && let Some(present) = self.present(player)
                {
                    presents.insert(player, bytes(&ServerMessage::ActorAppeared(present)));
                }
                if let Some(present) = presents.get(&player) {
                    sent = sent.and(outbox.send_event(Arc::clone(present)));
                    sent = sent.and(self.send_active_state(&outbox, player, tick));
                }
            }
            for (audience, message) in &told {
                let visible = match audience {
                    Audience::Actor(actor) => view.contains(actor) && !came.contains(actor),
                    Audience::Fight(attacker, defender) => {
                        *attacker == own
                            || *defender == own
                            || view.contains(attacker)
                            || view.contains(defender)
                    }
                    Audience::Owner(player) => *player == own,
                    Audience::Cast(actor, CastPhase::Started) => {
                        view.contains(actor) && !came.contains(actor)
                    }
                    Audience::Cast(actor, CastPhase::Completed) => view.contains(actor),
                    Audience::Cast(actor, CastPhase::Cancelled) => {
                        view.contains(actor) || old.contains(actor)
                    }
                };
                if visible {
                    sent = sent.and(outbox.send_event(Arc::clone(message)));
                }
            }
            if sent.is_err()
                || self
                    .send_drop_changes(&outbox, &old_drops, &drops, tick)
                    .is_err()
            {
                broken.push(connection);
            }
        }
        self.drop_overflowed(broken);
    }

    fn send_active_state(
        &self,
        outbox: &Outbox,
        actor: ActorId,
        tick: u64,
    ) -> Result<(), Overflow> {
        if let Some(cast) = self
            .space
            .player(PlayerId::new(actor))
            .and_then(rol_server::Player::cast)
        {
            outbox.send_event(bytes(&cast_cue(
                actor,
                cast,
                CastPhase::Started,
                cast.start.number(),
            )))?;
        }
        if let Some(player) = self.space.player(PlayerId::new(actor)) {
            for effect in player.active_effects() {
                outbox.send_event(bytes(&effect_message(actor, effect, true, tick)))?;
            }
        } else if let Some(monster) = self.space.monster(rol_server::MonsterId::new(actor)) {
            for effect in monster.active_effects() {
                outbox.send_event(bytes(&effect_message(actor, effect, true, tick)))?;
            }
        }
        Ok(())
    }

    fn send_drop_changes(
        &self,
        outbox: &Outbox,
        old: &BTreeSet<DropId>,
        view: &BTreeSet<DropId>,
        tick: u64,
    ) -> Result<(), Overflow> {
        for &id in old.difference(view) {
            outbox.send_event(bytes(&ServerMessage::DropDisappeared {
                id: id.number(),
                tick,
            }))?;
        }
        for &id in view.difference(old) {
            if let Some(drop) = self.space.drop(id) {
                if let DropContents::Stack(stack) = drop.contents {
                    outbox.send_event(bytes(&ServerMessage::StackAppeared {
                        id: id.number(),
                        position: position(drop.position),
                        tick,
                        definition: stack.definition.id,
                        quantity: stack.quantity(),
                    }))?;
                    continue;
                }
                outbox.send_event(bytes(&ServerMessage::DropAppeared {
                    id: id.number(),
                    position: position(drop.position),
                    tick,
                    equipment: match drop.contents {
                        DropContents::Coins(_) => None,
                        DropContents::Equipment(item) => Some(item.equipment.visual),
                        DropContents::Stack(_) => unreachable!("stacks use a stack appearance"),
                    },
                }))?;
            }
        }
        Ok(())
    }
    /// The players in view of a connection whose player stands at `here` (D2 (b) with (ii)):
    /// those within the radius, and those it already saw within the radius plus the hysteresis;
    /// its own player always.
    fn view_of(&self, known: &Registered, here: Vec2) -> BTreeSet<ActorId> {
        let AreaOfInterest { radius, hysteresis } = self.area_of_interest;
        let reach = radius + hysteresis;
        self.space
            .players_within(here, reach)
            .into_iter()
            .map(|(player, distance)| (player.number(), distance))
            .chain(
                self.space
                    .monsters_within(here, reach)
                    .into_iter()
                    .map(|(monster, distance)| (monster.number(), distance)),
            )
            .filter(|&(id, distance)| distance <= radius || known.in_view.contains(&id))
            .map(|(id, _)| id)
            .chain([known.player.number()])
            .collect()
    }

    /// This tick's answers to `WalkTo`, each to its client, after the walks they changed.
    fn send_acknowledgements(&mut self) {
        let mut broken = Vec::new();
        for (connection, acknowledged) in std::mem::take(&mut self.acknowledgements) {
            if let Some(known) = self.connections.get(&connection)
                && known.welcomed
                && let Err(Overflow) = known.outbox.send_event(bytes(&acknowledged))
            {
                broken.push(connection);
            }
        }
        self.drop_overflowed(broken);
    }
}
