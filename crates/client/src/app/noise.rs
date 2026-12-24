//! Seeded noise: the integer hash and the value noise milestone 4's textures and the
//! test region's hills (milestones 5 and 7) are drawn with. In the binary because the
//! client generates the test region's cells (milestone 7, D2 (b)) until milestone 9's
//! cooker writes them.
//!
//! Only integer hashing and `+`, `-`, `*`, `/` on floats, which IEEE 754 rounds correctly:
//! the same values on every platform.

/// A well-mixed integer hash: the same inputs always give the same "random" bits.
pub fn hash(x: u32, y: u32, seed: u32) -> u32 {
    let mut h = x.wrapping_mul(0x8DA6_B343) ^ y.wrapping_mul(0xD816_3841) ^ seed;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    h
}

/// A hash as a number in 0..1 (24 bits, exact in an `f32`).
pub fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / (1 << 24) as f32
}

/// The smoothstep curve, 3t^2 - 2t^3: 0 at 0, 1 at 1, flat at both ends.
pub fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// **Value noise**: random values (from [`hash`]) on a lattice of points `cell` units
/// apart, blended smoothly between the four around `(x, y)`. The lattice wraps around
/// every `period` cells, so a texture of `period * cell` texels tiles. Only `+`, `-`,
/// `*` and `/`, which IEEE 754 rounds correctly: the same result on every platform.
#[cfg(test)]
pub fn lattice_noise(x: u32, y: u32, cell: u32, period: u32, seed: u32) -> f32 {
    let (cx, cy) = (x / cell, y / cell);
    let (fx, fy) = (
        smooth((x % cell) as f32 / cell as f32),
        smooth((y % cell) as f32 / cell as f32),
    );
    let corner = |dx: u32, dy: u32| unit(hash((cx + dx) % period, (cy + dy) % period, seed));
    let top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * fx;
    let bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * fx;
    top + (bottom - top) * fy
}

/// [`lattice_noise`] at **signed** integer positions (milestone 7): the lattice point of
/// `x` is `x.div_euclid(cell)` and the position inside it `x.rem_euclid(cell)`, both right
/// for negative `x` (`/` and `%` round towards zero, and a negative position cast to `u32`
/// wraps near 2^32, which would put a cliff in the hills). No period: the lattice never
/// repeats. For non-negative positions it is exactly [`lattice_noise`] with no wrapping.
pub fn signed_lattice_noise(x: i64, y: i64, cell: u32, seed: u32) -> f32 {
    let cell = i64::from(cell);
    let (cx, cy) = (x.div_euclid(cell), y.div_euclid(cell));
    let (fx, fy) = (
        smooth(x.rem_euclid(cell) as f32 / cell as f32),
        smooth(y.rem_euclid(cell) as f32 / cell as f32),
    );
    // the hash takes the lattice point's bits: negative points wrap, which a hash minds not
    let corner = |dx: i64, dy: i64| unit(hash((cx + dx) as u32, (cy + dy) as u32, seed));
    let top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * fx;
    let bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * fx;
    top + (bottom - top) * fy
}

#[cfg(test)]
mod tests {
    use super::*;

    /// For non-negative positions the signed noise is milestone 5's, bit for bit.
    #[test]
    fn signed_noise_is_the_unsigned_one_at_non_negative_positions() {
        for (x, y) in [(0, 0), (5, 300), (127, 128), (1000, 77), (64, 64)] {
            for cell in [32, 64, 128] {
                assert_eq!(
                    signed_lattice_noise(i64::from(x), i64::from(y), cell, 11).to_bits(),
                    lattice_noise(x, y, cell, u32::MAX, 11).to_bits(),
                    "({x}, {y}) every {cell}"
                );
            }
        }
    }

    /// Continuous at negative positions and across 0: neighbors never differ by more than
    /// the noise's steepest step (smoothstep's slope is at most 1.5 per lattice cell), where
    /// a wrapped lattice would jump by up to 1.
    #[test]
    fn signed_noise_is_continuous_at_negative_positions_and_across_zero() {
        for cell in [32_u32, 64, 128] {
            let bound = 1.5 / cell as f32 + 1e-6;
            for y in [-300_i64, -129, -1, 0, 77] {
                for x in -600_i64..600 {
                    let (a, b) = (
                        signed_lattice_noise(x, y, cell, 12),
                        signed_lattice_noise(x + 1, y, cell, 12),
                    );
                    assert!(
                        (a - b).abs() <= bound,
                        "x {x}, y {y}, every {cell}: {a} to {b}"
                    );
                    let (c, d) = (
                        signed_lattice_noise(y, x, cell, 12),
                        signed_lattice_noise(y, x + 1, cell, 12),
                    );
                    assert!(
                        (c - d).abs() <= bound,
                        "y {x}, x {y}, every {cell}: {c} to {d}"
                    );
                }
            }
        }
    }
}
