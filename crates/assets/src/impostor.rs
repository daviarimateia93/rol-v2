//! Baking impostors (milestone 11, scope item 5, D5 (a) with (ii), D6 (a)): the cooker draws a
//! prop kind's level 0 from every direction of a hemi-octahedral map (`rol_cooked::impostor`)
//! with **our own CPU rasterizer**, so cooking (and `cargo xtask check`, which cooks) needs no
//! GPU, and the same sources give the same bytes.
//!
//! **The rasterizer** ([`bake_frame`]): each frame is an orthographic picture of the kind's
//! bounding sphere, `content x supersampling` samples per side. A triangle's vertices are
//! projected onto the frame's right and up axes and snapped to **fixed point** (1/256 of a
//! sample); a sample is inside when it lies on the inner side of all three edges, the
//! **edge functions** computed exactly in integers. On an edge itself the **top-left rule**
//! decides: a sample exactly on an edge belongs to the triangle only if the edge is a top or a
//! left one, so two triangles sharing an edge never both cover, nor both miss, a sample on it.
//! A **depth buffer** keeps the nearest surface. Each sample reads what the mesh's drawing
//! reads (planner review): the material's texture (bilinear, repeat addressing, level 0) at
//! the UVs times the material's UV scale, times its tint; a masked material's alpha below its
//! cutoff covers nothing; a back face is culled, or for a double-sided material drawn with its
//! normal negated (glTF's rule, D1 (1)).
//!
//! **A frame's texels** average `supersampling x supersampling` samples: the **coverage** (the
//! share of samples covered, the color atlas's alpha), the **albedo** (unlit: lighting comes at
//! run time from the baked normals, D5 (ii)) and the **normal** of the covered ones. Each frame
//! is then filled and its mipmaps built **on its own** (`super::masked_texture`), and the
//! frames are laid side by side in the atlases, a margin around each.
//!
//! **The atlas's alpha is a coverage, not cut**: the leaves' cutoff is already applied by the
//! bake, so a texel's alpha is the share of it the prop covers, and the client draws it as that
//! share of each pixel's samples (a crown seen through its gaps stays as porous as the mesh's).
//! Cut at a cutoff instead, a texel 70% covered would draw whole and a porous crown would
//! become a solid blob (measured at 200 m: the impostor's mean color half the mesh's). So its
//! mipmaps keep the coverage's **mean** (a plain average of alpha, which keeps it exactly), not
//! a share above a cutoff as a masked texture's do.
//!
//! The bake's parameters are a table per kind ([`IMPOSTOR_SETTINGS`], like the simplifier's
//! `PROP_SETTINGS`), part of the impostor's **stamp** with the prop's stamp, every texture its
//! materials name (their cooked stamps: the bark too, not only the leaves) and the baker's
//! version: an impostor is baked again when any of them changes.

use std::path::Path;
use std::time::Instant;

use rol_cooked::impostor::{ImpostorChannels, frame_basis, frame_direction};
use rol_cooked::keys::{cooked_texture_key, prop_impostor_key, prop_mesh_key, resolve};
use rol_cooked::texture::{TextureData, TextureFormat, srgb_byte_to_linear};
use rol_cooked::{
    CookedImpostor, CookedMaterial, CookedMesh, CookedTexture, MaterialAlpha, MeshVertex,
};

use super::cook::{CookError, write_atomically};
use super::masked_texture::{ColorSpace, coverage_levels_in};
use super::stable_hash::StableHasher;
use super::texture_cook::{decompress_bc7, masked_settings, opaque_settings, to_bc7};

/// The baker's version: part of every impostor's stamp. Raise it whenever what it writes for
/// the same sources changes (2: the atlas's mipmaps keep the coverage's mean, not a share
/// above a cutoff).
pub const IMPOSTOR_BAKER_VERSION: u32 = 2;

/// How a kind's impostor is baked (D5): frames per side of the atlas, texels per side of a
/// frame (margin included), the margin, the deepest mip level the client samples and the
/// samples per side of a texel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImpostorSettings {
    pub kind: &'static str,
    pub frames: u32,
    pub frame_size: u32,
    pub margin: u32,
    pub mip_limit: u32,
    pub supersampling: u32,
}

/// The kinds with an impostor and how each is baked (D5 with the expert's numbers): 8 x 8
/// frames spread evenly over the upper hemisphere, frames of 64 texels with a margin of 8 (48
/// of content: a texel of about 0.16 m over the tree's 7.8 m sphere, under a pixel of a
/// 720-line image beyond about 140 m), sampled down to level 3 (a frame of 8 texels, its
/// margin of one: a BC7 block never spans two frames, nor does bilinear filtering), 4 x 4
/// samples per texel. Two 512 x 512 atlases.
pub const IMPOSTOR_SETTINGS: [ImpostorSettings; 1] = [ImpostorSettings {
    kind: "tree",
    frames: 8,
    frame_size: 64,
    margin: 8,
    mip_limit: 3,
    supersampling: 4,
}];

/// The settings of kind `kind`'s impostor, if it has one.
pub fn impostor_settings(kind: &str) -> Option<&'static ImpostorSettings> {
    IMPOSTOR_SETTINGS
        .iter()
        .find(|settings| settings.kind == kind)
}

/// How a baked material treats its texture's alpha (the cooked material's, opaque until the
/// materials carry their glTF alpha mode).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BakeAlpha {
    Opaque,
    Mask { cutoff: f32 },
}

/// A texture as the baker samples it: level 0, linear RGB and alpha.
#[derive(Debug, Clone, PartialEq)]
pub struct BakeTexture {
    pub width: u32,
    pub height: u32,
    pub texels: Vec<[f32; 4]>,
}

impl BakeTexture {
    /// RGBA8 texels, colors sRGB.
    pub fn from_srgb(width: u32, height: u32, rgba: &[u8]) -> Self {
        let texels = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[r, g, b, a]| {
                [
                    srgb_byte_to_linear(r),
                    srgb_byte_to_linear(g),
                    srgb_byte_to_linear(b),
                    f32::from(a) / 255.0,
                ]
            })
            .collect();
        Self {
            width,
            height,
            texels,
        }
    }

    /// The texture at `uv` with bilinear filtering and repeat addressing, as the mesh's
    /// sampler reads level 0.
    pub fn sample(&self, uv: [f32; 2]) -> [f32; 4] {
        let x = uv[0] * self.width as f32 - 0.5;
        let y = uv[1] * self.height as f32 - 0.5;
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let texel = |x: f32, y: f32| {
            let wrap = |value: f32, side: u32| (value as i64).rem_euclid(i64::from(side)) as usize;
            self.texels[wrap(y, self.height) * self.width as usize + wrap(x, self.width)]
        };
        let (a, b, c, d) = (
            texel(x0, y0),
            texel(x0 + 1.0, y0),
            texel(x0, y0 + 1.0),
            texel(x0 + 1.0, y0 + 1.0),
        );
        std::array::from_fn(|channel| {
            let top = a[channel] * (1.0 - fx) + b[channel] * fx;
            let bottom = c[channel] * (1.0 - fx) + d[channel] * fx;
            top * (1.0 - fy) + bottom * fy
        })
    }
}

/// A material as the baker draws it: what the mesh's drawing reads (planner review).
#[derive(Debug, Clone, PartialEq)]
pub struct BakeMaterial {
    /// Linear RGB, multiplies the texture.
    pub tint: [f32; 3],
    pub uv_scale: [f32; 2],
    /// `None`: white.
    pub texture: Option<BakeTexture>,
    pub alpha: BakeAlpha,
    pub double_sided: bool,
}

/// What the baker draws: level 0's triangles, each submesh with its material.
#[derive(Debug, Clone, PartialEq)]
pub struct BakeMesh {
    pub vertices: Vec<MeshVertex>,
    /// Each submesh's indices (every 3 a triangle) and its material.
    pub submeshes: Vec<(Vec<u32>, BakeMaterial)>,
}

impl BakeMesh {
    /// The sphere around the box of its vertices, as the client places the kind's copies: its
    /// center and radius.
    pub fn sphere(&self) -> ([f32; 3], f32) {
        let first = self.vertices.first().map_or([0.0; 3], |v| v.position);
        let (low, high) = self.vertices.iter().fold((first, first), |(low, high), v| {
            let p = v.position;
            (
                std::array::from_fn(|i| low[i].min(p[i])),
                std::array::from_fn(|i| high[i].max(p[i])),
            )
        });
        let center = std::array::from_fn(|i| (low[i] + high[i]) / 2.0);
        let diagonal: f32 = (0..3)
            .map(|i| (high[i] - low[i]) * (high[i] - low[i]))
            .sum();
        (center, diagonal.sqrt() / 2.0)
    }
}

/// One sample of a frame: the nearest surface's depth (towards the viewer), albedo and
/// normal, or nothing.
#[derive(Debug, Clone, Copy)]
struct Sample {
    depth: f32,
    albedo: [f32; 3],
    normal: [f32; 3],
}

/// Fixed point: 1/256 of a sample.
const SUBSAMPLE: f64 = 256.0;

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The edge function of `a -> b` at `p`, exact in integers: positive on the inner side of a
/// triangle whose edges go this way round.
fn edge(a: (i64, i64), b: (i64, i64), p: (i64, i64)) -> i64 {
    (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
}

/// Whether `a -> b` is a top edge (horizontal, the triangle below it, y growing down) or a
/// left one (the triangle to its right): a sample exactly on it belongs to the triangle.
fn top_left(a: (i64, i64), b: (i64, i64)) -> bool {
    (a.1 == b.1 && b.0 > a.0) || b.1 < a.1
}

/// The samples of one frame: `side x side` of them, row by row (y down), seeing `mesh` from
/// `direction` (towards the viewer) within the sphere (`center`, `radius`); `None` where no
/// surface covers a sample.
fn rasterize(
    mesh: &BakeMesh,
    direction: [f32; 3],
    (center, radius): ([f32; 3], f32),
    side: u32,
) -> Vec<Option<Sample>> {
    let (right, up) = frame_basis(direction);
    let mut samples: Vec<Option<Sample>> = vec![None; (side * side) as usize];
    let scale = side as f32 / 2.0;
    // a vertex in samples (x right, y down), fixed point, and its depth towards the viewer
    let project = |vertex: &MeshVertex| {
        let p = [
            vertex.position[0] - center[0],
            vertex.position[1] - center[1],
            vertex.position[2] - center[2],
        ];
        let x = (dot(p, right) / radius + 1.0) * scale;
        let y = (1.0 - dot(p, up) / radius) * scale;
        (
            (
                (f64::from(x) * SUBSAMPLE).round() as i64,
                (f64::from(y) * SUBSAMPLE).round() as i64,
            ),
            dot(p, direction),
        )
    };
    let fixed_side = i64::from(side) * SUBSAMPLE as i64;
    for (indices, material) in &mesh.submeshes {
        for triangle in indices.as_chunks::<3>().0 {
            let corners = triangle.map(|index| &mesh.vertices[index as usize]);
            let projected = corners.map(project);
            let mut order = [0, 1, 2];
            let area = edge(projected[0].0, projected[1].0, projected[2].0);
            if area == 0 {
                continue;
            }
            // counter-clockwise as the viewer sees it (x right, y up) is clockwise with y down:
            // a front face has a negative area here
            let front = area < 0;
            if !front && !material.double_sided {
                continue;
            }
            if area < 0 {
                order = [0, 2, 1];
            }
            let [a, b, c] = order.map(|i| projected[i].0);
            let area = edge(a, b, c);
            let edges = [(b, c), (c, a), (a, b)];
            let bias = edges.map(|(from, to)| if top_left(from, to) { 0 } else { -1 });
            let low = (a.0.min(b.0).min(c.0).max(0), a.1.min(b.1).min(c.1).max(0));
            let high = (
                a.0.max(b.0).max(c.0).min(fixed_side - 1),
                a.1.max(b.1).max(c.1).min(fixed_side - 1),
            );
            let step = SUBSAMPLE as i64;
            // the samples whose centers (k + 1/2) lie in the box
            let first = |value: i64| (value - step / 2 + step - 1).div_euclid(step).max(0);
            let last = |value: i64| (value - step / 2).div_euclid(step).min(i64::from(side) - 1);
            for sy in first(low.1)..=last(high.1) {
                for sx in first(low.0)..=last(high.0) {
                    let p = (sx * step + step / 2, sy * step + step / 2);
                    let weights = edges.map(|(from, to)| edge(from, to, p));
                    if weights.iter().zip(bias).any(|(&w, bias)| w + bias < 0) {
                        continue;
                    }
                    // the barycentric weights of a, b and c
                    let w: [f32; 3] = weights.map(|w| (w as f64 / area as f64) as f32);
                    let [va, vb, vc] = order.map(|i| corners[i]);
                    let [da, db, dc] = order.map(|i| projected[i].1);
                    let depth = w[0] * da + w[1] * db + w[2] * dc;
                    let at = (sy * i64::from(side) + sx) as usize;
                    if samples[at].is_some_and(|sample| sample.depth >= depth) {
                        continue;
                    }
                    let mix2 = |f: fn(&MeshVertex) -> [f32; 2]| -> [f32; 2] {
                        std::array::from_fn(|i| w[0] * f(va)[i] + w[1] * f(vb)[i] + w[2] * f(vc)[i])
                    };
                    let mix3 = |f: fn(&MeshVertex) -> [f32; 3]| -> [f32; 3] {
                        std::array::from_fn(|i| w[0] * f(va)[i] + w[1] * f(vb)[i] + w[2] * f(vc)[i])
                    };
                    let uv = mix2(|v| v.uv);
                    let uv = [uv[0] * material.uv_scale[0], uv[1] * material.uv_scale[1]];
                    let texel = material
                        .texture
                        .as_ref()
                        .map_or([1.0; 4], |texture| texture.sample(uv));
                    if let BakeAlpha::Mask { cutoff } = material.alpha
                        && texel[3] < cutoff
                    {
                        continue;
                    }
                    let normal = mix3(|v| v.normal);
                    let length = dot(normal, normal).sqrt().max(1e-12);
                    // a back face (double-sided: culled above otherwise) shows its normal
                    // negated, glTF's rule (D1 (1))
                    let sign = if front { 1.0 } else { -1.0 } / length;
                    samples[at] = Some(Sample {
                        depth,
                        albedo: std::array::from_fn(|i| texel[i] * material.tint[i]),
                        normal: normal.map(|value| value * sign),
                    });
                }
            }
        }
    }
    samples
}

/// One frame's content, `content x content` texels row by row: each texel's coverage (the share
/// of its samples covered), albedo (linear) and normal (unit; up where nothing covers it).
#[derive(Debug, Clone, PartialEq)]
pub struct FrameContent {
    pub content: u32,
    pub coverage: Vec<f32>,
    pub albedo: Vec<[f32; 3]>,
    pub normal: Vec<[f32; 3]>,
}

/// Bakes one frame (see the module's documentation): `mesh` seen from `direction` within its
/// sphere, `content` texels per side of `supersampling x supersampling` samples each.
pub fn bake_frame(
    mesh: &BakeMesh,
    direction: [f32; 3],
    sphere: ([f32; 3], f32),
    content: u32,
    supersampling: u32,
) -> FrameContent {
    let side = content * supersampling;
    let samples = rasterize(mesh, direction, sphere, side);
    let texels = (content * content) as usize;
    let mut frame = FrameContent {
        content,
        coverage: Vec::with_capacity(texels),
        albedo: Vec::with_capacity(texels),
        normal: Vec::with_capacity(texels),
    };
    for ty in 0..content {
        for tx in 0..content {
            let (mut covered, mut albedo, mut normal) = (0_u32, [0.0_f32; 3], [0.0_f32; 3]);
            for sy in 0..supersampling {
                for sx in 0..supersampling {
                    let at = ((ty * supersampling + sy) * side + tx * supersampling + sx) as usize;
                    if let Some(sample) = samples[at] {
                        covered += 1;
                        for i in 0..3 {
                            albedo[i] += sample.albedo[i];
                            normal[i] += sample.normal[i];
                        }
                    }
                }
            }
            let length = dot(normal, normal).sqrt();
            frame
                .coverage
                .push(covered as f32 / (supersampling * supersampling) as f32);
            frame.albedo.push(if covered > 0 {
                albedo.map(|value| value / covered as f32)
            } else {
                [0.0; 3]
            });
            frame.normal.push(if length > 0.0 {
                normal.map(|value| value / length)
            } else {
                [0.0, 1.0, 0.0]
            });
        }
    }
    frame
}

/// A baked impostor before compression: its atlases (RGBA8, every level: color sRGB with the
/// coverage in alpha, normal linear with its fourth channel unused) and its sphere.
#[derive(Debug, Clone, PartialEq)]
pub struct BakedImpostor {
    pub color: TextureData,
    pub normal: TextureData,
    pub center: [f32; 3],
    pub radius: f32,
}

/// A frame as RGBA8 images of `frame_size` texels, its content in the middle and a margin of
/// transparent texels around it: color (albedo sRGB, coverage) and normal (`n * 0.5 + 0.5`,
/// coverage, so the margin is filled from the covered texels).
fn frame_images(frame: &FrameContent, frame_size: u32, margin: u32) -> (Vec<u8>, Vec<u8>) {
    let texels = (frame_size * frame_size * 4) as usize;
    let (mut color, mut normal) = (vec![0; texels], vec![0; texels]);
    for ty in 0..frame.content {
        for tx in 0..frame.content {
            let from = (ty * frame.content + tx) as usize;
            let at = (((ty + margin) * frame_size + tx + margin) * 4) as usize;
            let alpha = (frame.coverage[from] * 255.0).round() as u8;
            let albedo = frame.albedo[from].map(rol_cooked::texture::linear_to_srgb_byte);
            color[at..at + 4].copy_from_slice(&[albedo[0], albedo[1], albedo[2], alpha]);
            let n = frame.normal[from].map(|value| ((value * 0.5 + 0.5) * 255.0).round() as u8);
            normal[at..at + 4].copy_from_slice(&[n[0], n[1], n[2], alpha]);
        }
    }
    (color, normal)
}

/// Lays per-frame levels side by side: `frames x frames` frames, each a list of its levels
/// (frame (column, row) at index row * frames + column), into the atlas's levels; the levels
/// past a frame's last (a frame under one texel) averaged from the one above, never sampled.
fn atlas_levels(per_frame: &[Vec<Vec<u8>>], frames: u32, frame_size: u32) -> Vec<Vec<u8>> {
    let side = frames * frame_size;
    let frame_levels = per_frame[0].len();
    let mut levels: Vec<Vec<u8>> = Vec::new();
    for level in 0..frame_levels {
        let frame_side = (frame_size >> level).max(1);
        let atlas_side = frames * frame_side;
        let mut atlas = vec![0; (atlas_side * atlas_side * 4) as usize];
        for (index, frame) in per_frame.iter().enumerate() {
            let (column, row) = (index as u32 % frames, index as u32 / frames);
            for y in 0..frame_side {
                let from = (y * frame_side * 4) as usize;
                let to = (((row * frame_side + y) * atlas_side + column * frame_side) * 4) as usize;
                let row_bytes = (frame_side * 4) as usize;
                atlas[to..to + row_bytes].copy_from_slice(&frame[level][from..from + row_bytes]);
            }
        }
        levels.push(atlas);
    }
    let mut atlas_side = frames * (frame_size >> (frame_levels - 1)).max(1);
    while levels.len() < rol_cooked::texture::full_chain_length(side, side) {
        let previous = levels.last().expect("a level");
        let half = (atlas_side / 2).max(1);
        let mut next = vec![0; (half * half * 4) as usize];
        for y in 0..half {
            for x in 0..half {
                for channel in 0..4 {
                    let at = |dx: u32, dy: u32| {
                        let (sx, sy) = (
                            (2 * x + dx).min(atlas_side - 1),
                            (2 * y + dy).min(atlas_side - 1),
                        );
                        u32::from(previous[((sy * atlas_side + sx) * 4 + channel) as usize])
                    };
                    let sum = at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1);
                    next[((y * half + x) * 4 + channel) as usize] = ((sum + 2) / 4) as u8;
                }
            }
        }
        levels.push(next);
        atlas_side = half;
    }
    levels
}

/// Bakes `mesh`'s impostor with `settings` (see the module's documentation): every frame
/// rasterized, filled and given its mipmaps on its own, laid out in the two atlases.
pub fn bake(mesh: &BakeMesh, settings: &ImpostorSettings) -> BakedImpostor {
    let (center, radius) = mesh.sphere();
    let content = settings.frame_size - 2 * settings.margin;
    let mut colors = Vec::new();
    let mut normals = Vec::new();
    for row in 0..settings.frames {
        for column in 0..settings.frames {
            let direction = frame_direction(settings.frames, column, row);
            let frame = bake_frame(
                mesh,
                direction,
                (center, radius),
                content,
                settings.supersampling,
            );
            let (color, normal) = frame_images(&frame, settings.frame_size, settings.margin);
            let size = settings.frame_size;
            colors.push(coverage_levels_in(size, size, &color, ColorSpace::Srgb));
            let mut normal = coverage_levels_in(size, size, &normal, ColorSpace::Linear);
            // the fourth channel is unused (kept for a baked depth)
            for level in &mut normal {
                for texel in level.as_chunks_mut::<4>().0 {
                    texel[3] = 255;
                }
            }
            normals.push(normal);
        }
    }
    let side = settings.frames * settings.frame_size;
    let texture = |levels, format| {
        TextureData::from_levels(side, side, format, levels).expect("the atlas's levels")
    };
    BakedImpostor {
        color: texture(
            atlas_levels(&colors, settings.frames, settings.frame_size),
            TextureFormat::Rgba8Srgb,
        ),
        normal: texture(
            atlas_levels(&normals, settings.frames, settings.frame_size),
            TextureFormat::Rgba8Linear,
        ),
        center,
        radius,
    }
}

/// The keys (source-like, cooked to `.texture`) of kind `kind`'s impostor atlases.
pub fn atlas_keys(kind: &str) -> (String, String) {
    (
        format!("{}/{kind}/impostor-color.png", rol_cooked::keys::PROPS),
        format!("{}/{kind}/impostor-normal.png", rol_cooked::keys::PROPS),
    )
}

/// Where a cooked texture's and a cooked mesh's stamp are (after the magic and version).
const TEXTURE_STAMP_OFFSET: usize = 12;
const IMPOSTOR_STAMP_OFFSET: usize = 12;

fn stamp_at(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(offset..offset + 8)?.try_into().ok()?,
    ))
}

/// An impostor's stamp: the baker's version, the settings, the prop's stamp and the stamps of
/// the cooked textures its materials name (in submesh order), so an edited bark bakes it again
/// without simplifying the mesh again.
pub fn impostor_stamp(settings: &ImpostorSettings, prop: u64, textures: &[Option<u64>]) -> u64 {
    let hasher = StableHasher::new()
        .text("rol-v2 impostor")
        .u32(IMPOSTOR_BAKER_VERSION)
        .text(settings.kind)
        .u32(settings.frames)
        .u32(settings.frame_size)
        .u32(settings.margin)
        .u32(settings.mip_limit)
        .u32(settings.supersampling)
        .u64(prop);
    textures
        .iter()
        .fold(hasher, |hasher, texture| match texture {
            Some(stamp) => hasher.text("texture").u64(*stamp),
            None => hasher.text("flat"),
        })
        .finish()
}

/// Reads a cooked file under `cooked_root`, naming it in the error.
fn read(cooked_root: &Path, key: &str, what: &'static str) -> Result<Vec<u8>, CookError> {
    let path = resolve(cooked_root, key).map_err(|e| CookError {
        kind: what,
        key: key.to_owned(),
        path: None,
        reason: e.to_string(),
    })?;
    std::fs::read(&path).map_err(|e| CookError {
        kind: what,
        key: key.to_owned(),
        path: Some(path),
        reason: format!("{e} (the props and textures cook before the impostors)"),
    })
}

/// Cooks the impostor of every kind of `table` (the game's: [`IMPOSTOR_SETTINGS`]) whose
/// files are missing or stale (`force`: all of them), from the kind's cooked mesh, materials
/// and textures under `cooked_root`. Returns the kinds and how many were baked.
pub fn cook_impostors(
    cooked_root: &Path,
    table: &[ImpostorSettings],
    force: bool,
) -> Result<(Vec<String>, usize), CookError> {
    let mut kinds = Vec::new();
    let mut baked = 0;
    for settings in table {
        let kind = settings.kind;
        kinds.push(kind.to_owned());
        let error = |what: &'static str, key: &str, reason: String| CookError {
            kind: what,
            key: key.to_owned(),
            path: resolve(cooked_root, key).ok(),
            reason,
        };
        let mesh_key = prop_mesh_key(kind);
        let mesh = CookedMesh::decode(&read(cooked_root, &mesh_key, "prop mesh")?)
            .map_err(|e| error("prop mesh", &mesh_key, e.to_string()))?;
        let mut materials = Vec::new();
        let mut texture_stamps = Vec::new();
        for key in &mesh.submeshes {
            let material = CookedMaterial::decode(&read(cooked_root, key, "prop material")?)
                .map_err(|e| error("prop material", key, e.to_string()))?;
            let texture = match &material.base_color {
                Some(source) => {
                    let cooked = cooked_texture_key(source);
                    let bytes = read(cooked_root, &cooked, "cooked texture")?;
                    texture_stamps.push(stamp_at(&bytes, TEXTURE_STAMP_OFFSET));
                    Some(bytes)
                }
                None => {
                    texture_stamps.push(None);
                    None
                }
            };
            materials.push((material, texture));
        }
        let stamp = impostor_stamp(settings, mesh.source, &texture_stamps);
        let impostor_key = prop_impostor_key(kind);
        let impostor_path = resolve(cooked_root, &impostor_key)
            .map_err(|e| error("impostor", &impostor_key, e.to_string()))?;
        let (color_key, normal_key) = atlas_keys(kind);
        let atlases_there = [&color_key, &normal_key].iter().all(|key| {
            resolve(cooked_root, &cooked_texture_key(key)).is_ok_and(|path| path.is_file())
        });
        let current = std::fs::read(&impostor_path)
            .ok()
            .and_then(|bytes| stamp_at(&bytes, IMPOSTOR_STAMP_OFFSET))
            == Some(stamp);
        if !force && current && atlases_there {
            continue;
        }
        let start = Instant::now();
        let bake_mesh = bake_mesh(&mesh, materials, cooked_root)?;
        let impostor = bake(&bake_mesh, settings);
        let baked_in = start.elapsed();
        let cooked = CookedImpostor {
            frames: settings.frames,
            frame_size: settings.frame_size,
            margin: settings.margin,
            mip_limit: settings.mip_limit,
            channels: ImpostorChannels::AlbedoCoverageNormal,
            center: impostor.center,
            radius: impostor.radius,
            color: color_key.clone(),
            normal: normal_key.clone(),
            source: stamp,
        };
        for (key, texture, bc7) in [
            (&color_key, &impostor.color, masked_settings()),
            (&normal_key, &impostor.normal, opaque_settings()),
        ] {
            let cooked_key = cooked_texture_key(key);
            let path = resolve(cooked_root, &cooked_key)
                .map_err(|e| error("impostor atlas", &cooked_key, e.to_string()))?;
            let texture = CookedTexture::from_texture(&to_bc7(texture, bc7), stamp);
            write_atomically(&path, &texture.encode())
                .map_err(|e| error("impostor atlas", &cooked_key, e.to_string()))?;
        }
        write_atomically(&impostor_path, &cooked.encode())
            .map_err(|e| error("impostor", &impostor_key, e.to_string()))?;
        log::info!(
            "baked the impostor of {kind}: {0} x {0} frames of {1} texels, a sphere of {2:.2} m, \
             in {baked_in:.2?} ({3:.2?} with BC7)",
            settings.frames,
            settings.frame_size,
            cooked.radius,
            start.elapsed()
        );
        baked += 1;
    }
    Ok((kinds, baked))
}

/// The mesh's level 0 with its materials as the baker draws them: textures decoded from
/// their cooked level 0 (what the mesh's drawing samples up close).
fn bake_mesh(
    mesh: &CookedMesh,
    materials: Vec<(CookedMaterial, Option<Vec<u8>>)>,
    cooked_root: &Path,
) -> Result<BakeMesh, CookError> {
    let level = mesh.levels.first().ok_or_else(|| CookError {
        kind: "prop mesh",
        key: String::new(),
        path: Some(cooked_root.to_path_buf()),
        reason: "no level of detail".to_owned(),
    })?;
    let submeshes = level
        .ranges
        .iter()
        .zip(materials)
        .map(|(range, (material, texture))| {
            let texture = match texture {
                Some(bytes) => {
                    let cooked = CookedTexture::decode(&bytes).map_err(|e| CookError {
                        kind: "cooked texture",
                        key: material.base_color.clone().unwrap_or_default(),
                        path: None,
                        reason: e.to_string(),
                    })?;
                    let level0 = cooked.layer(0);
                    let rgba = if level0.format.is_compressed() {
                        decompress_bc7(&level0.levels[0], level0.width, level0.height)
                    } else {
                        level0.levels[0].clone()
                    };
                    let mut texture = BakeTexture::from_srgb(level0.width, level0.height, &rgba);
                    // glTF multiplies the texture's alpha by the factor's
                    for texel in &mut texture.texels {
                        texel[3] *= material.alpha_factor;
                    }
                    Some(texture)
                }
                None => None,
            };
            Ok((
                mesh.indices[range.start as usize..range.end as usize].to_vec(),
                BakeMaterial {
                    tint: material.tint,
                    uv_scale: material.uv_scale,
                    texture,
                    alpha: match material.alpha {
                        MaterialAlpha::Opaque => BakeAlpha::Opaque,
                        MaterialAlpha::Mask { cutoff } => BakeAlpha::Mask { cutoff },
                    },
                    double_sided: material.double_sided,
                },
            ))
        })
        .collect::<Result<Vec<_>, CookError>>()?;
    Ok(BakeMesh {
        vertices: mesh.vertices.clone(),
        submeshes,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn vertex(position: [f32; 3], normal: [f32; 3], uv: [f32; 2]) -> MeshVertex {
        MeshVertex {
            position,
            normal,
            uv,
        }
    }

    fn flat(alpha: BakeAlpha, double_sided: bool, texture: Option<BakeTexture>) -> BakeMaterial {
        BakeMaterial {
            tint: [1.0, 1.0, 1.0],
            uv_scale: [1.0, 1.0],
            texture,
            alpha,
            double_sided,
        }
    }

    /// A square card of side 2 in the plane z = 0, facing +z, its texture across it once.
    pub fn card(material: BakeMaterial) -> BakeMesh {
        let n = [0.0, 0.0, 1.0];
        BakeMesh {
            vertices: vec![
                vertex([-1.0, -1.0, 0.0], n, [0.0, 1.0]),
                vertex([1.0, -1.0, 0.0], n, [1.0, 1.0]),
                vertex([1.0, 1.0, 0.0], n, [1.0, 0.0]),
                vertex([-1.0, 1.0, 0.0], n, [0.0, 0.0]),
            ],
            submeshes: vec![(vec![0, 1, 2, 0, 2, 3], material)],
        }
    }

    /// The card's left half opaque red, its right half transparent (alpha 0.2) green.
    fn half_texture() -> BakeTexture {
        let texels = (0..16)
            .map(|i| {
                if i % 4 < 2 {
                    [1.0, 0.0, 0.0, 1.0]
                } else {
                    [0.0, 1.0, 0.0, 0.2]
                }
            })
            .collect();
        BakeTexture {
            width: 4,
            height: 4,
            texels,
        }
    }

    /// `[check: impostor bake tests]`: the rasterizer covers every sample of two triangles
    /// sharing an edge exactly once (the top-left rule: no gap, no sample covered twice, which
    /// would show as a different depth or a seam), and a sample centered exactly on the shared
    /// diagonal is covered.
    #[test]
    fn two_triangles_sharing_an_edge_cover_every_sample_once() {
        let mesh = card(flat(BakeAlpha::Opaque, false, None));
        // seen straight on, the card fills the sphere's square inset: count by triangle
        let sphere = ([0.0; 3], 2.0_f32.sqrt());
        let side = 64;
        let whole = rasterize(&mesh, [0.0, 0.0, 1.0], sphere, side);
        let mut counts = vec![0_u32; (side * side) as usize];
        for triangle in [[0, 1, 2], [0, 2, 3]] {
            let one = BakeMesh {
                submeshes: vec![(triangle.to_vec(), flat(BakeAlpha::Opaque, false, None))],
                ..mesh.clone()
            };
            for (count, sample) in
                counts
                    .iter_mut()
                    .zip(rasterize(&one, [0.0, 0.0, 1.0], sphere, side))
            {
                *count += u32::from(sample.is_some());
            }
        }
        assert!(
            counts.iter().all(|&count| count <= 1),
            "a sample covered twice"
        );
        // the samples centered exactly on the shared diagonal are covered, by one triangle: the
        // card's corners (-1, -1) and (1, 1) land at the frame's lower left and upper right (y
        // down), so the samples (k + 1/2, side - 1 - k + 1/2) lie on it exactly
        let inset = ((1.0 - 1.0 / 2.0_f32.sqrt()) * side as f32 / 2.0).ceil() as u32 + 1;
        for k in inset..side - inset {
            let at = ((side - 1 - k) * side + k) as usize;
            assert_eq!(counts[at], 1, "diagonal sample {k}");
        }
        for (at, (count, sample)) in counts.iter().zip(&whole).enumerate() {
            assert_eq!(*count == 1, sample.is_some(), "sample {at}");
        }
        // the card is 2 / (2 sqrt 2) of the frame's side: about half its samples
        let covered = whole.iter().filter(|sample| sample.is_some()).count();
        let expected = (side * side) as f32 / 2.0;
        assert!(
            (covered as f32 - expected).abs() < side as f32 * 2.0,
            "{covered}"
        );
    }

    /// `[check: impostor bake tests]` (D9 (b), condition 1): the baker's material input reads
    /// the alpha mode, the cutoff and the sidedness. A masked card covers only where its
    /// texture's alpha is at least the cutoff; seen from behind, a single-sided card covers
    /// nothing and a double-sided one shows its normal negated (glTF's rule, D1 (1)).
    #[test]
    fn the_bake_reads_the_cutoff_and_the_back_faces_normal_rule() {
        let sphere = ([0.0; 3], 2.0_f32.sqrt());
        let masked = card(flat(
            BakeAlpha::Mask { cutoff: 0.5 },
            false,
            Some(half_texture()),
        ));
        let front = bake_frame(&masked, [0.0, 0.0, 1.0], sphere, 32, 4);
        // the left half of the card (left of the frame's middle) covers, the right does not
        let row = 16 * 32;
        assert_eq!(front.coverage[row + 12], 1.0);
        assert_eq!(front.coverage[row + 20], 0.0);
        assert!(front.albedo[row + 12][0] > 0.9 && front.albedo[row + 12][1] < 0.1);
        // opaque: the transparent green half covers too
        let opaque = card(flat(BakeAlpha::Opaque, false, Some(half_texture())));
        assert_eq!(
            bake_frame(&opaque, [0.0, 0.0, 1.0], sphere, 32, 4).coverage[row + 20],
            1.0
        );
        // from behind
        let back = [0.0, 0.0, -1.0];
        let single = card(flat(BakeAlpha::Opaque, false, None));
        let behind = bake_frame(&single, back, sphere, 32, 4);
        assert!(
            behind.coverage.iter().all(|&c| c == 0.0),
            "a back face is culled"
        );
        let double = card(flat(BakeAlpha::Opaque, true, None));
        let behind = bake_frame(&double, back, sphere, 32, 4);
        assert_eq!(behind.coverage[row + 16], 1.0);
        assert_eq!(behind.normal[row + 16], [0.0, 0.0, -1.0]);
        let ahead = bake_frame(&double, [0.0, 0.0, 1.0], sphere, 32, 4);
        assert_eq!(ahead.normal[row + 16], [0.0, 0.0, 1.0]);
    }

    /// `[check: impostor bake tests]`: a frame shows the prop from its own direction: seen
    /// from +x, the card (in the plane z = 0) is edge on and covers almost nothing; seen from
    /// +z it covers its square; seen from behind, its left half (red) is on the frame's right.
    #[test]
    fn a_frame_shows_the_prop_from_its_direction() {
        let sphere = ([0.0; 3], 2.0_f32.sqrt());
        let mesh = card(flat(BakeAlpha::Opaque, true, Some(half_texture())));
        let edge_on = bake_frame(&mesh, [1.0, 0.0, 0.0], sphere, 32, 4);
        let covered: f32 = edge_on.coverage.iter().sum();
        assert!(covered < 40.0, "{covered}");
        let facing = bake_frame(&mesh, [0.0, 0.0, 1.0], sphere, 32, 4);
        let covered: f32 = facing.coverage.iter().sum();
        assert!((covered - 512.0).abs() < 40.0, "{covered}");
        // from behind, the red half is on the right
        let behind = bake_frame(&mesh, [0.0, 0.0, -1.0], sphere, 32, 4);
        assert!(behind.albedo[16 * 32 + 20][0] > 0.9);
    }

    /// `[check: impostor bake tests]`: the bake is deterministic: the same mesh gives the same
    /// atlases; the atlases have every level, the frames side by side.
    #[test]
    fn the_bake_is_deterministic_and_lays_the_frames_out() {
        let mesh = card(flat(BakeAlpha::Opaque, true, Some(half_texture())));
        let settings = ImpostorSettings {
            kind: "card",
            frames: 4,
            frame_size: 16,
            margin: 2,
            mip_limit: 1,
            supersampling: 2,
        };
        let first = bake(&mesh, &settings);
        assert_eq!(first, bake(&mesh, &settings));
        assert_eq!((first.color.width, first.color.levels.len()), (64, 7));
        assert_eq!(first.normal.format, TextureFormat::Rgba8Linear);
        // every texel's normal alpha is unused (255)
        assert!(
            first.normal.levels[0]
                .as_chunks::<4>()
                .0
                .iter()
                .all(|t| t[3] == 255)
        );
    }

    /// Cooks the test props and every texture under a fresh directory named `name`, as `cargo
    /// xtask cook` does before the impostors: (assets, cooked).
    fn cooked_test_props(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        use crate::cook::tests::scratch_dir;
        let (assets, cooked) = (
            scratch_dir(&format!("{name}-assets")),
            scratch_dir(&format!("{name}-cooked")),
        );
        std::fs::create_dir_all(assets.join(rol_cooked::keys::PROPS)).expect("directory");
        std::fs::create_dir_all(assets.join(rol_cooked::keys::TEXTURES)).expect("directory");
        for (key, bytes) in crate::props::test_props() {
            std::fs::write(resolve(&assets, key).expect("key"), bytes).expect("write");
        }
        for (key, rgba) in crate::textures::generated() {
            let side = crate::textures::SIDE;
            let png = crate::png_image::encode_rgba_png(side, side, &rgba);
            std::fs::write(resolve(&assets, &key).expect("key"), png).expect("write");
        }
        // as `cargo xtask cook` does: the props, their textures' uses, the textures
        let kinds = crate::prop_cook::cook_props(&assets, &cooked, false)
            .expect("props")
            .0;
        let uses = crate::texture_cook::plan_texture_uses(&cooked, &kinds).expect("uses");
        crate::texture_cook::cook_textures(&assets, &cooked, &uses, false).expect("textures");
        (assets, cooked)
    }

    /// The decoded levels of a cooked atlas, RGBA8 (level 0 first).
    fn decoded_atlas(cooked: &Path, key: &str) -> Vec<Vec<u8>> {
        let bytes = std::fs::read(resolve(cooked, &cooked_texture_key(key)).expect("key"))
            .expect("the atlas");
        let texture = CookedTexture::decode(&bytes).expect("a texture").layer(0);
        (0..texture.levels.len())
            .map(|level| {
                let (width, height) = texture.level_size(level);
                decompress_bc7(&texture.levels[level], width, height)
            })
            .collect()
    }

    /// The texels of frame (column, row) at `level` of a decoded atlas: (frame side, RGBA8).
    fn frame_texels(
        levels: &[Vec<u8>],
        impostor: &CookedImpostor,
        level: usize,
        (column, row): (u32, u32),
    ) -> (u32, Vec<[u8; 4]>) {
        let side = impostor.frame_size >> level;
        let atlas = impostor.atlas_side() >> level;
        let texels = levels[level].as_chunks::<4>().0;
        let frame = (0..side * side)
            .map(|i| {
                let (x, y) = (column * side + i % side, row * side + i / side);
                texels[(y * atlas + x) as usize]
            })
            .collect();
        (side, frame)
    }

    /// `[check: impostor bake tests]` (scope item 5, D5, D6): the tree's impostor, baked from
    /// its cooked files:
    /// - each frame shows the tree from its own direction: its covered texels (decoded back
    ///   from BC7) are the tree's silhouette rasterized again from that direction, all but a
    ///   few along the edge;
    /// - each frame keeps its coverage at every level the client samples, on the atlas decoded
    ///   back from BC7;
    /// - frames stay apart down to the mip limit: whole BC7 blocks aligned on them, content a
    ///   texel or more from their edge, and their outermost texels transparent (but BC7's
    ///   error), so neither filtering nor compression mixes a frame with its neighbors;
    /// - the same sources bake the same bytes; the file round-trips.
    #[test]
    fn the_trees_impostor_matches_its_silhouette_and_keeps_its_frames_apart() {
        let cooked = baked_tree();
        let read = |key: &str| std::fs::read(resolve(cooked, key).expect("key")).expect("a file");
        let impostor = CookedImpostor::decode(&read(&prop_impostor_key("tree"))).expect("reads");
        let settings = impostor_settings("tree").expect("the tree has an impostor");
        assert_eq!(
            (
                impostor.frames,
                impostor.frame_size,
                impostor.margin,
                impostor.mip_limit
            ),
            (
                settings.frames,
                settings.frame_size,
                settings.margin,
                settings.mip_limit
            )
        );
        let colors = decoded_atlas(cooked, &impostor.color);
        let normals = decoded_atlas(cooked, &impostor.normal);
        assert_eq!(colors[0].len(), (512 * 512 * 4) as usize);
        // the tree again, as the baker drew it
        let mesh = CookedMesh::decode(&read(&prop_mesh_key("tree"))).expect("a mesh");
        let materials = mesh
            .submeshes
            .iter()
            .map(|key| {
                let material = CookedMaterial::decode(&read(key)).expect("a material");
                let texture = material
                    .base_color
                    .as_ref()
                    .map(|source| read(&cooked_texture_key(source)));
                (material, texture)
            })
            .collect();
        let bake_mesh = bake_mesh(&mesh, materials, cooked).expect("the mesh");
        let content = impostor.content();
        // what keeps frames apart down to the mip limit: a frame there is whole BC7 blocks,
        // aligned on them (no block spans two frames), and its content is a texel or more from
        // its edge (bilinear filtering reaches half a texel past the content)
        let deepest = impostor.frame_size >> impostor.mip_limit;
        assert!(deepest.is_multiple_of(4) && impostor.margin >> impostor.mip_limit >= 1);
        let (mut silhouette, mut differ) = (0, 0);
        for row in 0..impostor.frames {
            for column in 0..impostor.frames {
                let direction = frame_direction(impostor.frames, column, row);
                let frame = bake_frame(
                    &bake_mesh,
                    direction,
                    (impostor.center, impostor.radius),
                    content,
                    settings.supersampling,
                );
                let (side, texels) = frame_texels(&colors, &impostor, 0, (column, row));
                for y in 0..content {
                    for x in 0..content {
                        let baked = frame.coverage[(y * content + x) as usize] >= 0.5;
                        let at = ((y + impostor.margin) * side + x + impostor.margin) as usize;
                        let decoded = texels[at][3] >= 128;
                        silhouette += u32::from(baked);
                        differ += u32::from(baked != decoded);
                    }
                }
                // coverage (the mean alpha) per level down to the mip limit, and transparent
                // outermost texels
                let level0 = coverage_of(&texels);
                for level in 0..=impostor.mip_limit as usize {
                    let (side, texels) = frame_texels(&colors, &impostor, level, (column, row));
                    let share = coverage_of(&texels);
                    assert!(
                        (share - level0).abs() <= FRAME_COVERAGE_TOLERANCE,
                        "frame {column}, {row} at level {level}: {share}, level 0 {level0}"
                    );
                    for i in 0..side {
                        for (x, y) in [(i, 0), (i, side - 1), (0, i), (side - 1, i)] {
                            let alpha = texels[(y * side + x) as usize][3];
                            assert!(
                                alpha <= MARGIN_ALPHA,
                                "frame {column}, {row} at level {level}: alpha {alpha} at its \
                                 edge ({x}, {y})"
                            );
                        }
                    }
                }
            }
        }
        assert!(
            (differ as f32) <= SILHOUETTE_TOLERANCE * silhouette as f32,
            "{differ} of {silhouette} silhouette texels differ"
        );
        // the normals face the viewer of their frame on the whole (a frame from +z, say)
        let (side, texels) = frame_texels(&normals, &impostor, 0, (4, 4));
        let (column, row) = (4, 4);
        let direction = frame_direction(impostor.frames, column, row);
        let (_, colors4) = frame_texels(&colors, &impostor, 0, (column, row));
        let facing: f32 = (0..side * side)
            .filter(|&i| colors4[i as usize][3] >= 128)
            .map(|i| {
                let n = texels[i as usize].map(|c| f32::from(c) / 127.5 - 1.0);
                n[0] * direction[0] + n[1] * direction[1] + n[2] * direction[2]
            })
            .sum();
        assert!(
            facing > 0.0,
            "the normals face away from the viewer: {facing}"
        );
        assert_eq!(CookedImpostor::decode(&impostor.encode()), Ok(impostor));
    }

    /// How far a frame's coverage (its mean alpha) at a level the client samples may stray from
    /// its level 0's, decoded back from BC7: 2 points (the plain average keeps it exactly; BC7's
    /// alpha error moves it a little).
    const FRAME_COVERAGE_TOLERANCE: f32 = 0.02;
    /// The share of a frame's silhouette texels whose coverage differs once decoded from BC7:
    /// 4%, measured (texels along the edge, whose alpha is near the cutoff).
    const SILHOUETTE_TOLERANCE: f32 = 0.04;

    /// The largest alpha a frame's outermost texels may have, decoded back from BC7: 32 of 255,
    /// measured (16 at the mip limit: a block of a frame of 8 texels holds content and margin,
    /// and BC7 interpolates its alpha), far under the cutoff.
    const MARGIN_ALPHA: u8 = 32;

    /// The mean alpha of texels, 0 to 1: the share of the frame the prop covers.
    fn coverage_of(texels: &[[u8; 4]]) -> f32 {
        texels.iter().map(|texel| f32::from(texel[3])).sum::<f32>() / (255.0 * texels.len() as f32)
    }

    /// The tree's impostor with the game's settings, baked once per test process (D6: the bake
    /// and its BC7 take seconds in the dev profile) under its own cooked root.
    fn baked_tree() -> &'static std::path::Path {
        static COOKED: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
        COOKED.get_or_init(|| {
            let (_, cooked) = cooked_test_props("impostor-tree");
            let (kinds, baked) = cook_impostors(&cooked, &IMPOSTOR_SETTINGS, false).expect("bakes");
            assert_eq!((kinds, baked), (vec!["tree".to_owned()], 1));
            cooked
        })
    }

    /// A tree impostor cheap to bake: 2 x 2 frames of 16 texels, one sample a texel.
    const SMALL: [ImpostorSettings; 1] = [ImpostorSettings {
        kind: "tree",
        frames: 2,
        frame_size: 16,
        margin: 2,
        mip_limit: 1,
        supersampling: 1,
    }];

    /// `[check: impostor bake tests]` (expert review): the impostor is baked again when a
    /// texture of the kind changes (the bark, not only the leaves), and not otherwise; the same
    /// sources bake the same bytes; its stamp follows the bake's parameters and the baker's
    /// version. With a small table, so the check pays the tree's real bake once (D6).
    #[test]
    fn the_impostor_is_baked_again_when_a_texture_or_its_parameters_change() {
        let (assets, cooked) = cooked_test_props("impostor-stale");
        assert_eq!(cook_impostors(&cooked, &SMALL, false).expect("bakes").1, 1);
        assert_eq!(cook_impostors(&cooked, &SMALL, false).expect("bakes").1, 0);
        // the same sources: the same bytes
        let (color, _) = atlas_keys("tree");
        let read = |key: &str| std::fs::read(resolve(&cooked, key).expect("key")).expect("a file");
        let first = read(&cooked_texture_key(&color));
        assert_eq!(cook_impostors(&cooked, &SMALL, true).expect("bakes").1, 1);
        assert!(read(&cooked_texture_key(&color)) == first);
        // the bark changes: its texture cooks again, and the tree's impostor bakes again
        let bark = crate::textures::PROP_BARK_TEXTURE;
        let png = crate::png_image::encode_rgba_png(4, 4, &[90; 64]);
        std::fs::write(resolve(&assets, bark).expect("key"), png).expect("write");
        let kinds = crate::prop_cook::prop_kinds(&assets).expect("kinds");
        let uses = crate::texture_cook::plan_texture_uses(&cooked, &kinds).expect("uses");
        crate::texture_cook::cook_textures(&assets, &cooked, &uses, false).expect("textures");
        assert_eq!(cook_impostors(&cooked, &SMALL, false).expect("bakes").1, 1);
        // a missing atlas: baked again
        std::fs::remove_file(resolve(&cooked, &cooked_texture_key(&color)).expect("key"))
            .expect("remove");
        assert_eq!(cook_impostors(&cooked, &SMALL, false).expect("bakes").1, 1);
        // the stamp follows every parameter
        let settings = IMPOSTOR_SETTINGS[0];
        let stamp = impostor_stamp(&settings, 7, &[Some(1), None]);
        for changed in [
            ImpostorSettings {
                frames: 12,
                ..settings
            },
            ImpostorSettings {
                frame_size: 128,
                ..settings
            },
            ImpostorSettings {
                margin: 4,
                ..settings
            },
            ImpostorSettings {
                mip_limit: 2,
                ..settings
            },
            ImpostorSettings {
                supersampling: 2,
                ..settings
            },
        ] {
            assert_ne!(
                impostor_stamp(&changed, 7, &[Some(1), None]),
                stamp,
                "{changed:?}"
            );
        }
        assert_ne!(impostor_stamp(&settings, 8, &[Some(1), None]), stamp);
        assert_ne!(impostor_stamp(&settings, 7, &[Some(2), None]), stamp);
    }

    /// `[check: impostor bake tests]` (D7's conditions, review of PR #24): the cooker refuses an
    /// impostor distance for a kind without an impostor to bake, naming it, and warns below the
    /// distance where a frame's texel is under a pixel of a 720-line image (about 137 m for the
    /// tree's), measured on the cooked impostor: not at 200 m, at 100 m.
    #[test]
    fn impostor_distances_are_checked_against_the_impostors() {
        use crate::cook::check_impostor_distances;
        use crate::region::RegionDescription;

        let cooked = baked_tree();
        let manifest_with = |name: &str, distance: f32| {
            let mut manifest = RegionDescription::test_region().manifest();
            for kind in &mut manifest.prop_kinds {
                kind.impostor_distance = (kind.name == name).then_some(distance);
            }
            manifest
        };
        assert_eq!(
            check_impostor_distances(&manifest_with("tree", 200.0), cooked),
            Ok(Vec::new())
        );
        let warnings = check_impostor_distances(&manifest_with("tree", 100.0), cooked).expect("ok");
        assert_eq!(warnings.len(), 1);
        assert!(
            warnings[0].contains("\"tree\"") && warnings[0].contains("blurred"),
            "{warnings:?}"
        );
        let error = check_impostor_distances(&manifest_with("rock", 200.0), cooked)
            .expect_err("no impostor for rocks");
        let message = error.to_string();
        assert!(
            message.contains("rock") && message.contains("no impostor"),
            "{message}"
        );
    }
}
