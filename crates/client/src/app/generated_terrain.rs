//! The generator of the test cell (milestone 5, D3 and D7): its heightmap and its splat
//! map, drawn by deterministic code so they are original, ours and reproducible. A test
//! cell, not the game's world: real terrain and biomes come from milestone 19's rules,
//! which can start from this.
//!
//! - **Heights**: *fractal Brownian motion* (fBm), value noise (milestone 4's) summed
//!   over a few **octaves**: a broad, strong layer of hills, then narrower and weaker ones
//!   adding detail, like the outline of a mountain range. The same **seed** always gives
//!   the same hills. Around the origin the hills fade into a **flat area at height 0**
//!   where the test objects stand.
//! - **The splat map's rules**, evaluated at each height sample, where its normal is:
//!   rock on steep slopes, dirt on moderate ones, moss in the lowest areas, grass (layer 0)
//!   elsewhere, with soft transitions. Weights are stored as bytes summing to 255.
//! - **The same samples on every platform**: only integer hashing and `+`, `-`, `*`, `/`
//!   and `sqrt` on floats, which IEEE 754 rounds correctly (hence identically
//!   everywhere), and Rust never fuses a multiply and an add on its own. `sin` or `powf`
//!   may differ in the last bit between platforms. This does not contradict
//!   docs/CONVENTIONS.md, section 6 (no bit-for-bit equality across platforms): the
//!   generation runs offline, its output is 16-bit integers, and the test compares the
//!   committed files.
//!
//! The PNG files are committed in `assets/terrain/`. When this generator changes, rewrite
//! them with `cargo test -p rol-client regenerate_terrain -- --ignored`; a normal test
//! checks that the committed files decode to the generator's samples.

use rol_world::{Heightmap, square_gradients};

use super::assets::{asset_root, resolve};
use super::generated_textures::{lattice_noise, smooth};
use crate::render::terrain::LAYER_COUNT;
use crate::render::texture::{Channels, Samples, decode_png, encode_png};
use crate::scene::terrain::{
    CELL_CORNER, DIRT_LAYER, GRASS_LAYER, HEIGHT_ENCODING, HEIGHTMAP, MOSS_LAYER, ROCK_LAYER,
    SAMPLE_SPACING, SAMPLES_PER_SIDE, SPLAT_MAP,
};

/// The test cell's seed.
pub const SEED: u32 = 11;
/// The hills' octaves: (weight, lattice cell in meters). The weights sum to 1.
const OCTAVES: [(f32, u32); 3] = [(0.55, 128), (0.32, 64), (0.13, 32)];
/// Meters between the noise's lowest and highest possible values.
const AMPLITUDE: f32 = 110.0;
/// The noise value that becomes height 0: a little below the middle, so there are more
/// hills than valleys.
const ZERO_LEVEL: f32 = 0.47;
/// Within this distance from the origin the ground is exactly flat at height 0, in meters
/// (the flat area covers at least +-12 m in x and z: its corners are 17 m away).
pub const FLAT_RADIUS: f32 = 18.0;
/// From this distance the hills are fully grown.
const HILLS_RADIUS: f32 = 56.0;
/// The steepest triangle the generator makes, as a slope (rise over run): tan 48°.
/// Planar texturing stretches textures on slopes (D8), so the test cell keeps them under
/// about 50°. A parameter of the test cell, not a design number.
pub const MAX_SLOPE: f32 = 1.110_612_5;

/// The splat rules: slopes (rise over run) and heights (m) where each layer fades in.
const DIRT_SLOPES: (f32, f32) = (0.25, 0.42);
const ROCK_SLOPES: (f32, f32) = (0.55, 0.72);
const MOSS_HEIGHTS: (f32, f32) = (-8.0, -14.0);

/// 0 before `from`, 1 after `to`, smooth between (`from` may be above `to`).
fn fade(value: f32, (from, to): (f32, f32)) -> f32 {
    smooth(((value - from) / (to - from)).clamp(0.0, 1.0))
}

/// The steepest of the two triangles of square `(i, j)`, as rise over run: the length of
/// its gradient, from `rol-world`'s one definition of a triangle's slope (the same the
/// walking rule judges, milestone 6, D2).
fn steepest_triangle(heights: &[f32], side: u32, i: u32, j: u32) -> f32 {
    let h = |di: u32, dj: u32| heights[((j + dj) * side + i + di) as usize];
    let [plus_x, plus_z] = square_gradients(h(0, 0), h(1, 0), h(0, 1), h(1, 1), SAMPLE_SPACING);
    plus_x.length().max(plus_z.length())
}

/// The steepest triangle of a grid of heights.
pub fn steepest(heights: &[f32], side: u32) -> f32 {
    (0..side - 1)
        .flat_map(|j| (0..side - 1).map(move |i| (i, j)))
        .map(|(i, j)| steepest_triangle(heights, side, i, j))
        .fold(0.0, f32::max)
}

/// The hills before quantization, in meters, row by row.
fn hill_heights() -> Vec<f32> {
    let side = SAMPLES_PER_SIDE;
    let mut heights: Vec<f32> = (0..side * side)
        .map(|index| {
            let (i, j) = (index % side, index / side);
            let noise: f32 = OCTAVES
                .iter()
                .zip(SEED..)
                .map(|(&(weight, cell), seed)| weight * lattice_noise(i, j, cell, u32::MAX, seed))
                .sum();
            // from the origin, the cell's center
            let x = CELL_CORNER.x + i as f32 * SAMPLE_SPACING;
            let z = CELL_CORNER.y + j as f32 * SAMPLE_SPACING;
            let grown = fade((x * x + z * z).sqrt(), (FLAT_RADIUS, HILLS_RADIUS));
            grown * (noise - ZERO_LEVEL) * AMPLITUDE
        })
        .collect();
    // lower every hill alike until the steepest triangle is under the limit
    let steepest = steepest(&heights, side);
    if steepest > MAX_SLOPE {
        let scale = MAX_SLOPE / steepest;
        for height in &mut heights {
            *height *= scale;
        }
    }
    heights
}

/// The generated test cell.
pub struct GeneratedTerrain {
    /// The heightmap file's samples, row by row.
    pub samples: Vec<u16>,
    /// The same samples as meters: the heights the client loads.
    pub ground: Heightmap,
    /// The splat map file's texels: RGBA, one byte per layer, row by row.
    pub splat: Vec<u8>,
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

/// Generates the test cell (see the module's documentation).
pub fn generate() -> GeneratedTerrain {
    let side = SAMPLES_PER_SIDE;
    let samples: Vec<u16> = hill_heights()
        .iter()
        .map(|&height| {
            let sample = ((height - HEIGHT_ENCODING.base) / HEIGHT_ENCODING.step).round();
            sample.clamp(0.0, f32::from(u16::MAX)) as u16
        })
        .collect();
    let ground = Heightmap::from_samples(
        side,
        side,
        SAMPLE_SPACING,
        CELL_CORNER,
        &samples,
        HEIGHT_ENCODING,
    )
    .expect("the generator makes a valid heightmap");
    // the rules see the heights as the client will, after quantization
    let splat = (0..side * side)
        .flat_map(|index| {
            let (i, j) = (index % side, index / side);
            let normal = ground.sample_normal(i, j);
            let slope = (normal.x * normal.x + normal.z * normal.z).sqrt() / normal.y;
            splat_texel(slope, ground.sample(i, j))
        })
        .collect();
    GeneratedTerrain {
        samples,
        ground,
        splat,
    }
}

/// The splat weights of sample `(i, j)` of generated texels, each 0 to 1, by layer.
pub fn splat_weights(splat: &[u8], i: u32, j: u32) -> [f32; LAYER_COUNT] {
    let at = ((j * SAMPLES_PER_SIDE + i) * LAYER_COUNT as u32) as usize;
    std::array::from_fn(|layer| f32::from(splat[at + layer]) / 255.0)
}

fn heightmap_png(samples: &[u16]) -> Vec<u8> {
    let bytes: Vec<u8> = samples
        .iter()
        .flat_map(|sample| sample.to_be_bytes())
        .collect();
    let side = SAMPLES_PER_SIDE;
    encode_png(
        side,
        side,
        png::ColorType::Grayscale,
        png::BitDepth::Sixteen,
        &bytes,
        None,
    )
}

fn splat_png(splat: &[u8]) -> Vec<u8> {
    let side = SAMPLES_PER_SIDE;
    encode_png(
        side,
        side,
        png::ColorType::Rgba,
        png::BitDepth::Eight,
        splat,
        None,
    )
}

/// Rewrites the committed heightmap and splat map from the generator. Run by hand when
/// the generator changes (see the module's documentation).
#[test]
#[ignore = "rewrites assets/terrain: run by hand when the generator changes"]
fn regenerate_terrain() {
    let root = asset_root();
    let terrain = generate();
    for (key, bytes) in [
        (HEIGHTMAP, heightmap_png(&terrain.samples)),
        (SPLAT_MAP, splat_png(&terrain.splat)),
    ] {
        let path = resolve(&root, key).expect("a valid key");
        std::fs::create_dir_all(path.parent().expect("a file in a directory"))
            .expect("the terrain directory");
        std::fs::write(&path, bytes).expect("the terrain file");
        log::info!("wrote {}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;

    const REGENERATE: &str = "run `cargo test -p rol-client regenerate_terrain -- --ignored`";

    fn committed(key: &str) -> crate::render::texture::DecodedImage {
        let path = resolve(&asset_root(), key).expect("a valid key");
        let bytes =
            std::fs::read(&path).unwrap_or_else(|error| panic!("{key}: {error}; {REGENERATE}"));
        decode_png(&bytes).expect("a valid PNG")
    }

    #[test]
    fn committed_terrain_decodes_to_the_generator_samples() {
        let terrain = generate();
        let heightmap = committed(HEIGHTMAP);
        assert_eq!(heightmap.channels, Channels::Gray);
        assert!(
            heightmap.samples == Samples::Sixteen(terrain.samples.clone()),
            "{HEIGHTMAP} differs from its generator; {REGENERATE}"
        );
        let splat = committed(SPLAT_MAP);
        assert_eq!(splat.channels, Channels::Rgba);
        assert!(
            splat.samples == Samples::Eight(terrain.splat.clone()),
            "{SPLAT_MAP} differs from its generator; {REGENERATE}"
        );
    }

    #[test]
    fn the_same_seed_gives_the_same_cell() {
        let (first, second) = (generate(), generate());
        assert_eq!(first.samples, second.samples);
        assert_eq!(first.splat, second.splat);
    }

    #[test]
    fn the_flat_area_is_exactly_at_height_0_over_12_m() {
        let terrain = generate();
        let ground = &terrain.ground;
        let mut checked = 0;
        for j in 0..SAMPLES_PER_SIDE {
            for i in 0..SAMPLES_PER_SIDE {
                let position = ground.sample_position(i, j);
                if position.x.abs() <= 12.0 && position.z.abs() <= 12.0 {
                    assert_eq!(position.y, 0.0, "sample ({i}, {j}) at {position}");
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 25 * 25);
        // and the hills beyond it are real hills
        let (low, high) = ground.height_range();
        assert!(low < -10.0 && high > 20.0, "heights {low} to {high}");
    }

    #[test]
    fn no_slope_is_steeper_than_the_limit() {
        let terrain = generate();
        let steepest = steepest(terrain.ground.heights(), SAMPLES_PER_SIDE);
        // tan 50°: the generator's limit plus the 4 mm quantization of the heights
        assert!(
            steepest < 1.191_753_6,
            "a triangle rises {steepest} per meter"
        );
        // and it uses most of that range, so rock has steep slopes to cover
        assert!(
            steepest > 0.9 * MAX_SLOPE,
            "the steepest triangle only rises {steepest}"
        );
    }

    /// The slope (rise over run) at sample `(i, j)`, from its normal.
    fn slope_at(ground: &Heightmap, i: u32, j: u32) -> f32 {
        let normal = ground.sample_normal(i, j);
        (normal.x * normal.x + normal.z * normal.z).sqrt() / normal.y
    }

    #[test]
    fn splat_map_has_one_texel_per_sample_and_follows_its_rules() {
        let terrain = generate();
        let side = SAMPLES_PER_SIDE;
        assert_eq!(terrain.splat.len(), (side * side) as usize * LAYER_COUNT);
        for (index, texel) in terrain
            .splat
            .as_chunks::<LAYER_COUNT>()
            .0
            .iter()
            .enumerate()
        {
            let sum: u32 = texel.iter().map(|&weight| u32::from(weight)).sum();
            assert_eq!(sum, 255, "texel {index}: {texel:?}");
        }
        for j in 0..side {
            for i in 0..side {
                let position = terrain.ground.sample_position(i, j);
                let weights = splat_weights(&terrain.splat, i, j);
                // the flat area is all grass, layer 0
                if position.x.abs() <= 12.0 && position.z.abs() <= 12.0 {
                    assert_eq!(weights, [1.0, 0.0, 0.0, 0.0], "({i}, {j})");
                }
                // steep samples favor rock
                if slope_at(&terrain.ground, i, j) > ROCK_SLOPES.1 {
                    let rock = weights[ROCK_LAYER];
                    assert!(
                        weights.iter().all(|&weight| weight <= rock),
                        "({i}, {j}) is steep, its weights are {weights:?}"
                    );
                }
            }
        }
    }

    /// The terrain acceptance tests need places where one layer has nearly all the weight:
    /// grass and rock, and rock slopes facing towards and away from the sun.
    #[test]
    fn every_test_case_has_enough_single_layer_samples() {
        let terrain = generate();
        let sun = crate::scene::Scene::default().lighting.direction_to_sun;
        let sun_across = Vec3::new(sun.x, 0.0, sun.z).normalize();
        let (mut grass, mut rock, mut rock_facing_sun, mut rock_facing_away) = (0, 0, 0, 0);
        for j in 0..SAMPLES_PER_SIDE {
            for i in 0..SAMPLES_PER_SIDE {
                let weights = splat_weights(&terrain.splat, i, j);
                if weights[GRASS_LAYER] >= 0.95 {
                    grass += 1;
                }
                if weights[ROCK_LAYER] >= 0.95 {
                    rock += 1;
                    let normal = terrain.ground.sample_normal(i, j);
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
}
