//! The space: the authoritative simulation of a map, owning every entity in it (glossary). The
//! top layer of the domain: it orchestrates every operation, records what happened as domain
//! events, and advances one tick at a time when told to (docs/CONVENTIONS.md, sections 5.5,
//! 5.6 and 5.8).
//!
//! Its loop, as `rol-infrastructure` drives it: between two ticks, the operations received
//! (entering, walking, teleporting, leaving) are applied **in arrival order**, each answered at
//! once with its result; then [`Space::step`] advances every player one tick; then the events
//! are taken ([`Space::take_events`]) and the players' positions read for the state.

use std::collections::BTreeMap;

use glam::{Vec2, Vec3};
use rol_sim::Tick;
use rol_world::Ground;

use crate::id::PlayerId;
use crate::name::PlayerName;
use crate::player::{Player, PlayerFactory, TeleportDenial};

/// A rectangle of the map seen from above: the region a space covers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub min: Vec2,
    pub max: Vec2,
}

impl Area {
    /// Whether `point` (x, z) is a finite point inside the area, its edges included.
    pub fn contains(&self, point: Vec2) -> bool {
        point.is_finite() && point.cmpge(self.min).all() && point.cmple(self.max).all()
    }
}

/// Something that happened in the space (glossary), recorded by its operations and taken by the
/// infrastructure after each tick, which decides who is told and how.
#[derive(Debug, Clone, PartialEq)]
pub enum DomainEvent {
    PlayerEntered {
        player: PlayerId,
        name: PlayerName,
        position: Vec3,
    },
    PlayerLeft {
        player: PlayerId,
    },
    /// A player was told to walk: the goal it now walks to (none if it was where it stands).
    MoveGoalSet {
        player: PlayerId,
        move_goal: Option<Vec2>,
    },
    /// A player was moved at once: a discontinuity from `tick`, the first tick that shows it.
    PlayerTeleported {
        player: PlayerId,
        position: Vec3,
        tick: Tick,
    },
}

/// Why a player could not enter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnterDenial {
    /// The name breaks the naming rule.
    InvalidName,
    /// The space holds as many players as it may.
    SpaceFull,
    /// Someone in the space has this name, letters compared regardless of case.
    NameTaken,
}

/// Why a walk was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalkToDenial {
    UnknownPlayer,
    /// The goal is outside the region, or not a point. (Whether it is walkable is not checked:
    /// the walking rule stops the player where it cannot go on; milestone 14 checks it first.)
    GoalOutsideRegion,
}

/// Why a player could not leave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaveDenial {
    UnknownPlayer,
}

/// A space that cannot be made: bad data, found when the server starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SpaceError {
    /// The spawn point is outside the region.
    SpawnOutsideRegion { spawn: Vec2 },
    /// There is no ground at the spawn point.
    NoGroundAtSpawn { spawn: Vec2 },
}

impl std::fmt::Display for SpaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SpawnOutsideRegion { spawn } => {
                write!(f, "the spawn point {spawn} is outside the region")
            }
            Self::NoGroundAtSpawn { spawn } => {
                write!(f, "there is no ground at the spawn point {spawn}")
            }
        }
    }
}

impl std::error::Error for SpaceError {}

/// The authoritative simulation of a map: its ground, its players by id and its tick.
#[derive(Debug)]
pub struct Space<G> {
    ground: G,
    region: Area,
    capacity: usize,
    factory: PlayerFactory,
    /// By id: a `BTreeMap`, so every walk over them has one order (docs/CONVENTIONS.md,
    /// section 6).
    players: BTreeMap<PlayerId, Player>,
    /// The next player's id: only goes up, never reused.
    next_id: u64,
    /// The last tick stepped; the state read now is this tick's.
    tick: Tick,
    events: Vec<DomainEvent>,
}

impl<G: Ground> Space<G> {
    /// A space over `ground`, covering `region`, holding at most `capacity` players, who enter
    /// as `factory` makes them; at tick 0, empty.
    pub fn new(
        ground: G,
        region: Area,
        capacity: usize,
        factory: PlayerFactory,
    ) -> Result<Self, SpaceError> {
        let spawn = factory.spawn();
        if !region.contains(spawn) {
            return Err(SpaceError::SpawnOutsideRegion { spawn });
        }
        if ground.height(spawn.x, spawn.y).is_none() {
            return Err(SpaceError::NoGroundAtSpawn { spawn });
        }
        Ok(Self {
            ground,
            region,
            capacity,
            factory,
            players: BTreeMap::new(),
            next_id: 1,
            tick: Tick::ZERO,
            events: Vec::new(),
        })
    }

    /// The last tick stepped.
    pub fn tick(&self) -> Tick {
        self.tick
    }

    /// The ground the space stands on.
    pub fn ground(&self) -> &G {
        &self.ground
    }

    /// The region the space covers.
    pub fn region(&self) -> Area {
        self.region
    }

    /// How many players it may hold.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// The players, by id.
    pub fn players(&self) -> impl ExactSizeIterator<Item = &Player> {
        self.players.values()
    }

    pub fn player(&self, id: PlayerId) -> Option<&Player> {
        self.players.get(&id)
    }

    /// The player with this name, letters compared regardless of case.
    pub fn player_named(&self, name: &str) -> Option<&Player> {
        self.players
            .values()
            .find(|player| player.name().is_same_name_as(name))
    }

    /// A player named `name` enters, standing at the spawn point, with a new id.
    pub fn enter(&mut self, name: &str) -> Result<PlayerId, EnterDenial> {
        let name = PlayerName::new(name).map_err(|_| EnterDenial::InvalidName)?;
        if self.players.len() >= self.capacity {
            return Err(EnterDenial::SpaceFull);
        }
        if self.player_named(name.as_str()).is_some() {
            return Err(EnterDenial::NameTaken);
        }
        let id = PlayerId::new(self.next_id);
        let player = self
            .factory
            .create(id, name.clone(), &self.ground)
            .expect("the space checked the ground at the spawn point when it was made");
        self.next_id += 1;
        self.events.push(DomainEvent::PlayerEntered {
            player: id,
            name,
            position: player.position(),
        });
        self.players.insert(id, player);
        Ok(id)
    }

    /// The player walks to `goal` (x, z) from the next tick.
    pub fn walk_to(&mut self, player: PlayerId, goal: Vec2) -> Result<(), WalkToDenial> {
        if !self.region.contains(goal) {
            return Err(WalkToDenial::GoalOutsideRegion);
        }
        let walker = self
            .players
            .get_mut(&player)
            .ok_or(WalkToDenial::UnknownPlayer)?;
        let move_goal = walker.walk_to(goal);
        self.events
            .push(DomainEvent::MoveGoalSet { player, move_goal });
        Ok(())
    }

    /// A game master's teleport (D9): the player stands at once on the walkable ground at `to`
    /// (x, z), standing still; the next tick is the first to show it.
    pub fn teleport(&mut self, player: PlayerId, to: Vec2) -> Result<(), TeleportDenial> {
        let target = self
            .players
            .get_mut(&player)
            .ok_or(TeleportDenial::UnknownPlayer)?;
        if !self.region.contains(to) {
            return Err(TeleportDenial::OutsideRegion);
        }
        let position = target.teleport(&self.ground, to)?;
        self.events.push(DomainEvent::PlayerTeleported {
            player,
            position,
            tick: self.tick.next(),
        });
        Ok(())
    }

    /// The player leaves the space.
    pub fn leave(&mut self, player: PlayerId) -> Result<(), LeaveDenial> {
        self.players
            .remove(&player)
            .ok_or(LeaveDenial::UnknownPlayer)?;
        self.events.push(DomainEvent::PlayerLeft { player });
        Ok(())
    }

    /// One tick: every player walks one step by the walking rule, in id order.
    pub fn step(&mut self) {
        for player in self.players.values_mut() {
            player.step(&self.ground);
        }
        self.tick = self.tick.next();
    }

    /// The events recorded since they were last taken, in the order they happened.
    pub fn take_events(&mut self) -> Vec<DomainEvent> {
        std::mem::take(&mut self.events)
    }
}

#[cfg(test)]
mod tests;
