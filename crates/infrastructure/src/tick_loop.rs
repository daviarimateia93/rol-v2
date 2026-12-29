//! The tick loop (milestone 13, D5): a thread of its own, the **only owner of the space**. The
//! network tasks never touch the space; they send what clients ask through a channel, and the
//! loop answers through each connection's outbox.
//!
//! Each tick, in order: the connections that broke their outbox's bound leave; what arrived
//! since the last tick is applied in arrival order (entering, walking, teleporting, leaving);
//! the space steps; its domain events become messages, each encoded **once** and its bytes
//! shared by every connection told (`Welcome` to a newcomer, `PlayerAppeared`,
//! `PlayerDisappeared`, `PlayerWalked` and `PlayerTeleported` to the others); then each client's
//! walks are acknowledged, after the walk they changed so a client reads the walk first. Nothing
//! is sent every tick (milestone 14, D1 (b)): only what changed. This is the boundary of PLAN 2:
//! messages become domain operations, and domain events become messages, here and nowhere else.
//!
//! When it runs is the [`Scheduler`]'s, from the injected [`Clock`]; how long each tick takes is
//! measured and logged once per window ([`TickMetrics`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use std::time::Duration;

use glam::{Vec2, Vec3};
use log::{debug, info, warn};
use rol_protocol::{
    CommandOutcome, CommandRefusal, PlayerPresent, Point, Position, RejectReason, ServerMessage,
    WalkState, encode_to_vec,
};
use rol_server::{DomainEvent, EnterDenial, PlayerId, Space, WalkToDenial};
use rol_sim::Walk;
use rol_world::LoadedCells;

use crate::clock::Clock;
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
}

/// The radius of the area of interest, in meters (D2; docs/PLAN.md, section 1).
pub const AREA_OF_INTEREST: f32 = 150.0;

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
    goal: Vec2,
}

/// The loop's state: the space and who is connected to it.
pub struct TickLoop<C> {
    space: Space<LoadedCells>,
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
    /// The **jitter buffer** (D3 (a), D13 (a)): walks held until the tick they are tagged with,
    /// by tick, each tick's in the order they arrived. The domain never sees a tag: the tick
    /// loop calls the space's operation when the tick comes.
    waiting: BTreeMap<u64, Vec<Waiting>>,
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
    ) -> Self {
        Self {
            space,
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
        }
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
                let start = self.clock.now();
                self.tick_started = start;
                self.tick();
                let took = self.clock.now().saturating_sub(start);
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
        self.walk_the_tick();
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
            } => self.hold(connection, tagged, Vec2::new(x, z)),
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
    fn hold(&mut self, connection: ConnectionId, tagged: u64, goal: Vec2) {
        let next = self.space.tick().next().number();
        let ahead = tagged.saturating_sub(next);
        if ahead > ABSURD_TICKS_AHEAD {
            warn!(conn = connection; "disconnected: a walk tagged for tick {tagged}, {ahead} ticks ahead");
            if let Some(known) = self.connections.get(&connection) {
                let absurd = ServerMessage::Disconnected {
                    reason: rol_protocol::DisconnectReason::AbsurdTick,
                };
                let _ = known.outbox.send_event(bytes(&absurd));
                known.outbox.finish();
            }
            self.leave(connection);
        } else if ahead > MAX_TICKS_AHEAD {
            debug!(conn = connection; "walk refused: tagged {ahead} ticks ahead");
            self.acknowledgements.push((
                connection,
                ServerMessage::Acknowledged {
                    tagged,
                    outcome: CommandOutcome::Refused(CommandRefusal::TickTooFarAhead),
                },
            ));
        } else {
            self.waiting
                .entry(tagged.max(next))
                .or_default()
                .push(Waiting {
                    connection,
                    tagged,
                    goal,
                });
        }
    }

    /// The walks due at the tick about to run, in the order they arrived, each acknowledged.
    fn walk_the_tick(&mut self) {
        let next = self.space.tick().next().number();
        while let Some(entry) = self.waiting.first_entry() {
            if *entry.key() > next {
                break;
            }
            for waiting in entry.remove() {
                self.walk(waiting);
            }
        }
    }

    fn walk(&mut self, waiting: Waiting) {
        let Waiting {
            connection,
            tagged,
            goal,
        } = waiting;
        let Some(player) = self.player_of(connection) else {
            return;
        };
        let outcome = match self.space.walk_to(player, goal) {
            Ok(()) => CommandOutcome::Applied {
                tick: self.space.tick().next().number(),
            },
            Err(denial) => {
                debug!(conn = connection, player = player.number(); "walk refused: {denial:?}");
                match refusal(denial) {
                    Some(refused) => CommandOutcome::Refused(refused),
                    None => return,
                }
            }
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
    fn present(&self, player: PlayerId) -> Option<PlayerPresent> {
        self.space.player(player).map(|found| PlayerPresent {
            id: player.number(),
            name: found.name().to_string(),
            walk: walk_state(found.walk(self.space.tick().next())),
        })
    }

    /// Sends to every welcomed connection but `except`.
    fn send_to_welcomed(&mut self, message: &ServerMessage, except: Option<ConnectionId>) {
        let encoded = bytes(message);
        let mut broken = Vec::new();
        for (&connection, known) in &self.connections {
            if known.welcomed
                && Some(connection) != except
                && let Err(Overflow) = known.outbox.send_event(Arc::clone(&encoded))
            {
                broken.push(connection);
            }
        }
        self.drop_overflowed(broken);
    }

    fn drop_overflowed(&mut self, broken: Vec<ConnectionId>) {
        for connection in broken {
            warn!(conn = connection; "disconnected: it does not read what it is sent (its outgoing queue is full)");
            self.overflowed.push(connection);
        }
    }

    /// The tick's events, as messages.
    fn send_events(&mut self, events: &[DomainEvent]) {
        let tick = self.space.tick().number();
        // players who entered and left within this tick were never announced
        let mut unannounced = BTreeSet::new();
        for event in events {
            match event {
                DomainEvent::PlayerEntered { player, .. } => {
                    let (Some(&connection), Some(present)) =
                        (self.by_player.get(player), self.present(*player))
                    else {
                        unannounced.insert(*player);
                        continue;
                    };
                    let mut players: Vec<PlayerPresent> = self
                        .connections
                        .values()
                        .filter(|known| known.welcomed)
                        .filter_map(|known| self.present(known.player))
                        .collect();
                    players.push(present.clone());
                    let welcome = ServerMessage::Welcome {
                        player: player.number(),
                        tick,
                        area_of_interest: AREA_OF_INTEREST,
                        players,
                    };
                    let known = self
                        .connections
                        .get_mut(&connection)
                        .expect("a player's connection is registered");
                    if let Err(Overflow) = known.outbox.send_event(bytes(&welcome)) {
                        self.drop_overflowed(vec![connection]);
                        continue;
                    }
                    known.welcomed = true;
                    self.send_to_welcomed(
                        &ServerMessage::PlayerAppeared(present),
                        Some(connection),
                    );
                }
                DomainEvent::PlayerLeft { player } => {
                    if !unannounced.contains(player) {
                        let left = ServerMessage::PlayerDisappeared {
                            id: player.number(),
                        };
                        self.send_to_welcomed(&left, None);
                    }
                }
                DomainEvent::PlayerTeleported {
                    player,
                    position: at,
                    tick,
                } => {
                    let teleported = ServerMessage::PlayerTeleported {
                        id: player.number(),
                        position: position(*at),
                        tick: tick.number(),
                    };
                    self.send_to_welcomed(&teleported, None);
                }
                DomainEvent::WalkChanged { player, walk } => {
                    let walked = ServerMessage::PlayerWalked {
                        id: player.number(),
                        walk: walk_state(*walk),
                    };
                    self.send_to_welcomed(&walked, None);
                }
            }
        }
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
