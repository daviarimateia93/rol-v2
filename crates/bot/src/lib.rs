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

mod wanderer;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rol_protocol::{
    ClientMessage, CommandOutcome, DisconnectReason, HandshakeError, MessageReader, Position,
    RejectReason, ServerMessage, WalkState, encode_to_vec,
};
use rol_sim::{RULES_VERSION, TICK, Tick, Walk};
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

    fn heard(&mut self, tick: u64) {
        self.last_tick = self.last_tick.max(tick);
    }

    fn walked(&mut self, id: u64, walk: Walk) {
        self.heard(walk.start.number().saturating_sub(1));
        self.walks.entry(id).or_default().push(walk);
    }

    fn apply(&mut self, message: ServerMessage) {
        match message {
            ServerMessage::PlayerAppeared(present) => {
                self.entered.push(present.id);
                self.names.insert(present.id, present.name);
                self.walks.remove(&present.id);
                self.walked(present.id, walk_of(present.walk));
            }
            ServerMessage::PlayerDisappeared { id } => {
                self.left.push(id);
                self.names.remove(&id);
                self.walks.remove(&id);
            }
            ServerMessage::PlayerWalked { id, walk } => {
                // a walk of a player never announced is ignored (milestone 13, D7)
                if self.names.contains_key(&id) {
                    self.walked(id, walk_of(walk));
                }
            }
            ServerMessage::PlayerTeleported { id, position, tick } => {
                self.teleported.push((id, position, tick));
                if self.names.contains_key(&id) {
                    let at = glam::Vec3::new(position.x, position.y, position.z);
                    let speed = self
                        .walk(id)
                        .map_or(rol_sim::PLAYER_SPEED, |walk| walk.speed);
                    self.walked(id, Walk::standing(Tick::new(tick + 1), at, speed));
                }
            }
            ServerMessage::Acknowledged { tagged, outcome } => {
                if let CommandOutcome::Applied { tick } = outcome {
                    self.heard(tick.saturating_sub(1));
                }
                self.acknowledged.push((tagged, outcome));
            }
            ServerMessage::Pong {
                id,
                tick,
                into_tick,
            } => {
                self.heard(tick);
                self.pongs.push((id, tick, into_tick));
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
    /// Connects to `server` as `name` with this `data_hash` and the rules' version of this build
    /// and waits for the welcome.
    pub async fn join(server: SocketAddr, name: &str, data_hash: u64) -> Result<Self, JoinError> {
        Self::join_with_rules(server, name, data_hash, RULES_VERSION).await
    }

    /// [`Self::join`] with another rules' version: for the test of a client of other rules.
    pub async fn join_with_rules(
        server: SocketAddr,
        name: &str,
        data_hash: u64,
        rules_version: u64,
    ) -> Result<Self, JoinError> {
        let io = |error: std::io::Error| JoinError::Io(error.to_string());
        let stream = TcpStream::connect(server).await.map_err(io)?;
        stream.set_nodelay(true).map_err(io)?;
        let (mut read, mut write) = stream.into_split();
        write
            .write_all(&rol_protocol::hello(name, data_hash, rules_version))
            .await
            .map_err(io)?;

        let mut reader = MessageReader::new(MAX_SERVER_MESSAGE);
        let deadline = Instant::now() + JOIN_TIMEOUT;
        let mut preamble_read = false;
        let welcome = loop {
            match rol_protocol::read_answer(&mut reader, &mut preamble_read) {
                Ok(Some(welcome)) => break welcome,
                Ok(None) => fill(&mut read, &mut reader, deadline).await?,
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
        for present in welcome.players {
            observed.names.insert(present.id, present.name);
            observed.walked(present.id, walk_of(present.walk));
        }
        let shared = Arc::new(Shared {
            observed: Mutex::new(observed),
            changed: Notify::new(),
        });
        let reader = tokio::spawn(read_messages(read, reader, Arc::clone(&shared)));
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

    /// Walks to (x, z), tagged with the tick after the newest it heard of; returns the tag.
    pub async fn walk_to(&self, x: f32, z: f32) -> std::io::Result<u64> {
        let tick = self.observed().last_tick + 1;
        self.send(&ClientMessage::WalkTo { tick, x, z }).await?;
        Ok(tick)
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

    /// Wanders around where it stands: walks to a goal drawn by `wanderer`, waits for the server
    /// to answer, then for about as long as the walk takes and a little more, and walks again;
    /// sends a keep-alive when it has said nothing for a while. Until the connection closes.
    pub async fn wander(&self, wanderer: &mut Wanderer) {
        const PAUSE_TICKS: u32 = 3;
        const KEEP_ALIVE: Duration = Duration::from_secs(10);
        loop {
            let (x, z) = wanderer.next_goal();
            let answers = self.observed().acknowledged.len();
            let Ok(tagged) = self.walk_to(x, z).await else {
                return;
            };
            let answered = self
                .wait_until(KEEP_ALIVE, |observed| {
                    observed.closed || observed.acknowledged.len() > answers
                })
                .await;
            let (closed, walk) = {
                let observed = self.observed();
                (observed.closed, observed.own_walk())
            };
            if closed {
                return;
            }
            // as many ticks as the walk takes to arrive, by its own arithmetic
            let ticks = match (answered, walk) {
                (true, Some(walk)) if walk.move_goal.is_some() => {
                    let mut cursor = walk.follow();
                    let start = cursor.tick();
                    while !cursor.arrived() && cursor.tick() < start + 20_000 {
                        cursor.advance_to(cursor.tick() + 1);
                    }
                    (cursor.tick() - start) as u32
                }
                _ => 0,
            };
            log::debug!(
                "{} walks to ({x:.1}, {z:.1}) [{tagged}]: {ticks} ticks",
                self.name
            );
            tokio::time::sleep(TICK * (ticks + PAUSE_TICKS)).await;
            if self.observed().closed {
                return;
            }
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
async fn read_messages(mut read: OwnedReadHalf, mut reader: MessageReader, shared: Arc<Shared>) {
    let mut buffer = vec![0; 16 * 1024];
    loop {
        let mut ended = false;
        loop {
            match reader.read_message::<ServerMessage>() {
                Ok(Some(message)) => shared
                    .observed
                    .lock()
                    .expect("a bot's lock is never poisoned")
                    .apply(message),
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
