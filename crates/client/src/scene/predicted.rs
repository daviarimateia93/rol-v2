//! The own character online, predicted (milestone 14, D4): presentation on top of `rol-sim`'s
//! prediction core ([`rol_sim::Prediction`]), which the bots run too.
//!
//! A click moves it **at once**: the prediction steps the own `Movement` by the walking rule on
//! the client's loaded cells, ahead of the server by the client's lead (D3), and the capsule is
//! drawn between its last two predicted ticks, as the offline character is. When the server's
//! word disagrees (a command that arrived late, a goal refused where the ground differs), the
//! prediction takes the replayed state and the drawn capsule keeps the difference as an offset
//! that fades in about 150 ms (D4 (ii)); a correction larger than the snapping distance, or a
//! teleport, snaps. **Only the drawn position is smoothed**: the predicted state, the streaming's
//! center and the goal's check use the prediction itself; the chase camera follows the drawn
//! capsule. While the prediction is held at ground not loaded (D4 (α)), the capsule is drawn
//! where the own mirror follows the server's walk.

use glam::{Mat4, Vec2, Vec3};
use rol_sim::{Prediction, TICK, Walk};
use rol_world::Ground;

use super::character::AIM_HEIGHT;
use super::mirror::{SNAP_DISTANCE, fade};
use super::{CAPSULE_MESH, CHARACTER_MATERIAL, material_id};
use crate::render::MeshInstance;

/// The own character as the client predicts and draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct PredictedCharacter {
    prediction: Prediction,
    /// The correction still to fade (x, z).
    offset: Vec2,
    /// The time it was last drawn at, in ticks of the prediction.
    time: f64,
    drawn: Vec3,
    following: bool,
    discontinuity: u64,
}

fn horizontal(at: Vec3) -> Vec2 {
    Vec2::new(at.x, at.z)
}

impl PredictedCharacter {
    /// Predicted from the welcome's walk of the own character.
    pub fn new(walk: Walk) -> Self {
        let prediction = Prediction::new(walk);
        Self {
            time: prediction.tick() as f64,
            drawn: walk.from,
            prediction,
            offset: Vec2::ZERO,
            following: false,
            discontinuity: 0,
        }
    }

    /// Discard pre-death commands and smoothing when the server starts a new life.
    pub fn reset(&mut self, walk: Walk) {
        let discontinuity = self.discontinuity + 1;
        *self = Self::new(walk);
        self.discontinuity = discontinuity;
    }

    pub fn prediction(&self) -> &Prediction {
        &self.prediction
    }

    /// A click tagged for `tick` (the tick after the predicted one), applied when it is stepped.
    pub fn command(&mut self, tick: u64, goal: Vec2) {
        self.prediction.command(tick, goal);
    }

    /// Steps the prediction up to `tick` on the client's ground.
    pub fn advance_to(
        &mut self,
        tick: u64,
        ground: &(impl Ground + ?Sized),
        loaded: &impl Fn(Vec2) -> bool,
    ) {
        self.prediction.advance_to(tick, ground, loaded);
    }

    /// The server's word: the own character's walk.
    pub fn server_walk(&mut self, walk: Walk) {
        self.prediction.server_walk(walk);
    }

    /// The server answered the commands tagged up to `tagged`.
    pub fn acknowledged(&mut self, tagged: u64) {
        self.prediction.acknowledged(tagged);
    }

    /// The server teleported the own character: never predicted, never smoothed.
    pub fn teleported(&mut self, position: Vec3, tick: u64) {
        self.prediction.teleported(position, tick);
        self.discontinuity += 1;
        self.offset = Vec2::ZERO;
        self.drawn = position;
    }

    /// Where the prediction draws it at `time` (in ticks): between its last two predicted ticks.
    fn interpolated(&self, time: f64) -> Vec3 {
        let fraction = (time - self.prediction.tick() as f64).clamp(0.0, 1.0) as f32;
        let previous = self.prediction.previous().position();
        previous.lerp(self.prediction.movement().position(), fraction)
    }

    /// Reconciles with the server's word; a correction's difference fades from the drawn capsule
    /// instead of jumping, unless it is larger than the snapping distance. Returns whether the
    /// prediction was corrected.
    pub fn reconcile(
        &mut self,
        ground: &(impl Ground + ?Sized),
        loaded: &impl Fn(Vec2) -> bool,
    ) -> bool {
        let before = horizontal(self.interpolated(self.time)) + self.offset;
        let reconciled = self.prediction.reconcile(ground, loaded);
        if reconciled.corrected {
            let correction = before - horizontal(self.interpolated(self.time));
            self.offset = if correction.length() > SNAP_DISTANCE {
                self.discontinuity += 1;
                Vec2::ZERO
            } else {
                correction
            };
        }
        reconciled.corrected
    }

    /// Places it for this frame at `time` (in ticks of the prediction, the client's clock plus its
    /// lead): between its last two predicted ticks, with what is left of its correction, on the
    /// client's ground; or at `held_at` (the own mirror) while the prediction is held.
    pub fn place(
        &mut self,
        time: f64,
        ground: &(impl Ground + ?Sized),
        held_at: Option<Vec3>,
        following: bool,
    ) {
        let elapsed = TICK.mul_f64((time - self.time).max(0.0));
        self.time = time;
        self.offset = fade(self.offset, elapsed);
        if !following && let (true, Some(mirror)) = (self.prediction.held(), held_at) {
            self.following = false;
            self.drawn = mirror;
            return;
        }
        let predicted = self.interpolated(time);
        let at = if following {
            held_at.unwrap_or(predicted)
        } else {
            predicted
        };
        if self.following != following {
            let offset = horizontal(self.drawn - at);
            self.offset = if offset.length() <= SNAP_DISTANCE {
                offset
            } else {
                Vec2::ZERO
            };
            self.following = following;
        }
        let drawn = horizontal(at) + self.offset;
        let height = ground.height(drawn.x, drawn.y).unwrap_or(at.y);
        self.drawn = Vec3::new(drawn.x, height, drawn.y);
    }

    pub fn discontinuity(&self) -> u64 {
        self.discontinuity
    }

    /// The predicted position: the streaming's center and where a click is checked from.
    pub fn position(&self) -> Vec3 {
        self.prediction.movement().position()
    }

    /// Where the last frame drew it.
    pub fn drawn(&self) -> Vec3 {
        self.drawn
    }

    /// What is left of the last correction (x, z).
    #[cfg(test)]
    pub fn offset(&self) -> Vec2 {
        self.offset
    }

    /// The point the chase camera aims at: its head, as drawn.
    pub fn aim_point(&self) -> Vec3 {
        self.drawn + Vec3::Y * AIM_HEIGHT
    }

    /// What the renderer draws: the capsule where it was placed.
    pub fn instance(&self) -> MeshInstance {
        MeshInstance {
            mesh: CAPSULE_MESH,
            model: Mat4::from_translation(self.drawn),
            material: material_id(CHARACTER_MATERIAL),
        }
    }
}

#[cfg(test)]
mod tests {
    use rol_sim::{PLAYER_SPEED, Tick};
    use rol_world::Heightmap;

    use super::*;

    fn flat() -> Heightmap {
        Heightmap::flat(129, 1.0, Vec2::ZERO, 0.0).expect("valid")
    }

    fn everywhere(_: Vec2) -> bool {
        true
    }

    /// A correction is smoothed: the drawn capsule slides to where the server's word puts it over
    /// about 150 ms, never jumping; the prediction itself (the streaming's center) takes the
    /// corrected state at once; one beyond the snapping distance snaps (D4 (ii)).
    #[test]
    fn a_correction_is_smoothed_and_a_large_one_snaps() {
        let ground = flat();
        let walk = Walk::standing(Tick::new(11), Vec3::new(10.0, 0.0, 10.0), PLAYER_SPEED);
        let mut own = PredictedCharacter::new(walk);
        own.command(11, Vec2::new(30.0, 10.0));
        own.advance_to(20, &ground, &everywhere);
        own.place(20.0, &ground, None, false);
        // 10 strides by tick 20, drawn between ticks 19 and 20: at tick 20's start, 12.25
        assert_eq!(own.drawn(), Vec3::new(12.25, 0.0, 10.0));
        // the server applied it two ticks late: from 13 it walks, from where it stood
        own.server_walk(Walk {
            start: Tick::new(13),
            move_goal: Some(Vec2::new(30.0, 10.0)),
            ..walk
        });
        own.acknowledged(11);
        assert!(own.reconcile(&ground, &everywhere));
        assert_eq!(
            own.position(),
            Vec3::new(12.0, 0.0, 10.0),
            "corrected at once"
        );
        let mut previous = own.drawn().x;
        let mut time: f64 = 20.0;
        for frame in 1..=9 {
            time += 1.0 / 3.0;
            own.advance_to(time.floor() as u64, &ground, &everywhere);
            own.place(time, &ground, None, false);
            let x = own.drawn().x;
            assert!(
                x - previous < 0.25 / 3.0 + 1e-4,
                "frame {frame}: never a jump forward"
            );
            assert!(previous - x < 0.2, "frame {frame}: never a jump back");
            previous = x;
        }
        // 150 ms later 5% of the half meter is left
        assert!(
            own.offset().length() < 0.5 * 0.05 + 1e-3,
            "{}",
            own.offset()
        );
        // a large correction snaps: the server says it never moved
        own.server_walk(walk);
        own.reconcile(&ground, &everywhere);
        own.place(time + 1.0 / 3.0, &ground, None, false);
        assert_eq!(own.offset(), Vec2::ZERO);
        assert_eq!(own.drawn(), Vec3::new(10.0, 0.0, 10.0));
    }

    /// While the prediction is held at ground not loaded, the capsule is drawn where the own
    /// mirror follows the server's walk (D4 (α)).
    #[test]
    fn a_held_prediction_draws_the_servers_walk() {
        let ground = flat();
        let walk = Walk {
            move_goal: Some(Vec2::new(40.0, 10.0)),
            ..Walk::standing(Tick::new(5), Vec3::new(10.0, 0.0, 10.0), PLAYER_SPEED)
        };
        let mut own = PredictedCharacter::new(walk);
        own.advance_to(100, &ground, &|at: Vec2| at.x < 20.0);
        assert!(own.prediction().held());
        own.place(100.0, &ground, Some(Vec3::new(31.0, 0.0, 10.0)), false);
        assert_eq!(own.drawn(), Vec3::new(31.0, 0.0, 10.0));
        assert!(own.position().x < 20.0, "the prediction itself waits");
    }
}
