//! The terrain as render data: what the terrain pipeline draws (`render::gpu_terrain`),
//! as plain data testable without a GPU. The renderer knows nothing of heightmaps or of
//! which piece of terrain is drawn at which level of detail: the scene chooses (the
//! selection, `scene::lod`), and the application loads the textures.
//!
//! - **One patch drawn many times** (milestone 8, D1 (a), CDLOD): a single grid of
//!   [`PATCH_QUADS`] x [`PATCH_QUADS`] squares, drawn once per **node** of the terrain's
//!   quadtree as an *instance* ([`TerrainNodeInstance`]: where the node is and how coarse).
//!   Its vertices have no position of their own: the vertex shader computes each one from
//!   the node's integer sample coordinates and reads its height from a texture (*vertex
//!   texture fetch*). [`patch_vertex`] is the shader's CPU twin.
//! - **The same diagonal as the ground** (milestone 5): every square of the patch is split
//!   from `(i, j)` to `(i + 1, j + 1)`, as `rol_world::Heightmap::triangles` does, so at the
//!   finest level the drawn triangles are exactly the queries' surface.
//! - **Morphing** (*geomorphing*): within the last part of a level's range each vertex at an
//!   odd position slides onto its even neighbor, (i - 1) and/or (j - 1), so the grid turns
//!   continuously into the next coarser one: no popping when the level changes, and no
//!   T-junction (a vertex of the finer grid in the middle of a coarser edge, a crack)
//!   where two levels meet, since the finer side is fully morphed there.
//! - **Sources** ([`TerrainSource`]): the heights a node reads are a loaded cell's (levels
//!   0 to 2, 1 m samples) or the **horizon map**'s (levels 3 and up, 8 m samples, always
//!   loaded). Both have the same data ([`TerrainSourceData`], D6): heights as `R32Float`
//!   meters (D13 (b)), a splat map and a normal map with their mipmaps (D3 (a), D7 (b)),
//!   so one pipeline and one vertex function draw them.
//! - **Layers** (milestone 5, D6): four textures of equal size and format (grass, dirt,
//!   rock...) uploaded as one **texture array**, sampled by layer index. Its layers must
//!   match, because they are one texture.
//! - **Splat map**: an RGBA data texture, one channel per layer, saying how much of each
//!   layer covers each point. One texel per height sample, aligned with them: texel `i`
//!   sits on sample `i`, so its texture coordinate is `(i + 0.5) / side`.
//! - **Texture coordinates from the position** (milestone 5, D8): a layer's coordinate is
//!   the position seen from above, divided by its repeat length, measured from the node's
//!   corner (a multiple of every repeat length), so it stays small and precise even 4 km
//!   away (milestone 5's note: "one origin per draw, a multiple of every repeat length").
//! - **Ids never reused** (milestone 7, D8 (b)): a cell's [`TerrainCellId`] comes from a
//!   counter that only goes up, so once a cell is removed its id can never name another
//!   cell's data.

use std::fmt;

use bytemuck::{Pod, Zeroable};
use glam::Vec3;

use super::texture::{TextureData, TextureError, TextureFormat};

/// Layers of the terrain: one per channel of the splat map (RGBA).
pub const LAYER_COUNT: usize = rol_world::format::SPLAT_CHANNELS;

/// The layers' size when none could be loaded to impose one.
pub const DEFAULT_LAYER_SIDE: u32 = 256;

/// Squares along a side of the patch every node draws (D4 (a)): 32 x 32 squares, 2 048
/// triangles.
pub const PATCH_QUADS: u32 = 32;
/// Vertices along a side of the patch.
pub const PATCH_SIDE: u32 = PATCH_QUADS + 1;
/// Indices of the whole patch.
pub const PATCH_INDEX_COUNT: u32 = PATCH_QUADS * PATCH_QUADS * 6;
/// Indices of one quarter of the patch (its first 16 x 16 squares, first in the index
/// buffer): what a node drawn over a quarter of its area uses.
pub const QUARTER_INDEX_COUNT: u32 = PATCH_INDEX_COUNT / 4;

/// A layer array registered with the renderer, shared by the cells using its layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TerrainLayersId(pub(super) u32);

/// A cell of terrain registered with the renderer: its own textures and uniform. Never
/// reused: a removed cell's id names nothing, ever again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TerrainCellId(pub(super) u64);

impl TerrainCellId {
    /// An id made up by a test that needs one without a registry.
    #[cfg(test)]
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }
}

/// A horizon map registered with the renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TerrainHorizonId(pub(super) u32);

impl TerrainHorizonId {
    /// An id made up by a test that needs one without a registry.
    #[cfg(test)]
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }
}

/// Where a node's heights, splat and normals come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TerrainSource {
    Cell(TerrainCellId),
    Horizon(TerrainHorizonId),
}

/// Why the layers cannot form one texture array.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayerError {
    Count(usize),
    /// A layer's size, format or mip levels differ from the first layer's.
    Mismatch {
        layer: usize,
        found: (u32, u32, TextureFormat, usize),
        expected: (u32, u32, TextureFormat, usize),
    },
}

impl fmt::Display for LayerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let describe = |(width, height, format, levels): (u32, u32, TextureFormat, usize)| {
            format!("{width} x {height} {format:?} with {levels} mip levels")
        };
        match self {
            Self::Count(count) => write!(f, "the terrain needs {LAYER_COUNT} layers, got {count}"),
            Self::Mismatch {
                layer,
                found,
                expected,
            } => write!(
                f,
                "terrain layer {layer} is {}, the other layers are {}: the layers of a \
                 texture array must all have the same size and format",
                describe(*found),
                describe(*expected)
            ),
        }
    }
}

fn shape(texture: &TextureData) -> (u32, u32, TextureFormat, usize) {
    (
        texture.width,
        texture.height,
        texture.format,
        texture.levels.len(),
    )
}

/// Whether `layer` can sit in a texture array next to `reference`.
pub fn check_layer(
    index: usize,
    layer: &TextureData,
    reference: &TextureData,
) -> Result<(), LayerError> {
    if shape(layer) == shape(reference) {
        Ok(())
    } else {
        Err(LayerError::Mismatch {
            layer: index,
            found: shape(layer),
            expected: shape(reference),
        })
    }
}

/// The terrain's layers, all of the same size and format, ready to become one texture
/// array (layer `i` is splat channel `i`).
#[derive(Debug, Clone, PartialEq)]
pub struct LayerArray {
    layers: Vec<TextureData>,
}

impl LayerArray {
    pub fn new(layers: Vec<TextureData>) -> Result<Self, LayerError> {
        if layers.len() != LAYER_COUNT {
            return Err(LayerError::Count(layers.len()));
        }
        for (index, layer) in layers.iter().enumerate() {
            check_layer(index, layer, &layers[0])?;
        }
        Ok(Self { layers })
    }

    pub fn layers(&self) -> &[TextureData] {
        &self.layers
    }

    /// The first layer: every layer has its size, format and mip levels.
    pub fn first(&self) -> &TextureData {
        &self.layers[0]
    }

    /// The bytes of every level of every layer.
    pub fn gpu_bytes(&self) -> u64 {
        self.layers
            .iter()
            .flat_map(|layer| &layer.levels)
            .map(|level| level.len() as u64)
            .sum()
    }
}

/// What a source of terrain (a cell or the horizon map) owns on the GPU: plain data, built
/// on a loader thread (a cell) or before the first frame (the horizon map).
#[derive(Debug, Clone, PartialEq)]
pub struct TerrainSourceData {
    /// Heights in meters (`R32Float`, one level), read texel by texel by the vertex shader.
    pub heights: TextureData,
    /// The heights texel of sample (0, 0): 1 for a cell, whose heights carry a one-sample
    /// border, 0 for the horizon map.
    pub height_offset: u32,
    /// Linear RGBA weights, one texel per sample, with mipmaps.
    pub splat_map: TextureData,
    /// `Rg8Snorm` normals, one texel per sample, with mipmaps.
    pub normal_map: TextureData,
    /// Meters per repeat of each layer's texture.
    pub repeat_lengths: [f32; LAYER_COUNT],
    /// Meters between samples (= between splat and normal texels).
    pub sample_spacing: f32,
}

impl TerrainSourceData {
    /// The bytes the source uploads (its textures, every level, and its uniform): what the
    /// memory budget counts. Logical bytes: what the driver really allocates (alignment,
    /// padding) is not reported on every platform.
    pub fn gpu_bytes(&self) -> u64 {
        let bytes =
            |texture: &TextureData| texture.levels.iter().map(Vec::len).sum::<usize>() as u64;
        bytes(&self.heights)
            + bytes(&self.splat_map)
            + bytes(&self.normal_map)
            + size_of::<TerrainUniform>() as u64
    }
}

/// Heights in meters as an `R32Float` texture of one level, `width` x `height` texels.
pub fn heights_texture(
    width: u32,
    height: u32,
    heights: &[f32],
) -> Result<TextureData, TextureError> {
    let bytes = bytemuck::cast_slice(heights).to_vec();
    TextureData::single_level(width, height, TextureFormat::R32Float, bytes)
}

/// A normal as `Rg8Snorm`: its x and z, each rounded to the nearest of -127..127 / 127.
pub fn encode_normal(normal: Vec3) -> [u8; 2] {
    let quantize = |value: f32| ((value.clamp(-1.0, 1.0) * 127.0).round() as i8) as u8;
    [quantize(normal.x), quantize(normal.z)]
}

/// A normal from its `Rg8Snorm` texel's two values (each -1 to 1), as the fragment shader
/// rebuilds it: the up component from the other two (a terrain's normal always points up).
/// The CPU twin of `decode_normal` in terrain.wgsl.
#[cfg(test)]
pub fn decode_normal(x: f32, z: f32) -> Vec3 {
    let up = (1.0 - x * x - z * z).max(0.0).sqrt();
    Vec3::new(x, up, z).normalize()
}

/// What the GPU reads from an `Rg8Snorm` byte: `max(c / 127, -1)`.
#[cfg(test)]
pub fn snorm_value(byte: u8) -> f32 {
    (f32::from(byte as i8) / 127.0).max(-1.0)
}

/// A normal map of `width` x `height` texels (one per sample) with its mipmaps: each
/// level's normal is the normalized sum of the 2 x 2 normals above it (the average
/// direction; a side already at 1 takes the same texel twice), quantized to `Rg8Snorm` when
/// the level is written; sizes halve rounded down, as the splat map's.
pub fn normal_map(width: u32, height: u32, normals: &[Vec3]) -> Result<TextureData, TextureError> {
    assert_eq!(
        normals.len(),
        width as usize * height as usize,
        "one normal per texel"
    );
    let quantized = |level: &[Vec3]| level.iter().flat_map(|&n| encode_normal(n)).collect();
    let mut current = normals.to_vec();
    let mut levels: Vec<Vec<u8>> = vec![quantized(&current)];
    let (mut w, mut h) = (width as usize, height as usize);
    while w > 1 || h > 1 {
        let (next_w, next_h) = ((w / 2).max(1), (h / 2).max(1));
        let next: Vec<Vec3> = (0..next_w * next_h)
            .map(|index| {
                let (x, y) = (index % next_w, index / next_w);
                let rows = [2 * y, (2 * y + 1).min(h - 1)];
                let columns = [2 * x, (2 * x + 1).min(w - 1)];
                let sum: Vec3 = rows
                    .iter()
                    .flat_map(|&row| columns.iter().map(move |&column| (row, column)))
                    .map(|(row, column)| current[row * w + column])
                    .sum();
                sum.normalize_or(Vec3::Y)
            })
            .collect();
        levels.push(quantized(&next));
        current = next;
        (w, h) = (next_w, next_h);
    }
    TextureData::from_levels(width, height, TextureFormat::Rg8Snorm, levels)
}

/// The patch's triangles: two per square, split along the diagonal from `(i, j)` to
/// `(i + 1, j + 1)` as the ground query is (`rol_world::Heightmap::triangles`), counter-
/// clockwise seen from above. A vertex's index is `j * PATCH_SIDE + i`. Ordered by quarter
/// of the patch, the first quarter (`i` and `j` below 16) first, so a node drawn over a
/// quarter of its area uses the first [`QUARTER_INDEX_COUNT`] indices.
pub fn patch_indices() -> Vec<u16> {
    let half = PATCH_QUADS / 2;
    let mut indices = Vec::with_capacity(PATCH_INDEX_COUNT as usize);
    for (quarter_x, quarter_z) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        for j in quarter_z * half..(quarter_z + 1) * half {
            for i in quarter_x * half..(quarter_x + 1) * half {
                let index = |di: u32, dj: u32| ((j + dj) * PATCH_SIDE + i + di) as u16;
                // +x triangle (00, 11, 10) and +z triangle (00, 01, 11): counter-clockwise
                // seen from +y, in a right-handed world where +z points towards the viewer
                indices.extend([index(0, 0), index(1, 1), index(1, 0)]);
                indices.extend([index(0, 0), index(0, 1), index(1, 1)]);
            }
        }
    }
    indices
}

/// The grid position `(i, j)` of a patch vertex from its index.
#[cfg(test)]
pub fn patch_grid(index: u32) -> (u32, u32) {
    (index % PATCH_SIDE, index / PATCH_SIDE)
}

/// One node to draw: an instance of the patch. Plain data the selection writes and the
/// vertex shader reads (instance step rate).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct TerrainNodeInstance {
    /// The node's corner, in its source's samples (integers: no rounding anywhere).
    pub origin: [u32; 2],
    /// Samples of the source between two vertices of the patch: 2^level for a cell,
    /// 2^(level - 3) for the horizon map.
    pub step: u32,
    /// The level of detail (0 the finest), for the debug tint.
    pub level: u32,
    /// The distances from the LOD center where the morph starts and where it is complete.
    pub morph: [f32; 2],
}

impl TerrainNodeInstance {
    const ATTRIBUTES: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
        0 => Uint32x2, 1 => Uint32, 2 => Uint32, 3 => Float32x2
    ];

    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<TerrainNodeInstance>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &Self::ATTRIBUTES,
    };
}

/// The nodes drawn from one source: its place in the world and its ranges of instances.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerrainBatch {
    pub source: TerrainSource,
    /// World position of the source's sample (0, 0) (heights are world heights: y is 0).
    pub corner: Vec3,
    /// Instances drawn with the whole patch: `(first, count)` in the frame's nodes.
    pub whole: (u32, u32),
    /// Instances drawn with a quarter of the patch.
    pub quarters: (u32, u32),
}

/// Rust twin of `Terrain` in terrain.wgsl (group 1, per source), in 16-byte blocks.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct TerrainUniform {
    pub repeat_lengths: [f32; 4],
    /// Source-local x and z in meters to splat (and normal) map coordinates:
    /// `local * scale + offset`.
    pub splat_scale: [f32; 2],
    pub splat_offset: [f32; 2],
    /// Meters between samples.
    pub sample_spacing: f32,
    /// The heights texel of sample (0, 0).
    pub height_offset: u32,
    pub unused: [u32; 2],
}

impl TerrainUniform {
    pub fn new(source: &TerrainSourceData) -> Self {
        let (width, height) = (
            source.splat_map.width as f32,
            source.splat_map.height as f32,
        );
        Self {
            repeat_lengths: source.repeat_lengths,
            splat_scale: [
                1.0 / (source.sample_spacing * width),
                1.0 / (source.sample_spacing * height),
            ],
            splat_offset: [0.5 / width, 0.5 / height],
            sample_spacing: source.sample_spacing,
            height_offset: source.height_offset,
            unused: [0; 2],
        }
    }

    /// The splat map coordinate of a source-local position: what the shader computes.
    #[cfg(test)]
    pub fn splat_coordinate(&self, local_x: f32, local_z: f32) -> [f32; 2] {
        [
            local_x * self.splat_scale[0] + self.splat_offset[0],
            local_z * self.splat_scale[1] + self.splat_offset[1],
        ]
    }
}

/// Rust twin of `Draw` in terrain.wgsl (group 2, per batch and frame).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct TerrainDrawUniform {
    /// The source's sample (0, 0), relative to the render origin; w unused.
    pub corner: [f32; 4],
    /// The LOD center, relative to the render origin; w is 1 to tint the terrain by level
    /// (`L`).
    pub lod_center: [f32; 4],
}

impl TerrainDrawUniform {
    /// Where a batch's source is drawn this frame, from the render `origin`, with the LOD
    /// center and whether the terrain is tinted by level (`L`).
    pub fn new(batch_corner: Vec3, origin: Vec3, lod_center: Vec3, tint: bool) -> Self {
        Self {
            corner: (batch_corner - origin).extend(0.0).to_array(),
            lod_center: (lod_center - origin)
                .extend(if tint { 1.0 } else { 0.0 })
                .to_array(),
        }
    }
}

/// How strongly the tint covers a surface's own color: the shapes stay readable. The CPU twin
/// of `TINT_AMOUNT` in terrain.wgsl (a test compares them), used for the props' tint
/// (milestone 9).
pub const LOD_TINT_AMOUNT: f32 = 0.65;

/// The colors of the levels of detail when `L` tints the terrain (and, from milestone 9, the
/// props), linear RGB, 0 the finest: the CPU twin of `lod_tint`'s palette in terrain.wgsl.
pub const LOD_TINTS: [[f32; 3]; 8] = [
    [0.9, 0.1, 0.1],
    [0.95, 0.55, 0.05],
    [0.9, 0.9, 0.1],
    [0.1, 0.8, 0.2],
    [0.1, 0.75, 0.85],
    [0.15, 0.3, 0.95],
    [0.6, 0.2, 0.9],
    [0.95, 0.95, 0.95],
];

/// The tint of a level of detail plus its morph (`level + morph`): its level's color,
/// blended towards the next level's across the morph. The CPU twin of `lod_tint` in
/// terrain.wgsl; the props' tint (milestone 9).
pub fn lod_tint(lod: f32) -> Vec3 {
    let level = lod.floor().clamp(0.0, 7.0) as usize;
    let next = (level + 1).min(7);
    Vec3::from(LOD_TINTS[level]).lerp(
        Vec3::from(LOD_TINTS[next]),
        (lod - level as f32).clamp(0.0, 1.0),
    )
}

/// What the vertex shader computes for one patch vertex (the CPU twin of `vs_main` in
/// terrain.wgsl, for tests): its position relative to the source's sample (0, 0), in
/// meters (x, height, z), and its morph factor. `corner` and `lod_center` are relative to
/// the same origin; `height(x, z)` is the height of the source's sample `(x, z)`.
///
/// The morph comes from the vertex's position before morphing, so a vertex shared by two
/// nodes (same sample, same inputs) gets the same factor in both. Fully morphed (factor
/// 1), it is exactly its target sample, height included: selected, not blended, since a
/// blend `a + (b - a) * 1` may round.
#[cfg(test)]
pub fn patch_vertex(
    grid: (u32, u32),
    node: &TerrainNodeInstance,
    spacing: f32,
    corner: Vec3,
    lod_center: Vec3,
    height: impl Fn(u32, u32) -> f32,
) -> (Vec3, f32) {
    let sample = (
        node.origin[0] + grid.0 * node.step,
        node.origin[1] + grid.1 * node.step,
    );
    let own = height(sample.0, sample.1);
    let position = corner + Vec3::new(sample.0 as f32 * spacing, own, sample.1 as f32 * spacing);
    let distance = position.distance(lod_center);
    let [start, end] = node.morph;
    let morph = ((distance - start) / (end - start)).clamp(0.0, 1.0);
    // an odd vertex slides onto its even neighbor, towards -x and -z
    let target = (
        sample.0 - (grid.0 % 2) * node.step,
        sample.1 - (grid.1 % 2) * node.step,
    );
    let target_height = height(target.0, target.1);
    let local = if morph >= 1.0 {
        Vec3::new(target.0 as f32, target_height, target.1 as f32)
    } else {
        let xz = glam::Vec2::new(sample.0 as f32, sample.1 as f32)
            .lerp(glam::Vec2::new(target.0 as f32, target.1 as f32), morph);
        Vec3::new(xz.x, own + (target_height - own) * morph, xz.y)
    };
    (
        Vec3::new(local.x * spacing, local.y, local.z * spacing),
        morph,
    )
}

/// How much of each layer a point shows, from its splat weights: normalized so they sum to
/// 1, and all of layer 0 when they sum to 0 (a badly painted map) instead of dividing by
/// zero. The CPU twin of `blend_weights` in terrain.wgsl, for tests.
#[cfg(test)]
pub fn blend_weights(splat: [f32; LAYER_COUNT]) -> [f32; LAYER_COUNT] {
    let sum: f32 = splat.iter().sum();
    if sum <= 0.0 {
        [1.0, 0.0, 0.0, 0.0]
    } else {
        splat.map(|weight| weight / sum)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(side: u32, format: TextureFormat) -> TextureData {
        TextureData::from_rgba8(side, side, format, vec![128; (side * side * 4) as usize])
            .expect("valid")
    }

    #[test]
    fn layers_of_equal_size_and_format_form_an_array() {
        let layers = vec![layer(256, TextureFormat::Rgba8Srgb); LAYER_COUNT];
        let array = LayerArray::new(layers).expect("matching layers");
        assert_eq!(array.layers().len(), LAYER_COUNT);
        assert_eq!(array.first().width, 256);
    }

    #[test]
    fn layers_of_different_sizes_or_formats_are_refused() {
        let good = layer(256, TextureFormat::Rgba8Srgb);
        let mut layers = vec![good.clone(); LAYER_COUNT];
        layers[2] = layer(128, TextureFormat::Rgba8Srgb);
        let error = LayerArray::new(layers).expect_err("different size");
        assert!(
            matches!(error, LayerError::Mismatch { layer: 2, .. }),
            "{error:?}"
        );
        let message = error.to_string();
        assert!(
            message.contains("layer 2") && message.contains("128 x 128"),
            "{message}"
        );
        assert!(message.contains("256 x 256"), "{message}");

        let mut layers = vec![good.clone(); LAYER_COUNT];
        layers[3] = layer(256, TextureFormat::Rgba8Linear);
        let error = LayerArray::new(layers).expect_err("different format");
        assert!(
            matches!(error, LayerError::Mismatch { layer: 3, .. }),
            "{error:?}"
        );
        assert!(error.to_string().contains("Rgba8Linear"), "{error}");

        let error = LayerArray::new(vec![good; 3]).expect_err("three layers");
        assert_eq!(error, LayerError::Count(3));
    }

    /// A full cell's drawn data (milestone 8: about 0.76 MiB): its bordered heights as
    /// `R32Float` (259^2 x 4 B), its splat map with mipmaps (257^2 x 4 B and the levels
    /// 128 ... 1), its normal map with mipmaps (2 B a texel) and its uniform.
    pub fn full_cell() -> TerrainSourceData {
        let heights = heights_texture(259, 259, &vec![0.0; 259 * 259]).expect("valid");
        let splat_map =
            TextureData::linear_with_mipmaps(257, 257, [255, 0, 0, 0].repeat(257 * 257))
                .expect("valid");
        let normal_map = normal_map(257, 257, &vec![Vec3::Y; 257 * 257]).expect("valid");
        TerrainSourceData {
            heights,
            height_offset: 1,
            splat_map,
            normal_map,
            repeat_lengths: [1.0; LAYER_COUNT],
            sample_spacing: 1.0,
        }
    }

    /// Changed by design (milestone 8, scope item 4): a cell no longer owns 66 049 vertices
    /// (1.76 MiB) but its textures, about 0.76 MiB (D3, D7, D13).
    #[test]
    fn a_full_cell_owns_about_0_76_mib() {
        let cell = full_cell();
        // the 257 chain: 257, 128, 64 ... 1 (9 levels), 21 845 texels below level 0
        assert_eq!(cell.splat_map.levels.len(), 9);
        assert_eq!(cell.normal_map.levels.len(), 9);
        let below: usize = (1..9).map(|level| (257_usize >> level).pow(2)).sum();
        assert_eq!(below, 21_845);
        let expected = 259 * 259 * 4 + (257 * 257 + below) * 4 + (257 * 257 + below) * 2 + 48;
        assert_eq!(cell.gpu_bytes(), expected as u64);
        let mib = cell.gpu_bytes() as f64 / f64::from(1 << 20);
        assert!((mib - 0.759).abs() < 0.001, "{mib}");
        let layers =
            LayerArray::new(vec![layer(4, TextureFormat::Rgba8Srgb); LAYER_COUNT]).expect("valid");
        // four layers of 4 x 4 RGBA texels with their mip levels (2 x 2 and 1 x 1)
        assert_eq!(layers.gpu_bytes(), 4 * (16 + 4 + 1) * 4);
    }

    /// The splat map's levels halve rounded down and average the 2 x 2 texels above.
    #[test]
    fn the_splat_maps_mipmaps_average_2_by_2_texels() {
        let rgba: Vec<u8> = (0..5 * 5)
            .flat_map(|index| [(index * 10) as u8, 0, 0, 255])
            .collect();
        let texture = TextureData::linear_with_mipmaps(5, 5, rgba).expect("valid");
        assert_eq!(texture.levels.len(), 3);
        assert_eq!(texture.level_size(1), (2, 2));
        // texels 0, 1, 5, 6 (x 10): 30
        assert_eq!(texture.levels[1][0], 30);
        assert_eq!(texture.format, TextureFormat::Rgba8Linear);
    }

    /// A normal survives its quantization within a 127th per component, and a mip level's
    /// normal is the average direction of the four above it.
    #[test]
    fn normals_are_quantized_and_averaged_by_direction() {
        for normal in [
            Vec3::Y,
            Vec3::new(0.3, 0.9, -0.2).normalize(),
            Vec3::new(-0.74, 0.67, 0.0).normalize(),
        ] {
            let [x, z] = encode_normal(normal);
            let decoded = decode_normal(snorm_value(x), snorm_value(z));
            assert!(decoded.distance(normal) < 0.012, "{normal} -> {decoded}");
        }
        let tilted = Vec3::new(0.6, 0.8, 0.0);
        let mirrored = Vec3::new(-0.6, 0.8, 0.0);
        let map = normal_map(2, 2, &[tilted, mirrored, tilted, mirrored]).expect("valid");
        assert_eq!(map.levels.len(), 2);
        // opposite tilts average to straight up
        assert_eq!(map.levels[1], encode_normal(Vec3::Y));
        // a rectangle (a region of 3 x 1 cells): levels down to 1 x 1
        let wide = normal_map(5, 2, &[Vec3::Y; 10]).expect("valid");
        assert_eq!(
            (0..wide.levels.len())
                .map(|level| wide.level_size(level))
                .collect::<Vec<_>>(),
            [(5, 2), (2, 1), (1, 1)]
        );
    }

    /// Counter-clockwise seen from above, split along the ground query's diagonal, the
    /// first quarter first.
    #[test]
    fn the_patch_follows_the_query_diagonal_by_quarters() {
        let indices = patch_indices();
        assert_eq!(indices.len() as u32, PATCH_INDEX_COUNT);
        assert_eq!(PATCH_INDEX_COUNT, 32 * 32 * 6);
        let position = |index: u16| {
            let (i, j) = patch_grid(u32::from(index));
            Vec3::new(i as f32, 0.0, j as f32)
        };
        for (number, triangle) in indices.as_chunks::<3>().0.iter().enumerate() {
            let [a, b, c] = triangle.map(position);
            // counter-clockwise seen from above: (b - a) x (c - a) points up, the winding
            // the pipeline treats as front (as milestone 5's mesh)
            assert!(
                (b - a).cross(c - a).y > 0.0,
                "triangle {number} {triangle:?}"
            );
            // every triangle has the diagonal (i, j) - (i + 1, j + 1) as an edge
            let low = a.min(b).min(c);
            let has = |p: Vec3| [a, b, c].contains(&p);
            assert!(
                has(low) && has(low + Vec3::new(1.0, 0.0, 1.0)),
                "{triangle:?}"
            );
            if number < (QUARTER_INDEX_COUNT / 3) as usize {
                assert!(low.x < 16.0 && low.z < 16.0, "quarter: {triangle:?}");
            }
        }
    }

    /// The splat map coordinate of sample `i` is the center of texel `i`.
    #[test]
    fn splat_coordinates_land_on_texel_centers() {
        let cell = full_cell();
        let uniform = TerrainUniform::new(&cell);
        assert_eq!(uniform.repeat_lengths, [1.0; 4]);
        assert_eq!((uniform.sample_spacing, uniform.height_offset), (1.0, 1));
        for i in [0, 1, 128, 256] {
            let [u, v] = uniform.splat_coordinate(i as f32, i as f32);
            let center = (i as f32 + 0.5) / 257.0;
            assert!(
                (u - center).abs() < 1e-6 && (v - center).abs() < 1e-6,
                "sample {i}"
            );
        }
        // 16-byte blocks: a vec4, two vec2, then a block of scalars
        assert_eq!(size_of::<TerrainUniform>(), 48);
        assert_eq!(size_of::<TerrainDrawUniform>(), 32);
        assert_eq!(size_of::<TerrainNodeInstance>(), 24);
    }

    /// `[check: LOD tint and overlay text tests]`: `L` reaches the batch's uniform (w of the
    /// LOD center), every level has a color of its own, and the morph blends towards the
    /// next level's; the twin's palette is the shader's.
    #[test]
    fn the_lod_tint_flag_reaches_the_uniform_and_each_level_has_its_color() {
        let origin = Vec3::new(9.0, 1.0, 13.0);
        let tinted = TerrainDrawUniform::new(Vec3::new(-256.0, 0.0, 0.0), origin, origin, true);
        assert_eq!(tinted.lod_center[3], 1.0);
        assert_eq!(tinted.corner, [-265.0, -1.0, -13.0, 0.0]);
        let plain = TerrainDrawUniform::new(Vec3::ZERO, origin, origin, false);
        assert_eq!(plain.lod_center[3], 0.0);
        for (a, first) in LOD_TINTS.iter().enumerate() {
            for second in &LOD_TINTS[a + 1..] {
                assert!(Vec3::from(*first).distance(Vec3::from(*second)) > 0.3);
            }
        }
        assert_eq!(lod_tint(2.0), Vec3::from(LOD_TINTS[2]));
        // the props' tint covers their color as the terrain's does
        assert!(
            super::super::gpu_terrain::TERRAIN_SHADER
                .contains(&format!("const TINT_AMOUNT: f32 = {LOD_TINT_AMOUNT};"))
        );
        let halfway = lod_tint(2.5);
        assert!(
            halfway.distance(Vec3::from(LOD_TINTS[2]).lerp(Vec3::from(LOD_TINTS[3]), 0.5)) < 1e-6
        );
        // the shader's palette, in the same order
        let shader = include_str!("../../shaders/terrain.wgsl");
        let palette = &shader[shader.find("array<vec3<f32>, 8>(").expect("the palette")..];
        for color in LOD_TINTS {
            let text = format!("vec3<f32>({:?}, {:?}, {:?})", color[0], color[1], color[2]);
            assert!(
                palette.contains(&text),
                "{text} not in the shader's palette"
            );
        }
    }

    #[test]
    fn weights_are_normalized_and_an_empty_texel_shows_layer_0() {
        assert_eq!(blend_weights([0.5, 0.5, 0.0, 0.0]), [0.5, 0.5, 0.0, 0.0]);
        assert_eq!(blend_weights([0.2, 0.2, 0.2, 0.2]), [0.25; 4]);
        assert_eq!(blend_weights([0.0; 4]), [1.0, 0.0, 0.0, 0.0]);
        let sum: f32 = blend_weights([0.1, 0.7, 0.3, 0.9]).iter().sum();
        assert!((sum - 1.0).abs() < 1e-6);
    }
}
