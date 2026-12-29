//! Ids: how aggregates refer to each other (docs/CONVENTIONS.md, section 5.5). Lowest layer.

use std::fmt;

/// A player's id in its space. Given by the space from a counter that only goes up, so an id is
/// never reused: a late message about a player who left never reaches another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlayerId(u64);

impl PlayerId {
    pub fn new(number: u64) -> Self {
        Self(number)
    }

    /// The number, for the boundary (messages, logs).
    pub fn number(self) -> u64 {
        self.0
    }
}

impl fmt::Display for PlayerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
