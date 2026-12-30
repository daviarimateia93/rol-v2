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
    ActorId, ActorKind, ActorPresent, CommandOutcome, CommandRefusal, Point, Position,
    RejectReason, ServerMessage, WalkState, encode_to_vec,
};
use rol_server::{
    AttackDenial, DomainEvent, DropId, EnterDenial, MonsterFactory, PickupDenial, PlayerId, Space,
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

/// A `WalkTo` waiting in the jitter buffer for its tick.
#[derive(Debug, Clone, Copy)]
struct Waiting {
    connection: ConnectionId,
    tagged: u64,
    intent: Intent,
}

#[derive(Debug, Clone, Copy)]
enum Intent {
    Walk(Vec2),
    Attack(ActorId),
    CancelApproach,
    PickUp(u64),
}

#[derive(Clone, Copy)]
enum Audience {
    Actor(ActorId),
    Fight(ActorId, ActorId),
    Owner(ActorId),
}

/// The loop's state: the space and who is connected to it.
pub struct TickLoop<C> {
    space: Space<LoadedCells>,
    monster_kinds: BTreeMap<u16, MonsterFactory>,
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
    waiting: BTreeMap<u64, BTreeMap<ConnectionId, Waiting>>,
}

fn position(at: Vec3) -> Position {
    Position {
        x: at.x,
        y: at.y,
        z: at.z,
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
        AttackDenial::Dead => Some(CommandRefusal::Dead),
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
    }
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
            area_of_interest,
        }
    }

    pub fn with_monster_kinds(mut self, kinds: BTreeMap<u16, MonsterFactory>) -> Self {
        self.monster_kinds = kinds;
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
            } => match self.space.enter(&name) {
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
            Inbound::Attack {
                connection,
                tick,
                target,
            } => {
                self.hold(connection, tick, Intent::Attack(target));
            }
            Inbound::CancelApproach { connection, tick } => {
                self.hold(connection, tick, Intent::CancelApproach);
            }
            Inbound::PickUp {
                connection,
                tick,
                drop,
            } => self.hold(connection, tick, Intent::PickUp(drop)),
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
            self.acknowledgements.push((
                connection,
                ServerMessage::Acknowledged {
                    tagged,
                    outcome: CommandOutcome::Refused(CommandRefusal::TickTooFarAhead),
                },
            ));
        } else {
            self.waiting.entry(tagged.max(next)).or_default().insert(
                connection,
                Waiting {
                    connection,
                    tagged,
                    intent,
                },
            );
        }
    }

    /// The walks due at the tick about to run, in the order they arrived, each acknowledged.
    fn apply_due_commands(&mut self) {
        let next = self.space.tick().next().number();
        while let Some(entry) = self.waiting.first_entry() {
            if *entry.key() > next {
                break;
            }
            for (_, waiting) in entry.remove() {
                self.apply_command(waiting);
            }
        }
    }

    fn apply_command(&mut self, waiting: Waiting) {
        let Waiting {
            connection,
            tagged,
            intent,
        } = waiting;
        let Some(player) = self.player_of(connection) else {
            return;
        };
        let result = match intent {
            Intent::Walk(goal) => self.space.walk_to(player, goal).map_err(refusal),
            Intent::Attack(target) => self
                .space
                .attack(player, rol_server::ActorId::new(target))
                .map_err(attack_refusal),
            Intent::CancelApproach => self.space.cancel_approach(player).map_err(attack_refusal),
            Intent::PickUp(drop) => self
                .space
                .pick_up(player, DropId::new(drop))
                .map_err(pickup_refusal),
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
            .push((connection, ServerMessage::Acknowledged { tagged, outcome }));
    }

    fn player_of(&self, connection: ConnectionId) -> Option<PlayerId> {
        self.connections.get(&connection).map(|known| known.player)
    }

    /// The connection's player leaves the space, if it is in it.
    fn leave(&mut self, connection: ConnectionId) {
        if let Some(known) = self.connections.remove(&connection) {
            self.by_player.remove(&known.player);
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
                facing: player.facing().to_array(),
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
            facing: monster.facing().to_array(),
        })
    }

    fn drop_overflowed(&mut self, broken: Vec<ConnectionId>) {
        for connection in broken {
            warn!(conn = connection; "disconnected: it does not read what it is sent (its outgoing queue is full)");
            self.overflowed.push(connection);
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
        let told: Vec<(Audience, Bytes)> = events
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
                    damage,
                    health,
                    tick,
                } => Some((
                    Audience::Fight(attacker.number(), defender.number()),
                    bytes(&ServerMessage::Strike {
                        attacker: attacker.number(),
                        defender: defender.number(),
                        damage: *damage,
                        health: *health,
                        tick: tick.number(),
                    }),
                )),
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
                if outbox.send_event(bytes(&welcome)).is_err()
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
                }
            }
            for (audience, message) in &told {
                let visible = match audience {
                    Audience::Actor(actor) => view.contains(actor) && !came.contains(actor),
                    Audience::Fight(attacker, defender) => {
                        view.contains(attacker) || view.contains(defender)
                    }
                    Audience::Owner(player) => *player == own,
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
                outbox.send_event(bytes(&ServerMessage::DropAppeared {
                    id: id.number(),
                    position: position(drop.position),
                    tick,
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
