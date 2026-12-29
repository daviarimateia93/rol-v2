//! The region a space covers, a value type (milestone 14: moved down from the space, layer 4, so
//! the rule contexts below the aggregates can use it; milestone 13's review). Lowest layer.

use glam::Vec2;

/// A rectangle of the map seen from above: the region a space covers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub min: Vec2,
    pub max: Vec2,
}

impl Area {
    /// Whether `point` (x, z) is a finite point inside the area, its edges included.
    pub fn contains(&self, point: Vec2) -> bool {
        point.is_finite() && point.cmpge(self.min).all() && point.cmple(self.max).all()
    }
}
