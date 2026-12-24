//! The generator of the test region (milestone 5, D3 and D7; milestone 7, D2): the heights
//! and splat map of each cell, drawn by deterministic code so they are original, ours and
//! reproducible. A test region, not the game's world: real terrain and biomes come from
//! milestone 19's rules, which can start from this.
//!
//! - **Heights**: *fractal Brownian motion* (fBm), value noise (milestone 4's) summed over a
//!   few **octaves**: a broad, strong layer of hills, then narrower and weaker ones adding
//!   detail. The same **seed** always gives the same hills. Around the origin the hills fade
//!   into a **flat area at height 0** where the test objects stand.
//! - **Every cell is a function of world positions only** (milestone 7): the noise is
//!   evaluated at each sample's world position, with signed lattice coordinates
//!   (`signed_lattice_noise`), and the hills are scaled by one **constant** slope factor. So
//!   the hills continue across borders, neighbors produce exactly the same edge samples,
//!   border samples and splat texels, and one cell can be regenerated alone. (Milestone 5
//!   lowered the hills by a factor computed over its single cell: per cell, neighbors would
//!   disagree; over the region, its size would change every height.) The lattice is offset
//!   by 128 m so the hills of milestones 5 and 6 stay where they were, 8% lower.
//! - **The splat map's rules**, evaluated at each height sample, where its normal is: rock
//!   on steep slopes, dirt on moderate ones, moss in the lowest areas, grass (layer 0)
//!   elsewhere, with soft transitions. Weights are stored as bytes summing to 255.
//! - **The same samples on every platform**: only integer hashing and `+`, `-`, `*`, `/`
//!   and `sqrt` on floats, which IEEE 754 rounds correctly.
//!
//! **Cooked, not committed** (D2 (b)): the cells are written to `target/cooked/` by
//! `super::cooked`, generated before the first frame when missing or made by another
//! version of this generator. The generator is in the client's binary only until milestone
//! 9's cooker writes the cells.

use glam::Vec2;
#[cfg(test)]
use rol_world::square_gradients;
use rol_world::{Cell, CellCoord, HeightStep, Heightmap, RegionManifest};

use super::noise::{signed_lattice_noise, smooth};
use crate::render::terrain::LAYER_COUNT;
use crate::scene::TerrainDescription;
use crate::scene::terrain::{
    DIRT_LAYER, GRASS_LAYER, MOSS_LAYER, ROCK_LAYER, SAMPLE_SPACING, SAMPLES_PER_SIDE,
};

/// The test region's seed.
pub const SEED: u32 = 11;
/// This generator's version: a cooked cell made by another version is made again. Raise it
/// whenever the generator's output changes.
pub const GENERATOR_VERSION: u32 = 1;
/// The source's stamp written in the manifest and every cell: the version and the seed.
pub const SOURCE: u64 = ((GENERATOR_VERSION as u64) << 32) | SEED as u64;
/// The global height step (D3): 2^-8 m = 1/256 m, about 4 mm, milestone 5's.
pub const HEIGHT_STEP_EXPONENT: i32 = -8;

/// The hills' octaves: (weight, lattice cell in meters). The weights sum to 1.
const OCTAVES: [(f32, u32); 3] = [(0.55, 128), (0.32, 64), (0.13, 32)];
/// Meters between the noise's lowest and highest possible values.
const AMPLITUDE: f32 = 110.0;
/// The noise value that becomes height 0: a little below the middle, so there are more
/// hills than valleys.
const ZERO_LEVEL: f32 = 0.47;
/// The lattice's offset from the world, in meters: milestone 5's cell evaluated the noise
/// at sample indices counted from its corner, (-128, -128).
const LATTICE_OFFSET: i64 = 128;
/// Within this distance from the origin the ground is exactly flat at height 0, in meters
/// (the flat area covers at least +-12 m in x and z: its corners are 17 m away).
pub const FLAT_RADIUS: f32 = 18.0;
/// From this distance the hills are fully grown.
const HILLS_RADIUS: f32 = 56.0;
/// The steepest triangle the generator makes, as a slope (rise over run): tan 48°.
/// Planar texturing stretches textures on slopes (D8), so the test region keeps them under
/// about 50°. A parameter of the test region, not a design number.
#[cfg(test)]
pub const MAX_SLOPE: f32 = 1.110_612_5;
/// The one factor every hill is scaled by (milestone 7): chosen so a 32 x 32 region (the
/// target size) stays under [`MAX_SLOPE`]. Without it the steepest triangle of the cells
/// -16 to 15 is 1.569 (in cell (-8, 3), measured by `no_slope_of_a_32_by_32_region_...`),
/// so the factor must be at most 0.7076; 0.7 keeps it at 1.099.
pub const SLOPE_FACTOR: f32 = 0.7;

/// The splat rules: slopes (rise over run) and heights (m) where each layer fades in.
const DIRT_SLOPES: (f32, f32) = (0.25, 0.42);
const ROCK_SLOPES: (f32, f32) = (0.55, 0.72);
const MOSS_HEIGHTS: (f32, f32) = (-8.0, -14.0);

/// 0 before `from`, 1 after `to`, smooth between (`from` may be above `to`).
fn fade(value: f32, (from, to): (f32, f32)) -> f32 {
    smooth(((value - from) / (to - from)).clamp(0.0, 1.0))
}

/// The global height step.
pub fn height_step() -> HeightStep {
    HeightStep::new(HEIGHT_STEP_EXPONENT).expect("a valid exponent")
}

/// The steepest of the two triangles of square `(i, j)`, as rise over run: the length of
/// its gradient, from `rol-world`'s one definition of a triangle's slope (the same the
/// walking rule judges, milestone 6, D2).
#[cfg(test)]
fn steepest_triangle(heights: &[f32], side: u32, i: u32, j: u32) -> f32 {
    let h = |di: u32, dj: u32| heights[((j + dj) * side + i + di) as usize];
    let [plus_x, plus_z] = square_gradients(h(0, 0), h(1, 0), h(0, 1), h(1, 1), SAMPLE_SPACING);
    plus_x.length().max(plus_z.length())
}

/// The steepest triangle of a grid of heights.
#[cfg(test)]
pub fn steepest(heights: &[f32], side: u32) -> f32 {
    (0..side - 1)
        .flat_map(|j| (0..side - 1).map(move |i| (i, j)))
        .map(|(i, j)| steepest_triangle(heights, side, i, j))
        .fold(0.0, f32::max)
}

/// The hills before quantization at the world sample `(x, z)` (meters, 1 m apart), scaled
/// by `factor`.
fn hill_height(x: i64, z: i64, factor: f32) -> f32 {
    let noise: f32 = OCTAVES
        .iter()
        .zip(SEED..)
        .map(|(&(weight, cell), seed)| {
            weight * signed_lattice_noise(x + LATTICE_OFFSET, z + LATTICE_OFFSET, cell, seed)
        })
        .sum();
    let (x, z) = (x as f32, z as f32);
    let grown = fade((x * x + z * z).sqrt(), (FLAT_RADIUS, HILLS_RADIUS));
    grown * (noise - ZERO_LEVEL) * AMPLITUDE * factor
}

/// The world sample position of a cell's sample `(i, j)` (`-1` and `side` are the border).
fn world_sample(cell: CellCoord, i: i64, j: i64) -> (i64, i64) {
    let squares = i64::from(SAMPLES_PER_SIDE - 1);
    (
        i64::from(cell.x) * squares + i,
        i64::from(cell.z) * squares + j,
    )
}

/// A cell's unquantized heights, `(side + 2)^2` with the border, scaled by `factor`.
fn raw_heights(cell: CellCoord, factor: f32) -> Vec<f32> {
    let outer = i64::from(SAMPLES_PER_SIDE) + 2;
    (0..outer * outer)
        .map(|index| {
            let (x, z) = world_sample(cell, index % outer - 1, index / outer - 1);
            hill_height(x, z, factor)
        })
        .collect()
}

/// The splat weights of one sample (one byte per layer, summing to 255): what the rules
/// give for its slope and height.
fn splat_texel(slope: f32, height: f32) -> [u8; LAYER_COUNT] {
    let rock = fade(slope, ROCK_SLOPES);
    let dirt = fade(slope, DIRT_SLOPES) * (1.0 - rock);
    let moss = fade(height, MOSS_HEIGHTS) * (1.0 - rock - dirt).max(0.0);
    // quantize the running sums, so the bytes always add up to exactly 255
    let byte = |weight: f32| (weight.clamp(0.0, 1.0) * 255.0).round() as u8;
    let rock_end = byte(rock);
    let dirt_end = byte(rock + dirt).max(rock_end);
    let moss_end = byte(rock + dirt + moss).max(dirt_end);
    let mut texel = [0; LAYER_COUNT];
    texel[ROCK_LAYER] = rock_end;
    texel[DIRT_LAYER] = dirt_end - rock_end;
    texel[MOSS_LAYER] = moss_end - dirt_end;
    texel[GRASS_LAYER] = 255 - moss_end;
    texel
}

/// The region's manifest (D12): the test region's grid, samples, step, source and layers.
pub fn region_manifest(description: &TerrainDescription) -> RegionManifest {
    RegionManifest {
        extent: description.region.extent,
        samples_per_side: SAMPLES_PER_SIDE,
        spacing: SAMPLE_SPACING,
        step: height_step(),
        source: SOURCE,
        layers: description
            .layers
            .iter()
            .map(|&key| key.to_owned())
            .collect(),
    }
}

/// Generates one cell of the test region (see the module's documentation).
pub fn generate_cell(cell: CellCoord) -> Cell {
    let step = height_step();
    let steps: Vec<i32> = raw_heights(cell, SLOPE_FACTOR)
        .iter()
        .map(|&height| (height / step.meters()).round() as i32)
        .collect();
    // the rules see the heights as the client will, after quantization, with the border
    let corner = Vec2::new(
        cell.x as f32 * (SAMPLES_PER_SIDE - 1) as f32 * SAMPLE_SPACING,
        cell.z as f32 * (SAMPLES_PER_SIDE - 1) as f32 * SAMPLE_SPACING,
    );
    let heights = steps.iter().map(|&s| step.height(s)).collect();
    let ground = Heightmap::with_border(SAMPLES_PER_SIDE, SAMPLE_SPACING, corner, heights)
        .expect("the generator makes a valid heightmap");
    let side = SAMPLES_PER_SIDE;
    let splat = (0..side * side)
        .flat_map(|index| {
            let (i, j) = (index % side, index / side);
            let normal = ground.sample_normal(i, j);
            let slope = (normal.x * normal.x + normal.z * normal.z).sqrt() / normal.y;
            splat_texel(slope, ground.sample(i, j))
        })
        .collect();
    Cell::from_steps(cell, side, step, SOURCE, &steps, Some(splat))
        .expect("the test region's hills fit in 16 bits of steps")
}

/// The splat weights of sample `(i, j)` of a cell's texels, each 0 to 1, by layer.
#[cfg(test)]
pub fn splat_weights(splat: &[u8], i: u32, j: u32) -> [f32; LAYER_COUNT] {
    let at = ((j * SAMPLES_PER_SIDE + i) * LAYER_COUNT as u32) as usize;
    std::array::from_fn(|layer| f32::from(splat[at + layer]) / 255.0)
}

#[cfg(test)]
mod tests {
    use glam::Vec3;
    use rol_world::CellRect;

    use super::*;
    use crate::scene::terrain::TEST_REGION;

    /// The four cells around the origin: milestone 5's test cell covered their inner
    /// quarters.
    fn central() -> [CellCoord; 4] {
        [(-1, -1), (0, -1), (-1, 0), (0, 0)].map(|(x, z)| CellCoord::new(x, z))
    }

    fn ground(cell: &Cell) -> Heightmap {
        let corner = TEST_REGION.corner(cell.header().coord);
        cell.heightmap(SAMPLE_SPACING, corner).expect("valid")
    }

    #[test]
    fn the_same_seed_gives_the_same_cell() {
        let coord = CellCoord::new(2, -3);
        assert_eq!(generate_cell(coord), generate_cell(coord));
        assert_ne!(generate_cell(coord), generate_cell(CellCoord::new(-3, 2)));
    }

    /// Neighbors agree exactly on their shared edge samples, their border samples (each
    /// cell's ring is the neighbor's next samples) and their splat map's edge texels.
    #[test]
    fn neighbor_cells_agree_on_their_edges_borders_and_splat_texels() {
        let side = SAMPLES_PER_SIDE as usize;
        let outer = side + 2;
        let cells: Vec<Cell> = CellRect::new(CellCoord::new(-1, -1), 3, 3)
            .cells()
            .map(generate_cell)
            .collect();
        let at = |x: i32, z: i32| &cells[((z + 1) * 3 + x + 1) as usize];
        // a height in steps at (i, j) of the bordered grid (0 is the border's row/column)
        let steps = |cell: &Cell, i: usize, j: usize| {
            cell.header().base + i32::from(cell.samples()[j * outer + i])
        };
        let texel = |cell: &Cell, i: usize, j: usize| {
            let splat = cell.splat().expect("a splat map");
            splat[(j * side + i) * 4..(j * side + i) * 4 + 4].to_vec()
        };
        for (left, right) in [((-1, 0), (0, 0)), ((0, -1), (1, -1)), ((0, 1), (1, 1))] {
            let (a, b) = (at(left.0, left.1), at(right.0, right.1));
            for j in 0..outer {
                // a's last column is b's first, and each one's border is the other's next
                assert_eq!(steps(a, side, j), steps(b, 1, j), "edge, row {j}");
                assert_eq!(steps(a, side + 1, j), steps(b, 2, j), "a's border, row {j}");
                assert_eq!(steps(a, side - 1, j), steps(b, 0, j), "b's border, row {j}");
            }
            for j in 0..side {
                assert_eq!(texel(a, side - 1, j), texel(b, 0, j), "texel row {j}");
            }
        }
        for (below, above) in [((0, -1), (0, 0)), ((-1, 0), (-1, 1))] {
            let (a, b) = (at(below.0, below.1), at(above.0, above.1));
            for i in 0..outer {
                assert_eq!(steps(a, i, side), steps(b, i, 1), "edge, column {i}");
                assert_eq!(
                    steps(a, i, side + 1),
                    steps(b, i, 2),
                    "a's border, column {i}"
                );
                assert_eq!(
                    steps(a, i, side - 1),
                    steps(b, i, 0),
                    "b's border, column {i}"
                );
            }
            for i in 0..side {
                assert_eq!(texel(a, i, side - 1), texel(b, i, 0), "texel column {i}");
            }
        }
    }

    #[test]
    fn the_flat_area_is_exactly_at_height_0_over_12_m() {
        let mut checked = 0;
        for coord in central() {
            let ground = ground(&generate_cell(coord));
            for j in 0..SAMPLES_PER_SIDE {
                for i in 0..SAMPLES_PER_SIDE {
                    let position = ground.sample_position(i, j);
                    if position.x.abs() <= 12.0 && position.z.abs() <= 12.0 {
                        assert_eq!(position.y, 0.0, "sample ({i}, {j}) at {position}");
                        checked += 1;
                    }
                }
            }
        }
        // 25 x 25 samples, those on the borders x = 0 and z = 0 counted in two or four cells
        assert_eq!(checked, 13 * 13 * 4);
    }

    /// The hills of milestones 5 and 6 stay where they were: the signed noise reproduces
    /// the old lattice, and the constant factor only lowers them, by 0.7 / 0.764.
    #[test]
    fn the_hills_around_the_origin_are_real_hills() {
        let (mut low, mut high) = (f32::MAX, f32::MIN);
        for coord in central() {
            let (a, b) = ground(&generate_cell(coord)).height_range();
            (low, high) = (low.min(a), high.max(b));
        }
        assert!(low < -10.0 && high > 20.0, "heights {low} to {high}");
    }

    /// The constant factor keeps the steepest triangle under the limit on a sample of the
    /// cells of a 32 x 32 region: every fourth cell along each axis and the steepest one
    /// found by the full sweep (`no_slope_of_a_32_by_32_region_is_steeper_than_the_limit`,
    /// run by hand: it generates 1 024 cells).
    #[test]
    fn no_slope_is_steeper_than_the_limit_on_a_sample_of_a_32_by_32_region() {
        let mut cells: Vec<CellCoord> = (-16..16)
            .step_by(4)
            .flat_map(|z| (-15..16).step_by(4).map(move |x| CellCoord::new(x, z)))
            .collect();
        cells.push(CellCoord::new(-8, 3));
        let side = SAMPLES_PER_SIDE;
        let mut overall: f32 = 0.0;
        for cell in cells {
            let core = ground(&generate_cell(cell)).heights().to_vec();
            let steepest = steepest(&core, side);
            // tan 50°: the generator's limit plus the 4 mm quantization of the heights
            assert!(
                steepest < 1.191_753_6,
                "cell {cell}: a triangle rises {steepest} per meter"
            );
            overall = overall.max(steepest);
        }
        // and the hills use most of that range, so rock has steep slopes to cover
        assert!(
            overall > 0.9 * MAX_SLOPE,
            "the steepest triangle only rises {overall}"
        );
    }

    /// The whole 32 x 32 region (cells -16 to 15) before quantization: the constant factor
    /// keeps every triangle under [`MAX_SLOPE`]. About 2 s with tests' optimizations; run by
    /// hand when the generator changes.
    #[test]
    #[ignore = "generates a 32 x 32 region: run by hand when the generator changes"]
    fn no_slope_of_a_32_by_32_region_is_steeper_than_the_limit() {
        let outer = SAMPLES_PER_SIDE + 2;
        let mut steepest_unscaled: f32 = 0.0;
        for cell in CellRect::new(CellCoord::new(-16, -16), 32, 32).cells() {
            let heights = raw_heights(cell, 1.0);
            steepest_unscaled = steepest_unscaled.max(steepest(&heights, outer));
        }
        assert!(
            steepest_unscaled * SLOPE_FACTOR <= MAX_SLOPE,
            "the steepest triangle rises {steepest_unscaled} unscaled: the factor must be at \
             most {}",
            MAX_SLOPE / steepest_unscaled
        );
    }

    /// The slope (rise over run) at sample `(i, j)`, from its normal.
    fn slope_at(ground: &Heightmap, i: u32, j: u32) -> f32 {
        let normal = ground.sample_normal(i, j);
        (normal.x * normal.x + normal.z * normal.z).sqrt() / normal.y
    }

    #[test]
    fn splat_map_has_one_texel_per_sample_and_follows_its_rules() {
        let side = SAMPLES_PER_SIDE;
        for coord in central() {
            let cell = generate_cell(coord);
            let ground = ground(&cell);
            let splat = cell.splat().expect("a splat map");
            assert_eq!(splat.len(), (side * side) as usize * LAYER_COUNT);
            for (index, texel) in splat.as_chunks::<LAYER_COUNT>().0.iter().enumerate() {
                let sum: u32 = texel.iter().map(|&weight| u32::from(weight)).sum();
                assert_eq!(sum, 255, "texel {index}: {texel:?}");
            }
            for j in 0..side {
                for i in 0..side {
                    let position = ground.sample_position(i, j);
                    let weights = splat_weights(splat, i, j);
                    // the flat area is all grass, layer 0
                    if position.x.abs() <= 12.0 && position.z.abs() <= 12.0 {
                        assert_eq!(weights, [1.0, 0.0, 0.0, 0.0], "({i}, {j})");
                    }
                    // steep samples favor rock
                    if slope_at(&ground, i, j) > ROCK_SLOPES.1 {
                        let rock = weights[ROCK_LAYER];
                        assert!(
                            weights.iter().all(|&weight| weight <= rock),
                            "({i}, {j}) is steep, its weights are {weights:?}"
                        );
                    }
                }
            }
        }
    }

    /// The terrain acceptance tests need places where one layer has nearly all the weight,
    /// near the origin: grass and rock, and rock slopes facing towards and away from the
    /// sun.
    #[test]
    fn every_test_case_has_enough_single_layer_samples() {
        let sun = crate::scene::Scene::default().lighting.direction_to_sun;
        let sun_across = Vec3::new(sun.x, 0.0, sun.z).normalize();
        let (mut grass, mut rock, mut rock_facing_sun, mut rock_facing_away) = (0, 0, 0, 0);
        for coord in central() {
            let cell = generate_cell(coord);
            let ground = ground(&cell);
            let splat = cell.splat().expect("a splat map");
            for j in 0..SAMPLES_PER_SIDE {
                for i in 0..SAMPLES_PER_SIDE {
                    let weights = splat_weights(splat, i, j);
                    if weights[GRASS_LAYER] >= 0.95 {
                        grass += 1;
                    }
                    if weights[ROCK_LAYER] >= 0.95 {
                        rock += 1;
                        let normal = ground.sample_normal(i, j);
                        let facing = Vec3::new(normal.x, 0.0, normal.z)
                            .normalize()
                            .dot(sun_across);
                        if facing > 0.5 {
                            rock_facing_sun += 1;
                        } else if facing < -0.5 {
                            rock_facing_away += 1;
                        }
                    }
                }
            }
        }
        assert!(grass >= 5000, "only {grass} grass samples");
        assert!(rock >= 2000, "only {rock} rock samples");
        assert!(
            rock_facing_sun >= 300,
            "only {rock_facing_sun} rock samples face the sun"
        );
        assert!(
            rock_facing_away >= 300,
            "only {rock_facing_away} rock samples face away"
        );
    }

    #[test]
    fn the_manifest_describes_the_test_region() {
        let manifest = region_manifest(&TerrainDescription::test_region());
        assert_eq!(manifest.grid(), TEST_REGION);
        assert_eq!(manifest.step.meters(), 1.0 / 256.0);
        assert_eq!(manifest.source, (1 << 32) | 11);
        assert_eq!(manifest.layers.len(), LAYER_COUNT);
        let cell = generate_cell(CellCoord::new(0, 0));
        assert_eq!(manifest.check(cell.header()), Ok(()));
    }
}
