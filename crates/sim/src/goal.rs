//! What a move goal may be (milestone 14, D7 (b) with (i)): the rule the server checks before it
//! accepts a walk, and the client checks before it predicts one, so an honest client is refused
//! only where its ground differs from the server's.
//!
//! A goal must be a point with ground under it, no farther than [`MAX_GOAL_DISTANCE`] from where
//! the character stands. A goal on ground too steep is **accepted**: the walk goes as near as it
//! can and stops at the foot of the slope (docs/DESIGN.md, section 3), which says "I cannot climb
//! that" better than a click doing nothing.

use glam::Vec2;
use rol_world::Ground;

/// The farthest a move goal may be from where the character stands, in meters (D7 (i)): beyond
/// the farthest ground a client can have loaded (its ring loads cells whose nearest point is
/// within 500 m and keeps them to 600 m, so loaded ground reaches about 862 to 962 m), so no
/// honest click is ever refused for it. Its real worth is bounding what a walk may ask of the
/// server (milestone 15's pathfinding), not stopping cheats.
pub const MAX_GOAL_DISTANCE: f32 = 1000.0;

/// Why a move goal is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoalRefusal {
    /// Not a finite point.
    NotAPoint,
    /// There is no ground at the goal (outside the region, or a cell not loaded on a client).
    NoGround,
    /// Farther than [`MAX_GOAL_DISTANCE`] from where the character stands.
    TooFar,
}

/// Whether a character standing at `from` (x, z) may walk to `goal` (x, z) on `ground`. Compares
/// squared distances, so only `*`, `+` and `-` decide (the crate's floating-point practice).
pub fn check_goal(
    ground: &(impl Ground + ?Sized),
    from: Vec2,
    goal: Vec2,
) -> Result<(), GoalRefusal> {
    if !goal.is_finite() {
        return Err(GoalRefusal::NotAPoint);
    }
    if (goal - from).length_squared() > MAX_GOAL_DISTANCE * MAX_GOAL_DISTANCE {
        return Err(GoalRefusal::TooFar);
    }
    if ground.height(goal.x, goal.y).is_none() {
        return Err(GoalRefusal::NoGround);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_ground::{from_function, ramp};

    #[test]
    fn a_goal_needs_ground_and_must_be_near_enough() {
        let ground = from_function(65, Vec2::ZERO, |_, _| 0.0);
        let from = Vec2::new(10.0, 10.0);
        assert_eq!(check_goal(&ground, from, Vec2::new(40.0, 50.0)), Ok(()));
        assert_eq!(
            check_goal(&ground, from, Vec2::new(70.0, 10.0)),
            Err(GoalRefusal::NoGround)
        );
        assert_eq!(
            check_goal(&ground, from, Vec2::new(f32::NAN, 10.0)),
            Err(GoalRefusal::NotAPoint)
        );
        // the distance is checked before the ground: a far point needs no lookup
        let far = from + Vec2::new(MAX_GOAL_DISTANCE, 1.0);
        assert_eq!(check_goal(&ground, from, far), Err(GoalRefusal::TooFar));
        // exactly the limit is near enough (the ground decides then)
        let limit = from + Vec2::new(MAX_GOAL_DISTANCE, 0.0);
        assert_eq!(check_goal(&ground, from, limit), Err(GoalRefusal::NoGround));
    }

    /// Steep ground is a goal like any other: the walk stops at its foot (D7 (b)).
    #[test]
    fn a_goal_on_steep_ground_is_accepted() {
        let ground = ramp(1.5);
        assert_eq!(
            check_goal(&ground, Vec2::new(5.0, 5.0), Vec2::new(25.0, 5.0)),
            Ok(())
        );
    }
}
