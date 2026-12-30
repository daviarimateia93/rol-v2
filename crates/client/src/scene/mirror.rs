//! Mirrors (milestone 13): the client's visual copies of the server's players (glossary;
//! docs/CONVENTIONS.md, section 7.1, rule 6). Presentation only: a mirror never decides where a
//! player is, it shows where the server said it would be.
//!
//! **Walks followed** (milestone 14, D1 (b)): the server tells a player's walk once (from tick T,
//! from here to there at this speed) instead of its position every tick, and a mirror computes
//! the walk itself, tick by tick, with `rol-sim`'s arithmetic (`rol_sim::WalkCursor`): on one
//! platform exactly where the server walks it. Between two ticks it is drawn on the straight line
//! between them; its height is the ground's where the client has the ground.
//!
//! **Drawn in the past, from the client's clock** (D1 (ii)): a walk starting at tick T is sent
//! once the server has run T and arrives the one-way latency later, so mirrors are drawn at the
//! client's estimate of the server's tick minus a delay (`rol_sim::ServerClock::mirror_delay`)
//! where the walks have arrived. The time drawn is given from outside: a mirror has no clock. When
//! the server stalls, the mirrors keep following the walks they know.
//!
//! **Corrections are smoothed** (D4 (ii)): a walk that arrives late (a stop the mirror had
//! already walked past) moves where the walks put the mirror; the drawn capsule keeps the
//! difference as an offset that fades in about [`CORRECTION_TIME`], so it slides back instead of
//! jumping; one larger than [`SNAP_DISTANCE`] snaps. A **teleport** (milestone 13, D17) is a jump:
//! never drawn in between, never smoothed. A walk of a player never announced is ignored.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use glam::{Mat4, Vec2, Vec3};
use rol_sim::{TICK, Tick, Walk, WalkCursor};
use rol_world::Ground;

#[cfg(test)]
use super::character::AIM_HEIGHT;
use super::{CAPSULE_MESH, CHARACTER_MATERIAL, material_id};
use crate::render::MeshInstance;

/// A correction larger than this, in meters, snaps instead of sliding (D4 (ii)).
pub const SNAP_DISTANCE: f32 = 2.0;
/// The time constant of a correction's fading: after three of them (150 ms) 5% is left.
pub const CORRECTION_TIME: Duration = Duration::from_millis(50);
/// The most walks a mirror keeps.
const MAX_WALKS: usize = 16;

/// A walk the mirror follows, and whether it begins with a jump (a teleport).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Segment {
    walk: Walk,
    jump: bool,
}

impl Segment {
    /// The first tick the walk describes: it stands at its `from` the tick before its start.
    fn first_tick(&self) -> u64 {
        self.walk.start.number().saturating_sub(1)
    }
}

/// One player as the server described it: the walks it was told, oldest first, and where the
/// last frame drew it.
#[derive(Debug, Clone, PartialEq)]
pub struct Mirror {
    segments: VecDeque<Segment>,
    /// The walk under way at the time drawn, followed up to the tick drawn.
    cursor: Option<WalkCursor>,
    /// Where the walks put it at the time last drawn, before the correction.
    placed: Vec3,
    /// The correction still to fade (x, z).
    offset: Vec2,
    drawn: Vec3,
    facing: Vec2,
    turns: VecDeque<(u64, Vec2)>,
    discontinuity: u64,
    last_jump: Option<Tick>,
}

/// Fades `offset` over `elapsed`: what is left after it.
pub(super) fn fade(offset: Vec2, elapsed: Duration) -> Vec2 {
    let left = (-elapsed.as_secs_f32() / CORRECTION_TIME.as_secs_f32()).exp();
    let faded = offset * left;
    if faded.length_squared() < 1e-8 {
        Vec2::ZERO
    } else {
        faded
    }
}

impl Mirror {
    fn new(walk: Walk) -> Self {
        Self {
            segments: VecDeque::from([Segment { walk, jump: false }]),
            cursor: None,
            placed: walk.from,
            offset: Vec2::ZERO,
            drawn: walk.from,
            facing: Vec2::Y,
            turns: VecDeque::new(),
            discontinuity: 0,
            last_jump: None,
        }
    }

    /// The segment that describes `tick`: the newest that has begun by then, or the oldest.
    fn segment_at(&self, tick: u64) -> usize {
        self.segments
            .iter()
            .rposition(|segment| segment.first_tick() <= tick)
            .unwrap_or(0)
    }

    /// Where the walks put it at `tick` (x, z), following the walk under way with the cursor.
    fn horizontal_at(&mut self, segment: usize, tick: u64) -> Vec2 {
        let walk = self.segments[segment].walk;
        let cursor = match &mut self.cursor {
            Some(cursor) if cursor.walk() == walk && cursor.tick() <= tick => cursor,
            _ => self.cursor.insert(walk.follow()),
        };
        cursor.advance_to(tick);
        cursor.here()
    }

    /// Where the walks put it at `time` (in ticks): between the ticks around it, on the straight
    /// line of the walk, never across a jump. Its height is the walk's start's (the server's
    /// ground), for where the client has no ground.
    fn at(&mut self, time: f64) -> Vec3 {
        let time = time.max(0.0);
        let tick = time.floor() as u64;
        let fraction = (time - tick as f64) as f32;
        let (first, next) = (self.segment_at(tick), self.segment_at(tick + 1));
        let here = self.horizontal_at(first, tick);
        let there = if next == first {
            let mut ahead = self.cursor.expect("the cursor follows the walk under way");
            ahead.advance_to(tick + 1);
            ahead.here()
        } else if self.segments[next].jump {
            // never drawn between the two ends of a teleport
            here
        } else {
            self.segments[next].walk.horizontal_at(tick + 1)
        };
        let at = here.lerp(there, fraction);
        Vec3::new(at.x, self.segments[first].walk.from.y, at.y)
    }

    /// A walk told: it takes its place among the others by its start, replacing one of the same
    /// start (the newer word on the same tick).
    /// Returns whether the walk begins with a jump (a teleport's own walk).
    fn told(&mut self, walk: Walk, mut jump: bool) -> bool {
        // a walk from where a teleport put the player, starting no later than the teleport's
        // standing: the server applied a walk right after the teleport (in the same tick, or the
        // next). It is the teleport's own walk, so it takes its place and keeps its jump
        let teleport = self.segments.iter().position(|other| {
            other.jump
                && other.walk.start >= walk.start
                && horizontal(other.walk.from) == horizontal(walk.from)
        });
        if let (false, Some(index)) = (jump, teleport) {
            self.segments.remove(index);
            jump = true;
        }
        let at = self
            .segments
            .partition_point(|other| other.walk.start < walk.start);
        if self
            .segments
            .get(at)
            .is_some_and(|other| other.walk.start == walk.start)
        {
            jump |= self.segments[at].jump;
            self.segments[at] = Segment { walk, jump };
        } else {
            let segment = Segment { walk, jump };
            self.segments.insert(at, segment);
        }
        if self.segments.len() > MAX_WALKS {
            self.segments.pop_front();
        }
        self.cursor = None;
        jump
    }

    /// Where the walks put it now (x, z), at the time last drawn: the newest word, before the
    /// correction's fading.
    #[cfg(test)]
    pub fn placed(&self) -> Vec3 {
        self.placed
    }

    /// Where the last frame drew it, on the ground where the client has the ground.
    pub fn drawn(&self) -> Vec3 {
        self.drawn
    }

    pub fn discontinuity(&self) -> u64 {
        self.discontinuity
    }

    pub fn facing(&self) -> Vec2 {
        self.facing
    }

    fn turn(&mut self, tick: u64, facing: Vec2) {
        let Some(facing) = facing.try_normalize() else {
            return;
        };
        let at = self.turns.partition_point(|&(other, _)| other < tick);
        if self.turns.get(at).is_some_and(|&(other, _)| other == tick) {
            self.turns[at] = (tick, facing);
        } else {
            self.turns.insert(at, (tick, facing));
        }
    }

    fn face_through(&mut self, tick: u64) {
        while self.turns.front().is_some_and(|&(turn, _)| turn <= tick) {
            self.facing = self.turns.pop_front().expect("a due facing change").1;
        }
    }

    /// Its newest walk.
    pub fn walk(&self) -> Walk {
        self.segments
            .back()
            .expect("a mirror always has a walk")
            .walk
    }

    /// The point the chase camera aims at: its head.
    #[cfg(test)]
    pub fn aim_point(&self) -> Vec3 {
        self.drawn + Vec3::Y * AIM_HEIGHT
    }

    /// What the renderer draws: the capsule standing where it was placed.
    pub fn instance(&self) -> MeshInstance {
        MeshInstance {
            mesh: CAPSULE_MESH,
            model: Mat4::from_translation(self.drawn),
            material: material_id(CHARACTER_MATERIAL),
        }
    }

    /// Drops the walks no longer needed: those before the one under way at `tick`.
    fn forget_before(&mut self, tick: u64) {
        while self.segments.len() > 1 && self.segments[1].first_tick() <= tick {
            self.segments.pop_front();
        }
    }
}

/// Every player the client knows, the client's own included, and the time they were last drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Mirrors {
    own: u64,
    mirrors: BTreeMap<u64, Mirror>,
    /// The time last drawn, in ticks.
    time: f64,
}

fn horizontal(at: Vec3) -> Vec2 {
    Vec2::new(at.x, at.z)
}

impl Mirrors {
    /// The players of a welcome, each with its walk: `own` is the client's, `time` the time the
    /// mirrors will first be drawn at.
    pub fn welcome(own: u64, time: f64, players: impl IntoIterator<Item = (u64, Walk)>) -> Self {
        let mut mirrors = Self {
            own,
            mirrors: players
                .into_iter()
                .map(|(id, walk)| (id, Mirror::new(walk)))
                .collect(),
            time,
        };
        for mirror in mirrors.mirrors.values_mut() {
            mirror.placed = mirror.at(time);
            mirror.drawn = mirror.placed;
        }
        mirrors
    }

    /// The client's own player's mirror.
    pub fn own(&self) -> Option<&Mirror> {
        self.mirrors.get(&self.own)
    }

    /// The client's own player's id.
    pub fn own_id(&self) -> u64 {
        self.own
    }

    pub fn get(&self, id: u64) -> Option<&Mirror> {
        self.mirrors.get(&id)
    }

    /// Every mirror, by id.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (u64, &Mirror)> {
        self.mirrors.iter().map(|(&id, mirror)| (id, mirror))
    }

    /// The time last drawn, in ticks.
    pub fn time(&self) -> f64 {
        self.time
    }

    /// A player came into view, walking its walk.
    pub fn appeared(&mut self, id: u64, walk: Walk) {
        let mut mirror = Mirror::new(walk);
        mirror.placed = mirror.at(self.time);
        mirror.drawn = mirror.placed;
        self.mirrors.insert(id, mirror);
    }

    pub fn initial_facing(&mut self, id: u64, facing: Vec2) {
        if let Some(mirror) = self.mirrors.get_mut(&id)
            && let Some(facing) = facing.try_normalize()
        {
            mirror.facing = facing;
        }
    }

    pub fn turned(&mut self, id: u64, tick: u64, facing: Vec2) {
        if let Some(mirror) = self.mirrors.get_mut(&id) {
            mirror.turn(tick, facing);
        }
    }

    /// A hit on the predicted player can be drawn before the attacker's mirrored walk.
    pub fn face_through(&mut self, id: u64, tick: u64) {
        if let Some(mirror) = self.mirrors.get_mut(&id) {
            mirror.face_through(tick);
        }
    }

    /// A player went out of view: its mirror goes.
    pub fn disappeared(&mut self, id: u64) {
        self.mirrors.remove(&id);
    }

    /// A player's walk changed (D1 (b)). If it changes where the mirror is at the time drawn (a
    /// walk that arrived late), the difference fades instead of jumping (D4 (ii)).
    pub fn walked(&mut self, id: u64, walk: Walk) {
        let time = self.time;
        if let Some(mirror) = self.mirrors.get_mut(&id) {
            if let Some(goal) = walk.move_goal {
                mirror.turn(walk.start.number(), goal - horizontal(walk.from));
            }
            let before = horizontal(mirror.at(time)) + mirror.offset;
            let jump = mirror.told(walk, false);
            let after = horizontal(mirror.at(time));
            let correction = before - after;
            // a teleport's walk is never smoothed, as the teleport itself
            if !jump && correction.length() > SNAP_DISTANCE {
                mirror.discontinuity += 1;
            }
            mirror.offset = if jump || correction.length() > SNAP_DISTANCE {
                Vec2::ZERO
            } else {
                correction
            };
        }
    }

    /// A player was teleported (milestone 13, D17): it stands at `position` from `tick` on, never
    /// drawn in between nor smoothed.
    pub fn teleported(&mut self, id: u64, position: Vec3, tick: u64) {
        if let Some(mirror) = self.mirrors.get_mut(&id) {
            let speed = mirror.walk().speed;
            let _ = mirror.told(Walk::standing(Tick::new(tick + 1), position, speed), true);
            mirror.offset = Vec2::ZERO;
        }
    }

    /// Places every mirror for this frame at `time` (in ticks): where its walks put it, the
    /// height the ground's where the client has the ground, with what is left of its correction.
    pub fn place(&mut self, time: f64, ground: &(impl Ground + ?Sized)) {
        let elapsed = TICK.mul_f64((time - self.time).max(0.0));
        self.time = time;
        let tick = time.max(0.0).floor() as u64;
        for mirror in self.mirrors.values_mut() {
            mirror.face_through(tick);
            let segment = &mirror.segments[mirror.segment_at(tick)];
            if segment.jump && mirror.last_jump != Some(segment.walk.start) {
                mirror.last_jump = Some(segment.walk.start);
                mirror.discontinuity += 1;
            }
            let at = mirror.at(time);
            let height = |x: f32, z: f32| ground.height(x, z).unwrap_or(at.y);
            mirror.placed = Vec3::new(at.x, height(at.x, at.z), at.z);
            mirror.offset = fade(mirror.offset, elapsed);
            let drawn = horizontal(at) + mirror.offset;
            mirror.drawn = Vec3::new(drawn.x, height(drawn.x, drawn.y), drawn.y);
            mirror.forget_before(tick);
        }
    }

    /// Where the walks put player `id` at `time` (x, z), without drawing it.
    #[cfg(test)]
    pub fn horizontal_at(&self, id: u64, time: f64) -> Option<Vec2> {
        let mut mirror = self.mirrors.get(&id)?.clone();
        Some(horizontal(mirror.at(time)))
    }
}

#[cfg(test)]
mod tests;
