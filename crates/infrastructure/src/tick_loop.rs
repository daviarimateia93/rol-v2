//! The tick loop (milestone 13, D5): a thread of its own, the **only owner of the space**. The
//! network tasks never touch the space; they send what clients ask through a channel, and the
//! loop answers through each connection's outbox.
//!
//! Each tick, in order: the connections that broke their outbox's bound leave; what arrived
//! since the last tick is applied in arrival order (entering, walking, teleporting, leaving);
//! the space steps; its domain events become messages (`Welcome` to a newcomer, `PlayerEntered`,
//! `PlayerLeft` and `PlayerTeleported` to the others); the state is encoded **once** and its
//! bytes shared by every connection. This is the boundary of PLAN 2: messages become domain
//! operations, and domain events and state become messages, here and nowhere else.
//!
//! When it runs is the [`Scheduler`]'s, from the injected [`Clock`]; how long each tick takes is
//! measured and logged once per window ([`TickMetrics`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};

use glam::{Vec2, Vec3};
use log::{debug, info, warn};
use rol_protocol::{
    PlayerPresent, PlayerState, Position, RejectReason, ServerMessage, encode_to_vec,
};
use rol_server::{DomainEvent, EnterDenial, PlayerId, Space};
use rol_world::LoadedCells;

use crate::clock::Clock;
use crate::connection::{ConnectionId, Inbound};
use crate::console::{CONSOLE_HELP, ConsoleCommand};
use crate::metrics::{TickMetrics, TickSignal, Traffic, WindowReport};
use crate::outbox::{Bytes, Outbox, Overflow};
use crate::scheduler::Scheduler;

/// A connection whose player is in the space.
#[derive(Debug)]
struct Registered {
    player: PlayerId,
    outbox: Arc<Outbox>,
    /// Told `Welcome`: from then on it receives the others' events and the state.
    welcomed: bool,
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

    /// One line per window (D10 (i)): the tick's measures, the players and connections, and the
    /// bytes per second.
    fn log_window(&mut self) {
        let report = self.metrics.take_window();
        let traffic = self.traffic.take();
        info!("{}", self.metrics_line(&report, traffic));
    }

    fn metrics_line(&self, report: &WindowReport, (bytes_in, bytes_out): (u64, u64)) -> String {
        let seconds = f64::from(report.ticks) / f64::from(rol_sim::TICKS_PER_SECOND);
        format!(
            "tick {}: {:.2} ms average, {:.2} ms worst, {} over budget, {} dropped; {} players, \
             {} connections; {:.0} B/s in, {:.0} B/s out",
            self.space.tick(),
            report.average.as_secs_f64() * 1000.0,
            report.worst.as_secs_f64() * 1000.0,
            report.overruns,
            report.dropped,
            self.space.players().len(),
            self.open.load(Ordering::Relaxed),
            bytes_in as f64 / seconds.max(f64::EPSILON),
            bytes_out as f64 / seconds.max(f64::EPSILON),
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
                let line = self.metrics_line(&self.metrics.current(), self.traffic.peek());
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
        self.space.step();
        let events = self.space.take_events();
        self.send_events(&events);
        self.send_state();
        self.signal.publish(self.space.tick().number());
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
            Inbound::WalkTo { connection, x, z } => {
                if let Some(player) = self.player_of(connection)
                    && let Err(denial) = self.space.walk_to(player, Vec2::new(x, z))
                {
                    debug!(conn = connection, player = player.number(); "walk refused: {denial:?}");
                }
            }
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

    fn present(&self, player: PlayerId) -> Option<PlayerPresent> {
        self.space.player(player).map(|found| PlayerPresent {
            id: player.number(),
            name: found.name().to_string(),
            position: position(found.position()),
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
                    self.send_to_welcomed(&ServerMessage::PlayerEntered(present), Some(connection));
                }
                DomainEvent::PlayerLeft { player } => {
                    if !unannounced.contains(player) {
                        let left = ServerMessage::PlayerLeft {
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
                DomainEvent::MoveGoalSet { .. } => {}
            }
        }
    }

    /// The tick's state, encoded once, its bytes shared by every welcomed connection.
    fn send_state(&mut self) {
        let state = ServerMessage::State {
            tick: self.space.tick().number(),
            players: self
                .space
                .players()
                .map(|player| PlayerState {
                    id: player.id().number(),
                    position: position(player.position()),
                })
                .collect(),
        };
        let encoded = bytes(&state);
        let broken: Vec<ConnectionId> = self
            .connections
            .iter()
            .filter(|(_, known)| known.welcomed)
            .filter(|(_, known)| known.outbox.send_state(Arc::clone(&encoded)).is_err())
            .map(|(&connection, _)| connection)
            .collect();
        self.drop_overflowed(broken);
    }
}
