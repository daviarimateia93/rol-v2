//! A heightmap: the heights of the ground on a square grid, and the ground's height and
//! normal anywhere inside it.
//!
//! - **Samples**: one height every `spacing` meters, in rows. Sample `(i, j)` sits at
//!   `corner + (i * spacing, j * spacing)` in the world's x and z: the first sample is the
//!   corner, a row runs along +x and the rows follow each other along +z. An image maps
//!   the same way: its columns along +x and its rows, top to bottom, along +z.
//! - **A cell of N meters has N / spacing + 1 samples per side**: the last row of one
//!   cell and the first row of the next are the same line on the ground (milestone 5,
//!   D1: 256 m at 1 m spacing, 257 x 257 samples; 2^n + 1 halves exactly, which the
//!   terrain LOD of milestone 8 needs).
//! - **The surface is the triangles the mesh draws**: every grid square is split into two
//!   triangles along the same diagonal, from sample `(i, j)` to `(i + 1, j + 1)`, and the
//!   height between samples lies on the plane of the triangle containing the point. A
//!   bilinear blend of the four samples would be a different, curved surface, and a
//!   character standing on the query would float above or sink into what is drawn.
//!   [`Heightmap::triangles`] gives the mesh the same split.

use std::fmt;

use glam::{Vec2, Vec3};

/// How 16-bit samples (a heightmap file) become meters: `base + sample * step`.
///
/// With `step` a power of two and `base` a multiple of it, every height is exactly
/// representable in `f32` (16 integer bits of sample and the step's fractional bits fit
/// in the 24-bit mantissa), so the conversion gives the same bits on every platform and
/// height 0 can be exactly 0. A linear map of 0..65535 onto a range such as -64..192 m
/// would not: height 0 would fall at sample 16 383.75 (milestone 5, D2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeightEncoding {
    /// The height of sample 0, in meters.
    pub base: f32,
    /// Meters per sample step.
    pub step: f32,
}

impl HeightEncoding {
    /// The height of a sample, in meters.
    pub fn height(self, sample: u16) -> f32 {
        self.base + f32::from(sample) * self.step
    }
}

/// Why samples cannot make a heightmap.
#[derive(Debug, Clone, PartialEq)]
pub enum HeightmapError {
    /// A heightmap covers a square cell.
    NotSquare { width: u32, depth: u32 },
    /// At least 2 x 2 samples: one grid square.
    TooSmall { width: u32, depth: u32 },
    /// The number of samples given is not `width * depth`.
    SampleCount { expected: usize, found: usize },
    /// The spacing between samples must be a positive, finite number of meters.
    BadSpacing(f32),
    /// The corner must be a finite position.
    BadCorner(Vec2),
    /// A height is infinite or not a number.
    NotFinite { index: usize },
    /// The bordered heights are not `(side + 2)^2`.
    BorderCount { expected: usize, found: usize },
}

impl fmt::Display for HeightmapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotSquare { width, depth } => write!(
                f,
                "the heightmap is {width} x {depth} samples: it must be square"
            ),
            Self::TooSmall { width, depth } => write!(
                f,
                "the heightmap is {width} x {depth} samples: it needs at least 2 x 2"
            ),
            Self::SampleCount { expected, found } => write!(
                f,
                "the heightmap needs {expected} samples for its size, {found} were given"
            ),
            Self::BadSpacing(spacing) => write!(
                f,
                "the spacing between samples must be a positive number of meters, got {spacing}"
            ),
            Self::BadCorner(corner) => {
                write!(f, "the heightmap's corner must be finite, got {corner}")
            }
            Self::NotFinite { index } => write!(f, "height number {index} is not finite"),
            Self::BorderCount { expected, found } => write!(
                f,
                "a heightmap with a one-sample border needs {expected} heights, {found} were given"
            ),
        }
    }
}

impl std::error::Error for HeightmapError {}

/// Which of the two triangles of a grid square: the one with the square's +x corner
/// `(i + 1, j)`, or the one with its +z corner `(i, j + 1)`. Both share the diagonal from
/// `(i, j)` to `(i + 1, j + 1)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Half {
    PlusX,
    PlusZ,
}

impl Half {
    /// The half containing the point at `(fx, fz)` inside its square (each 0 to 1).
    /// Points on the diagonal belong to both; `PlusX` is chosen.
    pub(crate) fn of(fx: f32, fz: f32) -> Self {
        if fx >= fz { Self::PlusX } else { Self::PlusZ }
    }

    /// The triangle's three samples, as offsets from the square's `(i, j)`, with the
    /// point's barycentric weight on each (how much each corner counts at that point; the
    /// three add up to 1, and the height there is the same blend of the corner heights).
    pub(crate) fn corners(self, fx: f32, fz: f32) -> [((u32, u32), f32); 3] {
        match self {
            Self::PlusX => [((0, 0), 1.0 - fx), ((1, 0), fx - fz), ((1, 1), fz)],
            Self::PlusZ => [((0, 0), 1.0 - fz), ((0, 1), fz - fx), ((1, 1), fx)],
        }
    }
}

/// The gradients (dh/dx, dh/dz) of the two drawn triangles of a grid square, from its four
/// corner heights (`h00` at `(i, j)`, `h10` at `(i + 1, j)`, `h01` at `(i, j + 1)`, `h11` at
/// `(i + 1, j + 1)`) and the spacing between samples: `[the +x triangle, the +z triangle]`.
///
/// A gradient is how much the ground rises per meter along x and along z. Its length is the
/// triangle's slope as rise over run (the tangent of its angle with the horizontal), and its
/// flat normal is `(-dh/dx, 1, -dh/dz)` normalized. The one definition of a triangle's slope,
/// shared by [`Heightmap::gradient`], the walking rule (`rol-sim`) and the terrain generator.
pub fn square_gradients(h00: f32, h10: f32, h01: f32, h11: f32, spacing: f32) -> [Vec2; 2] {
    [
        // the +x triangle (00, 10, 11): along x from 00 to 10, along z from 10 to 11
        Vec2::new((h10 - h00) / spacing, (h11 - h10) / spacing),
        // the +z triangle (00, 01, 11): along x from 01 to 11, along z from 00 to 01
        Vec2::new((h11 - h01) / spacing, (h01 - h00) / spacing),
    ]
}

/// The heights of one square cell of ground (see the module's documentation).
#[derive(Debug, Clone, PartialEq)]
pub struct Heightmap {
    /// Samples per side.
    side: u32,
    /// Meters between neighbor samples.
    spacing: f32,
    /// World (x, z) of sample (0, 0).
    corner: Vec2,
    /// World heights in meters, row by row (`j * side + i`).
    heights: Vec<f32>,
    /// The same heights with one ring of the neighbor cells' samples around them
    /// (milestone 7, D4), `side + 2` per row, or `None`: only the vertex normals on the
    /// edge read the ring.
    bordered: Option<Vec<f32>>,
    min_height: f32,
    max_height: f32,
}

impl Heightmap {
    /// A heightmap of `width` x `depth` samples, `spacing` meters apart, its first sample at
    /// world `(corner.x, corner.y)` in x and z, with these heights in meters (row by row).
    pub fn new(
        width: u32,
        depth: u32,
        spacing: f32,
        corner: Vec2,
        heights: Vec<f32>,
    ) -> Result<Self, HeightmapError> {
        if width < 2 || depth < 2 {
            return Err(HeightmapError::TooSmall { width, depth });
        }
        if width != depth {
            return Err(HeightmapError::NotSquare { width, depth });
        }
        let expected = width as usize * depth as usize;
        if heights.len() != expected {
            return Err(HeightmapError::SampleCount {
                expected,
                found: heights.len(),
            });
        }
        if !(spacing.is_finite() && spacing > 0.0) {
            return Err(HeightmapError::BadSpacing(spacing));
        }
        if !corner.is_finite() {
            return Err(HeightmapError::BadCorner(corner));
        }
        if let Some(index) = heights.iter().position(|height| !height.is_finite()) {
            return Err(HeightmapError::NotFinite { index });
        }
        let (min_height, max_height) = heights
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), &h| {
                (low.min(h), high.max(h))
            });
        Ok(Self {
            side: width,
            spacing,
            corner,
            heights,
            bordered: None,
            min_height,
            max_height,
        })
    }

    /// A heightmap of `side` x `side` samples whose heights come with a **one-sample
    /// border**: `bordered` holds `(side + 2)^2` heights, row by row, the heightmap's own
    /// with one ring of its neighbors' samples around them (row `-1` first, column `-1`
    /// first in each row). The queries answer on the `side` x `side` core; the ring only
    /// gives the edge samples their central-difference normals, the same in both cells
    /// sharing the edge (milestone 7, D4).
    pub fn with_border(
        side: u32,
        spacing: f32,
        corner: Vec2,
        bordered: Vec<f32>,
    ) -> Result<Self, HeightmapError> {
        let outer = side as usize + 2;
        if bordered.len() != outer * outer {
            return Err(HeightmapError::BorderCount {
                expected: outer * outer,
                found: bordered.len(),
            });
        }
        if let Some(index) = bordered.iter().position(|height| !height.is_finite()) {
            return Err(HeightmapError::NotFinite { index });
        }
        let core = (1..=side as usize)
            .flat_map(|j| {
                bordered[j * outer + 1..j * outer + 1 + side as usize]
                    .iter()
                    .copied()
            })
            .collect();
        let mut map = Self::new(side, side, spacing, corner, core)?;
        map.bordered = Some(bordered);
        Ok(map)
    }

    /// Whether the heightmap carries its neighbors' ring of samples.
    pub fn has_border(&self) -> bool {
        self.bordered.is_some()
    }

    /// A heightmap from 16-bit samples (as a heightmap file stores them), turned into
    /// meters by `encoding`.
    pub fn from_samples(
        width: u32,
        depth: u32,
        spacing: f32,
        corner: Vec2,
        samples: &[u16],
        encoding: HeightEncoding,
    ) -> Result<Self, HeightmapError> {
        let heights = samples
            .iter()
            .map(|&sample| encoding.height(sample))
            .collect();
        Self::new(width, depth, spacing, corner, heights)
    }

    /// Flat ground at `height`: what a cell shows when its heightmap cannot be loaded.
    pub fn flat(
        side: u32,
        spacing: f32,
        corner: Vec2,
        height: f32,
    ) -> Result<Self, HeightmapError> {
        let count = side as usize * side as usize;
        Self::new(side, side, spacing, corner, vec![height; count])
    }

    /// Samples per side.
    pub fn side(&self) -> u32 {
        self.side
    }

    /// Meters between neighbor samples.
    pub fn spacing(&self) -> f32 {
        self.spacing
    }

    /// World (x, z) of the first sample.
    pub fn corner(&self) -> Vec2 {
        self.corner
    }

    /// The length of a side, in meters.
    pub fn size(&self) -> f32 {
        (self.side - 1) as f32 * self.spacing
    }

    /// The lowest and highest heights, in meters.
    pub fn height_range(&self) -> (f32, f32) {
        (self.min_height, self.max_height)
    }

    /// Every height, row by row (`j * side + i`).
    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    /// The height of sample `(i, j)`: column `i` along +x, row `j` along +z.
    pub fn sample(&self, i: u32, j: u32) -> f32 {
        assert!(
            i < self.side && j < self.side,
            "sample ({i}, {j}) outside a {} x {} heightmap",
            self.side,
            self.side
        );
        self.heights[(j * self.side + i) as usize]
    }

    /// World position of sample `(i, j)`, on the ground.
    pub fn sample_position(&self, i: u32, j: u32) -> Vec3 {
        Vec3::new(
            self.corner.x + i as f32 * self.spacing,
            self.sample(i, j),
            self.corner.y + j as f32 * self.spacing,
        )
    }

    /// The grid square containing world `(x, z)` and the point's position inside it
    /// (`fx`, `fz`, each 0 to 1), or `None` outside the heightmap. The heightmap's edges are
    /// inside: the last square holds its far edge.
    fn locate(&self, x: f32, z: f32) -> Option<(u32, u32, f32, f32)> {
        let last = (self.side - 1) as f32;
        let u = (x - self.corner.x) / self.spacing;
        let w = (z - self.corner.y) / self.spacing;
        // `contains` is false for NaN too
        if !(0.0..=last).contains(&u) || !(0.0..=last).contains(&w) {
            return None;
        }
        let (i, j) = (
            (u.floor() as u32).min(self.side - 2),
            (w.floor() as u32).min(self.side - 2),
        );
        Some((i, j, u - i as f32, w - j as f32))
    }

    /// The height of the ground at world `(x, z)`: the sample's height on a sample, the
    /// plane of the drawn triangle between samples, `None` outside the heightmap.
    pub fn height(&self, x: f32, z: f32) -> Option<f32> {
        let (i, j, fx, fz) = self.locate(x, z)?;
        Some(self.triangle_height(i, j, Half::of(fx, fz), fx, fz))
    }

    /// The height at `(fx, fz)` on the plane of one triangle of square `(i, j)`. Valid
    /// outside the triangle too (the plane goes on), which the raycast relies on.
    pub(crate) fn triangle_height(&self, i: u32, j: u32, half: Half, fx: f32, fz: f32) -> f32 {
        half.corners(fx, fz)
            .iter()
            .map(|&((di, dj), weight)| weight * self.sample(i + di, j + dj))
            .sum()
    }

    /// How steep the ground is at world `(x, z)`, or `None` outside: the gradient
    /// (dh/dx, dh/dz) of the drawn triangle containing the point, the plane [`Self::height`]
    /// lies on (see [`square_gradients`]). On a sample or an edge shared by two triangles it
    /// is the gradient of the triangle [`Self::height`] uses there, so the query has one
    /// answer everywhere. This is the slope gameplay judges (milestone 6, D2); the lighting
    /// uses the smoothed [`Self::normal`].
    pub fn gradient(&self, x: f32, z: f32) -> Option<Vec2> {
        let (i, j, fx, fz) = self.locate(x, z)?;
        Some(self.triangle_gradient(i, j, fx >= fz))
    }

    pub(crate) fn triangle_gradient(&self, i: u32, j: u32, plus_x: bool) -> Vec2 {
        let [gradient_x, gradient_z] = square_gradients(
            self.sample(i, j),
            self.sample(i + 1, j),
            self.sample(i, j + 1),
            self.sample(i + 1, j + 1),
            self.spacing,
        );
        if plus_x { gradient_x } else { gradient_z }
    }

    /// The flat normal of the drawn triangle at world `(x, z)`, or `None` outside: the
    /// normal of the plane [`Self::height`] lies on, from [`Self::gradient`]. Gameplay's
    /// normal; [`Self::normal`] is the lighting's.
    pub fn flat_normal(&self, x: f32, z: f32) -> Option<Vec3> {
        let gradient = self.gradient(x, z)?;
        Some(Vec3::new(-gradient.x, 1.0, -gradient.y).normalize())
    }

    /// The normal at sample `(i, j)`, from the slope of the heights around it: **central
    /// differences**, the height difference between the samples on either side divided by
    /// their distance (exact on any plane). On the heightmap's edge the sample beyond is
    /// the border's ([`Self::with_border`]), so two cells sharing an edge give its samples
    /// the same normal, bit for bit; without a border the difference there is one-sided.
    /// This is the normal the mesh's vertex there gets.
    pub fn sample_normal(&self, i: u32, j: u32) -> Vec3 {
        let slope =
            |before: f32, after: f32, steps: u32| (after - before) / (steps as f32 * self.spacing);
        let (slope_x, slope_z) = if let Some(bordered) = &self.bordered {
            let outer = (self.side + 2) as usize;
            let at = |bi: usize, bj: usize| bordered[bj * outer + bi];
            let (bi, bj) = (i as usize + 1, j as usize + 1);
            (
                slope(at(bi - 1, bj), at(bi + 1, bj), 2),
                slope(at(bi, bj - 1), at(bi, bj + 1), 2),
            )
        } else {
            let last = self.side - 1;
            let (left, right) = (i.saturating_sub(1), (i + 1).min(last));
            let (back, front) = (j.saturating_sub(1), (j + 1).min(last));
            (
                slope(self.sample(left, j), self.sample(right, j), right - left),
                slope(self.sample(i, back), self.sample(i, front), front - back),
            )
        };
        // the surface y = h(x, z) has the normal (-dh/dx, 1, -dh/dz), normalized
        Vec3::new(-slope_x, 1.0, -slope_z).normalize()
    }

    /// The surface normal at world `(x, z)` as the GPU shows it, or `None` outside: the
    /// three vertex normals ([`Self::sample_normal`]) of the triangle containing the point,
    /// blended by the point's barycentric weights and normalized, as the rasterizer's
    /// interpolation and the fragment shader's `normalize` do. The flat normal of the
    /// triangle itself, which matches [`Self::height`], is [`Self::flat_normal`]: what
    /// gameplay judges slopes by.
    pub fn normal(&self, x: f32, z: f32) -> Option<Vec3> {
        let (i, j, fx, fz) = self.locate(x, z)?;
        Some(self.blended_normal(i, j, fx, fz))
    }

    pub(crate) fn blended_normal(&self, i: u32, j: u32, fx: f32, fz: f32) -> Vec3 {
        Half::of(fx, fz)
            .corners(fx, fz)
            .iter()
            .map(|&((di, dj), weight)| weight * self.sample_normal(i + di, j + dj))
            .sum::<Vec3>()
            .normalize()
    }

    /// The normal at world `(x, z)` with the point clamped into the heightmap (for points
    /// a rounding error outside its edge).
    pub(crate) fn clamped_normal(&self, x: f32, z: f32) -> Vec3 {
        let size = self.size();
        let x = (x - self.corner.x).clamp(0.0, size) + self.corner.x;
        let z = (z - self.corner.y).clamp(0.0, size) + self.corner.y;
        self.normal(x, z).unwrap_or(Vec3::Y)
    }

    /// The mesh's triangles: three sample indices each (`j * side + i`), counter-clockwise
    /// seen from above, two per grid square split along the same diagonal as
    /// [`Self::height`] (from `(i, j)` to `(i + 1, j + 1)`). The terrain LOD of milestone 8
    /// must keep this diagonal.
    pub fn triangles(&self) -> impl Iterator<Item = [u32; 3]> + 'static {
        Self::grid_triangles(self.side)
    }

    /// [`Self::triangles`] for any heightmap of `side` samples per side: every cell of a
    /// region has the same ones, so they share one index buffer (milestone 7).
    pub fn grid_triangles(side: u32) -> impl Iterator<Item = [u32; 3]> + 'static {
        (0..side.saturating_sub(1)).flat_map(move |j| {
            (0..side - 1).flat_map(move |i| {
                let index = |di: u32, dj: u32| (j + dj) * side + i + di;
                // seen from above (looking down -y), x to the right and +z downwards:
                // (0,0) -> (1,1) -> (1,0) and (0,0) -> (0,1) -> (1,1) turn counter-clockwise
                [
                    [index(0, 0), index(1, 1), index(1, 0)],
                    [index(0, 0), index(0, 1), index(1, 1)],
                ]
            })
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A heightmap whose heights come from `f(x, z)` at each sample's world position.
    pub(crate) fn from_function(
        side: u32,
        spacing: f32,
        corner: Vec2,
        f: impl Fn(f32, f32) -> f32,
    ) -> Heightmap {
        let heights = (0..side * side)
            .map(|index| {
                let (i, j) = (index % side, index / side);
                f(corner.x + i as f32 * spacing, corner.y + j as f32 * spacing)
            })
            .collect();
        Heightmap::new(side, side, spacing, corner, heights).expect("valid")
    }

    /// A 3 x 3 heightmap with known samples, corner at (10, 20), spacing 2 m.
    fn known() -> Heightmap {
        #[rustfmt::skip]
        let heights = vec![
            0.0, 1.0, 2.0,
            4.0, 8.0, 3.0,
            -1.0, 5.0, 6.0,
        ];
        Heightmap::new(3, 3, 2.0, Vec2::new(10.0, 20.0), heights).expect("valid")
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn heights_at_the_samples_are_the_samples() {
        let map = known();
        for j in 0..3 {
            for i in 0..3 {
                let position = map.sample_position(i, j);
                assert_eq!(
                    map.height(position.x, position.z),
                    Some(map.sample(i, j)),
                    "sample ({i}, {j})"
                );
            }
        }
        // rows along +z, columns along +x
        assert_eq!(map.sample(2, 0), 2.0);
        assert_eq!(map.sample(0, 2), -1.0);
        assert_eq!(map.sample_position(1, 2), Vec3::new(12.0, 5.0, 24.0));
        assert_eq!(map.size(), 4.0);
        assert_eq!(map.height_range(), (-1.0, 8.0));
    }

    /// Between samples the height lies on the plane of the triangle the mesh draws there,
    /// in both triangles and on the diagonal.
    #[test]
    fn height_between_samples_lies_on_the_drawn_triangle() {
        let map = known();
        // square (0, 0): samples h00 = 0, h10 = 1, h01 = 4, h11 = 8, corner (10, 20)
        let plane = |a: Vec3, b: Vec3, c: Vec3, x: f32, z: f32| {
            let normal = (b - a).cross(c - a);
            a.y - (normal.x * (x - a.x) + normal.z * (z - a.z)) / normal.y
        };
        let (p00, p10, p01, p11) = (
            map.sample_position(0, 0),
            map.sample_position(1, 0),
            map.sample_position(0, 1),
            map.sample_position(1, 1),
        );
        // the +x triangle (fx > fz) and the +z triangle (fz > fx)
        for (fx, fz) in [(0.7, 0.2), (0.9, 0.85), (0.5, 0.0)] {
            let (x, z) = (10.0 + 2.0 * fx, 20.0 + 2.0 * fz);
            let expected = plane(p00, p11, p10, x, z);
            assert!(
                close(map.height(x, z).expect("inside"), expected),
                "({fx}, {fz})"
            );
        }
        for (fx, fz) in [(0.2, 0.7), (0.0, 0.5), (0.85, 0.9)] {
            let (x, z) = (10.0 + 2.0 * fx, 20.0 + 2.0 * fz);
            let expected = plane(p00, p01, p11, x, z);
            assert!(
                close(map.height(x, z).expect("inside"), expected),
                "({fx}, {fz})"
            );
        }
        // on the diagonal both planes agree: the straight line from h00 to h11
        for f in [0.25, 0.5, 0.75] {
            let height = map.height(10.0 + 2.0 * f, 20.0 + 2.0 * f).expect("inside");
            assert!(close(height, 8.0 * f), "diagonal at {f}: {height}");
        }
        // not a bilinear blend: at the square's center the bilinear value is 3.25
        assert!(close(map.height(11.0, 21.0).expect("inside"), 4.0));
    }

    #[test]
    fn outside_the_heightmap_there_is_no_height() {
        let map = known();
        for (x, z) in [
            (9.99, 21.0),
            (14.01, 21.0),
            (11.0, 19.99),
            (11.0, 24.01),
            (f32::NAN, 21.0),
            (11.0, f32::INFINITY),
        ] {
            assert_eq!(map.height(x, z), None, "({x}, {z})");
            assert_eq!(map.normal(x, z), None, "({x}, {z})");
        }
        // the far edges are inside
        assert_eq!(map.height(14.0, 24.0), Some(6.0));
        assert_eq!(map.height(14.0, 22.0), Some(3.0));
    }

    #[test]
    fn bad_sizes_and_counts_are_refused_with_descriptive_errors() {
        let corner = Vec2::ZERO;
        let error = Heightmap::new(3, 3, 1.0, corner, vec![0.0; 8]).expect_err("8 of 9");
        assert_eq!(
            error,
            HeightmapError::SampleCount {
                expected: 9,
                found: 8
            }
        );
        let message = error.to_string();
        assert!(message.contains('9') && message.contains('8'), "{message}");

        let error = Heightmap::new(3, 4, 1.0, corner, vec![0.0; 12]).expect_err("not square");
        assert_eq!(error, HeightmapError::NotSquare { width: 3, depth: 4 });
        assert!(error.to_string().contains("square"), "{error}");

        for (width, depth) in [(1, 1), (1, 2), (0, 0)] {
            let count = (width * depth) as usize;
            let error =
                Heightmap::new(width, depth, 1.0, corner, vec![0.0; count]).expect_err("too small");
            assert_eq!(error, HeightmapError::TooSmall { width, depth });
            assert!(error.to_string().contains("2 x 2"), "{error}");
        }

        for spacing in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            let error = Heightmap::new(2, 2, spacing, corner, vec![0.0; 4]).expect_err("spacing");
            assert!(matches!(error, HeightmapError::BadSpacing(_)), "{error:?}");
        }
        let error =
            Heightmap::new(2, 2, 1.0, corner, vec![0.0, f32::NAN, 0.0, 0.0]).expect_err("NaN");
        assert_eq!(error, HeightmapError::NotFinite { index: 1 });
        let error =
            Heightmap::new(2, 2, 1.0, Vec2::new(f32::NAN, 0.0), vec![0.0; 4]).expect_err("corner");
        assert!(matches!(error, HeightmapError::BadCorner(_)), "{error:?}");
    }

    /// `base + sample * step` with a power-of-two step and a base that is a multiple of
    /// it: every sample is an exact `f32`, and the test cell's base and step put height 0
    /// exactly on sample 16 384.
    #[test]
    fn samples_become_exact_meters() {
        let encoding = HeightEncoding {
            base: -64.0,
            step: 1.0 / 256.0,
        };
        assert_eq!(encoding.height(16_384), 0.0);
        assert_eq!(encoding.height(0), -64.0);
        assert_eq!(encoding.height(65_535), 192.0 - 1.0 / 256.0);
        for sample in (0..=u16::MAX).step_by(97) {
            let exact = -64.0 + f64::from(sample) / 256.0;
            assert_eq!(f64::from(encoding.height(sample)), exact, "sample {sample}");
        }

        let samples = [16_384, 16_384 + 256, 16_384 - 512, 16_384 + 1];
        let map =
            Heightmap::from_samples(2, 2, 1.0, Vec2::ZERO, &samples, encoding).expect("valid");
        assert_eq!(map.heights(), [0.0, 1.0, -2.0, 1.0 / 256.0]);
        let error = Heightmap::from_samples(2, 2, 1.0, Vec2::ZERO, &samples[..3], encoding)
            .expect_err("3 of 4");
        assert_eq!(
            error,
            HeightmapError::SampleCount {
                expected: 4,
                found: 3
            }
        );
    }

    #[test]
    fn flat_heightmap_is_flat_and_faces_up() {
        let map = Heightmap::flat(5, 1.0, Vec2::new(-2.0, -2.0), 3.0).expect("valid");
        assert_eq!(map.height(0.3, -1.7), Some(3.0));
        assert_eq!(map.normal(0.3, -1.7), Some(Vec3::Y));
        for j in 0..5 {
            for i in 0..5 {
                assert_eq!(map.sample_normal(i, j), Vec3::Y);
            }
        }
    }

    /// Central differences are exact on a plane, and so are the one-sided differences on
    /// the edge: every sample of a tilted plane gets the plane's normal.
    #[test]
    fn normals_of_a_tilted_plane_are_exact_everywhere_including_the_edges() {
        let (a, b) = (0.3, -0.7);
        let map = from_function(6, 1.5, Vec2::new(-4.0, 2.0), |x, z| a * x + b * z + 1.0);
        let expected = Vec3::new(-a, 1.0, -b).normalize();
        for j in 0..6 {
            for i in 0..6 {
                let normal = map.sample_normal(i, j);
                assert!(
                    normal.distance(expected) < 1e-5,
                    "({i}, {j}): {normal} vs {expected}"
                );
            }
        }
        // and between samples
        let normal = map.normal(-1.3, 4.4).expect("inside");
        assert!(normal.distance(expected) < 1e-5);
    }

    /// With a border, the edge samples get central differences from the ring: on a ridge
    /// along the edge the normal faces up, where the one-sided difference tilts it.
    #[test]
    fn a_border_gives_the_edge_samples_central_normals() {
        // 5 x 5 bordered heights of a 3 x 3 heightmap: a ridge along x = 0 (column 1)
        let bordered: Vec<f32> = (0..25)
            .map(|index| if index % 5 == 1 { 2.0 } else { 0.0 })
            .collect();
        let map = Heightmap::with_border(3, 1.0, Vec2::ZERO, bordered).expect("valid");
        assert!(map.has_border());
        // the core is the inner 3 x 3
        assert_eq!(map.heights(), [2.0, 0.0, 0.0, 2.0, 0.0, 0.0, 2.0, 0.0, 0.0]);
        assert_eq!(map.sample_normal(0, 1), Vec3::Y);
        // sample (1, 1): (0 - 2) / 2 along x
        let inner = map.sample_normal(1, 1);
        assert!(inner.distance(Vec3::new(1.0, 1.0, 0.0).normalize()) < 1e-6);
        let error = Heightmap::with_border(3, 1.0, Vec2::ZERO, vec![0.0; 9]).expect_err("9");
        assert_eq!(
            error,
            HeightmapError::BorderCount {
                expected: 25,
                found: 9
            }
        );
        assert!(error.to_string().contains("25"), "{error}");
    }

    #[test]
    fn edge_normals_are_one_sided_and_inner_ones_central() {
        // a ridge along x = 1: heights 0, 2, 0 across x
        let map = from_function(3, 1.0, Vec2::ZERO, |x, _| if x == 1.0 { 2.0 } else { 0.0 });
        // inner sample: central difference (0 - 0) / 2 = 0, facing up
        assert_eq!(map.sample_normal(1, 1), Vec3::Y);
        // left edge: one-sided (2 - 0) / 1 = 2, so (-2, 1, 0) normalized
        let left = map.sample_normal(0, 1);
        assert!(left.distance(Vec3::new(-2.0, 1.0, 0.0).normalize()) < 1e-6);
        let right = map.sample_normal(2, 1);
        assert!(right.distance(Vec3::new(2.0, 1.0, 0.0).normalize()) < 1e-6);
    }

    /// Between samples the normal is what the GPU shows: the barycentric blend of the
    /// triangle's three vertex normals, normalized.
    #[test]
    fn normal_between_samples_is_the_blend_of_its_triangle_vertex_normals() {
        let map = known();
        let n = |i, j| map.sample_normal(i, j);
        // the +x triangle of square (1, 0): corners (1,0), (2,0), (2,1)
        let (fx, fz) = (0.6, 0.25);
        let expected = ((1.0 - fx) * n(1, 0) + (fx - fz) * n(2, 0) + fz * n(2, 1)).normalize();
        let found = map
            .normal(12.0 + 2.0 * fx, 20.0 + 2.0 * fz)
            .expect("inside");
        assert!(found.distance(expected) < 1e-6, "{found} vs {expected}");
        // the +z triangle of square (0, 1): corners (0,1), (0,2), (1,2)
        let (fx, fz) = (0.1, 0.8);
        let expected = ((1.0 - fz) * n(0, 1) + (fz - fx) * n(0, 2) + fx * n(1, 2)).normalize();
        let found = map
            .normal(10.0 + 2.0 * fx, 22.0 + 2.0 * fz)
            .expect("inside");
        assert!(found.distance(expected) < 1e-6, "{found} vs {expected}");
        // at a sample it is that sample's normal
        let at = map.sample_position(1, 1);
        assert!(map.normal(at.x, at.z).expect("inside").distance(n(1, 1)) < 1e-6);
    }

    /// On a plane every triangle has the plane's gradient, exactly (the heights are small
    /// integers, so every difference is exact).
    #[test]
    fn gradient_of_a_plane_is_exact() {
        let flat = Heightmap::flat(4, 1.0, Vec2::ZERO, 7.0).expect("valid");
        assert_eq!(flat.gradient(1.3, 2.7), Some(Vec2::ZERO));
        assert_eq!(flat.flat_normal(1.3, 2.7), Some(Vec3::Y));

        let tilted = from_function(5, 2.0, Vec2::new(-4.0, 0.0), |x, z| 3.0 * x - 2.0 * z + 1.0);
        for (x, z) in [(-3.5, 0.5), (-2.9, 1.0), (0.0, 0.0), (3.9, 7.2), (4.0, 8.0)] {
            assert_eq!(
                tilted.gradient(x, z),
                Some(Vec2::new(3.0, -2.0)),
                "({x}, {z})"
            );
        }
        let expected = Vec3::new(-3.0, 1.0, 2.0).normalize();
        let normal = tilted.flat_normal(1.0, 1.0).expect("inside");
        assert!(normal.distance(expected) < 1e-6, "{normal} vs {expected}");
    }

    /// In a square whose two triangles differ, each point gets its own triangle's gradient,
    /// the flat normal is perpendicular to its triangle's edges, and the height query agrees
    /// with that plane. On the diagonal the +x triangle wins, as for the height.
    #[test]
    fn each_triangle_of_a_square_has_its_own_gradient() {
        let map = known();
        // square (0, 0): h00 = 0, h10 = 1, h01 = 4, h11 = 8, spacing 2
        let (p00, p10, p01, p11) = (
            map.sample_position(0, 0),
            map.sample_position(1, 0),
            map.sample_position(0, 1),
            map.sample_position(1, 1),
        );
        let plus_x = Vec2::new((1.0 - 0.0) / 2.0, (8.0 - 1.0) / 2.0);
        let plus_z = Vec2::new((8.0 - 4.0) / 2.0, (4.0 - 0.0) / 2.0);
        assert_eq!(map.gradient(11.4, 20.4), Some(plus_x));
        assert_eq!(map.gradient(10.4, 21.4), Some(plus_z));
        // on the diagonal and on the square's corner: the +x triangle, like `height`
        assert_eq!(map.gradient(11.0, 21.0), Some(plus_x));
        assert_eq!(map.gradient(10.0, 20.0), Some(plus_x));

        for ((x, z), [a, b, c]) in [
            ((11.4, 20.4), [p00, p10, p11]),
            ((10.4, 21.4), [p00, p01, p11]),
        ] {
            let normal = map.flat_normal(x, z).expect("inside");
            for edge in [b - a, c - b, a - c] {
                assert!(
                    normal.dot(edge).abs() < 1e-5,
                    "({x}, {z}): {normal} . {edge}"
                );
            }
            // the height moves along the gradient: one small step in x and in z
            let gradient = map.gradient(x, z).expect("inside");
            let here = map.height(x, z).expect("inside");
            let along_x = map.height(x + 0.01, z).expect("inside") - here;
            let along_z = map.height(x, z + 0.01).expect("inside") - here;
            assert!(close(along_x, 0.01 * gradient.x), "({x}, {z}) along x");
            assert!(close(along_z, 0.01 * gradient.y), "({x}, {z}) along z");
        }
        assert_eq!(map.gradient(9.0, 21.0), None);
        assert_eq!(map.flat_normal(9.0, 21.0), None);
    }

    #[test]
    fn triangles_cover_every_square_counter_clockwise_from_above() {
        let map = known();
        let triangles: Vec<[u32; 3]> = map.triangles().collect();
        assert_eq!(triangles.len(), 2 * 2 * 2);
        let position = |index: u32| map.sample_position(index % 3, index / 3);
        for triangle in &triangles {
            let [a, b, c] = triangle.map(position);
            // counter-clockwise seen from above: the winding's normal points up
            assert!((b - a).cross(c - a).y > 0.0, "{triangle:?}");
            // and the triangle's center has the query's height on its plane
            let center = (a + b + c) / 3.0;
            let height = map.height(center.x, center.z).expect("inside");
            assert!(
                close(height, center.y),
                "{triangle:?}: {height} vs {}",
                center.y
            );
        }
    }
}
