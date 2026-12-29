//! Messages as bytes (milestone 13, D2 (a), D16): each message is its `postcard` encoding behind
//! a **length prefix**, a little-endian `u32` counting the bytes that follow.
//!
//! A byte stream (TCP) has no messages of its own: a read may return half a message, or three
//! and a bit. The length prefix is how the reader knows where each one ends, and a maximum
//! length is the first defense against a client that claims a huge one: the [`MessageReader`]
//! refuses it as soon as the prefix arrives, before reading, or keeping, the body.

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::preamble::{PREAMBLE_SIZE, Preamble, PreambleError};

/// The length prefix's size in bytes.
pub const LENGTH_PREFIX_SIZE: usize = 4;

/// Appends `message`, behind its length prefix, to `out`.
///
/// # Panics
///
/// If the message cannot be encoded, a programming error: the protocol's types are plain data
/// with known lengths, which `postcard` always encodes, and a message over 4 GiB is a bug.
pub fn encode<T: Serialize>(message: &T, out: &mut Vec<u8>) {
    let start = out.len();
    out.extend_from_slice(&[0; LENGTH_PREFIX_SIZE]);
    let encoded = postcard::to_extend(message, std::mem::take(out))
        .expect("the protocol's messages are plain data that postcard always encodes");
    *out = encoded;
    let length = u32::try_from(out.len() - start - LENGTH_PREFIX_SIZE)
        .expect("a message is far shorter than 4 GiB");
    out[start..start + LENGTH_PREFIX_SIZE].copy_from_slice(&length.to_le_bytes());
}

/// `message` behind its length prefix, in a new vector.
pub fn encode_to_vec<T: Serialize>(message: &T) -> Vec<u8> {
    let mut out = Vec::new();
    encode(message, &mut out);
    out
}

/// What makes the bytes read not a message. After any of these the stream cannot be trusted
/// to be in step any more: the connection is closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// The length prefix announces more bytes than the reader accepts; refused before the body
    /// is read.
    TooLong { length: u32, max: u32 },
    /// The body is not an encoding of the expected message.
    Malformed(postcard::Error),
    /// The body holds a message and then more bytes (`postcard` would ignore them).
    TrailingBytes { left: usize },
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLong { length, max } => {
                write!(f, "a message of {length} bytes, over the limit of {max}")
            }
            Self::Malformed(error) => write!(f, "a message that does not decode: {error}"),
            Self::TrailingBytes { left } => {
                write!(f, "a message followed by {left} unexpected bytes")
            }
        }
    }
}

impl std::error::Error for ReadError {}

/// Gathers the bytes read from a connection and gives back whole messages, whatever the split
/// of the reads: one byte at a time, or several messages in one read. Pure: whoever owns the
/// socket pushes what it read and asks for messages until there is none.
#[derive(Debug)]
pub struct MessageReader {
    buffer: Vec<u8>,
    /// Where the bytes not taken yet start in `buffer`.
    start: usize,
    max_length: u32,
}

/// Bytes already taken are dropped from the buffer once they pass this size and half of it,
/// so a long connection neither grows the buffer nor copies it on every message.
const COMPACT_AFTER: usize = 4096;

impl MessageReader {
    /// A reader refusing any message longer than `max_length` bytes (its length prefix not
    /// counted).
    pub fn new(max_length: u32) -> Self {
        Self {
            buffer: Vec::new(),
            start: 0,
            max_length,
        }
    }

    /// Adds bytes read from the connection.
    pub fn push(&mut self, bytes: &[u8]) {
        if self.start == self.buffer.len() {
            self.buffer.clear();
            self.start = 0;
        } else if self.start > COMPACT_AFTER && self.start * 2 > self.buffer.len() {
            self.buffer.drain(..self.start);
            self.start = 0;
        }
        self.buffer.extend_from_slice(bytes);
    }

    /// How many bytes are waiting to be taken.
    pub fn buffered(&self) -> usize {
        self.buffer.len() - self.start
    }

    fn waiting(&self) -> &[u8] {
        &self.buffer[self.start..]
    }

    /// The other side's preamble, once its bytes have arrived (`None` until then). Read once, at
    /// the start of a connection, before any message.
    pub fn read_preamble(&mut self) -> Result<Option<Preamble>, PreambleError> {
        let Some(bytes) = self.waiting().first_chunk::<PREAMBLE_SIZE>() else {
            return Ok(None);
        };
        let preamble = Preamble::decode(*bytes)?;
        self.start += PREAMBLE_SIZE;
        Ok(Some(preamble))
    }

    /// The next whole message, `None` if its bytes have not all arrived. A length over the
    /// limit is refused as soon as its prefix is here, without waiting for the body.
    pub fn read_message<T: DeserializeOwned>(&mut self) -> Result<Option<T>, ReadError> {
        let Some(prefix) = self.waiting().first_chunk::<LENGTH_PREFIX_SIZE>() else {
            return Ok(None);
        };
        let length = u32::from_le_bytes(*prefix);
        if length > self.max_length {
            return Err(ReadError::TooLong {
                length,
                max: self.max_length,
            });
        }
        // a u32 always fits a usize on the 64-bit platforms the game ships on
        let end = LENGTH_PREFIX_SIZE + length as usize;
        let Some(body) = self.waiting().get(LENGTH_PREFIX_SIZE..end) else {
            return Ok(None);
        };
        let (message, left) = postcard::take_from_bytes::<T>(body).map_err(ReadError::Malformed)?;
        if !left.is_empty() {
            return Err(ReadError::TrailingBytes { left: left.len() });
        }
        self.start += end;
        Ok(Some(message))
    }
}

#[cfg(test)]
mod tests;
