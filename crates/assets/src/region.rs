//! The test region's description (milestone 9, D17 (a)): the cooker owns it and writes it
//! into the region's manifest, which the client reads instead of keeping constants of its
//! own. What a cell is (its size, its samples), which layers paint the terrain and how far
//! apart the horizon map samples the cells.
//!
//! The **source stamp** written in the manifest and in every cooked file is a stable hash
//! of what made them (milestone 9, D2): the terrain generator's version, the scatter rules'
//! version and the seed. Changing any of them changes the stamp, so every cooked file of
//! the region is out of date and cooked again: milestone 8's cells, stamped by the
//! generator alone, never pass for cells with props.

use rol_world::format::SPLAT_CHANNELS;
use rol_world::{
    CellCoord, CellRect, HeightStep, PropKind, RegionGrid, RegionManifest, TerrainLayer,
};

use super::stable_hash::StableHasher;
use super::terrain::{GENERATOR_VERSION, SEED};

/// A cell (milestone 5, D1): 256 m at 1 m spacing, 257 x 257 samples.
pub const CELL_SIZE: f32 = 256.0;
pub const SAMPLE_SPACING: f32 = 1.0;
/// One more than the squares per side: neighbor cells share their edge samples.
pub const SAMPLES_PER_SIDE: u32 = (CELL_SIZE / SAMPLE_SPACING) as u32 + 1;
/// The test region (milestone 7, D1 and D2; grown in milestone 8, D11 (a)): 32 x 32 cells,
/// indices -16 to 15, 8 x 8 km centered on the origin (PLAN 1's target), cell (0, 0)'s
/// corner at the origin.
pub const TEST_REGION: RegionGrid = RegionGrid {
    extent: CellRect::new(CellCoord::new(-16, -16), 32, 32),
    cell_size: CELL_SIZE,
};
/// The horizon map takes every 8th sample of the cells (milestone 8, D2 (a)): one every 8 m,
/// 1 025 x 1 025 samples for the test region.
pub const HORIZON_STRIDE: u32 = 8;
/// The global height step's exponent (milestone 7, D3): 2^-8 m = 1/256 m, about 4 mm.
pub const HEIGHT_STEP_EXPONENT: i32 = -8;
/// The scatter rules' version (milestone 9, D8 (i)): part of the stamp. Raise it whenever
/// the props' placement changes (2: the first props; 3: an 18-bit jitter; 1 stamped the
/// cells before props).
pub const SCATTER_RULES_VERSION: u32 = 3;

// The layers, in splat map channel order.
/// Flat and gentle ground: milestone 4's ground texture, so the ground under the test
/// objects keeps the colors milestone 3's and 4's checks were tuned for.
pub const GRASS_LAYER: usize = 0;
/// Moderate slopes.
pub const DIRT_LAYER: usize = 1;
/// Steep slopes.
pub const ROCK_LAYER: usize = 2;
/// The lowest areas.
pub const MOSS_LAYER: usize = 3;

/// The layers' color textures (asset keys) and how many meters each covers before it
/// repeats, in channel order. The ground repeats every meter, as on milestone 4's slab.
/// A cell's side is a multiple of every repeat length, so the tiling continues across
/// cells.
const LAYERS: [(&str, f32); SPLAT_CHANNELS] = [
    ("textures/ground.png", 1.0),
    ("textures/terrain-dirt.png", 2.0),
    ("textures/terrain-rock.png", 4.0),
    ("textures/terrain-moss.png", 2.0),
];

/// What a region is made of: its grid of cells and how they are drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionDescription {
    pub grid: RegionGrid,
    pub layers: Vec<TerrainLayer>,
    pub horizon_stride: u32,
    /// The prop kinds a cell's props name by index.
    pub prop_kinds: Vec<PropKind>,
}

impl RegionDescription {
    /// The test region of milestones 7 to 9.
    pub fn test_region() -> Self {
        Self {
            grid: TEST_REGION,
            layers: LAYERS
                .iter()
                .map(|&(key, repeat_length)| TerrainLayer {
                    key: key.to_owned(),
                    repeat_length,
                })
                .collect(),
            horizon_stride: HORIZON_STRIDE,
            prop_kinds: super::scatter::prop_table(),
        }
    }

    /// The region's manifest (milestone 7, D12; version 2 in milestone 9).
    pub fn manifest(&self) -> RegionManifest {
        RegionManifest {
            extent: self.grid.extent,
            samples_per_side: SAMPLES_PER_SIDE,
            spacing: SAMPLE_SPACING,
            step: height_step(),
            source: source(),
            layers: self.layers.clone(),
            horizon_stride: self.horizon_stride,
            prop_kinds: self.prop_kinds.clone(),
        }
    }
}

/// The global height step.
pub fn height_step() -> HeightStep {
    HeightStep::new(HEIGHT_STEP_EXPONENT).expect("a valid exponent")
}

/// The source stamp of the test region's cooked files: a stable hash of the terrain
/// generator's version, the scatter rules' version and the seed.
pub fn source() -> u64 {
    // the prop table too: a cell names kinds by index, so a reordered table must re-cook it
    super::scatter::KINDS
        .iter()
        .fold(
            StableHasher::new()
                .text("rol-v2 test region")
                .u32(GENERATOR_VERSION)
                .u32(SCATTER_RULES_VERSION)
                .u32(SEED),
            // whether it has a far representation too: the far props' file holds its props
            // (milestone 10)
            |hasher, kind| {
                hasher
                    .text(kind.name)
                    .u32(u32::from(kind.far_distance.is_some()))
            },
        )
        .finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terrain::generate_cell;

    #[test]
    fn the_manifest_describes_the_test_region() {
        let manifest = RegionDescription::test_region().manifest();
        assert_eq!(manifest.grid(), TEST_REGION);
        assert_eq!(manifest.step.meters(), 1.0 / 256.0);
        assert_eq!(manifest.layers.len(), SPLAT_CHANNELS);
        assert_eq!(manifest.layers[GRASS_LAYER].key, "textures/ground.png");
        assert_eq!(manifest.horizon_stride, 8);
        let cell = generate_cell(CellCoord::new(0, 0));
        assert_eq!(manifest.check(cell.header()), Ok(()));
        // a cell's side is a multiple of every repeat length
        for layer in &manifest.layers {
            assert_eq!(CELL_SIZE % layer.repeat_length, 0.0, "{}", layer.key);
        }
        assert_eq!((SAMPLES_PER_SIDE - 1) % HORIZON_STRIDE, 0);
    }

    /// The stamp is milestone 8's no longer (`(1 << 32) | 11`, the generator's version and
    /// the seed), so milestone 8's cells are cooked again; and it is fixed by its inputs.
    #[test]
    fn the_source_stamp_is_a_stable_hash_of_what_made_the_region() {
        assert_ne!(source(), (1 << 32) | 11);
        assert_eq!(source(), source());
        let stamp = |rules: u32, kinds: &[(&str, bool)]| {
            kinds
                .iter()
                .fold(
                    StableHasher::new()
                        .text("rol-v2 test region")
                        .u32(GENERATOR_VERSION)
                        .u32(rules)
                        .u32(SEED),
                    |hasher, &(kind, far)| hasher.text(kind).u32(u32::from(far)),
                )
                .finish()
        };
        let kinds = [("rock", true), ("tree", true), ("bush", false)];
        assert_eq!(source(), stamp(SCATTER_RULES_VERSION, &kinds));
        assert_ne!(source(), stamp(SCATTER_RULES_VERSION + 1, &kinds));
        assert_ne!(
            source(),
            stamp(
                SCATTER_RULES_VERSION,
                &[("tree", true), ("rock", true), ("bush", false)]
            )
        );
        // milestone 10: which kinds have a far representation is part of it
        assert_ne!(
            source(),
            stamp(
                SCATTER_RULES_VERSION,
                &[("rock", true), ("tree", true), ("bush", true)]
            )
        );
    }
}
