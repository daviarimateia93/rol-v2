//! The connection to the server over TCP (milestone 13, D1 (a)), on two plain threads.
//!
//! [`TcpLink::connect`] runs **before the first frame**, where waiting is allowed
//! (docs/CONVENTIONS.md, section 9): it connects, sends the preamble and `Hello`, and waits for
//! the server's preamble and its `Welcome` or refusal within a time limit. Then a reading thread
//! turns bytes into messages and sends them through a channel, and a writing thread writes what
//! the frame thread queues, sending a `KeepAlive` when it has had nothing to say for a while
//! (the server's idle limit). The frame thread only takes what is in the channel.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use rol_protocol::{
    DisconnectReason, MessageReader, Preamble, RejectReason, encode, encode_to_vec,
};

use super::{ClientMessage, Link, NetEvent, ServerMessage, Traffic, Welcomed};

/// The longest message the client accepts from the server (the welcome of a full space).
const MAX_SERVER_MESSAGE: u32 = 1 << 20;
/// After this long without sending anything, the writing thread sends a `KeepAlive`, well
/// within the server's idle limit (30 s by default).
const KEEP_ALIVE: Duration = Duration::from_secs(10);
/// Bytes read at a time.
const READ_SIZE: usize = 16 * 1024;

/// Why the client could not join the server: the start fails naming it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectError {
    Io(String),
    /// The server speaks another protocol version.
    OtherVersion(u32),
    Rejected(RejectReason),
    Disconnected(DisconnectReason),
    /// The server's bytes are not the protocol.
    Protocol(String),
    /// No answer within the time limit.
    TimedOut,
}

impl std::fmt::Display for ConnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "{error}"),
            Self::OtherVersion(version) => write!(
                f,
                "the server speaks protocol {version}, this client {}",
                rol_protocol::PROTOCOL_VERSION
            ),
            Self::Rejected(RejectReason::DataMismatch { server_data_hash }) => write!(
                f,
                "the server has other data (data hash {server_data_hash:#x}): cook the same \
                 region as the server's (`cargo xtask cook`)"
            ),
            Self::Rejected(reason) => write!(f, "refused: {reason:?}"),
            Self::Disconnected(reason) => write!(f, "disconnected: {reason:?}"),
            Self::Protocol(error) => write!(f, "the server does not speak the protocol: {error}"),
            Self::TimedOut => write!(f, "the server did not answer in time"),
        }
    }
}

impl std::error::Error for ConnectError {}

/// A live connection to the server.
#[derive(Debug)]
pub struct TcpLink {
    /// To the writing thread; dropping it ends the connection.
    outgoing: Option<mpsc::Sender<Vec<u8>>>,
    incoming: mpsc::Receiver<NetEvent>,
    bytes_in: Arc<AtomicU64>,
    bytes_out: Arc<AtomicU64>,
    /// Lost once the reading thread said so: nothing more is queued.
    lost: bool,
}

impl TcpLink {
    /// Connects to `server` as `name` with the region's `data_hash` and waits, at most
    /// `timeout`, for the welcome. Blocks: before the first frame only.
    pub fn connect(
        server: SocketAddr,
        name: &str,
        data_hash: u64,
        timeout: Duration,
    ) -> Result<(Self, Welcomed), ConnectError> {
        let io = |error: std::io::Error| ConnectError::Io(format!("{server}: {error}"));
        let deadline = Instant::now() + timeout;
        let mut stream = TcpStream::connect_timeout(&server, timeout).map_err(io)?;
        // Nagle's algorithm waits to fill a packet; a game's small messages must go at once
        stream.set_nodelay(true).map_err(io)?;
        let mut hello = Preamble::ours().encode().to_vec();
        encode(
            &ClientMessage::Hello {
                data_hash,
                name: name.to_owned(),
            },
            &mut hello,
        );
        stream.write_all(&hello).map_err(io)?;

        let mut reader = MessageReader::new(MAX_SERVER_MESSAGE);
        let mut already_read = 0;
        let mut fill = |reader: &mut MessageReader| -> Result<(), ConnectError> {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(ConnectError::TimedOut);
            }
            stream.set_read_timeout(Some(left)).map_err(io)?;
            let mut buffer = [0; READ_SIZE];
            match stream.read(&mut buffer) {
                Ok(0) => Err(ConnectError::Io(format!("{server}: closed by the server"))),
                Ok(count) => {
                    already_read += count;
                    reader.push(&buffer[..count]);
                    Ok(())
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    Err(ConnectError::TimedOut)
                }
                Err(error) => Err(io(error)),
            }
        };
        let preamble = loop {
            match reader.read_preamble() {
                Ok(Some(preamble)) => break preamble,
                Ok(None) => fill(&mut reader)?,
                Err(error) => return Err(ConnectError::Protocol(error.to_string())),
            }
        };
        if !preamble.is_ours() {
            return Err(ConnectError::OtherVersion(preamble.version));
        }
        let first = loop {
            match reader.read_message::<ServerMessage>() {
                Ok(Some(message)) => break message,
                Ok(None) => fill(&mut reader)?,
                Err(error) => return Err(ConnectError::Protocol(error.to_string())),
            }
        };
        let welcomed = match first {
            ServerMessage::Welcome {
                player,
                tick,
                players,
            } => Welcomed {
                player,
                tick,
                players,
            },
            ServerMessage::Rejected { reason } => return Err(ConnectError::Rejected(reason)),
            ServerMessage::Disconnected { reason } => {
                return Err(ConnectError::Disconnected(reason));
            }
            other => {
                return Err(ConnectError::Protocol(format!(
                    "{other:?} before the welcome"
                )));
            }
        };
        stream.set_read_timeout(None).map_err(io)?;
        let link = Self::start(stream, reader, already_read, hello.len()).map_err(io)?;
        Ok((link, welcomed))
    }

    /// The two threads over a connection whose handshake is done; `reader` holds what was
    /// read past the welcome.
    fn start(
        stream: TcpStream,
        reader: MessageReader,
        already_read: usize,
        already_sent: usize,
    ) -> std::io::Result<Self> {
        let writing = stream.try_clone()?;
        let (incoming_tx, incoming) = mpsc::channel();
        let (outgoing, outgoing_rx) = mpsc::channel();
        let bytes_in = Arc::new(AtomicU64::new(already_read as u64));
        let bytes_out = Arc::new(AtomicU64::new(already_sent as u64));
        std::thread::Builder::new()
            .name("rol-net-read".into())
            .spawn({
                let bytes_in = Arc::clone(&bytes_in);
                move || read_messages(stream, reader, &incoming_tx, &bytes_in)
            })?;
        std::thread::Builder::new()
            .name("rol-net-write".into())
            .spawn({
                let bytes_out = Arc::clone(&bytes_out);
                move || write_messages(writing, &outgoing_rx, &bytes_out)
            })?;
        Ok(Self {
            outgoing: Some(outgoing),
            incoming,
            bytes_in,
            bytes_out,
            lost: false,
        })
    }
}

impl Drop for TcpLink {
    fn drop(&mut self) {
        // the writing thread sees the channel close, shuts the socket down and ends; the
        // reading thread then reads the end of the stream and ends too
        self.outgoing.take();
    }
}

impl Link for TcpLink {
    fn receive(&mut self, into: &mut Vec<NetEvent>) {
        let start = into.len();
        into.extend(self.incoming.try_iter());
        if into[start..]
            .iter()
            .any(|event| matches!(event, NetEvent::Lost(_)))
        {
            self.lost = true;
            self.outgoing.take();
        }
    }

    fn send(&mut self, message: &ClientMessage) {
        if !self.lost
            && let Some(outgoing) = &self.outgoing
        {
            let _ = outgoing.send(encode_to_vec(message));
        }
    }

    fn traffic(&self) -> Traffic {
        Traffic {
            bytes_in: self.bytes_in.load(Ordering::Relaxed),
            bytes_out: self.bytes_out.load(Ordering::Relaxed),
        }
    }
}

/// The reading thread: every message into the channel, then why it ended.
fn read_messages(
    mut stream: TcpStream,
    mut reader: MessageReader,
    events: &mpsc::Sender<NetEvent>,
    bytes_in: &AtomicU64,
) {
    let mut buffer = vec![0; READ_SIZE];
    let reason = loop {
        loop {
            match reader.read_message::<ServerMessage>() {
                Ok(Some(message)) => {
                    if events.send(NetEvent::Message(message)).is_err() {
                        return; // the link is gone
                    }
                }
                Ok(None) => break,
                Err(error) => {
                    let _ =
                        events.send(NetEvent::Lost(format!("bad data from the server: {error}")));
                    return;
                }
            }
        }
        match stream.read(&mut buffer) {
            Ok(0) => break "the server closed the connection".to_owned(),
            Ok(count) => {
                bytes_in.fetch_add(count as u64, Ordering::Relaxed);
                reader.push(&buffer[..count]);
            }
            Err(error) => break format!("the connection failed: {error}"),
        }
    };
    let _ = events.send(NetEvent::Lost(reason));
}

/// The writing thread: what the frame thread queues, a keep-alive after a silence, until the
/// link is dropped or lost.
fn write_messages(
    mut stream: TcpStream,
    outgoing: &mpsc::Receiver<Vec<u8>>,
    bytes_out: &AtomicU64,
) {
    let keep_alive = encode_to_vec(&ClientMessage::KeepAlive);
    loop {
        let bytes = match outgoing.recv_timeout(KEEP_ALIVE) {
            Ok(bytes) => bytes,
            Err(mpsc::RecvTimeoutError::Timeout) => keep_alive.clone(),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        if stream.write_all(&bytes).is_err() {
            break;
        }
        bytes_out.fetch_add(bytes.len() as u64, Ordering::Relaxed);
    }
    let _ = stream.shutdown(Shutdown::Both);
}

#[cfg(test)]
mod tests;
