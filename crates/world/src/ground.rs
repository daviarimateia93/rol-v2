//! The ground as the game asks about it: one [`Heightmap`], or the [`LoadedCells`] of a
//! region. The walking rule (`rol-sim`), the chase camera and the mouse ask the same
//! questions of either, so their tests on one heightmap keep working on a region.
//!
//! [`LoadedCells`]: crate::LoadedCells

use glam::{Vec2, Vec3};

use super::heightmap::Heightmap;
use super::raycast::RayHit;

/// The ground's height, slope and normal at any point, and a ray against it. `None` where
/// there is no ground: outside a heightmap, outside a region, or in a cell not loaded.
pub trait Ground {
    /// The height of the ground at world `(x, z)` (see [`Heightmap::height`]).
    fn height(&self, x: f32, z: f32) -> Option<f32>;
    /// The gradient of the drawn triangle there (see [`Heightmap::gradient`]).
    fn gradient(&self, x: f32, z: f32) -> Option<Vec2>;
    /// The normal as the GPU shows it (see [`Heightmap::normal`]).
    fn normal(&self, x: f32, z: f32) -> Option<Vec3>;
    /// The first point the ray meets the ground between `t_min` and `t_max` (see
    /// [`Heightmap::raycast`]).
    fn raycast(&self, origin: Vec3, direction: Vec3, t_min: f32, t_max: f32) -> Option<RayHit>;
    /// Calls `visit` with every heightmap of the ground whose square comes within `radius`
    /// of `center` (horizontally): for tools that walk the samples themselves.
    fn heightmaps_near(&self, center: Vec2, radius: f32, visit: &mut dyn FnMut(&Heightmap));
}

impl Ground for Heightmap {
    fn height(&self, x: f32, z: f32) -> Option<f32> {
        Heightmap::height(self, x, z)
    }

    fn gradient(&self, x: f32, z: f32) -> Option<Vec2> {
        Heightmap::gradient(self, x, z)
    }

    fn normal(&self, x: f32, z: f32) -> Option<Vec3> {
        Heightmap::normal(self, x, z)
    }

    fn raycast(&self, origin: Vec3, direction: Vec3, t_min: f32, t_max: f32) -> Option<RayHit> {
        Heightmap::raycast(self, origin, direction, t_min, t_max)
    }

    fn heightmaps_near(&self, center: Vec2, radius: f32, visit: &mut dyn FnMut(&Heightmap)) {
        let low = self.corner();
        let high = low + Vec2::splat(self.size());
        if center.clamp(low, high).distance(center) <= radius {
            visit(self);
        }
    }
}
