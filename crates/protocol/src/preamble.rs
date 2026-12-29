//! The preamble (milestone 13, D15): the first bytes each side sends, before any message, in a
//! layout that **never changes**: 4 magic bytes, then the protocol's version as a little-endian
//! `u32`.
//!
//! Why: a message's layout is its type's (`postcard` writes no field names), so if a later
//! version's `Hello` changed shape, an older server could not even decode it to answer "another
//! version". The preamble stays readable by every version. The client sends its preamble, the
//! server answers with its own: when the versions differ, both sides know which ones and the
//! server closes the connection. Bytes that do not start with the magic (a port scanner, a web
//! browser) are dropped without an answer.

/// The magic bytes that open every connection.
pub const PREAMBLE_MAGIC: [u8; 4] = *b"ROLN";

/// The preamble's size in bytes: the magic and a `u32`.
pub const PREAMBLE_SIZE: usize = 8;

/// What a side says before any message: the protocol version it speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preamble {
    pub version: u32,
}

/// Bytes that are not a preamble.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreambleError {
    /// The first bytes are not [`PREAMBLE_MAGIC`]: not one of our programs.
    BadMagic([u8; 4]),
}

impl std::fmt::Display for PreambleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadMagic(found) => write!(
                f,
                "the connection does not start with the protocol's magic bytes (found {found:?})"
            ),
        }
    }
}

impl std::error::Error for PreambleError {}

impl Preamble {
    /// This program's preamble.
    pub fn ours() -> Self {
        Self {
            version: crate::PROTOCOL_VERSION,
        }
    }

    /// The preamble's bytes.
    pub fn encode(self) -> [u8; PREAMBLE_SIZE] {
        let mut bytes = [0; PREAMBLE_SIZE];
        bytes[..4].copy_from_slice(&PREAMBLE_MAGIC);
        bytes[4..].copy_from_slice(&self.version.to_le_bytes());
        bytes
    }

    /// Reads a preamble from its bytes.
    pub fn decode(bytes: [u8; PREAMBLE_SIZE]) -> Result<Self, PreambleError> {
        let [m0, m1, m2, m3, v0, v1, v2, v3] = bytes;
        let magic = [m0, m1, m2, m3];
        if magic != PREAMBLE_MAGIC {
            return Err(PreambleError::BadMagic(magic));
        }
        Ok(Self {
            version: u32::from_le_bytes([v0, v1, v2, v3]),
        })
    }

    /// Whether the other side speaks this program's version.
    pub fn is_ours(self) -> bool {
        self == Self::ours()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preamble_reads_back_as_written() {
        for version in [0, 1, crate::PROTOCOL_VERSION, u32::MAX] {
            let preamble = Preamble { version };
            assert_eq!(Preamble::decode(preamble.encode()), Ok(preamble));
        }
        assert!(Preamble::ours().is_ours());
        assert!(!Preamble { version: 1 }.is_ours());
    }

    #[test]
    fn bytes_without_the_magic_are_not_a_preamble() {
        let http = *b"GET / HT";
        assert_eq!(
            Preamble::decode(http),
            Err(PreambleError::BadMagic(*b"GET "))
        );
    }
}
