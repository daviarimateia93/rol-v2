//! The CPU twins of mesh.wgsl's **coverage masks** (milestones 10 and 11), so the rules the
//! shader follows are tested without a GPU.
//!
//! With 4x MSAA each pixel has 4 samples; a fragment shader may say which of them it writes
//! (`@builtin(sample_mask)`), and the pixel's final color is the average of its samples. A
//! surface writing 2 of 4 samples thus shows half of its color over what is behind it, with no
//! blending and no sorting: the depth test still runs per sample. Three things write a mask:
//!
//! - a **fade** (milestone 10): a prop at the end of its distance covers a falling share of
//!   each pixel ([`fade_mask`]: 16 levels over a 2 x 2 block of pixels);
//! - a **masked material's alpha** (milestone 11, D1 (a'1)): the texture's alpha, sharpened
//!   by how fast it changes on screen ([`alpha_coverage`]), becomes a share of the pixel too:
//!   a leaf's edge gets the in-between coverage MSAA gives a triangle's edge, where a plain
//!   `discard` would keep all or nothing of a pixel (a hard, shimmering edge);
//! - a **cross-fade** (D7 (ii)): a mesh fading into its impostor writes a mask and the
//!   impostor its complement ([`cross_fade_masks`]), so every sample is offered to exactly one.
//!
//! A masked copy that also fades writes both at once ([`coverage_mask`]): both masks take
//! their samples in the same order, so the samples of the smaller amount are among the
//! larger's, and combining them (AND) is the smaller amount's mask.

/// The samples of a pixel a surface covering `amount` of it writes (milestone 10, D16): 16
/// levels over a 2 x 2 block of pixels with 4 samples each, ordered so the covered samples
/// spread over the block. A function of the amount and the pixel alone, so it needs no state
/// between frames.
pub fn fade_mask(amount: f32, pixel: (u32, u32)) -> u32 {
    let level = (amount.clamp(0.0, 1.0) * 16.0).round() as u32;
    let cell = (pixel.0 & 1) + 2 * (pixel.1 & 1);
    let order = (0x1320 >> (4 * cell)) & 15;
    (0..4)
        .filter(|sample| sample * 4 + order < level)
        .fold(0, |mask, sample| mask | 1 << sample)
}

/// How much of a pixel a masked surface covers (milestone 11, D1 (a'1)), from its texture's
/// `alpha` there, the material's `cutoff` and `width`, how much alpha changes from one pixel to
/// the next (`fwidth(alpha)` in the shader). Alpha at the cutoff covers half; the edge then
/// spreads over about one pixel whatever the distance: up close a texel spans many pixels and
/// alpha changes slowly, so the edge stays sharp instead of a blur as wide as a texel; far
/// away it changes fast and the edge softens, as a triangle's does.
pub fn alpha_coverage(alpha: f32, cutoff: f32, width: f32) -> f32 {
    ((alpha - cutoff) / width.max(1.0 / 4096.0) + 0.5).clamp(0.0, 1.0)
}

/// The samples a masked copy covering `coverage` of a pixel writes while its fade is `fade`:
/// the smaller amount's mask, which is the two masks combined (AND), since both take their
/// samples in the same order.
pub fn coverage_mask(coverage: f32, fade: f32, pixel: (u32, u32)) -> u32 {
    fade_mask(coverage.min(fade), pixel)
}

/// The two halves of a cross-fade at `amount` (D7 (ii)): the samples the mesh writes, and the
/// samples the impostor writes, the complement. `fade_mask(1 - amount)` would **not** do for
/// the impostor: it takes its samples in the same order as `fade_mask(amount)`, so at 0.5 the
/// two would write the very same samples and leave the others empty.
pub fn cross_fade_masks(amount: f32, pixel: (u32, u32)) -> (u32, u32) {
    let mesh = fade_mask(amount, pixel);
    (mesh, !mesh & 0b1111)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLOCK: [(u32, u32); 4] = [(0, 0), (1, 0), (0, 1), (1, 1)];

    /// `[check: coverage mask tests]` (D1 (a'1)): alpha at the cutoff covers half the pixel,
    /// a step of one pixel's change goes from nothing to all, and a sharp texture up close
    /// (no change between pixels) is all or nothing.
    #[test]
    fn alpha_coverage_is_half_at_the_cutoff_and_spans_a_pixel() {
        // values exact in binary, so the arithmetic is too
        assert_eq!(alpha_coverage(0.5, 0.5, 0.25), 0.5);
        assert_eq!(alpha_coverage(0.625, 0.5, 0.25), 1.0);
        assert_eq!(alpha_coverage(0.375, 0.5, 0.25), 0.0);
        assert_eq!(alpha_coverage(0.5625, 0.5, 0.25), 0.75);
        assert_eq!(alpha_coverage(0.51, 0.5, 0.0), 1.0);
        assert_eq!(alpha_coverage(0.49, 0.5, 0.0), 0.0);
        assert_eq!(alpha_coverage(0.0, 0.5, 1.0), 0.0);
        assert_eq!(alpha_coverage(1.0, 0.5, 1.0), 1.0);
    }

    /// `[check: coverage mask tests]` (scope item 3, the rule stated): for every coverage,
    /// fade and pixel, a masked copy's mask is the alpha's mask AND the fade's, which is the
    /// smaller amount's mask; and it never writes a sample either would leave out.
    #[test]
    fn a_masked_fading_copy_writes_the_smaller_amounts_mask() {
        for coverage_level in 0..=16 {
            for fade_level in 0..=16 {
                let (coverage, fade) = (coverage_level as f32 / 16.0, fade_level as f32 / 16.0);
                for y in 0..4 {
                    for x in 0..4 {
                        let pixel = (x, y);
                        let mask = coverage_mask(coverage, fade, pixel);
                        let (alpha, faded) = (fade_mask(coverage, pixel), fade_mask(fade, pixel));
                        assert_eq!(mask, alpha & faded, "{coverage} {fade} {pixel:?}");
                        assert_eq!(mask, fade_mask(coverage.min(fade), pixel));
                    }
                }
            }
        }
    }

    /// `[check: coverage mask tests]` (D7 (ii)): a cross-fade's two masks are disjoint and
    /// together cover all 4 samples of every pixel, at every amount; the mesh's half covers its
    /// amount of a 2 x 2 block's 16 samples; and `fade_mask(1 - f)` is not the complement.
    #[test]
    fn a_cross_fades_two_masks_split_every_sample() {
        for level in 0..=16 {
            let amount = level as f32 / 16.0;
            let mut mesh_samples = 0;
            for pixel in BLOCK {
                let (mesh, impostor) = cross_fade_masks(amount, pixel);
                assert_eq!(
                    mesh & impostor,
                    0,
                    "{amount} {pixel:?}: a sample written twice"
                );
                assert_eq!(
                    mesh | impostor,
                    0b1111,
                    "{amount} {pixel:?}: a sample left empty"
                );
                mesh_samples += mesh.count_ones();
            }
            assert_eq!(mesh_samples, level, "{amount}");
        }
        let pixel = (0, 0);
        assert_eq!(fade_mask(0.5, pixel), fade_mask(1.0 - 0.5, pixel));
        assert_ne!(cross_fade_masks(0.5, pixel).1, fade_mask(0.5, pixel));
    }
}
