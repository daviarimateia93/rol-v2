//! Masked textures (milestone 11, scope item 2, D3 (a)): a texture whose alpha a material
//! cuts at a **cutoff** (glTF's `MASK`), so a texel is either drawn or not. Two things go
//! wrong with the plain mipmaps milestone 4 builds, and this module fixes both:
//!
//! - **Leaves thin out far away.** A level's alpha is the average of the four texels above
//!   it, so a leaf one texel wide at level 0 (alpha 1, next to alpha 0) becomes alpha 0.5,
//!   then 0.25: below a cutoff of 0.5 it disappears. The share of texels at or above the
//!   cutoff, the **coverage**, falls level by level, and a tree's crown goes sparse with
//!   distance. Here each level's alpha is **scaled** by the factor that brings its coverage
//!   back to level 0's ([`masked_levels`], found by bisection: coverage only grows with the
//!   factor). The idea is Ignacio Castaño's ("computing alpha mipmaps", 2010), as engines use
//!   it (Unreal's "preserve alpha coverage" setting on a texture).
//! - **Dark fringes.** A transparent texel's color is never seen at level 0, but averaging
//!   mixes it into the visible ones at smaller levels, and generated or exported images leave
//!   it black: a dark halo grows around every leaf far away (BC7 also spends its endpoints
//!   on those colors). So every texel of alpha 0 first takes the color of its nearest visible
//!   texels ([`fill_transparent`], growing outwards until none is left), and the levels
//!   average colors **weighted by alpha**, so a transparent texel never pulls the color.
//!
//! Everything is computed in linear space with `+ - * /` only, so the same texels give the
//! same bytes on every machine.

use rol_cooked::texture::{linear_to_srgb_byte, srgb_byte_to_linear};

/// How an image's color bytes encode their values: sRGB colors, or values used as they are
/// (milestone 11: an impostor's normal atlas, filled and averaged like a color).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorSpace {
    Srgb,
    Linear,
}

impl ColorSpace {
    fn to_linear(self, byte: u8) -> f32 {
        match self {
            Self::Srgb => srgb_byte_to_linear(byte),
            Self::Linear => f32::from(byte) / 255.0,
        }
    }

    fn to_byte(self, value: f32) -> u8 {
        match self {
            Self::Srgb => linear_to_srgb_byte(value),
            Self::Linear => (value.clamp(0.0, 1.0) * 255.0).round() as u8,
        }
    }
}

/// The texture's alpha as bytes, one per texel.
fn alphas(rgba: &[u8]) -> impl Iterator<Item = u8> + '_ {
    rgba.as_chunks::<4>().0.iter().map(|texel| texel[3])
}

/// The smallest alpha byte at or above `cutoff` (glTF: a texel is drawn when its alpha is
/// at least the cutoff); 256 when none is.
fn threshold_byte(cutoff: f32) -> u32 {
    (0..=255_u32)
        .find(|&byte| byte as f32 / 255.0 >= cutoff)
        .unwrap_or(256)
}

/// The share of texels drawn at `cutoff` (0 to 1): those whose alpha is at least it.
pub fn coverage(rgba: &[u8], cutoff: f32) -> f32 {
    let threshold = threshold_byte(cutoff);
    let (mut drawn, mut count) = (0_u32, 0_u32);
    for alpha in alphas(rgba) {
        drawn += u32::from(u32::from(alpha) >= threshold);
        count += 1;
    }
    if count == 0 {
        return 0.0;
    }
    drawn as f32 / count as f32
}

/// The 8 neighbors of texel `at` that lie inside a `width` x `height` image.
fn neighbors(at: usize, width: usize, height: usize) -> impl Iterator<Item = usize> {
    let (x, y) = ((at % width) as isize, (at / width) as isize);
    (-1..=1_isize)
        .flat_map(move |dy| (-1..=1_isize).map(move |dx| (x + dx, y + dy)))
        .filter(move |&(nx, ny)| {
            (nx, ny) != (x, y)
                && (0..width as isize).contains(&nx)
                && (0..height as isize).contains(&ny)
        })
        .map(move |(nx, ny)| ny as usize * width + nx as usize)
}

/// Fills the color of every texel of alpha 0 (D3 (a)) from the visible texels, growing
/// outwards ring by ring: a texel next to filled ones takes the average of their colors (in
/// linear space), until every texel is filled. Alpha is left as it is, and so are the colors
/// of texels with any alpha. An image without a visible texel is left as it is (there is no
/// color to spread).
///
/// Each ring is computed from the rings before it only, so the result does not depend on the
/// order texels are visited: a breadth-first growth, every texel visited once.
pub fn fill_transparent(rgba: &mut [u8], width: u32, height: u32) {
    fill_transparent_in(rgba, width, height, ColorSpace::Srgb);
}

/// [`fill_transparent`] of an image whose color bytes are in `space`.
pub fn fill_transparent_in(rgba: &mut [u8], width: u32, height: u32, space: ColorSpace) {
    let (width, height) = (width as usize, height as usize);
    let texels = width * height;
    assert_eq!(rgba.len(), texels * 4, "a {width} x {height} RGBA image");
    let mut linear: Vec<[f32; 3]> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|texel| [0, 1, 2].map(|channel| space.to_linear(texel[channel])))
        .collect();
    let mut known: Vec<bool> = alphas(rgba).map(|alpha| alpha > 0).collect();
    let mut ring: Vec<usize> = (0..texels).filter(|&at| known[at]).collect();
    if ring.is_empty() {
        return;
    }
    // whether a texel is already in the next ring
    let mut queued = vec![false; texels];
    loop {
        let mut next: Vec<usize> = Vec::new();
        for &at in &ring {
            for neighbor in neighbors(at, width, height) {
                if !known[neighbor] && !queued[neighbor] {
                    queued[neighbor] = true;
                    next.push(neighbor);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        next.sort_unstable();
        let colors: Vec<[f32; 3]> = next
            .iter()
            .map(|&at| {
                let (mut sum, mut count) = ([0.0_f32; 3], 0.0_f32);
                for neighbor in neighbors(at, width, height).filter(|&n| known[n]) {
                    for channel in 0..3 {
                        sum[channel] += linear[neighbor][channel];
                    }
                    count += 1.0;
                }
                sum.map(|value| value / count)
            })
            .collect();
        for (&at, color) in next.iter().zip(colors) {
            linear[at] = color;
            known[at] = true;
            for channel in 0..3 {
                rgba[at * 4 + channel] = space.to_byte(color[channel]);
            }
        }
        ring = next;
    }
}

/// One level in linear space: each texel's color (linear RGB) and its alpha, unscaled.
struct LinearLevel {
    width: u32,
    height: u32,
    texels: Vec<[f32; 4]>,
    space: ColorSpace,
}

impl LinearLevel {
    fn from_rgba8(width: u32, height: u32, rgba: &[u8], space: ColorSpace) -> Self {
        let texels = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|texel| {
                [
                    space.to_linear(texel[0]),
                    space.to_linear(texel[1]),
                    space.to_linear(texel[2]),
                    f32::from(texel[3]) / 255.0,
                ]
            })
            .collect();
        Self {
            width,
            height,
            texels,
            space,
        }
    }

    /// The next level, half the size (rounded down, at least 1): each texel's alpha the
    /// average of the 2 x 2 above it, its color their average **weighted by alpha** (the
    /// plain average where all four are transparent).
    fn half(&self) -> Self {
        let (width, height) = ((self.width / 2).max(1), (self.height / 2).max(1));
        let at = |x: u32, y: u32| {
            self.texels[(y.min(self.height - 1) * self.width + x.min(self.width - 1)) as usize]
        };
        let mut texels = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            for x in 0..width {
                let four = [
                    at(2 * x, 2 * y),
                    at(2 * x + 1, 2 * y),
                    at(2 * x, 2 * y + 1),
                    at(2 * x + 1, 2 * y + 1),
                ];
                let alpha_sum: f32 = four.iter().map(|texel| texel[3]).sum();
                let mut texel = [0.0; 4];
                for channel in 0..3 {
                    texel[channel] = if alpha_sum > 0.0 {
                        four.iter().map(|t| t[channel] * t[3]).sum::<f32>() / alpha_sum
                    } else {
                        four.iter().map(|t| t[channel]).sum::<f32>() / 4.0
                    };
                }
                texel[3] = alpha_sum / 4.0;
                texels.push(texel);
            }
        }
        Self {
            width,
            height,
            texels,
            space: self.space,
        }
    }

    /// How many texels are drawn at `threshold` (an alpha byte) once alpha is scaled by
    /// `scale` and written as a byte.
    fn drawn(&self, scale: f32, threshold: u32) -> u32 {
        self.texels
            .iter()
            .map(|texel| u32::from(u32::from(alpha_byte(texel[3] * scale)) >= threshold))
            .sum()
    }

    /// The level as RGBA8 bytes in its color space, its alpha scaled by `scale`.
    fn to_rgba8(&self, scale: f32) -> Vec<u8> {
        self.texels
            .iter()
            .flat_map(|texel| {
                [
                    self.space.to_byte(texel[0]),
                    self.space.to_byte(texel[1]),
                    self.space.to_byte(texel[2]),
                    alpha_byte(texel[3] * scale),
                ]
            })
            .collect()
    }
}

fn alpha_byte(alpha: f32) -> u8 {
    (alpha.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// The factor that scales `level`'s alpha so that the share of its texels drawn at
/// `threshold` is nearest to `target` (a share, 0 to 1).
///
/// The texels drawn only grow with the factor, in steps: a bisection finds the smallest
/// factor reaching the target, and the step just below it is kept instead if its share is
/// nearer. Within the chosen step any factor draws the same texels, so the factor taken is
/// the **middle** of the step, not its edge: at an edge some texels sit exactly at the
/// threshold, where compressing to BC7 would move them across it.
fn coverage_scale(level: &LinearLevel, threshold: u32, target: f32) -> f32 {
    let count = level.texels.len() as f32;
    let drawn = |scale: f32| level.drawn(scale, threshold);
    // the smallest factor (within 40 halvings) drawing at least `wanted` texels, searched
    // between `low` (drawing fewer) and `high` (drawing enough)
    let smallest = |wanted: u32, mut low: f32, mut high: f32| {
        for _ in 0..40 {
            let middle = (low + high) / 2.0;
            if middle <= low || middle >= high {
                break;
            }
            if drawn(middle) >= wanted {
                high = middle;
            } else {
                low = middle;
            }
        }
        high
    };
    // alpha 1/255 times 2^16 is past any threshold: everything that can be drawn is by then
    const MOST: f32 = 65_536.0;
    let wanted = (target * count).ceil() as u32;
    let reach = if drawn(MOST) >= wanted {
        smallest(wanted, 0.0, MOST)
    } else {
        MOST
    };
    // the step reached and the one just below it: keep the nearer to the target
    let (above, below) = (
        drawn(reach),
        drawn(0.0).max(drawn(reach * (1.0 - f32::EPSILON))),
    );
    let step = if reach > 0.0
        && (target - below as f32 / count).abs() < (above as f32 / count - target).abs()
    {
        below
    } else {
        above
    };
    // where the chosen step starts and ends (capped at four times its start)
    let start = if drawn(0.0) >= step {
        0.0
    } else {
        smallest(step, 0.0, reach.max(f32::MIN_POSITIVE))
    };
    let cap = (start * 4.0).clamp(1.0, MOST);
    let end = if drawn(cap) <= step {
        cap
    } else {
        smallest(step + 1, start, cap)
    };
    (start + end) / 2.0
}

/// Every mip level of a masked texture (`width` x `height`, sRGB RGBA8, powers of two), level
/// 0 first: its transparent texels' color filled ([`fill_transparent`]), each smaller level
/// averaged from the **unscaled** one above it (colors weighted by alpha), then its alpha
/// scaled so that its coverage at `cutoff` stays level 0's.
pub fn masked_levels(width: u32, height: u32, rgba: &[u8], cutoff: f32) -> Vec<Vec<u8>> {
    masked_levels_in(width, height, rgba, cutoff, ColorSpace::Srgb)
}

/// Every mip level of an image whose alpha is a **coverage** (the share of a texel something
/// covers: an impostor's frame, milestone 11), its color bytes in `space`: its transparent
/// texels' color filled, each smaller level's colors averaged weighted by alpha and its alpha
/// the plain average, which keeps the coverage's mean exactly (what such an alpha is drawn as:
/// a share of each pixel's samples, not cut at a cutoff).
pub fn coverage_levels_in(width: u32, height: u32, rgba: &[u8], space: ColorSpace) -> Vec<Vec<u8>> {
    let mut level0 = rgba.to_vec();
    fill_transparent_in(&mut level0, width, height, space);
    let mut levels = vec![level0.clone()];
    let mut level = LinearLevel::from_rgba8(width, height, &level0, space);
    while level.width > 1 || level.height > 1 {
        level = level.half();
        levels.push(level.to_rgba8(1.0));
    }
    levels
}

/// [`masked_levels`] of an image whose color bytes are in `space`.
pub fn masked_levels_in(
    width: u32,
    height: u32,
    rgba: &[u8],
    cutoff: f32,
    space: ColorSpace,
) -> Vec<Vec<u8>> {
    let mut level0 = rgba.to_vec();
    fill_transparent_in(&mut level0, width, height, space);
    let threshold = threshold_byte(cutoff);
    let target = coverage(&level0, cutoff);
    let mut levels = vec![level0.clone()];
    let mut level = LinearLevel::from_rgba8(width, height, &level0, space);
    while level.width > 1 || level.height > 1 {
        level = level.half();
        let scale = coverage_scale(&level, threshold, target);
        levels.push(level.to_rgba8(scale));
    }
    levels
}

#[cfg(test)]
pub(crate) mod tests {
    use rol_cooked::texture::{TextureData, TextureFormat};

    use super::*;

    /// Sparse leaves: about a fifth of the texels opaque green (alpha between the cutoff
    /// and 1, at random), scattered at random, the rest transparent black. Plain mipmaps
    /// average them away: a texel of level 2 is the mean of 16, and few have enough opaque
    /// ones to reach 0.5, so the share drawn at a cutoff of 0.5 falls from a fifth to almost
    /// nothing.
    pub fn sparse_leaves(side: u32) -> Vec<u8> {
        use crate::noise::{hash, unit};
        (0..side * side)
            .flat_map(|i| {
                let (x, y) = (i % side, i / side);
                if unit(hash(x, y, 7)) < 0.2 {
                    [60, 140, 50, 128 + (hash(x, y, 8) % 128) as u8]
                } else {
                    [0, 0, 0, 0]
                }
            })
            .collect()
    }

    #[test]
    fn coverage_counts_the_texels_at_or_above_the_cutoff() {
        let rgba = [0, 0, 0, 0, 0, 0, 0, 127, 0, 0, 0, 128, 0, 0, 0, 255];
        assert_eq!(coverage(&rgba, 0.5), 0.5);
        assert_eq!(coverage(&rgba, 0.0), 1.0);
        assert_eq!(coverage(&rgba, 1.0), 0.25);
        // 127.5 / 255 is exactly 0.5: byte 128 is the first drawn
        assert_eq!(threshold_byte(0.5), 128);
        assert_eq!(threshold_byte(1.5), 256);
    }

    /// `[check: alpha coverage tests]` (D3 (a)): every texel of alpha 0 gets a color from the
    /// visible texels (the nearest ring first), alpha and visible colors untouched.
    #[test]
    fn transparent_texels_take_the_color_of_the_nearest_visible_ones() {
        let side = 8;
        let mut rgba = vec![0; side * side * 4];
        // one red texel at (1, 1), one blue at (6, 6)
        let put = |rgba: &mut Vec<u8>, x: usize, y: usize, color: [u8; 4]| {
            rgba[(y * side + x) * 4..][..4].copy_from_slice(&color);
        };
        put(&mut rgba, 1, 1, [255, 0, 0, 255]);
        put(&mut rgba, 6, 6, [0, 0, 255, 200]);
        let source = rgba.clone();
        fill_transparent(&mut rgba, side as u32, side as u32);
        let texel =
            |x: usize, y: usize| -> [u8; 4] { rgba[(y * side + x) * 4..][..4].try_into().unwrap() };
        // nothing black is left, and alpha is unchanged
        for (index, (found, before)) in rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(source.as_chunks::<4>().0)
            .enumerate()
        {
            assert_eq!(found[3], before[3], "texel {index}");
            assert_ne!(found[..3], [0, 0, 0], "texel {index} left black");
        }
        assert_eq!(texel(1, 1), [255, 0, 0, 255]);
        assert_eq!(texel(6, 6), [0, 0, 255, 200]);
        // near each visible texel, its color
        assert_eq!(texel(0, 0), [255, 0, 0, 0]);
        assert_eq!(texel(7, 7), [0, 0, 255, 0]);
        // halfway, a mix of both
        let middle = texel(3, 4);
        assert!(middle[0] > 0 && middle[2] > 0, "{middle:?}");
        // an image with nothing visible is left alone
        let mut empty = vec![0; 16 * 4];
        fill_transparent(&mut empty, 4, 4);
        assert!(empty.iter().all(|&byte| byte == 0));
    }

    /// `[check: alpha coverage tests]`: plain mipmaps thin sparse leaves out, masked levels
    /// keep level 0's coverage within 2 points down to 8 x 8 (below, a texel is a large share);
    /// and the colors averaged by alpha are the leaves' green, never darkened by the black
    /// texels.
    #[test]
    fn masked_levels_keep_the_coverage_and_the_color() {
        let side = 128;
        let rgba = sparse_leaves(side);
        let target = coverage(&rgba, 0.5);
        assert!((0.15..0.25).contains(&target), "{target}");
        let plain = TextureData::from_rgba8(side, side, TextureFormat::Rgba8Srgb, rgba.clone())
            .expect("a texture");
        let thinned = coverage(&plain.levels[2], 0.5);
        assert!(thinned < 0.1, "plain mipmaps thin out: {thinned}");
        let masked = masked_levels(side, side, &rgba, 0.5);
        assert_eq!(masked.len(), plain.levels.len());
        for (level, texels) in masked.iter().enumerate() {
            if level <= 4 {
                let share = coverage(texels, 0.5);
                assert!(
                    (share - target).abs() <= 0.02,
                    "level {level}: {share} drawn, level 0 {target}"
                );
            }
            for texel in texels.as_chunks::<4>().0 {
                for (found, expected) in texel[..3].iter().zip([60_u8, 140, 50]) {
                    assert!(
                        found.abs_diff(expected) <= 1,
                        "level {level}: {texel:?} is not the leaves' green"
                    );
                }
            }
        }
    }

    /// The same texels give the same levels.
    #[test]
    fn masked_levels_are_deterministic() {
        let rgba = crate::textures::leaves();
        let side = crate::textures::SIDE;
        assert!(masked_levels(side, side, &rgba, 0.5) == masked_levels(side, side, &rgba, 0.5));
    }
}
