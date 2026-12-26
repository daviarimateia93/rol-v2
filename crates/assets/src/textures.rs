//! The generator of the first textures (milestone 4, D4): small stylized test
//! patterns drawn by code, so they are original, ours and reproducible. They are
//! not the game's art (the art style is decided before milestone 16). Milestone 5 adds
//! the terrain's other layers (dirt, rock, moss), drawn the same way as the ground.
//!
//! The PNG files are committed in `assets/textures/`. When this generator changes,
//! rewrite them by hand with
//! `cargo test -p rol-assets regenerate_textures -- --ignored`; a normal test
//! checks that the committed files decode to the generator's pixels (not the same
//! bytes: another version of the compressor may write different bytes for the
//! same pixels).
//!
//! Moved from the client by milestone 10, with the PNG code: the cooker turns these files
//! into cooked textures, and the client never reads PNG. It names the files by its own keys;
//! a test of the client checks that every key the scene names is among the textures the
//! cooker writes (milestone 10, D17 (α)).

use super::noise::{hash, lattice_noise, unit};
use super::region::{DIRT_LAYER, MOSS_LAYER, ROCK_LAYER, RegionDescription};

/// The keys of the generated textures the scene uses, under the asset root.
pub const GROUND_TEXTURE: &str = "textures/ground.png";
pub const TEST_TEXTURE: &str = "textures/test-quadrants.png";
pub const TILES_TEXTURE: &str = "textures/tiles.png";
/// The keys of the test props' textures (milestone 10, D4 (ii)): the props' `.glb` files name
/// them by URI, and every kind naming one shares it.
pub const PROP_BARK_TEXTURE: &str = "textures/prop-bark.png";
pub const PROP_ROCK_TEXTURE: &str = "textures/prop-rock.png";
pub const PROP_FOLIAGE_TEXTURE: &str = "textures/prop-foliage.png";
/// The leaf texture (milestone 11): leaves on transparent texels, drawn by masked materials
/// (the main scene's leaf card).
pub const LEAVES_TEXTURE: &str = "textures/leaves.png";

/// The bark's bands around the trunk (milestone 10): `BARK_BANDS` vertical bands across u,
/// alternating `BARK_DARK` and `BARK_LIGHT` (sRGB), so a test knows which color a point of the
/// trunk shows. The trunk's u goes once around it, over 16 faces: a band covers two faces.
pub const BARK_BANDS: u32 = 8;
pub const BARK_DARK: [u8; 3] = [70, 45, 25];
pub const BARK_LIGHT: [u8; 3] = [170, 120, 80];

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

/// Smooth random blotches `cell` texels wide that tile across the texture's edges.
fn value_noise(x: u32, y: u32, cell: u32, seed: u32) -> f32 {
    lattice_noise(x, y, cell, SIDE / cell, seed)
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

/// Shades of one color between `dark` and `light` (sRGB, chosen with the same hue so
/// only the brightness changes), with soft blotches `blotch` texels wide and a per-texel
/// grain, tiling seamlessly. How the terrain's dirt, rock and moss layers are drawn.
fn speckled(dark: [u8; 3], light: [u8; 3], blotch: u32, seed: u32) -> Vec<u8> {
    image(|x, y| {
        let brightness = 0.3 * value_noise(x, y, blotch, seed)
            + 0.2 * value_noise(x, y, blotch / 4, seed + 1)
            + 0.5 * unit(hash(x, y, seed + 2));
        mix(dark, light, brightness)
    })
}

/// The terrain's dirt layer (moderate slopes): warm browns, fine blotches. Like every
/// layer, on average about as bright as milestone 3's ground (the debug boxes' test
/// reads lines over it), and never "mostly" one channel.
pub fn dirt() -> Vec<u8> {
    speckled([176, 142, 104], [226, 186, 140], 16, 10)
}

/// The terrain's rock layer (steep slopes): cool blue grays, large blotches.
pub fn rock() -> Vec<u8> {
    speckled([140, 148, 160], [192, 200, 214], 64, 20)
}

/// The terrain's moss layer (the lowest areas): teal greens.
pub fn moss() -> Vec<u8> {
    speckled([106, 160, 140], [148, 208, 186], 32, 30)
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

/// The bark (milestone 10): [`BARK_BANDS`] vertical bands, dark and light, with a fine
/// vertical grain, so it reads as bark on a trunk; tiles across both edges.
pub fn prop_bark() -> Vec<u8> {
    let band = SIDE / BARK_BANDS;
    image(|x, y| {
        let (dark, light) = if (x / band).is_multiple_of(2) {
            (BARK_DARK, [86, 56, 32])
        } else {
            ([150, 104, 68], BARK_LIGHT)
        };
        // the grain varies along u (columns) more than along v: streaks up the trunk
        let grain = 0.7 * unit(hash(x, y / 16, 40)) + 0.3 * unit(hash(x, y, 41));
        mix(dark, light, grain)
    })
}

/// The test rock's stone (milestone 10): warm grays, large blotches.
pub fn prop_rock() -> Vec<u8> {
    speckled([150, 140, 130], [195, 185, 172], 64, 50)
}

/// The foliage of the tree's crown and of the bush (milestone 10, shared by both kinds):
/// greens, small blotches like clusters of leaves. Opaque: milestone 11's leaf cards
/// replace it.
pub fn prop_foliage() -> Vec<u8> {
    speckled([45, 100, 40], [85, 150, 80], 16, 60)
}

/// One leaf of [`leaves`]: its center (texels), the direction of its axis (any length), its
/// half length and its half width (texels).
struct Leaf {
    center: (f32, f32),
    axis: (f32, f32),
    half_length: f32,
    half_width: f32,
}

/// The leaves of [`leaves`], kept 8 texels or more from the edges, so neither bilinear
/// filtering nor a mip level wraps one onto the far side.
const LEAVES: [Leaf; 7] = [
    Leaf {
        center: (70.0, 64.0),
        axis: (1.0, 2.0),
        half_length: 52.0,
        half_width: 20.0,
    },
    Leaf {
        center: (180.0, 60.0),
        axis: (-2.0, 3.0),
        half_length: 50.0,
        half_width: 19.0,
    },
    Leaf {
        center: (128.0, 128.0),
        axis: (0.0, 1.0),
        half_length: 58.0,
        half_width: 22.0,
    },
    Leaf {
        center: (60.0, 180.0),
        axis: (3.0, 1.0),
        half_length: 50.0,
        half_width: 18.0,
    },
    Leaf {
        center: (190.0, 180.0),
        axis: (-1.0, 1.0),
        half_length: 54.0,
        half_width: 21.0,
    },
    Leaf {
        center: (128.0, 215.0),
        axis: (1.0, 0.0),
        half_length: 40.0,
        half_width: 15.0,
    },
    Leaf {
        center: (128.0, 40.0),
        axis: (1.0, 0.0),
        half_length: 40.0,
        half_width: 14.0,
    },
];

/// The leaves' colors (sRGB): the base of a leaf, its tip and its midrib.
pub const LEAF_BASE: [u8; 3] = [40, 95, 35];
pub const LEAF_TIP: [u8; 3] = [95, 160, 70];
pub const LEAF_MIDRIB: [u8; 3] = [150, 190, 110];

/// How many texels a leaf's edge takes to go from opaque to transparent: a soft edge, as a
/// painted texture has, so the material's cutoff decides where the leaf ends.
const LEAF_EDGE: f32 = 1.5;

impl Leaf {
    /// How opaque the leaf is at texel (x, y), 0 to 1, and its color there (sRGB).
    ///
    /// The leaf is a **lens**: the overlap of two discs whose circles cross at its two tips,
    /// so it is pointed at both ends. Each circle passes through a tip (half length `L` along
    /// the axis) and the far side of the leaf's middle (half width `W` across it), so its
    /// center lies `c = (L² - W²) / 2W` across the axis on the other side, with radius
    /// `W + c`. The signed distance to the lens is about the larger of the distances to the
    /// two circles (negative inside).
    fn at(&self, x: f32, y: f32, index: u32) -> (f32, [u8; 3]) {
        let length = (self.axis.0 * self.axis.0 + self.axis.1 * self.axis.1).sqrt();
        let (ax, ay) = (self.axis.0 / length, self.axis.1 / length);
        let (dx, dy) = (x - self.center.0, y - self.center.1);
        // along the axis and across it
        let (u, v) = (dx * ax + dy * ay, dy * ax - dx * ay);
        let (l, w) = (self.half_length, self.half_width);
        let c = (l * l - w * w) / (2.0 * w);
        let radius = w + c;
        let to_circle = |center: f32| (u * u + (v - center) * (v - center)).sqrt() - radius;
        let distance = to_circle(c).max(to_circle(-c));
        let alpha = (0.5 - distance / LEAF_EDGE).clamp(0.0, 1.0);
        // from the base (u = -L) to the tip (u = L), lighter along the midrib, a fine grain
        let along = (0.5 + 0.5 * u / l).clamp(0.0, 1.0);
        let grain = 0.15 * unit(hash(x as u32, y as u32, 70 + index)) - 0.075;
        let [r, g, b, _] = mix(LEAF_BASE, LEAF_TIP, (along + grain).clamp(0.0, 1.0));
        let color = if v.abs() < 1.2 && u.abs() < 0.85 * l {
            LEAF_MIDRIB
        } else {
            [r, g, b]
        };
        (alpha, color)
    }
}

/// The leaf texture (milestone 11): a few pointed leaves of greens with a lighter midrib, on
/// **transparent** texels (alpha 0, black: the cooker fills their color, D3), each with a
/// soft edge. What a masked material cuts out at its cutoff; the leaf cards' texture.
pub fn leaves() -> Vec<u8> {
    image(|x, y| {
        // the texel's center
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let mut best = (0.0, [0, 0, 0]);
        for (index, leaf) in LEAVES.iter().enumerate() {
            let (alpha, color) = leaf.at(px, py, index as u32);
            // the later leaf lies on top where both are as opaque
            if alpha > 0.0 && alpha >= best.0 {
                best = (alpha, color);
            }
        }
        let (alpha, [r, g, b]) = best;
        if alpha == 0.0 {
            return [0, 0, 0, 0];
        }
        [r, g, b, (alpha * 255.0).round() as u8]
    })
}

/// The asset key of the test region's terrain layer `layer`, as the cooker writes it in
/// the region's manifest (milestone 9, D17 (a)).
fn layer_key(layer: usize) -> String {
    RegionDescription::test_region().layers[layer].key.clone()
}

/// Every generated texture: its asset key and RGBA pixels (sRGB, top row first).
pub fn generated() -> [(String, Vec<u8>); 10] {
    [
        (GROUND_TEXTURE.to_owned(), ground()),
        (TEST_TEXTURE.to_owned(), test_quadrants()),
        (TILES_TEXTURE.to_owned(), tiles()),
        (layer_key(DIRT_LAYER), dirt()),
        (layer_key(ROCK_LAYER), rock()),
        (layer_key(MOSS_LAYER), moss()),
        (PROP_BARK_TEXTURE.to_owned(), prop_bark()),
        (PROP_ROCK_TEXTURE.to_owned(), prop_rock()),
        (PROP_FOLIAGE_TEXTURE.to_owned(), prop_foliage()),
        (LEAVES_TEXTURE.to_owned(), leaves()),
    ]
}

#[cfg(test)]
mod tests {
    use rol_cooked::keys::resolve;

    use super::*;
    use crate::asset_root;
    use crate::png_image::{decode_png, encode_rgba_png};

    /// Rewrites the committed texture files from the generator. Run by hand when the
    /// generator changes (see the module's documentation).
    #[test]
    #[ignore = "rewrites assets/textures: run by hand when the generator changes"]
    fn regenerate_textures() {
        let root = asset_root();
        for (key, rgba) in generated() {
            let path = resolve(&root, &key).expect("a valid key");
            std::fs::create_dir_all(path.parent().expect("a file in a directory"))
                .expect("the textures directory");
            std::fs::write(&path, encode_rgba_png(SIDE, SIDE, &rgba)).expect("the texture file");
            log::info!("wrote {}", path.display());
        }
    }

    #[test]
    fn committed_textures_decode_to_the_generator_pixels() {
        let root = asset_root();
        for (key, rgba) in generated() {
            let path = resolve(&root, &key).expect("a valid key");
            let bytes = std::fs::read(&path).unwrap_or_else(|error| {
            panic!(
                "{key}: {error}; run `cargo test -p rol-assets regenerate_textures -- --ignored`"
            )
        });
            let image = decode_png(&bytes).expect("a valid PNG");
            assert_eq!((image.width, image.height), (SIDE, SIDE), "{key}");
            assert!(
                image.to_rgba8() == rgba,
                "{key} differs from its generator; run \
             `cargo test -p rol-assets regenerate_textures -- --ignored`"
            );
        }
    }

    #[test]
    fn generated_textures_tile_and_are_deterministic() {
        assert_eq!(ground(), ground());
        assert_eq!(rock(), rock());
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
}
