//! Walking on the ground (milestone 6): kinematic movement that follows the ground, no
//! physics. Each tick a character moves in a straight line, seen from above, towards its
//! `move_goal` at its speed, and its height is the ground's: no gravity, no falling, no
//! jumping (docs/PLAN.md, section 2: from BotW only the world, ROSE-style movement).
//!
//! It stops on ground steeper than [`WALKABLE_SLOPE`] and at the edge of the ground, at most
//! one tick's move before them (docs/DESIGN.md, section 4).

use glam::{Vec2, Vec3};
use rol_world::Heightmap;

use crate::tick::TICKS_PER_SECOND;

/// A player's walking speed, horizontal, in meters per second (docs/DESIGN.md, section 4;
/// provisional, revisited with the real character in milestone 15). The default a player's
/// [`Movement`] carries: monsters (milestone 14) and speed attributes (milestone 17) give
/// their own.
pub const PLAYER_SPEED: f32 = 5.0;

/// The steepest ground a character walks on, as rise over run: tan 45° (docs/DESIGN.md,
/// section 4). A tangent written as a literal, so no trigonometry decides whether a point
/// is walkable (see the crate's floating-point practice).
pub const WALKABLE_SLOPE: f32 = 1.0;

/// Whether ground with this gradient (dh/dx, dh/dz, `rol_world::Heightmap::gradient`) can be
/// walked on: its slope is at most [`WALKABLE_SLOPE`]. Compares the squared gradient with
/// the squared tangent, so only `*` and `+` decide. The rule milestone 14's A* grid marks
/// blocked squares with.
pub fn is_walkable(gradient: Vec2) -> bool {
    gradient.length_squared() <= WALKABLE_SLOPE * WALKABLE_SLOPE
}

/// Where a character stands on the ground, the point it walks to (its `move_goal`) and its
/// speed: the state the walking rule advances one tick at a time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Movement {
    /// On the ground: `y` is always the ground's height at `(x, z)`.
    position: Vec3,
    /// The point on the ground (x, z) it walks to, if it is walking.
    move_goal: Option<Vec2>,
    /// Meters per second, horizontally.
    speed: f32,
}

/// The ground at a point, as the walking rule sees it.
#[derive(Debug, Clone, Copy)]
struct Ground {
    height: f32,
    gradient: Vec2,
}

/// The ground at `(x, z)`, or `None` outside it. Every query the walking rule makes goes
/// through here, so milestone 7 swaps the single cell for a region-level query in one place.
fn ground_at(ground: &Heightmap, point: Vec2) -> Option<Ground> {
    Some(Ground {
        height: ground.height(point.x, point.y)?,
        gradient: ground.gradient(point.x, point.y)?,
    })
}

/// Whether a tick may end at `to`, starting at `from`. Walkable ground may always be
/// entered. Steep ground may not be entered from walkable ground: a cliff is a wall both
/// ways. A character already on steep ground (a spawn, a teleport, a knockback, an edited
/// terrain) may move only where it does not climb, so it can always get off but never
/// further up (milestone 6, D8 (c)).
fn may_enter(from: Ground, to: Ground) -> bool {
    if is_walkable(to.gradient) {
        true
    } else if is_walkable(from.gradient) {
        false
    } else {
        to.height <= from.height
    }
}

impl Movement {
    /// A character standing still on the ground at `(x, z)` with this speed, or `None` if
    /// the point is outside the ground.
    ///
    /// # Panics
    ///
    /// If `speed` is not a positive, finite number of meters per second (a programming
    /// error: speeds come from the game's constants). Once speeds come from data tables
    /// (milestone 17), a bad one is bad data and becomes a `Result` instead.
    pub fn standing(ground: &Heightmap, at: Vec2, speed: f32) -> Option<Self> {
        assert!(
            speed.is_finite() && speed > 0.0,
            "a speed must be a positive number of meters per second, got {speed}"
        );
        let here = ground_at(ground, at)?;
        Some(Self {
            position: Vec3::new(at.x, here.height, at.y),
            move_goal: None,
            speed,
        })
    }

    /// Where it stands, on the ground.
    pub fn position(&self) -> Vec3 {
        self.position
    }

    /// The point on the ground (x, z) it walks to, if it is walking.
    pub fn move_goal(&self) -> Option<Vec2> {
        self.move_goal
    }

    /// Meters per second, horizontally.
    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// Whether it has a `move_goal`.
    pub fn is_walking(&self) -> bool {
        self.move_goal.is_some()
    }

    /// Its position seen from above.
    fn here(&self) -> Vec2 {
        Vec2::new(self.position.x, self.position.z)
    }

    /// Told to walk to `goal` (x, z): the new goal replaces any previous one. A goal at its
    /// own position, or one that is not a finite point, is no movement: it stands still.
    pub fn walk_to(self, goal: Vec2) -> Self {
        let move_goal = (goal.is_finite() && goal != self.here()).then_some(goal);
        Self { move_goal, ..self }
    }

    /// The state one tick later. Without a goal nothing changes. Otherwise it moves in a
    /// straight line towards the goal, the same distance (speed times the tick) in every
    /// direction, and stops exactly on the goal when it is no further than one tick's move.
    /// A tick that would end outside the ground, or on ground it may not enter (see
    /// [`is_walkable`]), does not move it and clears its goal: it stops where it is.
    pub fn step(self, ground: &Heightmap) -> Self {
        let Some(goal) = self.move_goal else {
            return self;
        };
        let here = self.here();
        let to_goal = goal - here;
        let distance = to_goal.length();
        // speed / 20 instead of speed * 0.05: 0.05 is not exact in binary, 20 is
        let stride = self.speed / TICKS_PER_SECOND as f32;
        let (next, arrives) = if distance <= stride {
            (goal, true)
        } else {
            (here + to_goal / distance * stride, false)
        };
        let enters = match (ground_at(ground, here), ground_at(ground, next)) {
            (Some(from), Some(to)) => may_enter(from, to).then_some(to),
            _ => None,
        };
        match enters {
            Some(to) => Self {
                position: Vec3::new(next.x, to.height, next.y),
                move_goal: (!arrives).then_some(goal),
                ..self
            },
            None => self.stopped(),
        }
    }

    /// Standing where it is, without a goal.
    fn stopped(self) -> Self {
        Self {
            move_goal: None,
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_ground::{from_function, ramp};

    /// One tick's move at the player's speed: 5 m/s / 20 = 0.25 m, exact in binary.
    const STRIDE: f32 = 0.25;

    fn walk(mut movement: Movement, ground: &Heightmap, ticks: usize) -> (Movement, usize) {
        let mut taken = 0;
        while movement.is_walking() && taken < ticks {
            movement = movement.step(ground);
            taken += 1;
            let p = movement.position();
            assert_eq!(
                ground.height(p.x, p.z),
                Some(p.y),
                "after tick {taken} it must stand on the ground"
            );
        }
        (movement, taken)
    }

    /// A goal 10.1 m away (not a multiple of one tick's move, so rounding cannot add a
    /// tick) is reached in exactly ceil(10.1 / 0.25) = 41 ticks, on flat ground, on a tilted
    /// plane and diagonally, and the final position is the goal.
    #[test]
    fn walking_reaches_the_goal_in_the_expected_ticks_and_stops_on_it() {
        let flat = from_function(65, Vec2::new(-32.0, -32.0), |_, _| 2.0);
        let tilted = from_function(65, Vec2::new(-32.0, -32.0), |x, z| 0.3 * x - 0.2 * z);
        let expected = (10.1_f32 / STRIDE).ceil() as usize;
        assert_eq!(expected, 41);
        for ground in [&flat, &tilted] {
            for direction in [Vec2::X, Vec2::NEG_Y, Vec2::new(1.0, 1.0).normalize()] {
                let start = Vec2::new(-3.0, 4.0);
                let goal = start + direction * 10.1;
                let movement = Movement::standing(ground, start, PLAYER_SPEED)
                    .expect("on the ground")
                    .walk_to(goal);
                let (arrived, ticks) = walk(movement, ground, 100);
                assert_eq!(ticks, expected, "towards {direction}");
                assert_eq!(arrived.move_goal(), None);
                let p = arrived.position();
                assert_eq!(Vec2::new(p.x, p.z), goal, "towards {direction}");
            }
        }
    }

    #[test]
    fn a_new_goal_replaces_the_old_one() {
        let ground = from_function(65, Vec2::ZERO, |_, _| 0.0);
        let movement = Movement::standing(&ground, Vec2::new(10.0, 10.0), PLAYER_SPEED)
            .expect("on the ground")
            .walk_to(Vec2::new(40.0, 10.0));
        let (halfway, _) = walk(movement, &ground, 8);
        assert_eq!(halfway.position(), Vec3::new(12.0, 0.0, 10.0));
        let turned = halfway.walk_to(Vec2::new(12.0, 20.0));
        assert_eq!(turned.move_goal(), Some(Vec2::new(12.0, 20.0)));
        let (arrived, ticks) = walk(turned, &ground, 100);
        assert_eq!(ticks, 40);
        assert_eq!(arrived.position(), Vec3::new(12.0, 0.0, 20.0));
    }

    #[test]
    fn a_goal_at_its_own_position_or_no_goal_does_not_move_it() {
        let ground = from_function(9, Vec2::ZERO, |x, _| 0.5 * x);
        let standing =
            Movement::standing(&ground, Vec2::new(3.0, 3.0), PLAYER_SPEED).expect("on the ground");
        assert_eq!(standing.step(&ground), standing);
        let same = standing.walk_to(Vec2::new(3.0, 3.0));
        assert!(!same.is_walking());
        assert_eq!(same.step(&ground), standing);
        let nowhere = standing.walk_to(Vec2::new(f32::NAN, 3.0));
        assert!(!nowhere.is_walking());
        assert_eq!(Movement::standing(&ground, Vec2::new(9.0, 3.0), 1.0), None);
    }

    /// A ramp of 1.5 m per meter (56°, steeper than the limit) between x = 20 and 30: walking
    /// up from the flat ground stops on the last tick before its first steep triangle, with
    /// the goal cleared, and so does walking down from the plateau above.
    #[test]
    fn walking_stops_before_ground_steeper_than_the_limit_both_ways() {
        let ground = ramp(1.5);
        let up = Movement::standing(&ground, Vec2::new(10.0, 5.5), PLAYER_SPEED)
            .expect("on the ground")
            .walk_to(Vec2::new(35.0, 5.5));
        let (stopped, _) = walk(up, &ground, 1000);
        assert_eq!(stopped.move_goal(), None);
        assert_eq!(stopped.position(), Vec3::new(20.0 - STRIDE, 0.0, 5.5));

        let down = Movement::standing(&ground, Vec2::new(35.0, 5.5), PLAYER_SPEED)
            .expect("on the ground")
            .walk_to(Vec2::new(10.0, 5.5));
        let (stopped, _) = walk(down, &ground, 1000);
        assert_eq!(stopped.move_goal(), None);
        // x = 30 is the plateau's first sample, which the flat square (30, j) holds
        assert_eq!(stopped.position(), Vec3::new(30.0, 15.0, 5.5));
    }

    /// A ramp of exactly the limit (45°) and one just under it are climbed to the goal.
    #[test]
    fn ground_at_or_under_the_limit_is_climbed() {
        for slope in [WALKABLE_SLOPE, 0.99] {
            let ground = ramp(slope);
            let up = Movement::standing(&ground, Vec2::new(10.0, 5.5), PLAYER_SPEED)
                .expect("on the ground")
                .walk_to(Vec2::new(35.0, 5.5));
            let (arrived, _) = walk(up, &ground, 1000);
            assert_eq!(arrived.move_goal(), None, "slope {slope}");
            let p = arrived.position();
            assert_eq!((p.x, p.z), (35.0, 5.5), "slope {slope}");
        }
        assert!(is_walkable(Vec2::new(0.6, 0.8)));
        assert!(!is_walkable(Vec2::new(0.6, 0.81)));
    }

    /// The edge of the ground is the edge of the world: a goal outside stops the character
    /// on the last tick inside, with the goal cleared.
    #[test]
    fn walking_stops_at_the_edge_of_the_ground() {
        let ground = from_function(65, Vec2::ZERO, |_, _| 0.0);
        let towards_edge = Movement::standing(&ground, Vec2::new(60.0, 7.0), PLAYER_SPEED)
            .expect("on the ground")
            .walk_to(Vec2::new(70.0, 7.0));
        let (stopped, ticks) = walk(towards_edge, &ground, 1000);
        // 16 ticks reach x = 64, the far edge (inside); the 17th would leave
        assert_eq!(ticks, 17);
        assert_eq!(stopped.position(), Vec3::new(64.0, 0.0, 7.0));
        assert_eq!(stopped.move_goal(), None);
    }

    /// A character on a steep triangle (put there by something other than walking) walks
    /// off it downhill and along it level, but never higher on it (D8 (c)).
    #[test]
    fn a_character_on_steep_ground_gets_off_it_but_never_climbs_it() {
        let ground = ramp(1.5);
        let on_the_ramp =
            Movement::standing(&ground, Vec2::new(25.0, 5.5), PLAYER_SPEED).expect("on the ground");
        assert!(!is_walkable(ground.gradient(25.0, 5.5).expect("inside")));

        let (down, _) = walk(on_the_ramp.walk_to(Vec2::new(10.0, 5.5)), &ground, 1000);
        assert_eq!(down.position(), Vec3::new(10.0, 0.0, 5.5));

        let (along, _) = walk(on_the_ramp.walk_to(Vec2::new(25.0, 9.5)), &ground, 1000);
        assert_eq!(along.position(), Vec3::new(25.0, 7.5, 9.5));

        let up = on_the_ramp.walk_to(Vec2::new(35.0, 5.5)).step(&ground);
        assert_eq!(up.position(), on_the_ramp.position());
        assert_eq!(up.move_goal(), None);
    }

    /// The distance moved per tick is the speed times the tick in every direction (16 of
    /// them, diagonals included), within a few ulps: the normalized direction is rounded,
    /// so exact equality would test the rounding, not the rule. Starting at the origin keeps
    /// the positions' own rounding out of the measure.
    #[test]
    fn the_distance_per_tick_is_the_same_in_every_direction_at_each_speed() {
        let ground = from_function(65, Vec2::new(-32.0, -32.0), |_, _| 0.0);
        for (speed, stride) in [(PLAYER_SPEED, STRIDE), (2.0, 0.1), (7.0, 0.35)] {
            let start = Movement::standing(&ground, Vec2::ZERO, speed).expect("on the ground");
            for k in 0..16 {
                let angle = k as f32 * std::f32::consts::TAU / 16.0;
                let goal = Vec2::new(angle.cos(), angle.sin()) * 20.0;
                let moved = start.walk_to(goal).step(&ground).position();
                let distance = Vec2::new(moved.x, moved.z).length();
                assert!(
                    (distance - stride).abs() <= 4.0 * f32::EPSILON * stride,
                    "speed {speed}, direction {k}: moved {distance}, expected {stride}"
                );
            }
        }
    }
}
