//! The last meaningful horizontal direction of a character.

use glam::{Vec2, Vec3};
use rol_sim::{Movement, Walk};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Facing(Vec2);

impl Default for Facing {
    fn default() -> Self {
        Self(Vec2::Y)
    }
}

impl Facing {
    pub fn direction(self) -> Vec2 {
        self.0
    }

    pub fn observe_walk(&mut self, walk: Walk, position: Vec3) {
        let from = horizontal(walk.from);
        if horizontal(position) != from
            && let Some(goal) = walk.move_goal
        {
            self.turn(goal - from);
        }
    }

    pub fn at_melee_range(&mut self, movement: Movement, target: Vec3, reach: f32) -> Option<Vec2> {
        let delta = horizontal(target) - horizontal(movement.position());
        if movement.is_walking() || delta.length_squared() > reach * reach {
            return None;
        }
        self.turn(delta)
    }

    fn turn(&mut self, delta: Vec2) -> Option<Vec2> {
        let next = delta.try_normalize()?;
        if self.0.abs_diff_eq(next, 0.0001) {
            return None;
        }
        self.0 = next;
        Some(next)
    }
}

fn horizontal(position: Vec3) -> Vec2 {
    Vec2::new(position.x, position.z)
}
