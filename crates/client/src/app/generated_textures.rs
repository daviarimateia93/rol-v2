//! The generator of the first textures (milestone 4, D4): small stylized test
//! patterns drawn by code, so they are original, ours and reproducible. They are
//! not the game's art (the art style is decided before milestone 15).
//!
//! The PNG files are committed in `assets/textures/`. When this generator changes,
//! rewrite them by hand with
//! `cargo test -p rol-client regenerate_textures -- --ignored`; a normal test
//! checks that the committed files decode to the generator's pixels (not the same
//! bytes: another version of the compressor may write different bytes for the
//! same pixels).

use crate::render::texture::{decode_png, encode_png};
use crate::scene::{GROUND_TEXTURE, TEST_TEXTURE, TILES_TEXTURE};

use super::assets::{asset_root, resolve};

/// Every generated texture is this many texels per side: a power of two, and a
/// multiple of the 4 x 4 blocks of GPU-compressed formats.
pub const SIDE: u32 = 256;

/// The test texture's quadrants, sRGB: top-left, top-right, bottom-left,
/// bottom-right. The orange's hue tells a correct sRGB decode (linear 1.0, 0.216,
/// 0.0) from a wrong one (1.0, 0.5, 0.0).
pub const QUADRANT_COLORS: [[u8; 3]; 4] = [
    [255, 128, 0],  // orange
    [40, 90, 220],  // blue
    [60, 170, 50],  // green
    [150, 60, 190], // purple
];

/// A well-mixed integer hash: the same inputs always give the same "random" bits.
fn hash(x: u32, y: u32, seed: u32) -> u32 {
    let mut h = x.wrapping_mul(0x8DA6_B343) ^ y.wrapping_mul(0xD816_3841) ^ seed;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    h
}

/// A hash as a number in 0..1.
fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / (1 << 24) as f32
}

/// Smooth random blotches `cell` texels wide that tile across the texture's edges:
/// random values on a lattice that wraps around, blended smoothly between them.
fn value_noise(x: u32, y: u32, cell: u32, seed: u32) -> f32 {
    let cells = SIDE / cell;
    let (cx, cy) = (x / cell, y / cell);
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let (fx, fy) = (
        smooth((x % cell) as f32 / cell as f32),
        smooth((y % cell) as f32 / cell as f32),
    );
    let corner = |dx: u32, dy: u32| unit(hash((cx + dx) % cells, (cy + dy) % cells, seed));
    let top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * fx;
    let bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * fx;
    top + (bottom - top) * fy
}

fn mix(from: [u8; 3], to: [u8; 3], t: f32) -> [u8; 4] {
    let channel = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    [
        channel(from[0], to[0]),
        channel(from[1], to[1]),
        channel(from[2], to[2]),
        255,
    ]
}

fn image(texel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    (0..SIDE * SIDE)
        .flat_map(|i| texel(i % SIDE, i / SIDE))
        .collect()
}

/// The ground: shades of one muted green (the dark one about half the light one in
/// linear RGB, so the hue barely changes), with soft blotches and a strong
/// per-texel grain, tiling seamlessly (one tile per meter). The grain is what
/// shimmers far away without mipmaps. On average about as bright as the flat
/// ground of milestone 3 (linear 0.30, 0.45, 0.25), whose debug lines' tests count
/// on it; never "mostly" one channel and far from white and the debug box color,
/// so the color checks of milestone 3 stay meaningful.
pub fn ground() -> Vec<u8> {
    const DARK: [u8; 3] = [130, 156, 120];
    const LIGHT: [u8; 3] = [176, 210, 162];
    image(|x, y| {
        let brightness = 0.25 * value_noise(x, y, 32, 1)
            + 0.15 * value_noise(x, y, 4, 2)
            + 0.60 * unit(hash(x, y, 3));
        mix(DARK, LIGHT, brightness)
    })
}

/// The test texture: four quadrants of known colors (`QUADRANT_COLORS`), so a
/// test can tell whether a texture shows upright, not mirrored and in its colors.
pub fn test_quadrants() -> Vec<u8> {
    let half = SIDE / 2;
    image(|x, y| {
        let quadrant = usize::from(x >= half) + 2 * usize::from(y >= half);
        let [r, g, b] = QUADRANT_COLORS[quadrant];
        [r, g, b, 255]
    })
}

/// Tiles: 4 x 4 light tiles of slightly varying shade, with dark grout lines on
/// their edges (half a line on each side, so the texture tiles too). Nearly gray,
/// so a material's tint gives it its color.
pub fn tiles() -> Vec<u8> {
    const TILE: u32 = SIDE / 4;
    const HALF_GROUT: u32 = 3;
    image(|x, y| {
        let (tx, ty) = (x % TILE, y % TILE);
        let on_grout = |t: u32| !(HALF_GROUT..TILE - HALF_GROUT).contains(&t);
        if on_grout(tx) || on_grout(ty) {
            [70, 70, 75, 255]
        } else {
            let shade = 0.88 + 0.12 * unit(hash(x / TILE, y / TILE, 4));
            mix([0, 0, 0], [240, 236, 228], shade)
        }
    })
}

/// Every generated texture: its asset key and RGBA pixels (sRGB, top row first).
pub fn generated() -> [(&'static str, Vec<u8>); 3] {
    [
        (GROUND_TEXTURE, ground()),
        (TEST_TEXTURE, test_quadrants()),
        (TILES_TEXTURE, tiles()),
    ]
}

fn encode(rgba: &[u8]) -> Vec<u8> {
    encode_png(
        SIDE,
        SIDE,
        png::ColorType::Rgba,
        png::BitDepth::Eight,
        rgba,
        None,
    )
}

/// Rewrites the committed texture files from the generator. Run by hand when the
/// generator changes (see the module's documentation).
#[test]
#[ignore = "rewrites assets/textures: run by hand when the generator changes"]
fn regenerate_textures() {
    let root = asset_root();
    for (key, rgba) in generated() {
        let path = resolve(&root, key).expect("a valid key");
        std::fs::create_dir_all(path.parent().expect("a file in a directory"))
            .expect("the textures directory");
        std::fs::write(&path, encode(&rgba)).expect("the texture file");
        log::info!("wrote {}", path.display());
    }
}

#[test]
fn committed_textures_decode_to_the_generator_pixels() {
    let root = asset_root();
    for (key, rgba) in generated() {
        let path = resolve(&root, key).expect("a valid key");
        let bytes = std::fs::read(&path).unwrap_or_else(|error| {
            panic!(
                "{key}: {error}; run `cargo test -p rol-client regenerate_textures -- --ignored`"
            )
        });
        let image = decode_png(&bytes).expect("a valid PNG");
        assert_eq!((image.width, image.height), (SIDE, SIDE), "{key}");
        assert!(
            image.to_rgba8() == rgba,
            "{key} differs from its generator; run \
             `cargo test -p rol-client regenerate_textures -- --ignored`"
        );
    }
}

#[test]
fn generated_textures_tile_and_are_deterministic() {
    assert_eq!(ground(), ground());
    // the blotches wrap around: the lattice value at the right edge is the left one's
    for y in [0, 17, 200] {
        let left = value_noise(0, y, 32, 1);
        let wrapped = value_noise(SIDE, y, 32, 1);
        assert!((left - wrapped).abs() < 1e-6);
    }
    let quadrants = test_quadrants();
    let texel = |x: u32, y: u32| {
        let at = ((y * SIDE + x) * 4) as usize;
        [quadrants[at], quadrants[at + 1], quadrants[at + 2]]
    };
    assert_eq!(texel(10, 10), QUADRANT_COLORS[0]);
    assert_eq!(texel(250, 10), QUADRANT_COLORS[1]);
    assert_eq!(texel(10, 250), QUADRANT_COLORS[2]);
    assert_eq!(texel(250, 250), QUADRANT_COLORS[3]);
}
