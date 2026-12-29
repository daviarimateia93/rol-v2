//! One client's connection (glossary: never a "session", which is the client's frame loop): two
//! `tokio` tasks, one reading and one writing, that never touch the space. They talk to the
//! tick loop's thread through channels: the reader sends what the client asks
//! ([`Inbound`]), the tick loop answers through the connection's [`Outbox`].
//!
//! **The server never trusts the client** (docs/CONVENTIONS.md, section 10): every message is
//! checked (its length, its decoding, whether it is allowed now, the rate), and anything else
//! disconnects with a log line naming the connection and the reason. The handshake, within a
//! time limit: the client's preamble (another version is answered with ours and closed;
//! anything that is not a preamble is dropped without an answer), then its `Hello` (another
//! data hash is refused). Then playing, under an idle limit.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use log::{debug, info, warn};
use rol_protocol::{
    ClientMessage, DisconnectReason, GameMasterOrder, MessageReader, Preamble, ReadError,
    RejectReason, ServerMessage, encode_to_vec,
};
use rol_sim::RULES_VERSION;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::config::Limits;
use crate::metrics::{TickSignal, Traffic};
use crate::outbox::Outbox;
use crate::rate::RateLimit;

/// A connection's number, for the logs and the tick loop: only goes up.
pub type ConnectionId = u64;

/// What a connection tells the tick loop, in the order it happened.
#[derive(Debug)]
pub enum Inbound {
    /// A client passed its preamble and data hash and asks to enter with this name; the tick
    /// loop answers through `verdict` (the player's id, or `None` when refused) and the outbox.
    Hello {
        connection: ConnectionId,
        name: String,
        outbox: Arc<Outbox>,
        verdict: oneshot::Sender<Option<u64>>,
    },
    /// A walk asked for the server's tick `tick` (milestone 14, D3 (a)).
    WalkTo {
        connection: ConnectionId,
        tick: u64,
        x: f32,
        z: f32,
    },
    Attack {
        connection: ConnectionId,
        tick: u64,
        target: u64,
    },
    CancelApproach {
        connection: ConnectionId,
        tick: u64,
    },
    PickUp {
        connection: ConnectionId,
        tick: u64,
        drop: u64,
    },
    TeleportSelf {
        connection: ConnectionId,
        x: f32,
        z: f32,
    },
    /// The connection is gone: its player leaves at the next tick.
    Closed {
        connection: ConnectionId,
    },
    /// A game master's command from the server's console; each line of its answer is sent
    /// through `reply`.
    Console {
        command: crate::console::ConsoleCommand,
        reply: mpsc::Sender<String>,
    },
}

/// The server's clock as the connections read it: the time now.
pub type Now = Arc<dyn Fn() -> Duration + Send + Sync>;

/// What every connection shares.
pub struct Shared {
    pub limits: Limits,
    pub data_hash: u64,
    pub tables_hash: u64,
    pub game_masters: Vec<String>,
    pub inbox: mpsc::Sender<Inbound>,
    pub traffic: Arc<Traffic>,
    /// Connections open now, those in their handshake included.
    pub open: Arc<AtomicUsize>,
    /// The last tick run and when it started, for the pings' answers (milestone 14, D3).
    pub signal: Arc<TickSignal>,
    /// The server's clock, the tick loop's own.
    pub now: Now,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared")
            .field("limits", &self.limits)
            .field("data_hash", &self.data_hash)
            .field("tables_hash", &self.tables_hash)
            .field("game_masters", &self.game_masters)
            .finish_non_exhaustive()
    }
}

impl Shared {
    fn is_game_master(&self, name: &str) -> bool {
        self.game_masters.iter().any(|game_master| {
            rol_server::PlayerName::new(game_master)
                .is_ok_and(|listed| listed.is_same_name_as(name))
        })
    }
}

/// Counts an open connection for as long as it lives, even when its task is aborted (or never
/// polled): made where the connection is counted, moved into its task.
pub struct Open(Arc<AtomicUsize>);

impl Open {
    /// Counts one more open connection.
    pub fn count(open: &Arc<AtomicUsize>) -> Self {
        open.fetch_add(1, Ordering::Relaxed);
        Self(Arc::clone(open))
    }
}

/// Tells the tick loop the connection is gone when its reading task ends, however it ends:
/// returning, or aborted (by the writing task when a write fails, or by back-pressure). The tick
/// loop ignores a connection whose player never entered.
struct Closed {
    connection: ConnectionId,
    inbox: mpsc::Sender<Inbound>,
}

impl Drop for Closed {
    fn drop(&mut self) {
        let _ = self.inbox.send(Inbound::Closed {
            connection: self.connection,
        });
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// How a connection ends, as the reading task sees it.
enum End {
    /// The client closed it, or the socket failed.
    Gone,
    /// The server disconnects it, telling it why.
    Disconnect(DisconnectReason),
    /// Already handled (refused, or the tick loop is gone).
    Quiet,
}

fn message(message: &ServerMessage) -> Arc<[u8]> {
    encode_to_vec(message).into()
}

/// The connection's reading task: the handshake, then every message, until it ends. `open`
/// counts the connection until the task ends; then its player leaves at the next tick.
pub async fn run(
    stream: TcpStream,
    connection: ConnectionId,
    outbox: Arc<Outbox>,
    shared: Arc<Shared>,
    open: Open,
) {
    let _open = open;
    let _closed = Closed {
        connection,
        inbox: shared.inbox.clone(),
    };
    // Nagle's algorithm waits to fill a packet; a game's small messages must go at once
    if let Err(error) = stream.set_nodelay(true) {
        warn!(conn = connection; "cannot turn Nagle's algorithm off: {error}");
    }
    let peer = stream
        .peer_addr()
        .map_or_else(|_| "?".to_owned(), |a| a.to_string());
    let (mut read, write) = stream.into_split();
    let writer = tokio::spawn(write_all(
        write,
        Arc::clone(&outbox),
        Arc::clone(&shared.traffic),
    ));
    outbox.attach(writer.abort_handle());

    let mut reader = MessageReader::new(shared.limits.max_message_bytes);
    let mut connected = Connection {
        connection,
        read: &mut read,
        reader: &mut reader,
        shared: &shared,
        outbox: &outbox,
        pushed: 0,
        handled: 0,
    };
    let (end, player, name) = match connected.handshake(&peer).await {
        Ok((player, name)) => (connected.play(player, &name).await, Some(player), name),
        Err(end) => (end, None, String::new()),
    };
    let player = player.unwrap_or(0);
    match end {
        End::Gone => {
            info!(conn = connection, player = player, name = name.as_str(); "connection closed by the client");
            outbox.abort();
        }
        End::Disconnect(reason) => {
            warn!(conn = connection, player = player, name = name.as_str(); "disconnected: {reason:?}");
            let _ = outbox.send_event(message(&ServerMessage::Disconnected { reason }));
            outbox.finish();
        }
        End::Quiet => {}
    }
}

/// The writing task: writes what the outbox gives, in order, until it is finished or aborted.
/// A failed write, or the last message of a finished outbox written (a refusal, a disconnection,
/// a kick), ends the whole connection: the reading task is stopped too, and its end tells the
/// tick loop.
async fn write_all(mut write: OwnedWriteHalf, outbox: Arc<Outbox>, traffic: Arc<Traffic>) {
    while let Some(bytes) = outbox.next().await {
        if write.write_all(&bytes).await.is_err() {
            outbox.abort();
            return;
        }
        traffic.add_out(bytes.len());
        outbox.add_written(bytes.len());
    }
    let _ = write.shutdown().await;
    outbox.abort();
}

/// One client's connection, as its reading task drives it (glossary: a connection, never a
/// session).
struct Connection<'a> {
    connection: ConnectionId,
    read: &'a mut OwnedReadHalf,
    reader: &'a mut MessageReader,
    shared: &'a Shared,
    outbox: &'a Arc<Outbox>,
    /// Bytes read into the reader, and bytes whose messages were passed on.
    pushed: u64,
    handled: u64,
}

/// Bytes read at a time.
const READ_SIZE: usize = 4096;

impl Connection<'_> {
    /// Reads more bytes before `deadline`: `Ok(false)` when the client closed the connection,
    /// `Err(())` when the deadline passed.
    async fn fill(&mut self, deadline: Instant) -> Result<bool, ()> {
        let mut buffer = [0; READ_SIZE];
        match tokio::time::timeout_at(deadline, self.read.read(&mut buffer)).await {
            Err(_) => Err(()),
            Ok(Ok(0) | Err(_)) => Ok(false),
            Ok(Ok(read)) => {
                self.shared.traffic.add_in(read);
                self.reader.push(&buffer[..read]);
                self.pushed += read as u64;
                Ok(true)
            }
        }
    }

    /// The preamble and the `Hello`, within the handshake's time limit: the player's id and the
    /// name it entered with, or how the connection ends.
    async fn handshake(&mut self, peer: &str) -> Result<(u64, String), End> {
        let connection = self.connection;
        let deadline = Instant::now() + self.shared.limits.handshake_timeout;
        let preamble = loop {
            match self.reader.read_preamble() {
                Ok(Some(preamble)) => break preamble,
                Ok(None) => {}
                Err(error) => {
                    info!(conn = connection; "dropped {peer}: {error}");
                    self.outbox.abort();
                    return Err(End::Quiet);
                }
            }
            match self.fill(deadline).await {
                Ok(true) => {}
                Ok(false) => return Err(End::Gone),
                Err(()) => {
                    info!(conn = connection; "dropped {peer}: no preamble in time");
                    self.outbox.abort();
                    return Err(End::Quiet);
                }
            }
        };
        let _ = self
            .outbox
            .send_event(Preamble::ours().encode().to_vec().into());
        if !preamble.is_ours() {
            info!(
                conn = connection;
                "refused {peer}: it speaks protocol {}, this server {}",
                preamble.version,
                rol_protocol::PROTOCOL_VERSION
            );
            self.outbox.finish();
            return Err(End::Quiet);
        }
        let hello = loop {
            match self.reader.read_message::<ClientMessage>() {
                Ok(Some(hello)) => break hello,
                Ok(None) => {}
                Err(error) => return Err(self.malformed(error)),
            }
            match self.fill(deadline).await {
                Ok(true) => {}
                Ok(false) => return Err(End::Gone),
                Err(()) => return Err(End::Disconnect(DisconnectReason::HandshakeTimedOut)),
            }
        };
        let ClientMessage::Hello {
            data_hash,
            tables_hash,
            rules_version,
            name,
        } = hello
        else {
            return Err(End::Disconnect(DisconnectReason::UnexpectedMessage));
        };
        if rules_version != RULES_VERSION {
            info!(
                conn = connection;
                "refused {peer}: rules version {rules_version:#x}, this server's {RULES_VERSION:#x}"
            );
            let reason = RejectReason::RulesMismatch {
                server_rules_version: RULES_VERSION,
            };
            let _ = self
                .outbox
                .send_event(message(&ServerMessage::Rejected { reason }));
            self.outbox.finish();
            return Err(End::Quiet);
        }
        if data_hash != self.shared.data_hash {
            info!(
                conn = connection;
                "refused {peer}: data hash {data_hash:#x}, this server's {:#x}",
                self.shared.data_hash
            );
            let reason = RejectReason::DataMismatch {
                server_data_hash: self.shared.data_hash,
            };
            let _ = self
                .outbox
                .send_event(message(&ServerMessage::Rejected { reason }));
            self.outbox.finish();
            return Err(End::Quiet);
        }
        if tables_hash != self.shared.tables_hash {
            info!(
                conn = connection;
                "refused {peer}: combat tables hash {tables_hash:#x}, this server's {:#x}",
                self.shared.tables_hash
            );
            let reason = RejectReason::TablesMismatch {
                server_tables_hash: self.shared.tables_hash,
            };
            let _ = self
                .outbox
                .send_event(message(&ServerMessage::Rejected { reason }));
            self.outbox.finish();
            return Err(End::Quiet);
        }
        let (verdict, entered) = oneshot::channel();
        let hello = Inbound::Hello {
            connection,
            name: name.clone(),
            outbox: Arc::clone(self.outbox),
            verdict,
        };
        if self.shared.inbox.send(hello).is_err() {
            return Err(End::Quiet);
        }
        self.count_handled();
        match entered.await {
            Ok(Some(player)) => {
                info!(conn = connection, player = player, name = name.as_str(); "{peer} entered");
                Ok((player, name))
            }
            // refused: the tick loop answered and finished the outbox
            _ => Err(End::Quiet),
        }
    }

    /// Counts the bytes whose messages were passed on: all read but a message not whole yet.
    fn count_handled(&mut self) {
        let handled = self.pushed - self.reader.buffered() as u64;
        self.shared.traffic.add_handled(handled - self.handled);
        self.handled = handled;
    }

    fn malformed(&self, error: ReadError) -> End {
        debug!(conn = self.connection; "malformed message: {error}");
        End::Disconnect(DisconnectReason::MalformedMessage)
    }

    /// Every message after the handshake, until the connection ends.
    async fn play(&mut self, player: u64, name: &str) -> End {
        let connection = self.connection;
        let start = Instant::now();
        // the idle limit counts from the last whole message, never from a byte: a client
        // dripping a byte now and then holds no connection open
        let mut last_message = Instant::now();
        let mut rate = RateLimit::new(
            self.shared.limits.messages_per_second,
            self.shared.limits.message_burst,
            Duration::ZERO,
        );
        loop {
            loop {
                let message = match self.reader.read_message::<ClientMessage>() {
                    Ok(Some(message)) => message,
                    Ok(None) => {
                        self.count_handled();
                        break;
                    }
                    Err(error) => return self.malformed(error),
                };
                last_message = Instant::now();
                if !rate.allow(start.elapsed()) {
                    return End::Disconnect(DisconnectReason::TooManyMessages);
                }
                let inbound = match message {
                    ClientMessage::WalkTo { tick, x, z } => Inbound::WalkTo {
                        connection,
                        tick,
                        x,
                        z,
                    },
                    ClientMessage::Attack { tick, target } => Inbound::Attack {
                        connection,
                        tick,
                        target,
                    },
                    ClientMessage::CancelApproach { tick } => {
                        Inbound::CancelApproach { connection, tick }
                    }
                    ClientMessage::PickUp { tick, drop } => Inbound::PickUp {
                        connection,
                        tick,
                        drop,
                    },
                    ClientMessage::Ping { id } => {
                        // answered here, not by the tick loop, so the answer never waits for
                        // a tick: the tick it names and how far into it the server is
                        let (tick, started) = self.shared.signal.last();
                        let into = (self.shared.now)().saturating_sub(started);
                        let pong = ServerMessage::Pong {
                            id,
                            tick,
                            into_tick: u32::try_from(into.as_micros()).unwrap_or(u32::MAX),
                        };
                        if self.outbox.send_event(encode_to_vec(&pong).into()).is_err() {
                            return End::Quiet;
                        }
                        continue;
                    }
                    ClientMessage::GameMaster(order) => {
                        if !self.shared.is_game_master(name) {
                            return End::Disconnect(DisconnectReason::NotAGameMaster);
                        }
                        let GameMasterOrder::TeleportSelf { x, z } = order;
                        info!(
                            conn = connection, player = player, name = name;
                            "game master {name}: teleport {name} to ({x}, {z})"
                        );
                        Inbound::TeleportSelf { connection, x, z }
                    }
                    ClientMessage::KeepAlive => continue,
                    ClientMessage::Hello { .. } => {
                        return End::Disconnect(DisconnectReason::UnexpectedMessage);
                    }
                };
                if self.shared.inbox.send(inbound).is_err() {
                    return End::Quiet;
                }
            }
            let deadline = last_message + self.shared.limits.idle_timeout;
            match self.fill(deadline).await {
                Ok(true) => {}
                Ok(false) => return End::Gone,
                Err(()) => return End::Disconnect(DisconnectReason::Idle),
            }
        }
    }
}
