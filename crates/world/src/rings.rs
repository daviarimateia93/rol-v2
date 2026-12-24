//! Streaming rings (milestone 7, D5; docs/PLAN.md, section 3: "only what is near is
//! loaded"): which cells to load and which to unload around a center.
//!
//! A cell is "within R" of the center when the nearest point of its square is. It is
//! loaded within the **load radius** and unloaded only beyond a larger **unload radius**:
//! the band between them is **hysteresis**, so walking back and forth over a border does
//! not load and unload the same cell every few seconds. Loads go nearest first; ties are
//! broken by the coordinates, so the order never depends on anything else.

use glam::Vec2;

use super::grid::{CellCoord, RegionGrid};

/// The cells within a distance of a center, loaded and kept as a unit of streaming
/// (glossary: ring).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ring {
    /// Cells within this many meters of the center are loaded.
    pub load_radius: f32,
    /// Loaded cells beyond this many meters are unloaded; at least the load radius.
    pub unload_radius: f32,
}

/// What a ring asks for, from what is present now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RingChanges {
    /// Cells to load, nearest first.
    pub load: Vec<CellCoord>,
    /// Cells to unload, farthest first.
    pub unload: Vec<CellCoord>,
}

/// The order cells are loaded in: by distance from the center, then by coordinates.
pub fn priority(grid: &RegionGrid, center: Vec2, a: CellCoord, b: CellCoord) -> std::cmp::Ordering {
    grid.distance_to(center, a)
        .total_cmp(&grid.distance_to(center, b))
        .then(a.cmp(&b))
}

impl Ring {
    /// The region's cells within the load radius of `center`, nearest first.
    pub fn wanted(&self, grid: &RegionGrid, center: Vec2) -> Vec<CellCoord> {
        let reach = |position: f32, extent_min: i32, extent_max: i32| {
            let low = ((position - self.load_radius) / grid.cell_size).floor() as i64;
            let high = ((position + self.load_radius) / grid.cell_size).floor() as i64;
            let clamp = |value: i64| value.clamp(i64::from(extent_min), i64::from(extent_max) - 1);
            (clamp(low) as i32)..=(clamp(high) as i32)
        };
        if !center.is_finite() || grid.extent.width() == 0 || grid.extent.depth() == 0 {
            return Vec::new();
        }
        let columns = reach(center.x, grid.extent.min.x, grid.extent.max.x);
        let rows = reach(center.y, grid.extent.min.z, grid.extent.max.z);
        let mut cells: Vec<CellCoord> = rows
            .flat_map(|z| columns.clone().map(move |x| CellCoord::new(x, z)))
            .filter(|&cell| grid.distance_to(center, cell) <= self.load_radius)
            .collect();
        cells.sort_by(|&a, &b| priority(grid, center, a, b));
        cells
    }

    /// What to load and unload around `center`, given the cells `present` now (loaded or
    /// on their way): the wanted cells not present, nearest first, and the present cells
    /// beyond the unload radius, farthest first.
    pub fn changes(
        &self,
        grid: &RegionGrid,
        center: Vec2,
        present: impl IntoIterator<Item = CellCoord>,
        is_present: impl Fn(CellCoord) -> bool,
    ) -> RingChanges {
        let load = self
            .wanted(grid, center)
            .into_iter()
            .filter(|&cell| !is_present(cell))
            .collect();
        let mut unload: Vec<CellCoord> = present
            .into_iter()
            .filter(|&cell| {
                // a NaN distance (a center that is not a point) keeps nothing either
                let kept = grid.distance_to(center, cell) <= self.unload_radius;
                !grid.extent.contains(cell) || !kept
            })
            .collect();
        unload.sort_by(|&a, &b| priority(grid, center, b, a));
        RingChanges { load, unload }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::grid::CellRect;

    /// The rings of D5.
    const RING: Ring = Ring {
        load_radius: 500.0,
        unload_radius: 600.0,
    };

    fn region(side: u32) -> RegionGrid {
        let half = side as i32 / 2;
        RegionGrid {
            extent: CellRect::new(CellCoord::new(-half, -half), side, side),
            cell_size: 256.0,
        }
    }

    fn changes(center: Vec2, present: &BTreeSet<CellCoord>) -> RingChanges {
        RING.changes(&region(32), center, present.iter().copied(), |cell| {
            present.contains(&cell)
        })
    }

    #[test]
    fn the_cells_within_the_load_radius_are_wanted_nearest_first() {
        let grid = region(32);
        let center = Vec2::new(9.0, 13.0);
        let wanted = RING.wanted(&grid, center);
        assert_eq!(wanted[0], CellCoord::new(0, 0));
        // then cell (-1, 0), 9 m away, before (0, -1), 13 m away
        assert_eq!(wanted[1..3], [CellCoord::new(-1, 0), CellCoord::new(0, -1)]);
        for pair in wanted.windows(2) {
            let (a, b) = (
                grid.distance_to(center, pair[0]),
                grid.distance_to(center, pair[1]),
            );
            assert!(a < b || (a == b && pair[0] < pair[1]), "{pair:?}");
        }
        assert!(
            wanted
                .iter()
                .all(|&cell| grid.distance_to(center, cell) <= 500.0)
        );
        // every cell within the radius, none missed
        let all: BTreeSet<_> = grid
            .extent
            .cells()
            .filter(|&cell| grid.distance_to(center, cell) <= 500.0)
            .collect();
        assert_eq!(wanted.iter().copied().collect::<BTreeSet<_>>(), all);
    }

    /// D5's counts: within 500 m from 16 to 23 cells, within 600 m from 25 to 32,
    /// depending on where the center is inside its cell.
    #[test]
    fn the_rings_hold_the_counts_of_d5() {
        let grid = region(32);
        let count = |radius: f32, center: Vec2| {
            Ring {
                load_radius: radius,
                unload_radius: radius,
            }
            .wanted(&grid, center)
            .len()
        };
        let (mut low, mut high) = ((usize::MAX, usize::MAX), (0, 0));
        for i in 0..=32 {
            for j in 0..=32 {
                let center = Vec2::new(i as f32 * 8.0, j as f32 * 8.0);
                let (load, unload) = (count(500.0, center), count(600.0, center));
                low = (low.0.min(load), low.1.min(unload));
                high = (high.0.max(load), high.1.max(unload));
            }
        }
        assert_eq!((low.0, high.0), (16, 23));
        assert_eq!((low.1, high.1), (25, 32));
    }

    #[test]
    fn cells_are_kept_until_beyond_the_unload_radius_farthest_first() {
        let grid = region(32);
        let center = Vec2::new(100.0, 100.0);
        let mut present: BTreeSet<CellCoord> = RING.wanted(&grid, center).into_iter().collect();
        assert!(changes(center, &present).load.is_empty());
        // 300 m further along +x: the cells now between 500 and 600 m stay, those beyond go
        let moved = center + Vec2::new(300.0, 0.0);
        let step = changes(moved, &present);
        assert!(!step.unload.is_empty());
        for &cell in &present {
            let distance = grid.distance_to(moved, cell);
            assert_eq!(step.unload.contains(&cell), distance > 600.0, "{cell}");
        }
        for pair in step.unload.windows(2) {
            assert!(grid.distance_to(moved, pair[0]) >= grid.distance_to(moved, pair[1]));
        }
        assert!(step.load.iter().all(|cell| !present.contains(cell)));
        // cells outside the region are never asked for, and are dropped if present
        let corner = Vec2::new(4000.0, 4000.0);
        let at_edge = changes(corner, &BTreeSet::new());
        assert!(at_edge.load.iter().all(|&cell| grid.extent.contains(cell)));
        assert!(!at_edge.load.is_empty());
        present.insert(CellCoord::new(99, 0));
        assert!(
            changes(center, &present)
                .unload
                .contains(&CellCoord::new(99, 0))
        );
    }

    /// Hysteresis: walking 10 m back and forth over a border unloads and reloads nothing.
    #[test]
    fn walking_back_and_forth_over_a_border_unloads_nothing() {
        let mut present: BTreeSet<CellCoord> = BTreeSet::new();
        let mut loads = 0;
        for step in 0..200 {
            let x = 256.0 + if step % 2 == 0 { -5.0 } else { 5.0 };
            let changes = changes(Vec2::new(x, 37.0), &present);
            if step > 0 {
                assert!(changes.unload.is_empty(), "step {step}: {changes:?}");
            }
            loads += changes.load.len();
            present.extend(changes.load);
        }
        // the cells of both sides were loaded once and stayed
        assert_eq!(loads, present.len());
    }
}
