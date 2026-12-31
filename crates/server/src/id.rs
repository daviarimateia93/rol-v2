//! Ids: how aggregates refer to each other (docs/CONVENTIONS.md, section 5.5). Lowest layer.

use std::fmt;

/// The weapon category shared by equipment and passive activation rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeaponFamily {
    Waystaff,
    LightBlade,
    Bow,
    Crossbow,
    Launcher,
}

/// The number shared across the space's actor kinds, for operations on a picked target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ActorId(u64);

impl ActorId {
    pub fn new(number: u64) -> Self {
        Self(number)
    }

    pub fn number(self) -> u64 {
        self.0
    }
}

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

/// A monster's id, from the same space counter as player ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MonsterId(u64);

/// A drop's id, from the same space counter as the actors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DropId(u64);

/// The identity of a single authorized cast, independent of its cast request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CastId(pub(crate) u64);

impl CastId {
    pub fn number(self) -> u64 {
        self.0
    }
}

/// The identity of one projectile, independent of the cast and actor counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProjectileId(pub(crate) u64);

impl ProjectileId {
    pub fn number(self) -> u64 {
        self.0
    }
}

/// The identity of one equipment instance throughout its lifetime in the space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemInstanceId(u64);

impl ItemInstanceId {
    pub fn new(number: u64) -> Self {
        Self(number)
    }

    pub fn number(self) -> u64 {
        self.0
    }
}

impl DropId {
    pub fn new(number: u64) -> Self {
        Self(number)
    }
    pub fn number(self) -> u64 {
        self.0
    }
}

impl MonsterId {
    pub fn new(number: u64) -> Self {
        Self(number)
    }

    pub fn number(self) -> u64 {
        self.0
    }
}
