//! Mirrors (milestone 13): the client's visual copies of the server's players (glossary;
//! docs/CONVENTIONS.md, section 7.1, rule 6). Presentation only: a mirror never decides where a
//! player is, it shows where the server said it was.
//!
//! **Snapshot interpolation** (D7 (a), (i)): the server sends every player's position after
//! each tick, 20 times a second. Drawing the newest would make a capsule jump 25 cm three times
//! a second and stall whenever a state arrives late; instead mirrors are drawn **in the past**,
//! a fixed [`INTERPOLATION_DELAY`] of 2 ticks (100 ms) behind the newest state, between the two
//! states around that time. A state arriving a little late is then still in time.
//!
//! **The playback clock** (D7 (1)): the time drawn, in ticks, advances with the client's own
//! fixed step. If it drifts out of a window of [`SNAP_WINDOW`] around "newest minus the delay"
//! (states stopped coming and resumed, or the client's clock runs a little fast or slow), it
//! snaps back to it, so the delay never grows or shrinks for good.
//!
//! A **teleport** (D17) is a discontinuity: the mirror drops the states before it and starts
//! again there, so it never flies across the map. State about a player never announced is
//! ignored (D7): it cannot happen over TCP, but will over a channel that may reorder.

use std::collections::{BTreeMap, VecDeque};

use glam::{Mat4, Vec2, Vec3};
use rol_world::Ground;

use super::character::AIM_HEIGHT;
use super::{CAPSULE_MESH, CHARACTER_MATERIAL, material_id};
use crate::render::MeshInstance;

/// How far behind the newest state mirrors are drawn, in ticks: 100 ms.
pub const INTERPOLATION_DELAY: f64 = 2.0;
/// How far, in ticks, the playback may drift from where it should be before it snaps back.
pub const SNAP_WINDOW: f64 = 1.0;
/// The most states a mirror keeps.
const MAX_STATES: usize = 32;

/// One player as the server last described it: its states, oldest first, and where the last
/// frame drew it.
#[derive(Debug, Clone, PartialEq)]
pub struct Mirror {
    states: VecDeque<(u64, Vec3)>,
    drawn: Vec3,
}

impl Mirror {
    fn new(tick: u64, position: Vec3) -> Self {
        Self {
            states: VecDeque::from([(tick, position)]),
            drawn: position,
        }
    }

    /// A state; an older or repeated tick is ignored.
    fn push(&mut self, tick: u64, position: Vec3) {
        if self.states.back().is_some_and(|&(last, _)| tick <= last) {
            return;
        }
        if self.states.len() == MAX_STATES {
            self.states.pop_front();
        }
        self.states.push_back((tick, position));
    }

    /// A teleport: the states before `tick` are dropped, so nothing is interpolated across it.
    fn teleport(&mut self, tick: u64, position: Vec3) {
        self.states.retain(|&(state, _)| state > tick);
        self.states.push_front((tick, position));
    }

    /// The position at `time` (in ticks): between the two states around it, the oldest before
    /// them and the newest after them (a mirror holds still when states stop, never guesses).
    fn at(&self, time: f64) -> Vec3 {
        let after = self
            .states
            .partition_point(|&(tick, _)| (tick as f64) <= time);
        match (
            after.checked_sub(1).map(|index| self.states[index]),
            self.states.get(after),
        ) {
            (Some((t0, p0)), Some(&(t1, p1))) => {
                let fraction = ((time - t0 as f64) / (t1 - t0) as f64) as f32;
                p0 + (p1 - p0) * fraction
            }
            (Some((_, position)), None) | (None, Some(&(_, position))) => position,
            (None, None) => self.drawn,
        }
    }

    /// The newest state's position: where the server has the player now.
    pub fn newest(&self) -> Vec3 {
        self.states
            .back()
            .map_or(self.drawn, |&(_, position)| position)
    }

    /// Where the last frame drew it, on the ground where the client has the ground.
    pub fn drawn(&self) -> Vec3 {
        self.drawn
    }

    /// The point the chase camera aims at: its head.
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
}

/// Every player the client knows, the client's own included, and the playback clock.
#[derive(Debug, Clone, PartialEq)]
pub struct Mirrors {
    own: u64,
    mirrors: BTreeMap<u64, Mirror>,
    /// The time drawn, in ticks (fractions of a tick come from the fixed step's alpha).
    playback: f64,
    /// The newest state's tick.
    newest: u64,
}

impl Mirrors {
    /// The players of a welcome: `own` is the client's, `tick` the server's.
    pub fn welcome(own: u64, tick: u64, players: impl IntoIterator<Item = (u64, Vec3)>) -> Self {
        Self {
            own,
            mirrors: players
                .into_iter()
                .map(|(id, position)| (id, Mirror::new(tick, position)))
                .collect(),
            playback: tick as f64 - INTERPOLATION_DELAY,
            newest: tick,
        }
    }

    /// The client's own player's mirror.
    pub fn own(&self) -> Option<&Mirror> {
        self.mirrors.get(&self.own)
    }

    #[cfg(test)]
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

    /// The newest state's tick.
    pub fn newest_tick(&self) -> u64 {
        self.newest
    }

    /// The time drawn, in ticks, before the frame's fraction.
    #[cfg(test)]
    pub fn playback(&self) -> f64 {
        self.playback
    }

    /// A player entered: its mirror appears where it stands.
    pub fn entered(&mut self, id: u64, position: Vec3) {
        self.mirrors.insert(id, Mirror::new(self.newest, position));
    }

    /// A player left: its mirror goes.
    pub fn left(&mut self, id: u64) {
        self.mirrors.remove(&id);
    }

    /// A player was teleported (D17).
    pub fn teleported(&mut self, id: u64, position: Vec3, tick: u64) {
        if let Some(mirror) = self.mirrors.get_mut(&id) {
            mirror.teleport(tick, position);
        }
    }

    /// A state: every known player's position at `tick`; unknown ids are ignored.
    pub fn state(&mut self, tick: u64, players: impl IntoIterator<Item = (u64, Vec3)>) {
        self.newest = self.newest.max(tick);
        for (id, position) in players {
            if let Some(mirror) = self.mirrors.get_mut(&id) {
                mirror.push(tick, position);
            }
        }
    }

    /// The fixed step ran `ticks` ticks: the playback advances, and snaps back to "newest minus
    /// the delay" when it has drifted out of the window around it.
    pub fn advance(&mut self, ticks: u32) {
        self.playback += f64::from(ticks);
        let target = self.newest as f64 - INTERPOLATION_DELAY;
        if (self.playback - target).abs() > SNAP_WINDOW {
            log::debug!(
                "the playback drifted to tick {:.2}, {:.2} from tick {target}: snapped back",
                self.playback,
                self.playback - target
            );
            self.playback = target;
        }
    }

    /// Places every mirror for this frame, `alpha` (0 to 1) of a tick past the playback: x and
    /// z interpolated, the height the ground's where the client has the ground, the server's
    /// elsewhere.
    pub fn place(&mut self, alpha: f32, ground: &(impl Ground + ?Sized)) {
        let time = self.playback + f64::from(alpha.clamp(0.0, 1.0));
        for mirror in self.mirrors.values_mut() {
            let at = mirror.at(time);
            let height = ground.height(at.x, at.z).unwrap_or(at.y);
            mirror.drawn = Vec3::new(at.x, height, at.z);
            // states before the one just before the time drawn are no longer needed
            while mirror.states.len() > 2
                && mirror
                    .states
                    .get(1)
                    .is_some_and(|&(tick, _)| (tick as f64) <= time)
            {
                mirror.states.pop_front();
            }
        }
    }

    /// Where the server has the client's own player now (x, z): the streaming's center.
    pub fn own_newest(&self) -> Option<Vec2> {
        self.own().map(|mirror| {
            let position = mirror.newest();
            Vec2::new(position.x, position.z)
        })
    }
}

#[cfg(test)]
mod tests;
