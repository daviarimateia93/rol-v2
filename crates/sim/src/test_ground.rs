//! Ground for the tests: planes, ramps and seeded random hills. The seeded generator is a
//! small hash of the crate's own (milestone 5's lives in `rol-client`, and `rand` would be a
//! new dependency); `rol-sim` never reads the test cell's asset.

use glam::Vec2;
use rol_world::{CellCoord, CellRect, Heightmap, LoadedCells, RegionGrid};

/// A heightmap of `side` x `side` samples 1 m apart, its first sample at `corner`, with the
/// heights `f(x, z)` at each sample's world position.
pub fn from_function(side: u32, corner: Vec2, f: impl Fn(f32, f32) -> f32) -> Heightmap {
    let heights = (0..side * side)
        .map(|index| {
            let (i, j) = (index % side, index / side);
            f(corner.x + i as f32, corner.y + j as f32)
        })
        .collect();
    Heightmap::new(side, side, 1.0, corner, heights).expect("a valid heightmap")
}

/// 41 x 41 samples from the origin: flat at height 0 up to x = 20, a ramp rising `slope`
/// meters per meter along +x up to x = 30, then a flat plateau.
pub fn ramp(slope: f32) -> Heightmap {
    from_function(41, Vec2::ZERO, |x, _| slope * (x.clamp(20.0, 30.0) - 20.0))
}

/// A seeded hash: the same seed always gives the same sequence.
pub struct Hash(u32);

impl Hash {
    pub fn new(seed: u32) -> Self {
        Self(seed)
    }

    pub fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9);
        let mut x = self.0;
        x ^= x >> 16;
        x = x.wrapping_mul(0x7FEB_352D);
        x ^= x >> 15;
        x = x.wrapping_mul(0x846C_A68B);
        x ^ (x >> 16)
    }

    /// A number in [0, 1).
    pub fn next_f32(&mut self) -> f32 {
        (self.next() >> 8) as f32 / (1u32 << 24) as f32
    }
}

/// Seeded random hills over `side` x `side` samples 1 m apart from the origin: random
/// heights on a lattice every 8 m, blended linearly between, up to 10 m high. Most of the
/// ground is walkable, with steep places here and there.
pub fn random_ground(side: u32, seed: u32) -> Heightmap {
    const LATTICE: u32 = 8;
    let points = side.div_ceil(LATTICE) + 1;
    let mut hash = Hash::new(seed);
    let lattice: Vec<f32> = (0..points * points)
        .map(|_| hash.next_f32() * 10.0)
        .collect();
    let at = |a: u32, b: u32| lattice[(b * points + a) as usize];
    from_function(side, Vec2::ZERO, |x, z| {
        let (i, j) = (x as u32, z as u32);
        let (a, b) = (i / LATTICE, j / LATTICE);
        let fx = (i % LATTICE) as f32 / LATTICE as f32;
        let fz = (j % LATTICE) as f32 / LATTICE as f32;
        let near = at(a, b) + (at(a + 1, b) - at(a, b)) * fx;
        let far = at(a, b + 1) + (at(a + 1, b + 1) - at(a, b + 1)) * fx;
        near + (far - near) * fz
    })
}

/// The same samples as `uncut` (cornered at (0, 0), 1 m apart) cut into the 2 x 2 region of
/// cells 0 and 1, `squares` squares per side each, sharing their edge samples (milestone 7).
pub fn cut_into_cells(uncut: &Heightmap, squares: u32) -> LoadedCells {
    assert_eq!(uncut.corner(), Vec2::ZERO);
    assert_eq!(uncut.side(), 2 * squares + 1);
    let grid = RegionGrid {
        extent: CellRect::new(CellCoord::new(0, 0), 2, 2),
        cell_size: squares as f32,
    };
    let mut cells = LoadedCells::new(grid);
    for cell in grid.extent.cells() {
        let corner = grid.corner(cell);
        let (i0, j0) = (corner.x as u32, corner.y as u32);
        let side = squares + 1;
        let heights = (0..side * side)
            .map(|index| uncut.sample(i0 + index % side, j0 + index / side))
            .collect();
        let map = Heightmap::new(side, side, 1.0, corner, heights).expect("a valid cell");
        cells.insert(cell, map).expect("its own cell");
    }
    cells
}

/// One raised sample gives the diagonal of the lower-right square a steep corner.
pub(crate) fn steep_corner() -> Heightmap {
    from_function(
        4,
        Vec2::ZERO,
        |x, z| if (x, z) == (1.0, 1.0) { 2.0 } else { 0.0 },
    )
}
