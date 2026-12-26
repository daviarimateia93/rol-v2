//! The cooked impostor (milestone 11, D5, D6): a prop kind's pictures, baked by the cooker from
//! many directions, that the client draws far away as **one quad per copy** instead of the
//! mesh.
//!
//! **Hemi-octahedral impostors** (Ryan Brucks' octahedral impostors, over the upper hemisphere
//! only, D5 (a)): `frames x frames` pictures (**frames**), each looking at the prop's bounding
//! sphere from one direction, laid out in a square **atlas**. Which direction a frame shows
//! comes from the **hemi-octahedral map** ([`hemi_octahedral_decode`]): the upper hemisphere of
//! directions folded onto a diamond (`|a| + |b| <= 1`, a direction's x and z over the sum of its
//! three components' sizes), the diamond turned 45 degrees onto the square `[-1, 1]^2`. Straight
//! up is the square's center, the horizon its border. Frame `(i, j)` (column `i`, row `j` of the
//! atlas) shows the direction at the center of its cell of the square. Only `+ - * /` and a
//! square root: the cooker and the shader compute the same directions, no trigonometry.
//!
//! Each frame is an orthographic picture of the sphere: its right and up axes are
//! [`frame_basis`] of its direction, and the sphere's diameter spans the frame's **content**,
//! the frame without its **margin** of texels on every side (filled with the nearest
//! content's color, so neither bilinear filtering nor the mipmaps reach a neighbor frame).
//! A view between frames blends the three nearest ([`frame_blend`]).
//!
//! The atlases are cooked textures of their own (two keys): **color** (albedo, sRGB, the
//! coverage in alpha: BC7) and **normal** (the surface's normal in the prop's own space, `n *
//! 0.5 + 0.5`, linear BC7, its fourth channel unused: kept for a baked depth). Every level of
//! the chain is cooked; the client samples down to [`CookedImpostor::mip_limit`] only, the
//! deepest level where a frame keeps its texels apart from its neighbors'.
//!
//! The file, version 1, little-endian: magic `ROLIMPS\0`, the version (`u32`), the source's
//! stamp (`u64`), frames per side, frame size, margin, mip limit and the channels' layout (five
//! `u32`), the sphere's center (three `f32`) and radius (`f32`), then the color atlas's and the
//! normal atlas's keys (a length `u16` and UTF-8 bytes each).

use super::bytes::{CookedError, Reader, invalid, write_text};
use super::texture::MAX_TEXTURE_SIDE;

/// The cooked impostor format's version this crate reads and writes.
pub const IMPOSTOR_FORMAT_VERSION: u32 = 1;
const IMPOSTOR_MAGIC: &[u8; 8] = b"ROLIMPS\0";

/// How an impostor's atlases hold their channels: a value of the file's header, so adding a
/// baked depth (the normal atlas's fourth channel) is a re-cook with a new layout, not a new
/// format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImpostorChannels {
    /// Color: albedo (sRGB) and coverage (alpha). Normal: the normal in the prop's own space
    /// (`n * 0.5 + 0.5`), the fourth channel unused.
    AlbedoCoverageNormal = 1,
}

impl ImpostorChannels {
    fn from_u32(value: u32) -> Option<Self> {
        (value == 1).then_some(Self::AlbedoCoverageNormal)
    }
}

/// A cooked impostor: how its atlases are laid out, the sphere its frames span and its
/// atlases' keys.
#[derive(Debug, Clone, PartialEq)]
pub struct CookedImpostor {
    /// Frames per side of the atlas.
    pub frames: u32,
    /// Texels per side of a frame (a power of two), its margin included.
    pub frame_size: u32,
    /// Texels on every side of a frame's content, filled from it.
    pub margin: u32,
    /// The deepest mip level the client samples.
    pub mip_limit: u32,
    pub channels: ImpostorChannels,
    /// The bounding sphere the frames span, in the prop's own space.
    pub center: [f32; 3],
    pub radius: f32,
    /// The color atlas's key (a texture's source key: cooked to `.texture`).
    pub color: String,
    /// The normal atlas's key.
    pub normal: String,
    /// Which sources, settings and baker made it.
    pub source: u64,
}

impl CookedImpostor {
    /// Texels per side of the atlases.
    pub fn atlas_side(&self) -> u32 {
        self.frames * self.frame_size
    }

    /// Texels per side of a frame's content: the sphere's diameter.
    pub fn content(&self) -> u32 {
        self.frame_size - 2 * self.margin
    }

    /// Why it is not a valid impostor, if it is not.
    pub fn check(&self) -> Result<(), CookedError> {
        if self.frames == 0 {
            return Err(invalid("the impostor's frames", "no frame"));
        }
        if !self.frame_size.is_power_of_two() || self.frame_size < 4 {
            return Err(invalid(
                "the impostor's frame size",
                format!("{} is not a power of two of at least 4", self.frame_size),
            ));
        }
        if u64::from(self.frames) * u64::from(self.frame_size) > u64::from(MAX_TEXTURE_SIDE) {
            return Err(invalid(
                "the impostor's atlas",
                format!(
                    "{} frames of {} texels exceed {MAX_TEXTURE_SIDE} texels",
                    self.frames, self.frame_size
                ),
            ));
        }
        if self.margin * 2 >= self.frame_size {
            return Err(invalid(
                "the impostor's margin",
                format!(
                    "{} texels leave no content in a frame of {}",
                    self.margin, self.frame_size
                ),
            ));
        }
        if self.frame_size >> self.mip_limit == 0 {
            return Err(invalid(
                "the impostor's mip limit",
                format!(
                    "level {} is smaller than a texel of a frame of {}",
                    self.mip_limit, self.frame_size
                ),
            ));
        }
        if !self.center.iter().all(|value| value.is_finite())
            || !self.radius.is_finite()
            || self.radius <= 0.0
        {
            return Err(invalid(
                "the impostor's sphere",
                format!("{:?} and {} are no sphere", self.center, self.radius),
            ));
        }
        Ok(())
    }

    /// The file's bytes (see the module's documentation).
    ///
    /// # Panics
    ///
    /// If it is not valid (a cooker's bug).
    pub fn encode(&self) -> Vec<u8> {
        self.check().expect("a valid impostor");
        let mut out = Vec::new();
        out.extend_from_slice(IMPOSTOR_MAGIC);
        out.extend_from_slice(&IMPOSTOR_FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&self.source.to_le_bytes());
        for value in [
            self.frames,
            self.frame_size,
            self.margin,
            self.mip_limit,
            self.channels as u32,
        ] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for value in self.center.iter().chain([&self.radius]) {
            out.extend_from_slice(&value.to_le_bytes());
        }
        write_text(&mut out, &self.color);
        write_text(&mut out, &self.normal);
        out
    }

    /// Reads a cooked impostor; bad bytes are an error naming what is wrong.
    pub fn decode(bytes: &[u8]) -> Result<Self, CookedError> {
        let mut reader = Reader::new(bytes);
        reader.preamble(IMPOSTOR_MAGIC, "cooked impostor", IMPOSTOR_FORMAT_VERSION)?;
        let source = reader.u64("the source's stamp")?;
        let mut header = [0; 5];
        for value in &mut header {
            *value = reader.u32("the impostor's layout")?;
        }
        let channels = ImpostorChannels::from_u32(header[4]).ok_or_else(|| {
            invalid(
                "the impostor's channels",
                format!("layout {} is unknown", header[4]),
            )
        })?;
        let mut sphere = [0.0; 4];
        for value in &mut sphere {
            *value = reader.f32("the impostor's sphere")?;
        }
        let color = reader.text("the color atlas's key")?;
        let normal = reader.text("the normal atlas's key")?;
        reader.end("cooked impostor")?;
        let impostor = Self {
            frames: header[0],
            frame_size: header[1],
            margin: header[2],
            mip_limit: header[3],
            channels,
            center: [sphere[0], sphere[1], sphere[2]],
            radius: sphere[3],
            color,
            normal,
            source,
        };
        impostor.check()?;
        Ok(impostor)
    }
}

fn length(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn normalized(v: [f32; 3]) -> [f32; 3] {
    let l = length(v);
    [v[0] / l, v[1] / l, v[2] / l]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The point of the square `[-1, 1]^2` a direction of the upper hemisphere maps to (a
/// direction below the horizon is taken at the horizon: a tree uphill seen from below shows
/// its horizon frames). Straight up is `(0, 0)`, the horizon the square's border. CPU twin of
/// `hemi_octahedral_encode` in impostor.wgsl.
pub fn hemi_octahedral_encode(direction: [f32; 3]) -> [f32; 2] {
    let [x, y, z] = [direction[0], direction[1].max(0.0), direction[2]];
    let sum = x.abs() + y + z.abs();
    if sum <= 0.0 {
        return [0.0, 0.0];
    }
    let (a, b) = (x / sum, z / sum);
    [a + b, a - b]
}

/// The unit direction of the upper hemisphere a point of the square `[-1, 1]^2` stands for
/// (the inverse of [`hemi_octahedral_encode`]).
pub fn hemi_octahedral_decode(point: [f32; 2]) -> [f32; 3] {
    let (a, b) = ((point[0] + point[1]) * 0.5, (point[0] - point[1]) * 0.5);
    normalized([a, 1.0 - a.abs() - b.abs(), b])
}

/// The direction frame `(column, row)` of a `frames x frames` atlas shows: from the sphere's
/// center towards where the frame's picture was taken from.
pub fn frame_direction(frames: u32, column: u32, row: u32) -> [f32; 3] {
    let at = |index: u32| (index as f32 + 0.5) / frames as f32 * 2.0 - 1.0;
    hemi_octahedral_decode([at(column), at(row)])
}

/// A frame's right and up axes, seen from `direction` (unit): right is horizontal (up x the
/// direction), up completes them; straight up or down, right is +x. CPU twin of `frame_basis`
/// in impostor.wgsl.
pub fn frame_basis(direction: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let horizontal = [direction[2], 0.0, -direction[0]];
    let right = if length(horizontal) > 1e-6 {
        normalized(horizontal)
    } else {
        [1.0, 0.0, 0.0]
    };
    (right, cross(direction, right))
}

/// The three frames a view from `direction` (from the sphere's center towards the eye, in the
/// prop's own space, any length) blends and their weights (summing to 1). The view's point of
/// the square falls between four frame centers; the triangle of three of them containing it,
/// and its barycentric weights, are taken: a view exactly from a frame's direction shows that
/// frame alone. Outside the frame centers (near the horizon) the nearest ones are used. CPU twin
/// of `frame_blend` in impostor.wgsl.
pub fn frame_blend(frames: u32, direction: [f32; 3]) -> [((u32, u32), f32); 3] {
    let point = hemi_octahedral_encode(direction);
    let last = frames.saturating_sub(1) as f32;
    // the point in units of frames, frame centers on whole numbers
    let grid = point.map(|value| ((value * 0.5 + 0.5) * frames as f32 - 0.5).clamp(0.0, last));
    let base = grid.map(|value| value.floor().min((last - 1.0).max(0.0)));
    let [fx, fy] = [grid[0] - base[0], grid[1] - base[1]];
    let (bx, by) = (base[0] as u32, base[1] as u32);
    let next = |index: u32| (index + 1).min(frames - 1);
    if fx >= fy {
        [
            ((bx, by), 1.0 - fx),
            ((next(bx), by), fx - fy),
            ((next(bx), next(by)), fy),
        ]
    } else {
        [
            ((bx, by), 1.0 - fy),
            ((bx, next(by)), fy - fx),
            ((next(bx), next(by)), fx),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> CookedImpostor {
        CookedImpostor {
            frames: 8,
            frame_size: 64,
            margin: 8,
            mip_limit: 3,
            channels: ImpostorChannels::AlbedoCoverageNormal,
            center: [0.0, 2.3, 0.1],
            radius: 3.9,
            color: "props/tree/impostor-color.png".into(),
            normal: "props/tree/impostor-normal.png".into(),
            source: 42,
        }
    }

    /// `[check: impostor bake tests]`: the file round-trips; bad bytes and impossible layouts
    /// are refused naming what is wrong.
    #[test]
    fn an_impostor_round_trips_and_bad_bytes_are_refused() {
        let impostor = tree();
        assert_eq!((impostor.atlas_side(), impostor.content()), (512, 48));
        let bytes = impostor.encode();
        assert_eq!(&bytes[..8], IMPOSTOR_MAGIC);
        assert_eq!(CookedImpostor::decode(&bytes), Ok(impostor.clone()));
        let refused = |bytes: &[u8], text: &str| {
            let message = CookedImpostor::decode(bytes).expect_err(text).to_string();
            assert!(message.contains(text), "{message} should mention {text:?}");
        };
        refused(b"ROLMESH\0\x01\x00\x00\x00", "not a cooked impostor");
        let mut version = bytes.clone();
        version[8] = 2;
        refused(&version, "version 2");
        refused(&bytes[..40], "truncated");
        let mut longer = bytes.clone();
        longer.push(0);
        refused(&longer, "cooked impostor");
        let with = |field: usize, value: u32| {
            let mut bytes = bytes.clone();
            let at = 20 + 4 * field;
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
            bytes
        };
        refused(&with(0, 0), "no frame");
        refused(&with(1, 48), "not a power of two");
        refused(&with(0, 128), "exceed");
        refused(&with(2, 32), "no content");
        refused(&with(3, 7), "mip limit");
        refused(&with(4, 9), "layout 9");
        let mut radius = bytes.clone();
        radius[52..56].copy_from_slice(&(-1.0_f32).to_le_bytes());
        refused(&radius, "no sphere");
    }

    /// The hemi-octahedral map: straight up is the center, the horizon the border, the
    /// decode inverts the encode, and every frame looks from above the horizon.
    #[test]
    fn the_hemi_octahedral_map_folds_the_upper_hemisphere_onto_the_square() {
        assert_eq!(hemi_octahedral_encode([0.0, 1.0, 0.0]), [0.0, 0.0]);
        assert_eq!(hemi_octahedral_encode([1.0, 0.0, 0.0]), [1.0, 1.0]);
        assert_eq!(hemi_octahedral_encode([0.0, 0.0, 1.0]), [1.0, -1.0]);
        // below the horizon: taken at the horizon
        assert_eq!(hemi_octahedral_encode([1.0, -0.5, 0.0]), [1.0, 1.0]);
        for point in [
            [0.3, -0.2],
            [0.9, 0.95],
            [-0.5, 0.25],
            [0.0, 0.0],
            [-1.0, 1.0],
        ] {
            let direction = hemi_octahedral_decode(point);
            assert!((length(direction) - 1.0).abs() < 1e-6);
            assert!(direction[1] >= 0.0);
            let back = hemi_octahedral_encode(direction);
            assert!(
                (back[0] - point[0]).abs() < 1e-5 && (back[1] - point[1]).abs() < 1e-5,
                "{point:?} -> {direction:?} -> {back:?}"
            );
        }
        for row in 0..8 {
            for column in 0..8 {
                let direction = frame_direction(8, column, row);
                assert!(direction[1] > 0.1, "{column} {row}: {direction:?}");
            }
        }
    }

    /// A frame's basis is right-handed and orthonormal, right horizontal; seen from +z, right
    /// is +x and up is +y.
    #[test]
    fn a_frames_basis_is_orthonormal_with_a_horizontal_right() {
        assert_eq!(
            frame_basis([0.0, 0.0, 1.0]),
            ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0])
        );
        assert_eq!(frame_basis([0.0, 1.0, 0.0]).0, [1.0, 0.0, 0.0]);
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        for (column, row) in [(0, 0), (3, 5), (7, 2)] {
            let direction = frame_direction(8, column, row);
            let (right, up) = frame_basis(direction);
            assert!(right[1] == 0.0);
            assert!(dot(right, up).abs() < 1e-6 && dot(right, direction).abs() < 1e-6);
            assert!((length(up) - 1.0).abs() < 1e-5 && up[1] >= 0.0);
            // right x up = the direction (towards the viewer)
            let towards = cross(right, up);
            assert!(dot(towards, direction) > 0.999);
        }
    }

    /// `[check: impostor bake tests]`: a view from a frame's own direction shows that frame
    /// alone; any view blends three neighboring frames with weights summing to 1; near the
    /// horizon, the outermost frames.
    #[test]
    fn a_view_blends_the_three_nearest_frames() {
        for (column, row) in [(0, 0), (3, 4), (7, 7), (2, 6)] {
            let blend = frame_blend(8, frame_direction(8, column, row));
            let alone: Vec<_> = blend.iter().filter(|(_, weight)| *weight > 1e-4).collect();
            assert_eq!(alone.len(), 1, "{column} {row}: {blend:?}");
            assert_eq!(alone[0].0, (column, row));
        }
        for direction in [
            [0.3, 0.2, -0.9],
            [0.0, 1.0, 0.0],
            [-1.0, 0.05, 0.2],
            [0.5, -1.0, 0.5],
        ] {
            let blend = frame_blend(8, direction);
            let sum: f32 = blend.iter().map(|(_, weight)| weight).sum();
            assert!((sum - 1.0).abs() < 1e-5, "{direction:?}: {blend:?}");
            for ((column, row), weight) in blend {
                assert!(column < 8 && row < 8 && (0.0..=1.0).contains(&weight));
            }
            // the three are neighbors
            let (first, last) = (blend[0].0, blend[2].0);
            assert!(last.0 - first.0 <= 1 && last.1 - first.1 <= 1);
        }
        // the horizon, between frame centers: the outermost frames
        let edge = frame_blend(8, [1.0, 0.0, 0.0]);
        assert_eq!(
            edge.iter().find(|(_, w)| *w > 0.5).map(|f| f.0),
            Some((7, 7))
        );
        // one frame: always it
        assert_eq!(frame_blend(1, [0.2, 0.5, 0.1])[0], ((0, 0), 1.0));
    }
}
