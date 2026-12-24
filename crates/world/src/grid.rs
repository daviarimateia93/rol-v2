//! Where cells sit in a region (milestone 7, D1): a grid of square cells, each named by its
//! integer **cell coordinate**.
//!
//! - Cell `(i, k)` has its corner at `(i * size, k * size)` in x and z, so cell (0, 0)'s
//!   corner is the origin and a region centered on the origin has negative indices too.
//! - A point belongs to the cell whose **half-open** square `[corner, corner + size)`
//!   contains it: a point exactly on a border belongs to one cell only, the one on its +x
//!   (or +z) side, so every query has one answer. The index comes from `floor`, never from
//!   truncating towards zero (`-0.5 as i32` is 0, which would make cell 0 twice as wide).
//! - The region's own outer edges on the +x and +z sides are **closed**: the last row and
//!   column of samples there have ground, as a single heightmap's far edges do.

use std::fmt;

use glam::Vec2;

/// A cell's integer position in its region's grid (glossary: cell coordinate).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellCoord {
    /// Along +x.
    pub x: i32,
    /// Along +z.
    pub z: i32,
}

impl CellCoord {
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }
}

impl fmt::Display for CellCoord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}, {})", self.x, self.z)
    }
}

/// A rectangle of cells: `min` included, `max` excluded on both axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRect {
    pub min: CellCoord,
    pub max: CellCoord,
}

impl CellRect {
    /// `width` x `depth` cells from `min`.
    pub const fn new(min: CellCoord, width: u32, depth: u32) -> Self {
        Self {
            min,
            max: CellCoord::new(min.x + width as i32, min.z + depth as i32),
        }
    }

    pub fn contains(&self, cell: CellCoord) -> bool {
        (self.min.x..self.max.x).contains(&cell.x) && (self.min.z..self.max.z).contains(&cell.z)
    }

    /// Cells along x.
    pub fn width(&self) -> u32 {
        (self.max.x - self.min.x).max(0) as u32
    }

    /// Cells along z.
    pub fn depth(&self) -> u32 {
        (self.max.z - self.min.z).max(0) as u32
    }

    /// Every cell, row by row (along +x, then +z).
    pub fn cells(&self) -> impl Iterator<Item = CellCoord> + '_ {
        (self.min.z..self.max.z)
            .flat_map(move |z| (self.min.x..self.max.x).map(move |x| CellCoord::new(x, z)))
    }
}

/// The grid of a region: its cells' size and which cells exist.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegionGrid {
    /// The cells of the region.
    pub extent: CellRect,
    /// The side of a cell, in meters.
    pub cell_size: f32,
}

impl RegionGrid {
    /// World (x, z) of a cell's corner (its first sample).
    pub fn corner(&self, cell: CellCoord) -> Vec2 {
        Vec2::new(
            cell.x as f32 * self.cell_size,
            cell.z as f32 * self.cell_size,
        )
    }

    /// The index along one axis of the cell whose half-open span contains `position`.
    /// `floor` of the division, corrected by one when the division rounded across a
    /// border (the cell's span is checked with the same corners the cells use).
    fn index(&self, position: f32) -> i32 {
        let mut index = (position / self.cell_size).floor() as i32;
        if position < index as f32 * self.cell_size {
            index -= 1;
        } else if position >= (index + 1) as f32 * self.cell_size {
            index += 1;
        }
        index
    }

    /// The index along one axis, the region's far edge (`max`, excluded as a cell) being
    /// closed: a point exactly on it belongs to the last cell.
    fn index_closed(&self, position: f32, max: i32) -> i32 {
        let index = self.index(position);
        if index == max && position == max as f32 * self.cell_size {
            max - 1
        } else {
            index
        }
    }

    /// The cell a world point belongs to, or `None` outside the region (or not a finite
    /// point). Points outside the region's square are refused before any index is
    /// computed, so a huge position (a client's, a bad goal) never overflows one.
    pub fn cell_of(&self, x: f32, z: f32) -> Option<CellCoord> {
        let (low, high) = self.bounds();
        let inside = |v: f32, low: f32, high: f32| (low..=high).contains(&v);
        if !inside(x, low.x, high.x) || !inside(z, low.y, high.y) {
            return None;
        }
        let cell = CellCoord::new(
            self.index_closed(x, self.extent.max.x),
            self.index_closed(z, self.extent.max.z),
        );
        self.extent.contains(cell).then_some(cell)
    }

    /// The horizontal distance from `center` to the nearest point of a cell's square (0
    /// inside it).
    pub fn distance_to(&self, center: Vec2, cell: CellCoord) -> f32 {
        let low = self.corner(cell);
        let high = low + Vec2::splat(self.cell_size);
        center.clamp(low, high).distance(center)
    }

    /// The world (x, z) rectangle the region covers: (min corner, max corner).
    pub fn bounds(&self) -> (Vec2, Vec2) {
        (self.corner(self.extent.min), self.corner(self.extent.max))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> RegionGrid {
        RegionGrid {
            extent: CellRect::new(CellCoord::new(-4, -4), 8, 8),
            cell_size: 256.0,
        }
    }

    #[test]
    fn a_cell_covers_its_half_open_square() {
        let grid = grid();
        assert_eq!(grid.corner(CellCoord::new(0, 0)), Vec2::ZERO);
        assert_eq!(grid.corner(CellCoord::new(-1, 2)), Vec2::new(-256.0, 512.0));
        assert_eq!(grid.cell_of(0.0, 0.0), Some(CellCoord::new(0, 0)));
        assert_eq!(grid.cell_of(255.99, 13.0), Some(CellCoord::new(0, 0)));
        // a border belongs to the cell on its + side
        assert_eq!(grid.cell_of(256.0, 0.0), Some(CellCoord::new(1, 0)));
        assert_eq!(grid.cell_of(9.0, -256.0), Some(CellCoord::new(0, -1)));
        // floor, never truncation: just below 0 is cell -1
        assert_eq!(grid.cell_of(-0.5, 3.0), Some(CellCoord::new(-1, 0)));
        assert_eq!(grid.cell_of(-1e-6, -1e-6), Some(CellCoord::new(-1, -1)));
        assert_eq!(grid.cell_of(-256.0, 0.0), Some(CellCoord::new(-1, 0)));
    }

    #[test]
    fn the_regions_far_edges_are_closed_and_outside_is_nothing() {
        let grid = grid();
        assert_eq!(grid.bounds(), (Vec2::splat(-1024.0), Vec2::splat(1024.0)));
        assert_eq!(grid.cell_of(1024.0, 1024.0), Some(CellCoord::new(3, 3)));
        assert_eq!(grid.cell_of(1024.0, -1024.0), Some(CellCoord::new(3, -4)));
        for (x, z) in [
            (1024.01, 0.0),
            (0.0, 1024.01),
            (-1024.01, 0.0),
            (0.0, -1024.001),
            (f32::NAN, 0.0),
            (0.0, f32::INFINITY),
            // huge but finite: no index may overflow (review of PR #16)
            (1e12, 0.0),
            (-1e12, 0.0),
            (0.0, 1e30),
            (f32::MAX, f32::MIN),
        ] {
            assert_eq!(grid.cell_of(x, z), None, "({x}, {z})");
        }
    }

    #[test]
    fn the_distance_to_a_cell_is_to_its_nearest_point() {
        let grid = grid();
        let center = Vec2::new(9.0, 13.0);
        assert_eq!(grid.distance_to(center, CellCoord::new(0, 0)), 0.0);
        assert_eq!(grid.distance_to(center, CellCoord::new(-1, 0)), 9.0);
        assert_eq!(grid.distance_to(center, CellCoord::new(1, 0)), 247.0);
        let diagonal = grid.distance_to(center, CellCoord::new(-1, -1));
        assert_eq!(diagonal, Vec2::new(9.0, 13.0).length());
    }

    #[test]
    fn a_rect_lists_its_cells_row_by_row() {
        let rect = CellRect::new(CellCoord::new(-1, 0), 2, 2);
        let cells: Vec<_> = rect.cells().collect();
        assert_eq!(
            cells,
            [(-1, 0), (0, 0), (-1, 1), (0, 1)].map(|(x, z)| CellCoord::new(x, z))
        );
        assert_eq!((rect.width(), rect.depth()), (2, 2));
        assert!(!rect.contains(CellCoord::new(1, 0)));
        assert_eq!(CellCoord::new(-3, 2).to_string(), "(-3, 2)");
    }
}
