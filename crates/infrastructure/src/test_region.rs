//! A small cooked region written by code, for the tests (milestone 13, D4): the server's tests
//! and the end-to-end test read it exactly as they read the cooked test region, without
//! depending on `target/cooked` or on the cooker. Written with `rol-world`'s encoders.

use std::path::Path;

use rol_cooked::keys::{REGION, cell_key, manifest_key, resolve};
use rol_world::{Cell, CellCoord, CellRect, HeightStep, RegionManifest};

/// The test region's height step: 1/256 m, as the cooked region's.
const STEP_EXPONENT: i32 = -8;

/// The test region's description.
#[derive(Debug, Clone, Copy)]
pub struct TestRegion {
    /// The cells, from cell `min`.
    pub extent: CellRect,
    /// Samples per side of a cell (cells of `samples_per_side - 1` meters).
    pub samples_per_side: u32,
    /// Its source stamp: the data hash a client must say.
    pub source: u64,
}

impl TestRegion {
    /// 2 x 2 cells of 32 m from the origin (64 x 64 m, the spawn point (9, 13) on it).
    pub fn small() -> Self {
        Self {
            extent: CellRect::new(CellCoord::new(0, 0), 2, 2),
            samples_per_side: 33,
            source: 0x5EED_0013,
        }
    }

    /// 5 x 5 cells of 256 m from the origin (1 280 m a side): room for the area of interest
    /// (milestone 14, D2) and groups of players far apart.
    pub fn wide() -> Self {
        Self {
            extent: CellRect::new(CellCoord::new(0, 0), 5, 5),
            samples_per_side: 257,
            source: 0x5EED_0014,
        }
    }

    /// The manifest of this region.
    pub fn manifest(&self) -> RegionManifest {
        RegionManifest {
            extent: self.extent,
            samples_per_side: self.samples_per_side,
            spacing: 1.0,
            step: HeightStep::new(STEP_EXPONENT).expect("a valid step"),
            source: self.source,
            layers: Vec::new(),
            horizon_stride: 8,
            prop_kinds: Vec::new(),
        }
    }

    /// Writes the region's manifest and cells under the cooked root `root`, the ground's height
    /// at world `(x, z)` given by `height` (rounded to the step).
    pub fn write(&self, root: &Path, height: impl Fn(f32, f32) -> f32) -> std::io::Result<()> {
        let manifest = self.manifest();
        let write = |key: &str, bytes: &[u8]| {
            let path = resolve(root, key).expect("a valid key");
            std::fs::create_dir_all(path.parent().expect("a key has a directory"))?;
            std::fs::write(path, bytes)
        };
        write(&manifest_key(REGION), &manifest.encode())?;
        let side = self.samples_per_side;
        let outer = side as usize + 2;
        let steps_per_meter = 2f32.powi(-STEP_EXPONENT);
        for coord in self.extent.cells() {
            let corner = manifest.grid().corner(coord);
            let steps: Vec<i32> = (0..outer * outer)
                .map(|index| {
                    let x = corner.x + (index % outer) as f32 - 1.0;
                    let z = corner.y + (index / outer) as f32 - 1.0;
                    (height(x, z) * steps_per_meter).round() as i32
                })
                .collect();
            let cell = Cell::from_steps(coord, side, manifest.step, self.source, &steps, None)
                .expect("a valid test cell");
            write(&cell_key(REGION, coord.x, coord.z), &cell.encode())?;
        }
        Ok(())
    }
}

/// The end-to-end test's ground: flat at height 0 up to x = 40, a ramp of 2 m per meter (63°,
/// too steep to walk or to teleport onto) up to x = 48, a plateau at 16 m beyond.
pub fn ramp_ground(x: f32, _z: f32) -> f32 {
    2.0 * (x.clamp(40.0, 48.0) - 40.0)
}
