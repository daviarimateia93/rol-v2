//! The ground as the game asks about it: one [`Heightmap`], or the [`LoadedCells`] of a
//! region. The walking rule (`rol-sim`), the chase camera and the mouse ask the same
//! questions of either, so their tests on one heightmap keep working on a region.
//!
//! [`LoadedCells`]: crate::LoadedCells

use glam::{DVec2, Vec2, Vec3};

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
    /// Visits the gradients of the triangles crossed by the horizontal segment, in order.
    /// Returns false on missing ground or when the visitor rejects a gradient.
    fn all_segment_gradients(
        &self,
        from: Vec2,
        to: Vec2,
        accepts: &mut dyn FnMut(Vec2) -> bool,
    ) -> bool;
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

    fn all_segment_gradients(
        &self,
        from: Vec2,
        to: Vec2,
        accepts: &mut dyn FnMut(Vec2) -> bool,
    ) -> bool {
        self.located_endpoints(from, to)
            && self.visit_segment_gradients(from.as_dvec2(), to.as_dvec2(), accepts)
    }

    fn heightmaps_near(&self, center: Vec2, radius: f32, visit: &mut dyn FnMut(&Heightmap)) {
        let low = self.corner();
        let high = low + Vec2::splat(self.size());
        if center.clamp(low, high).distance(center) <= radius {
            visit(self);
        }
    }
}

impl Heightmap {
    fn located_endpoints(&self, from: Vec2, to: Vec2) -> bool {
        let low = self.corner();
        let high = low + Vec2::splat(self.size());
        [from, to]
            .into_iter()
            .all(|point| point.cmpge(low).all() && point.cmple(high).all())
    }

    /// In sample coordinates, every triangle edge lies on an integer x, z or x - z line.
    pub(crate) fn visit_segment_gradients(
        &self,
        from: DVec2,
        to: DVec2,
        accepts: &mut dyn FnMut(Vec2) -> bool,
    ) -> bool {
        let last = f64::from(self.side() - 1);
        let grid = |point: DVec2| {
            let sample = (point - self.corner().as_dvec2()) / f64::from(self.spacing());
            // Region traversal has already selected this cell. Snap roundoff at its
            // reconstructed boundary to the edge of the cell's sample coordinates.
            sample.clamp(DVec2::ZERO, DVec2::splat(last))
        };
        let (from, to) = (grid(from), grid(to));
        let delta = to - from;
        all_grid_spans(
            [from.x, from.y, from.x - from.y],
            [delta.x, delta.y, delta.x - delta.y],
            |start, end| {
                let point = from + delta * ((start + end) * 0.5);
                let square = point.floor().min(DVec2::splat(last - 1.0));
                let offset = point - square;
                accepts(self.triangle_gradient(
                    square.x as u32,
                    square.y as u32,
                    offset.x >= offset.y,
                ))
            },
        )
    }
}

/// Visits the open spans between grid lines in order. A line hit at an endpoint creates no
/// span. Working in f64 keeps short spans near a corner distinct at region-scale coordinates.
pub(crate) fn all_grid_spans<const N: usize>(
    origin: [f64; N],
    delta: [f64; N],
    mut accepts: impl FnMut(f64, f64) -> bool,
) -> bool {
    let mut lines: [f64; N] = std::array::from_fn(|axis| {
        if delta[axis] > 0.0 {
            origin[axis].floor() + 1.0
        } else {
            origin[axis].ceil() - 1.0
        }
    });
    let mut start = 0.0;
    loop {
        let crossings: [f64; N] = std::array::from_fn(|axis| {
            if delta[axis] == 0.0 {
                f64::INFINITY
            } else {
                (lines[axis] - origin[axis]) / delta[axis]
            }
        });
        let end = crossings.into_iter().fold(1.0, f64::min);
        if end > start && !accepts(start, end) {
            return false;
        }
        if end == 1.0 {
            return true;
        }
        for (axis, line) in lines.iter_mut().enumerate() {
            if crossings[axis] == end {
                *line += delta[axis].signum();
            }
        }
        start = end;
    }
}
