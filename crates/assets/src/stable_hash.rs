//! A hash whose value is fixed by its algorithm (milestone 9, scope item 1): the stamps of
//! cooked files and the digests tests compare must be the same on every machine and with
//! every Rust release. std's `DefaultHasher` makes no such promise (its algorithm may
//! change between releases), so the cooker has its own.
//!
//! **FNV-1a**, 64 bits (Fowler, Noll and Vo): for each byte, xor it into the hash, then
//! multiply by a fixed prime. Tiny, well known and good at telling inputs apart; not a
//! cryptographic hash (nobody here is an adversary). Numbers are fed little-endian.

/// FNV-1a's 64-bit starting value.
const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a's 64-bit prime.
const PRIME: u64 = 0x0000_0100_0000_01b3;

/// A running FNV-1a hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StableHasher(u64);

impl Default for StableHasher {
    fn default() -> Self {
        Self(OFFSET_BASIS)
    }
}

impl StableHasher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds bytes.
    #[must_use]
    pub fn bytes(mut self, bytes: &[u8]) -> Self {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(PRIME);
        }
        self
    }

    #[must_use]
    pub fn u32(self, value: u32) -> Self {
        self.bytes(&value.to_le_bytes())
    }

    #[must_use]
    pub fn i32(self, value: i32) -> Self {
        self.bytes(&value.to_le_bytes())
    }

    #[must_use]
    pub fn u64(self, value: u64) -> Self {
        self.bytes(&value.to_le_bytes())
    }

    /// Feeds a text, its length first so `("ab", "c")` and `("a", "bc")` differ.
    #[must_use]
    pub fn text(self, text: &str) -> Self {
        self.u64(text.len() as u64).bytes(text.as_bytes())
    }

    pub fn finish(self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The published FNV-1a test vectors: the algorithm is the one everyone means.
    #[test]
    fn fnv1a_matches_its_published_values() {
        assert_eq!(StableHasher::new().finish(), 0xcbf2_9ce4_8422_2325);
        assert_eq!(
            StableHasher::new().bytes(b"a").finish(),
            0xaf63_dc4c_8601_ec8c
        );
        assert_eq!(
            StableHasher::new().bytes(b"foobar").finish(),
            0x8594_4171_f739_67e8
        );
    }

    #[test]
    fn texts_are_told_apart_by_their_lengths() {
        let ab_c = StableHasher::new().text("ab").text("c").finish();
        let a_bc = StableHasher::new().text("a").text("bc").finish();
        assert_ne!(ab_c, a_bc);
        // chunks of bytes, unlike texts, are only their concatenation
        assert_eq!(
            StableHasher::new().bytes(b"ab").bytes(b"c").finish(),
            StableHasher::new().bytes(b"abc").finish()
        );
    }
}
