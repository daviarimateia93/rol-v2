//! Walking on the ground (milestone 6): kinematic movement that follows the ground, no
//! physics. Each tick a character moves in a straight line, seen from above, towards its
//! `move_goal` at its speed, and its height is the ground's: no gravity, no falling, no
//! jumping (docs/PLAN.md, section 2: from BotW only the world, ROSE-style movement).
//!
//! It stops on ground steeper than [`WALKABLE_SLOPE`] and at the edge of the ground, at most
//! one tick's move before them (docs/DESIGN.md, section 3).

use glam::{Vec2, Vec3};
use rol_world::Ground;

use crate::tick::TICKS_PER_SECOND;

/// The offline character's horizontal speed in meters per second. Online actors use the
/// speed of their authoritative walk.
pub const PLAYER_SPEED: f32 = 5.0;

/// The steepest ground a character walks on, as rise over run: tan 45° (docs/DESIGN.md,
/// section 4). A tangent written as a literal, so no trigonometry decides whether a point
/// is walkable (see the crate's floating-point practice).
pub const WALKABLE_SLOPE: f32 = 1.0;

/// Whether ground with this gradient (dh/dx, dh/dz, `rol_world::Heightmap::gradient`) can be
/// walked on: its slope is at most [`WALKABLE_SLOPE`]. Compares the squared gradient with
/// the squared tangent, so only `*` and `+` decide. The rule milestone 15's A* grid marks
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

/// Why a character could not be placed on the ground.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandRefusal {
    InvalidSpeed,
    NoGround,
}

/// One tick's move seen from above, the walking rule's arithmetic without the ground: from
/// `here` towards `goal` at `speed` meters per second, a straight line of speed times the tick,
/// landing exactly on the goal when it is no further than that. Returns where the tick ends and
/// whether it arrives. [`Movement::step`] runs it and then asks the ground whether the tick may
/// end there; a mirror following a walk the server told (milestone 14, D1 (b)) runs it alone,
/// so on one platform it computes the same bits as the server.
pub fn stride_toward(here: Vec2, goal: Vec2, speed: f32) -> (Vec2, bool) {
    let to_goal = goal - here;
    let distance = to_goal.length();
    // speed / 20 instead of speed * 0.05: 0.05 is not exact in binary, 20 is
    let stride = speed / TICKS_PER_SECOND as f32;
    if distance <= stride {
        (goal, true)
    } else {
        (here + to_goal / distance * stride, false)
    }
}

/// Steep ground can only be traversed downhill or along its contour, and only until
/// the character first reaches walkable ground.
fn may_cross(ground: &(impl Ground + ?Sized), from: Vec2, to: Vec2) -> bool {
    let Some(start) = ground.gradient(from.x, from.y) else {
        return false;
    };
    let Some(end) = ground.gradient(to.x, to.y) else {
        return false;
    };
    let delta = (to - from).as_dvec2();
    let mut on_walkable = is_walkable(start);
    let mut accepts = |gradient: Vec2| {
        if is_walkable(gradient) {
            on_walkable = true;
            true
        } else {
            !on_walkable && gradient.as_dvec2().dot(delta) <= 0.0
        }
    };
    // The directional test applies to triangles traveled through. At an edge the
    // endpoint can belong to the next triangle, which the step has only touched.
    ground.all_segment_gradients(from, to, &mut accepts) && (is_walkable(end) || !on_walkable)
}

impl Movement {
    /// A character standing on the ground at `(x, z)` with a positive, finite speed.
    pub fn standing(
        ground: &(impl Ground + ?Sized),
        at: Vec2,
        speed: f32,
    ) -> Result<Self, StandRefusal> {
        if !speed.is_finite() || speed <= 0.0 {
            return Err(StandRefusal::InvalidSpeed);
        }
        let height = ground.height(at.x, at.y).ok_or(StandRefusal::NoGround)?;
        Ok(Self {
            position: Vec3::new(at.x, height, at.y),
            move_goal: None,
            speed,
        })
    }

    /// A character as the server describes it (milestone 14: a walk's start, which a client
    /// predicts or replays from): standing at `position`, walking to `move_goal` (none: standing)
    /// at `speed`. The server's word, so no check: the server is the authority.
    pub fn described(position: Vec3, move_goal: Option<Vec2>, speed: f32) -> Self {
        Self {
            position,
            move_goal,
            speed,
        }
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
    /// A tick that would end where there is no ground (outside it, or in a cell of a region
    /// that is not loaded), or on ground it may not enter (see [`is_walkable`]), does not
    /// move it and clears its goal: it stops where it is.
    pub fn step(self, ground: &(impl Ground + ?Sized)) -> Self {
        let Some(goal) = self.move_goal else {
            return self;
        };
        let here = self.here();
        let (next, arrives) = stride_toward(here, goal, self.speed);
        match ground.height(next.x, next.y) {
            Some(height) if may_cross(ground, here, next) => Self {
                position: Vec3::new(next.x, height, next.y),
                move_goal: (!arrives).then_some(goal),
                ..self
            },
            _ => self.stopped(),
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
    use rol_world::{CellCoord, Heightmap};

    use super::*;
    use crate::test_ground::{
        Hash, cut_into_cells, from_function, ramp, random_ground, steep_corner,
    };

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
        assert_eq!(
            Movement::standing(&ground, Vec2::new(9.0, 3.0), 1.0),
            Err(StandRefusal::NoGround)
        );
    }

    #[test]
    fn standing_refuses_an_invalid_speed_without_panicking() {
        let ground = from_function(9, Vec2::ZERO, |_, _| 0.0);
        for speed in [0.0, -1.0, f32::INFINITY, f32::NAN] {
            assert_eq!(
                Movement::standing(&ground, Vec2::new(3.0, 3.0), speed),
                Err(StandRefusal::InvalidSpeed)
            );
        }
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

    #[test]
    fn a_downhill_step_can_end_at_the_foot_of_an_uphill_triangle() {
        let valley = from_function(3, Vec2::ZERO, |x, _| 2.0 * (x - 1.0).abs());
        let feet = Vec2::new(0.8, 0.5);
        let foot = Vec2::new(1.0, 0.5);
        let standing = Movement::standing(&valley, feet, 4.8).unwrap();
        let at_foot = standing.walk_to(foot).step(&valley);
        assert_eq!(at_foot.position(), Vec3::new(1.0, 0.0, 0.5));
        assert_eq!(at_foot.walk_to(Vec2::new(1.2, 0.5)).step(&valley), at_foot);
    }

    #[test]
    fn a_step_cannot_cross_a_steep_corner_between_flat_endpoints() {
        let ground = steep_corner();
        let midpoint = Vec2::splat(1.95);
        let direction = Vec2::new(1.0, -1.0).normalize();
        for speed in [4.8, 5.2, 6.8, 7.6, 8.36] {
            for direction in [direction, -direction] {
                let start = midpoint - direction * (speed / 40.0);
                let goal = midpoint + direction * (speed / 40.0);
                let (next, _) = stride_toward(start, goal, speed);
                assert_eq!(ground.gradient(start.x, start.y), Some(Vec2::ZERO));
                assert_eq!(ground.gradient(next.x, next.y), Some(Vec2::ZERO));
                let standing = Movement::standing(&ground, start, speed).unwrap();
                assert_eq!(standing.walk_to(goal).step(&ground), standing);
            }
        }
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

    /// Milestone 7: a seeded walk crossing cell borders over a 2 x 2 region gives exactly
    /// the same states, tick by tick and bit for bit, as over one heightmap holding the same
    /// samples (cornered at (0, 0), where a cell's local coordinates are exact).
    #[test]
    fn walking_across_borders_gives_the_same_states_as_one_heightmap() {
        let uncut = random_ground(97, 31);
        let cells = cut_into_cells(&uncut, 48);
        let mut hash = Hash::new(5);
        let start = Vec2::new(47.5, 49.25);
        let (mut one, mut region) = (
            Movement::standing(&uncut, start, PLAYER_SPEED).expect("on the ground"),
            Movement::standing(&cells, start, PLAYER_SPEED).expect("on the ground"),
        );
        assert_eq!(one, region);
        let (mut crossings, mut ticks) = (0, 0);
        for _ in 0..60 {
            let goal = Vec2::new(hash.next_f32() * 96.0, hash.next_f32() * 96.0);
            one = one.walk_to(goal);
            region = region.walk_to(goal);
            while one.is_walking() && ticks < 20_000 {
                let before = one.position();
                one = one.step(&uncut);
                region = region.step(&cells);
                ticks += 1;
                let bits = |m: &Movement| m.position().to_array().map(f32::to_bits);
                assert_eq!(bits(&one), bits(&region), "tick {ticks}");
                assert_eq!(one.move_goal(), region.move_goal(), "tick {ticks}");
                let after = one.position();
                let side = |v: f32| v >= 48.0;
                if side(before.x) != side(after.x) || side(before.z) != side(after.z) {
                    crossings += 1;
                }
            }
        }
        assert!(crossings >= 10, "only {crossings} border crossings");
        assert!(region.is_walking() || ticks > 1000);
    }

    #[test]
    fn a_flat_border_at_zero_is_walkable_at_both_profile_speeds() {
        use rol_world::{CellRect, LoadedCells, RegionGrid};

        let grid = RegionGrid {
            extent: CellRect::new(CellCoord::new(-1, 0), 2, 1),
            cell_size: 8.0,
        };
        let mut cells = LoadedCells::new(grid);
        for cell in grid.extent.cells() {
            cells
                .insert(cell, from_function(9, grid.corner(cell), |_, _| 0.0))
                .unwrap();
        }
        for (x, speed) in [(-0.124482796, 4.8), (-0.10943885, 5.2)] {
            let start = Vec2::new(x, 1.0);
            let goal = Vec2::new(2.0, 1.0);
            let (next, _) = stride_toward(start, goal, speed);
            let walking = Movement::standing(&cells, start, speed)
                .unwrap()
                .walk_to(goal);
            assert_eq!(
                walking.step(&cells).position(),
                Vec3::new(next.x, 0.0, next.y)
            );
        }
    }

    /// A tick that would end in a cell that is not loaded does not move the character and
    /// clears its goal, as at the edge of the ground.
    #[test]
    fn a_walk_into_a_cell_not_loaded_stops_with_its_goal_cleared() {
        let uncut = from_function(65, Vec2::ZERO, |_, _| 0.0);
        let mut cells = cut_into_cells(&uncut, 32);
        cells.remove(CellCoord::new(1, 0));
        let walking = Movement::standing(&cells, Vec2::new(20.0, 7.0), PLAYER_SPEED)
            .expect("on the ground")
            .walk_to(Vec2::new(50.0, 7.0));
        let mut movement = walking;
        let mut ticks = 0;
        while movement.is_walking() {
            movement = movement.step(&cells);
            ticks += 1;
        }
        // 48 ticks of 0.25 m reach x = 32, the last point of cell (0, 0) before the border
        // (on the border itself the point belongs to cell (1, 0), not loaded)
        assert_eq!(movement.move_goal(), None);
        assert!(movement.position().x < 32.0, "{}", movement.position());
        assert!(
            movement.position().x >= 32.0 - 0.25,
            "{}",
            movement.position()
        );
        assert!(ticks < 60);
    }
}
