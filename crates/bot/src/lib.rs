//! Bots (milestone 13, D12): clients without a window, driven by code. A bot connects like any
//! client, says `Hello` with a name and the data hash, keeps what the server tells it (the
//! players, their positions tick after tick, teleports) for the tests to assert on, and may
//! wander around the spawn on its own. The end-to-end test runs them against a real server; the
//! program (`cargo run -p rol-bot -- --count 20`) shows the owner a crowd.
//!
//! A bot is a client like any other: it never links the server's code (an architecture rule),
//! so it can only do what the protocol lets any client do.

mod wanderer;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rol_protocol::{
    ClientMessage, DisconnectReason, MessageReader, Position, Preamble, RejectReason,
    ServerMessage, encode_to_vec,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::Notify;
use tokio::time::Instant;

pub use wanderer::Wanderer;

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

/// What a bot was told.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Observed {
    /// Its own player's id.
    pub player: u64,
    /// The tick of its welcome.
    pub welcome_tick: u64,
    /// The players it knows, by id: their names.
    pub names: BTreeMap<u64, String>,
    /// Their last positions.
    pub positions: BTreeMap<u64, Position>,
    /// Every state's position of each player, with the state's tick (kept only when asked).
    pub history: BTreeMap<u64, Vec<(u64, Position)>>,
    /// The tick of the last state.
    pub last_tick: Option<u64>,
    /// How many states arrived.
    pub states: u64,
    /// Players announced after the welcome, and players gone, in order.
    pub entered: Vec<u64>,
    pub left: Vec<u64>,
    /// Teleports: (id, position, tick).
    pub teleported: Vec<(u64, Position, u64)>,
    /// Why the server closed the connection, if it said so.
    pub disconnected: Option<DisconnectReason>,
    /// The connection is closed.
    pub closed: bool,
    /// States whose ticks did not follow the previous one: never, over TCP.
    pub out_of_order: u64,
}

impl Observed {
    /// Its own last position.
    pub fn own_position(&self) -> Option<Position> {
        self.positions.get(&self.player).copied()
    }

    fn apply(&mut self, message: ServerMessage, keep_history: bool) {
        match message {
            ServerMessage::PlayerEntered(present) => {
                self.entered.push(present.id);
                self.names.insert(present.id, present.name);
                self.positions.insert(present.id, present.position);
            }
            ServerMessage::PlayerLeft { id } => {
                self.left.push(id);
                self.names.remove(&id);
                self.positions.remove(&id);
            }
            ServerMessage::PlayerTeleported { id, position, tick } => {
                self.teleported.push((id, position, tick));
            }
            ServerMessage::State { tick, players } => {
                if self.last_tick.is_some_and(|last| tick != last + 1) {
                    self.out_of_order += 1;
                }
                self.last_tick = Some(tick);
                self.states += 1;
                for player in players {
                    // state of a player never announced is ignored (milestone 13, D7)
                    if !self.names.contains_key(&player.id) {
                        continue;
                    }
                    self.positions.insert(player.id, player.position);
                    if keep_history {
                        self.history
                            .entry(player.id)
                            .or_default()
                            .push((tick, player.position));
                    }
                }
            }
            ServerMessage::Disconnected { reason } => self.disconnected = Some(reason),
            // only before the welcome, handled by `connect`
            ServerMessage::Welcome { .. } | ServerMessage::Rejected { .. } => {}
        }
    }
}

/// Why a bot could not join.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinError {
    /// The connection failed or closed before an answer.
    Io(String),
    /// The server speaks another protocol version.
    OtherVersion(u32),
    /// The server refused the `Hello`.
    Rejected(RejectReason),
    /// The server disconnected it before welcoming it.
    Disconnected(DisconnectReason),
    /// The server answered with something that is not a protocol message.
    Protocol(String),
    /// No answer in time.
    TimedOut,
}

impl std::fmt::Display for JoinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "the connection failed: {error}"),
            Self::OtherVersion(version) => write!(
                f,
                "the server speaks protocol {version}, this bot {}",
                rol_protocol::PROTOCOL_VERSION
            ),
            Self::Rejected(reason) => write!(f, "refused: {reason:?}"),
            Self::Disconnected(reason) => write!(f, "disconnected: {reason:?}"),
            Self::Protocol(error) => write!(f, "not the protocol: {error}"),
            Self::TimedOut => write!(f, "no answer in time"),
        }
    }
}

impl std::error::Error for JoinError {}

/// How long a bot waits for the server to answer its `Hello`.
const JOIN_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Default)]
struct Shared {
    observed: Mutex<Observed>,
    changed: Notify,
}

/// A connected bot.
#[derive(Debug)]
pub struct Bot {
    name: String,
    write: tokio::sync::Mutex<OwnedWriteHalf>,
    shared: Arc<Shared>,
    reader: tokio::task::JoinHandle<()>,
}

impl Drop for Bot {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl Bot {
    /// Connects to `server` as `name` with this `data_hash` and waits for the welcome. With
    /// `keep_history`, every state's positions are kept (the tests); without, only the last.
    pub async fn join(
        server: SocketAddr,
        name: &str,
        data_hash: u64,
        keep_history: bool,
    ) -> Result<Self, JoinError> {
        let io = |error: std::io::Error| JoinError::Io(error.to_string());
        let stream = TcpStream::connect(server).await.map_err(io)?;
        stream.set_nodelay(true).map_err(io)?;
        let (mut read, mut write) = stream.into_split();
        let mut hello = Preamble::ours().encode().to_vec();
        rol_protocol::encode(
            &ClientMessage::Hello {
                data_hash,
                name: name.to_owned(),
            },
            &mut hello,
        );
        write.write_all(&hello).await.map_err(io)?;

        let mut reader = MessageReader::new(MAX_SERVER_MESSAGE);
        let deadline = Instant::now() + JOIN_TIMEOUT;
        let preamble = loop {
            match reader.read_preamble() {
                Ok(Some(preamble)) => break preamble,
                Ok(None) => fill(&mut read, &mut reader, deadline).await?,
                Err(error) => return Err(JoinError::Protocol(error.to_string())),
            }
        };
        if !preamble.is_ours() {
            return Err(JoinError::OtherVersion(preamble.version));
        }
        let first = loop {
            match reader.read_message::<ServerMessage>() {
                Ok(Some(message)) => break message,
                Ok(None) => fill(&mut read, &mut reader, deadline).await?,
                Err(error) => return Err(JoinError::Protocol(error.to_string())),
            }
        };
        let observed = match first {
            ServerMessage::Welcome {
                player,
                tick,
                players,
            } => {
                let mut observed = Observed {
                    player,
                    welcome_tick: tick,
                    ..Observed::default()
                };
                for present in players {
                    observed.names.insert(present.id, present.name);
                    observed.positions.insert(present.id, present.position);
                }
                observed
            }
            ServerMessage::Rejected { reason } => return Err(JoinError::Rejected(reason)),
            ServerMessage::Disconnected { reason } => return Err(JoinError::Disconnected(reason)),
            other => return Err(JoinError::Protocol(format!("{other:?} before the welcome"))),
        };
        let shared = Arc::new(Shared {
            observed: Mutex::new(observed),
            changed: Notify::new(),
        });
        let reader = tokio::spawn(read_messages(
            read,
            reader,
            Arc::clone(&shared),
            keep_history,
        ));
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
        self.shared
            .observed
            .lock()
            .expect("a bot's lock is never poisoned")
    }

    /// Sends a message.
    pub async fn send(&self, message: &ClientMessage) -> std::io::Result<()> {
        self.send_bytes(&encode_to_vec(message)).await
    }

    /// Sends raw bytes: for the tests of a misbehaving client.
    pub async fn send_bytes(&self, bytes: &[u8]) -> std::io::Result<()> {
        self.write.lock().await.write_all(bytes).await
    }

    /// Walks to (x, z).
    pub async fn walk_to(&self, x: f32, z: f32) -> std::io::Result<()> {
        self.send(&ClientMessage::WalkTo { x, z }).await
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

    /// Wanders around where it stands: walks to a goal drawn by `wanderer`, and to a new one
    /// whenever it has stood still for a few states (arrived, or stopped by the ground); sends
    /// a keep-alive when it has said nothing for a while. Until the connection closes.
    pub async fn wander(&self, wanderer: &mut Wanderer) {
        const STILL_STATES: u32 = 3;
        const KEEP_ALIVE: Duration = Duration::from_secs(10);
        let mut last_sent = Instant::now();
        let mut still = STILL_STATES;
        let mut last: Option<(u64, Position)> = None;
        loop {
            let seen = self.observed().states;
            self.wait_until(KEEP_ALIVE, |observed| {
                observed.closed || observed.states > seen
            })
            .await;
            let (closed, tick, position) = {
                let observed = self.observed();
                (observed.closed, observed.last_tick, observed.own_position())
            };
            if closed {
                return;
            }
            if let (Some(tick), Some(position)) = (tick, position) {
                let moved = last.is_none_or(|(_, before)| before != position);
                still = if moved { 0 } else { still + 1 };
                last = Some((tick, position));
            }
            let sent = if still >= STILL_STATES {
                still = 0;
                let (x, z) = wanderer.next_goal();
                self.walk_to(x, z).await
            } else if last_sent.elapsed() >= KEEP_ALIVE {
                self.send(&ClientMessage::KeepAlive).await
            } else {
                continue;
            };
            if sent.is_err() {
                return;
            }
            last_sent = Instant::now();
        }
    }
}

/// Reads more bytes before `deadline`.
async fn fill(
    read: &mut OwnedReadHalf,
    reader: &mut MessageReader,
    deadline: Instant,
) -> Result<(), JoinError> {
    let mut buffer = [0; 4096];
    match tokio::time::timeout_at(deadline, read.read(&mut buffer)).await {
        Err(_) => Err(JoinError::TimedOut),
        Ok(Ok(0)) => Err(JoinError::Io("closed by the server".into())),
        Ok(Err(error)) => Err(JoinError::Io(error.to_string())),
        Ok(Ok(count)) => {
            reader.push(&buffer[..count]);
            Ok(())
        }
    }
}

/// The reading task: every message into what the bot observed, until the connection closes.
async fn read_messages(
    mut read: OwnedReadHalf,
    mut reader: MessageReader,
    shared: Arc<Shared>,
    keep_history: bool,
) {
    let mut buffer = vec![0; 16 * 1024];
    loop {
        let mut ended = false;
        loop {
            match reader.read_message::<ServerMessage>() {
                Ok(Some(message)) => shared
                    .observed
                    .lock()
                    .expect("a bot's lock is never poisoned")
                    .apply(message, keep_history),
                Ok(None) => break,
                Err(_) => {
                    ended = true;
                    break;
                }
            }
        }
        shared.changed.notify_waiters();
        if ended {
            break;
        }
        match read.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(count) => reader.push(&buffer[..count]),
        }
    }
    shared
        .observed
        .lock()
        .expect("a bot's lock is never poisoned")
        .closed = true;
    shared.changed.notify_waiters();
}

#[cfg(test)]
mod tests;
