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
    fn told(&mut self, walk: Walk, jump: bool) {
        let segment = Segment { walk, jump };
        let at = self
            .segments
            .partition_point(|other| other.walk.start < walk.start);
        if self
            .segments
            .get(at)
            .is_some_and(|other| other.walk.start == walk.start)
        {
            self.segments[at] = segment;
        } else {
            self.segments.insert(at, segment);
        }
        if self.segments.len() > MAX_WALKS {
            self.segments.pop_front();
        }
        self.cursor = None;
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

    #[cfg(test)]
    pub fn get(&self, id: u64) -> Option<&Mirror> {
        self.mirrors.get(&id)
    }

    /// Every mirror, by id.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (u64, &Mirror)> {
        self.mirrors.iter().map(|(&id, mirror)| (id, mirror))
    }

    /// The time last drawn, in ticks.
    #[cfg(test)]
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

    /// A player went out of view: its mirror goes.
    pub fn disappeared(&mut self, id: u64) {
        self.mirrors.remove(&id);
    }

    /// A player's walk changed (D1 (b)). If it changes where the mirror is at the time drawn (a
    /// walk that arrived late), the difference fades instead of jumping (D4 (ii)).
    pub fn walked(&mut self, id: u64, walk: Walk) {
        let time = self.time;
        if let Some(mirror) = self.mirrors.get_mut(&id) {
            let before = horizontal(mirror.at(time)) + mirror.offset;
            mirror.told(walk, false);
            let after = horizontal(mirror.at(time));
            let correction = before - after;
            mirror.offset = if correction.length() > SNAP_DISTANCE {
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
            mirror.told(Walk::standing(Tick::new(tick + 1), position, speed), true);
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

/// The color of the area of interest's circle (`I`).
pub const AREA_OF_INTEREST_COLOR: Vec3 = Vec3::new(0.2, 0.8, 1.0);
/// The pieces the circle is drawn in, each following the ground.
const CIRCLE_PIECES: usize = 180;

/// Draws the area of interest (`I`, milestone 14, D2): a circle of `radius` around `center` lying
/// on the ground (lifted a little, in pieces that follow the heights), the edge where the other
/// players come into view. Where there is no ground the pieces lie at `fallback_height`.
pub fn draw_area_of_interest(
    lines: &mut crate::debug::DebugLines,
    ground: &(impl Ground + ?Sized),
    center: Vec2,
    radius: f32,
    fallback_height: f32,
) {
    const LIFT: f32 = 0.3;
    let point = |k: usize| {
        let angle = std::f32::consts::TAU * k as f32 / CIRCLE_PIECES as f32;
        let at = center + Vec2::new(angle.cos(), angle.sin()) * radius;
        let height = ground.height(at.x, at.y).unwrap_or(fallback_height);
        Vec3::new(at.x, height + LIFT, at.y)
    };
    for k in 0..CIRCLE_PIECES {
        lines.line(point(k), point(k + 1), AREA_OF_INTEREST_COLOR);
    }
}

#[cfg(test)]
mod tests;
