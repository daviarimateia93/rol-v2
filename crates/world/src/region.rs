//! The cells of a region loaded now, and the ground queries over all of them (milestone 7,
//! scope item 3; glossary: loaded cells). Not the glossary's `Region`, which is the whole
//! map a space simulates: this holds only the cells in memory now.
//!
//! - A query finds the point's cell by the grid's half-open rule (`RegionGrid::cell_of`),
//!   then asks that cell's heightmap. On a border both cells give the same height (their
//!   edge samples are the same); the gradient there is the one of the cell the rule picks,
//!   so every query has one answer, as inside a cell.
//! - A point in a cell that is not loaded, or outside the region, has **no ground**
//!   (`None`), as outside a heightmap.
//! - **The raycast walks the cells in order along the ray** (the same DDA as inside a cell,
//!   with cells for squares) and drives each cell's raycast over its piece of the ray,
//!   carrying the "height above the ground" from one cell to the next: a ray touching the
//!   ground exactly on a border cannot slip between two cells. Cells not loaded are passed
//!   over.

use std::collections::BTreeMap;
use std::fmt;

use glam::{Vec2, Vec3};

use super::grid::{CellCoord, RegionGrid};
use super::ground::{Ground, all_grid_spans};
use super::heightmap::Heightmap;
use super::raycast::RayHit;

/// Where a point falls in a region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellLookup {
    /// Outside the region: there is never ground there.
    Outside,
    /// In a cell that is not loaded now.
    NotLoaded(CellCoord),
    Loaded(CellCoord),
}

/// Why a heightmap cannot be one of the loaded cells.
#[derive(Debug, Clone, PartialEq)]
pub enum InsertError {
    OutsideRegion(CellCoord),
    /// Its corner or size is not the cell's.
    Misplaced {
        cell: CellCoord,
        expected: (Vec2, f32),
        found: (Vec2, f32),
    },
}

impl fmt::Display for InsertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutsideRegion(cell) => write!(f, "cell {cell} is outside the region"),
            Self::Misplaced {
                cell,
                expected,
                found,
            } => write!(
                f,
                "cell {cell} has its corner at {} and a size of {} m, the heightmap given has \
                 {} and {} m",
                expected.0, expected.1, found.0, found.1
            ),
        }
    }
}

impl std::error::Error for InsertError {}

/// The cells of a region in memory now, which answer the ground queries (glossary: loaded
/// cells).
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedCells {
    grid: RegionGrid,
    /// By coordinate, in a sorted map: iterating them never depends on insertion order.
    cells: BTreeMap<CellCoord, Heightmap>,
}

impl LoadedCells {
    /// No cell loaded yet.
    pub fn new(grid: RegionGrid) -> Self {
        Self {
            grid,
            cells: BTreeMap::new(),
        }
    }

    pub fn grid(&self) -> &RegionGrid {
        &self.grid
    }

    /// Loads a cell's heightmap, replacing any already there. Its corner and size must be
    /// the cell's.
    pub fn insert(&mut self, cell: CellCoord, heightmap: Heightmap) -> Result<(), InsertError> {
        if !self.grid.extent.contains(cell) {
            return Err(InsertError::OutsideRegion(cell));
        }
        let expected = (self.grid.corner(cell), self.grid.cell_size);
        let found = (heightmap.corner(), heightmap.size());
        if expected != found {
            return Err(InsertError::Misplaced {
                cell,
                expected,
                found,
            });
        }
        self.cells.insert(cell, heightmap);
        Ok(())
    }

    /// Unloads a cell, giving its heightmap back.
    pub fn remove(&mut self, cell: CellCoord) -> Option<Heightmap> {
        self.cells.remove(&cell)
    }

    pub fn get(&self, cell: CellCoord) -> Option<&Heightmap> {
        self.cells.get(&cell)
    }

    pub fn contains(&self, cell: CellCoord) -> bool {
        self.cells.contains_key(&cell)
    }

    /// The loaded cells, by coordinate.
    pub fn cells(&self) -> impl Iterator<Item = (CellCoord, &Heightmap)> {
        self.cells.iter().map(|(&cell, map)| (cell, map))
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Where world `(x, z)` falls: outside the region, in a cell not loaded, or in a loaded
    /// one.
    pub fn locate(&self, x: f32, z: f32) -> CellLookup {
        match self.grid.cell_of(x, z) {
            None => CellLookup::Outside,
            Some(cell) if self.cells.contains_key(&cell) => CellLookup::Loaded(cell),
            Some(cell) => CellLookup::NotLoaded(cell),
        }
    }

    /// The loaded heightmap a point belongs to.
    fn at(&self, x: f32, z: f32) -> Option<&Heightmap> {
        self.cells.get(&self.grid.cell_of(x, z)?)
    }

    pub fn height(&self, x: f32, z: f32) -> Option<f32> {
        self.at(x, z)?.height(x, z)
    }

    pub fn gradient(&self, x: f32, z: f32) -> Option<Vec2> {
        self.at(x, z)?.gradient(x, z)
    }

    pub fn flat_normal(&self, x: f32, z: f32) -> Option<Vec3> {
        self.at(x, z)?.flat_normal(x, z)
    }

    pub fn normal(&self, x: f32, z: f32) -> Option<Vec3> {
        self.at(x, z)?.normal(x, z)
    }

    /// The first point where the ray meets the loaded ground between `t_min` and `t_max`
    /// (see the module's documentation and `Heightmap::raycast`).
    pub fn raycast(&self, origin: Vec3, direction: Vec3, t_min: f32, t_max: f32) -> Option<RayHit> {
        let direction = direction.try_normalize()?;
        if !origin.is_finite() || t_min.is_nan() || t_max.is_nan() || t_min > t_max {
            return None;
        }
        let (low, high) = self.grid.bounds();
        // clip to the region's square in x and z
        let (mut start, mut end) = (t_min, t_max);
        for (o, d, low, high) in [
            (origin.x, direction.x, low.x, high.x),
            (origin.z, direction.z, low.y, high.y),
        ] {
            if d == 0.0 {
                if o < low || o > high {
                    return None;
                }
                continue;
            }
            let (a, b) = ((low - o) / d, (high - o) / d);
            start = start.max(a.min(b));
            end = end.min(a.max(b));
        }
        if start > end || !start.is_finite() {
            return None;
        }
        let size = self.grid.cell_size;
        let extent = self.grid.extent;
        let entry = origin + direction * start;
        let first = |position: f32, d: f32, min: i32, max: i32| {
            let cells = position / size;
            let floor = cells.floor();
            let mut index = floor as i64;
            if d < 0.0 && cells == floor {
                index -= 1;
            }
            index.clamp(i64::from(min), i64::from(max) - 1) as i32
        };
        let mut x = first(entry.x, direction.x, extent.min.x, extent.max.x);
        let mut z = first(entry.z, direction.z, extent.min.z, extent.max.z);
        let leave = |o: f32, d: f32, index: i32| {
            if d > 0.0 {
                ((index + 1) as f32 * size - o) / d
            } else if d < 0.0 {
                (index as f32 * size - o) / d
            } else {
                f32::INFINITY
            }
        };

        let mut t = start;
        let mut previous = None;
        loop {
            let (leave_x, leave_z) = (
                leave(origin.x, direction.x, x),
                leave(origin.z, direction.z, z),
            );
            let piece_end = leave_x.min(leave_z).min(end).max(t);
            match self.cells.get(&CellCoord::new(x, z)) {
                Some(map) => {
                    if let Some(hit) =
                        map.raycast_piece(origin, direction, t, piece_end, &mut previous)
                    {
                        let position = origin + direction * hit;
                        let normal = self
                            .normal(position.x, position.z)
                            .unwrap_or_else(|| map.clamped_normal(position.x, position.z));
                        return Some(RayHit {
                            position,
                            distance: hit,
                            normal,
                        });
                    }
                }
                // no ground here: the next loaded cell starts fresh
                None => previous = None,
            }
            if piece_end >= end {
                return None;
            }
            // through a corner both borders are crossed at once
            if leave_x <= leave_z {
                x += if direction.x > 0.0 { 1 } else { -1 };
            }
            if leave_z <= leave_x {
                z += if direction.z > 0.0 { 1 } else { -1 };
            }
            if !extent.contains(CellCoord::new(x, z)) {
                return None;
            }
            t = piece_end;
        }
    }
}

impl Ground for LoadedCells {
    fn height(&self, x: f32, z: f32) -> Option<f32> {
        LoadedCells::height(self, x, z)
    }

    fn gradient(&self, x: f32, z: f32) -> Option<Vec2> {
        LoadedCells::gradient(self, x, z)
    }

    fn normal(&self, x: f32, z: f32) -> Option<Vec3> {
        LoadedCells::normal(self, x, z)
    }

    fn raycast(&self, origin: Vec3, direction: Vec3, t_min: f32, t_max: f32) -> Option<RayHit> {
        LoadedCells::raycast(self, origin, direction, t_min, t_max)
    }

    fn all_segment_gradients(
        &self,
        from: Vec2,
        to: Vec2,
        accepts: &mut dyn FnMut(Vec2) -> bool,
    ) -> bool {
        if self.at(from.x, from.y).is_none() || self.at(to.x, to.y).is_none() {
            return false;
        }
        let from = from.as_dvec2();
        let delta = to.as_dvec2() - from;
        let size = f64::from(self.grid.cell_size);
        all_grid_spans(
            (from / size).to_array(),
            (delta / size).to_array(),
            |start, end| {
                let middle = (from + delta * ((start + end) * 0.5)) / size;
                let extent = self.grid.extent;
                let index = |value: f64, maximum: i32| {
                    if value == f64::from(maximum) {
                        maximum - 1
                    } else {
                        value.floor() as i32
                    }
                };
                let cell =
                    CellCoord::new(index(middle.x, extent.max.x), index(middle.y, extent.max.z));
                self.cells.get(&cell).is_some_and(|map| {
                    map.visit_segment_gradients(from + delta * start, from + delta * end, accepts)
                })
            },
        )
    }

    fn heightmaps_near(&self, center: Vec2, radius: f32, visit: &mut dyn FnMut(&Heightmap)) {
        for (&cell, map) in &self.cells {
            if self.grid.distance_to(center, cell) <= radius {
                visit(map);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::CellRect;
    use crate::heightmap::tests::from_function;

    /// Cells of `squares` squares per side, 1 m apart.
    const SQUARES: u32 = 16;

    /// A small deterministic generator for the tests (xorshift).
    struct Random(u64);

    impl Random {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 40) as f32 / (1u64 << 24) as f32
        }

        fn range(&mut self, low: f32, high: f32) -> f32 {
            low + (high - low) * self.next()
        }
    }

    /// Seeded rolling hills, with integer and half-integer heights so every difference is
    /// exact enough to compare.
    fn hills(x: f32, z: f32) -> f32 {
        let wave = |v: f32| ((v * 0.37).sin() * 4.0).round() / 2.0;
        wave(x) + wave(z + 3.0 * x.cos())
    }

    /// One heightmap cornered at (0, 0), two cells wide, and the same samples cut into
    /// the 2 x 2 region of cells 0 and 1, each with its one-sample border (outside the
    /// uncut heightmap the border repeats the edge: those normals are not compared).
    fn uncut_and_cells() -> (Heightmap, LoadedCells) {
        let side = 2 * SQUARES + 1;
        let uncut = from_function(side, 1.0, Vec2::ZERO, hills);
        let grid = RegionGrid {
            extent: CellRect::new(CellCoord::new(0, 0), 2, 2),
            cell_size: SQUARES as f32,
        };
        let mut cells = LoadedCells::new(grid);
        for cell in grid.extent.cells() {
            let corner = grid.corner(cell);
            let outer = SQUARES + 3;
            let bordered = (0..outer * outer)
                .map(|index| {
                    let clamp = |v: i64| v.clamp(0, i64::from(side) - 1) as u32;
                    let i = clamp(i64::from(index % outer) - 1 + corner.x as i64);
                    let j = clamp(i64::from(index / outer) - 1 + corner.y as i64);
                    uncut.sample(i, j)
                })
                .collect();
            let map =
                Heightmap::with_border(SQUARES + 1, 1.0, corner, bordered).expect("a valid cell");
            cells.insert(cell, map).expect("its own cell");
        }
        (uncut, cells)
    }

    /// The points worth checking: seeded ones, every border line, the shared corner and the
    /// outer edges (closed on +x and +z).
    fn points() -> Vec<Vec2> {
        let size = (2 * SQUARES) as f32;
        let mut random = Random(0xC0FF_EE11_2233_4455);
        let mut points: Vec<Vec2> = (0..2000)
            .map(|_| Vec2::new(random.range(0.0, size), random.range(0.0, size)))
            .collect();
        for k in 0..=64 {
            let along = k as f32 * size / 64.0;
            let middle = SQUARES as f32;
            points.extend([
                Vec2::new(middle, along),
                Vec2::new(along, middle),
                Vec2::new(size, along),
                Vec2::new(along, size),
                Vec2::new(0.0, along),
            ]);
        }
        points.push(Vec2::splat(SQUARES as f32));
        points.push(Vec2::splat(size));
        points
    }

    #[test]
    fn the_region_answers_exactly_as_one_heightmap_with_the_same_samples() {
        let (uncut, cells) = uncut_and_cells();
        let last = (2 * SQUARES) as f32;
        for point in points() {
            let (x, z) = (point.x, point.y);
            assert_eq!(cells.height(x, z), uncut.height(x, z), "height at {point}");
            assert_eq!(
                cells.gradient(x, z),
                uncut.gradient(x, z),
                "gradient at {point}"
            );
            assert_eq!(
                cells.flat_normal(x, z),
                uncut.flat_normal(x, z),
                "at {point}"
            );
            // the uncut normal is central only away from its own edge
            let inner = |v: f32| v >= 1.0 && v <= last - 1.0;
            if inner(x) && inner(z) {
                // the same central differences and the same weights: bit for bit
                let bits = |normal: Option<Vec3>| normal.map(|n| n.to_array().map(f32::to_bits));
                assert_eq!(
                    bits(cells.normal(x, z)),
                    bits(uncut.normal(x, z)),
                    "normal at {point}"
                );
            }
        }
    }

    /// On a border the half-open rule picks the cell on the + side; both cells give the
    /// shared samples the same normal, bit for bit.
    #[test]
    fn the_border_belongs_to_one_cell_and_its_normals_are_the_same_in_both() {
        let (_, cells) = uncut_and_cells();
        let middle = SQUARES as f32;
        assert_eq!(
            cells.locate(middle, 3.0),
            CellLookup::Loaded(CellCoord::new(1, 0))
        );
        assert_eq!(
            cells.locate(middle - 0.001, 3.0),
            CellLookup::Loaded(CellCoord::new(0, 0))
        );
        let (left, right) = (
            cells.get(CellCoord::new(0, 0)).expect("loaded"),
            cells.get(CellCoord::new(1, 0)).expect("loaded"),
        );
        let (above, corner) = (
            cells.get(CellCoord::new(0, 1)).expect("loaded"),
            cells.get(CellCoord::new(1, 1)).expect("loaded"),
        );
        for j in 0..=SQUARES {
            assert_eq!(left.sample(SQUARES, j), right.sample(0, j));
            assert_eq!(
                left.sample_normal(SQUARES, j).to_array().map(f32::to_bits),
                right.sample_normal(0, j).to_array().map(f32::to_bits),
                "row {j}"
            );
            assert_eq!(
                left.sample_normal(j, SQUARES).to_array().map(f32::to_bits),
                above.sample_normal(j, 0).to_array().map(f32::to_bits),
                "column {j}"
            );
        }
        // the corner shared by four cells
        let shared = [
            left.sample_normal(SQUARES, SQUARES),
            right.sample_normal(0, SQUARES),
            above.sample_normal(SQUARES, 0),
            corner.sample_normal(0, 0),
        ];
        assert!(
            shared
                .iter()
                .all(|normal| normal.to_array() == shared[0].to_array())
        );
    }

    #[test]
    fn no_ground_in_a_cell_not_loaded_or_outside() {
        let (_, mut cells) = uncut_and_cells();
        assert!(cells.remove(CellCoord::new(1, 1)).is_some());
        assert_eq!(
            cells.locate(20.0, 20.0),
            CellLookup::NotLoaded(CellCoord::new(1, 1))
        );
        assert_eq!(cells.height(20.0, 20.0), None);
        assert_eq!(cells.gradient(20.0, 20.0), None);
        assert_eq!(cells.normal(20.0, 20.0), None);
        assert!(cells.height(5.0, 20.0).is_some());
        for (x, z) in [
            (-0.5, 3.0),
            (3.0, 32.01),
            (f32::NAN, 1.0),
            (1e12, 3.0),
            (3.0, -1e30),
        ] {
            assert_eq!(cells.locate(x, z), CellLookup::Outside, "({x}, {z})");
            assert_eq!(cells.height(x, z), None);
        }
        assert_eq!(cells.len(), 3);
    }

    #[test]
    fn a_heightmap_is_inserted_only_where_it_belongs() {
        let (_, mut cells) = uncut_and_cells();
        let flat = |corner| Heightmap::flat(SQUARES + 1, 1.0, corner, 0.0).expect("valid");
        let error = cells
            .insert(CellCoord::new(1, 0), flat(Vec2::ZERO))
            .expect_err("misplaced");
        assert!(error.to_string().contains("cell (1, 0)"), "{error}");
        assert_eq!(
            cells.insert(CellCoord::new(2, 0), flat(Vec2::new(32.0, 0.0))),
            Err(InsertError::OutsideRegion(CellCoord::new(2, 0)))
        );
        let small = Heightmap::flat(5, 1.0, Vec2::ZERO, 0.0).expect("valid");
        assert!(cells.insert(CellCoord::new(0, 0), small).is_err());
    }

    fn assert_same_hit(region: Option<RayHit>, one: Option<RayHit>, what: &str) {
        match (region, one) {
            (None, None) => {}
            (Some(a), Some(b)) => {
                assert!(
                    a.position.distance(b.position) < 1e-4
                        && (a.distance - b.distance).abs() < 1e-4,
                    "{what}: {} at {} vs {} at {}",
                    a.position,
                    a.distance,
                    b.position,
                    b.distance
                );
            }
            _ => panic!("{what}: the region hits {region:?}, the heightmap {one:?}"),
        }
    }

    /// Seeded rays and the hard cases agree with the uncut heightmap's raycast: along the
    /// borders, through the shared corner, grazing the ground exactly on a border.
    #[test]
    fn the_region_raycast_finds_the_heightmaps_hits() {
        let (uncut, cells) = uncut_and_cells();
        let size = (2 * SQUARES) as f32;
        let mut random = Random(0x1234_5678_9ABC_DEF1);
        let mut hits = 0;
        for _ in 0..3000 {
            let origin = Vec3::new(
                random.range(-8.0, size + 8.0),
                random.range(3.0, 12.0),
                random.range(-8.0, size + 8.0),
            );
            let target = Vec3::new(
                random.range(0.0, size),
                random.range(-3.0, 3.0),
                random.range(0.0, size),
            );
            let direction = target - origin;
            let (region, one) = (
                cells.raycast(origin, direction, 0.0, 100.0),
                uncut.raycast(origin, direction, 0.0, 100.0),
            );
            hits += usize::from(one.is_some());
            assert_same_hit(region, one, &format!("ray {origin} {direction}"));
        }
        assert!(hits > 2000, "only {hits} rays hit");

        let middle = SQUARES as f32;
        let mut cases = Vec::new();
        for k in 0..=32 {
            let along = k as f32;
            let height = uncut.height(middle, along).expect("inside");
            // straight down onto the border lines
            cases.push((Vec3::new(middle, height + 5.0, along), Vec3::NEG_Y));
            cases.push((Vec3::new(along, height + 5.0, middle), Vec3::NEG_Y));
            // along a border line, descending
            cases.push((
                Vec3::new(middle, 9.0, -4.0),
                Vec3::new(0.0, -0.35 - along / 50.0, 1.0),
            ));
            cases.push((
                Vec3::new(-4.0, 9.0, middle),
                Vec3::new(1.0, -0.35 - along / 50.0, 0.0),
            ));
            // grazing: aimed exactly at a border point, from aside
            let on_border = Vec3::new(middle, height, along);
            let origin = on_border + Vec3::new(-6.0, 3.0, 1.5);
            cases.push((origin, on_border - origin));
        }
        // through the corner shared by four cells
        let corner = Vec3::new(
            middle,
            uncut.height(middle, middle).expect("inside"),
            middle,
        );
        for offset in [
            Vec3::new(-5.0, 4.0, -5.0),
            Vec3::new(5.0, 4.0, -5.0),
            Vec3::new(-7.0, 2.0, 7.0),
        ] {
            cases.push((corner + offset, -offset));
        }
        for (origin, direction) in cases {
            let one = uncut.raycast(origin, direction, 0.0, 100.0);
            assert!(one.is_some(), "the case {origin} {direction} should hit");
            assert_same_hit(
                cells.raycast(origin, direction, 0.0, 100.0),
                one,
                &format!("case {origin} {direction}"),
            );
        }
    }

    #[test]
    fn the_region_raycast_keeps_its_interval_and_passes_over_cells_not_loaded() {
        let (uncut, mut cells) = uncut_and_cells();
        let origin = Vec3::new(4.0, 20.0, 4.0);
        let hit = cells.raycast(origin, Vec3::NEG_Y, 0.0, 100.0).expect("hit");
        assert_eq!(
            cells.raycast(origin, Vec3::NEG_Y, 0.0, hit.distance - 0.01),
            None
        );
        assert_eq!(
            cells.raycast(origin, Vec3::NEG_Y, hit.distance + 0.01, 100.0),
            None
        );
        // a ray across cell (1, 0), removed, to cell (1, 1)... nothing in (1, 0)
        let target = Vec3::new(24.0, uncut.height(24.0, 5.0).expect("inside"), 5.0);
        let from = target + Vec3::new(-14.0, 7.0, -3.0);
        assert!(cells.raycast(from, target - from, 0.0, 100.0).is_some());
        cells.remove(CellCoord::new(1, 0));
        let through = cells.raycast(from, target - from, 0.0, 100.0);
        assert!(
            through.is_none_or(|hit| cells.height(hit.position.x, hit.position.z).is_some()),
            "{through:?}"
        );
        // a ray over the gap reaches the loaded cell beyond it
        let beyond = Vec3::new(24.0, uncut.height(24.0, 24.0).expect("inside"), 24.0);
        let from = Vec3::new(24.0, beyond.y + 8.0, 2.0);
        let hit = cells.raycast(from, beyond - from, 0.0, 100.0);
        assert_same_hit(
            hit,
            uncut.raycast(from, beyond - from, 0.0, 100.0),
            "over the gap",
        );
    }
}
