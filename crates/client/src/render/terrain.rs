//! The terrain as render data: what the terrain pipeline draws (`render::gpu_terrain`),
//! as plain data testable without a GPU. The renderer knows nothing of heightmaps: the
//! scene turns one into vertices, and the application loads the textures.
//!
//! - **One mesh per cell** (milestone 5, D5): one vertex per height sample and two
//!   triangles per grid square, with **32-bit indices**: a 257 x 257 grid has 66 049
//!   vertices, more than the 65 536 a 16-bit index can name. Milestone 8 replaces this
//!   geometry with a continuous LOD; the texturing below stays.
//! - **Layers** (D6): four textures of equal size and format (grass, dirt, rock...)
//!   uploaded as one **texture array**: a single texture with several layers, sampled by
//!   layer index. Its layers must match, because they are one texture.
//! - **Splat map**: an RGBA data texture, one channel per layer, saying how much of each
//!   layer covers each point. One texel per height sample (257 x 257), aligned with them:
//!   texel `i` sits on sample `i`, so its texture coordinate is `(i + 0.5) / 257`, the
//!   center of the texel. Uploaded linear (it holds weights, not colors) with one level.
//! - **Texture coordinates from the position** (planar projection, D8): a layer's
//!   coordinate is the cell-local position seen from above, `u` along +x and `v` along
//!   +z, divided by the layer's repeat length in meters. Cell-local, not world: 8 km from
//!   the origin a world coordinate in `f32` keeps only about half a millimeter, an eighth
//!   of a texel of a texture repeating every meter, and the texture would swim as the
//!   camera moves. Across cells (milestone 7) the tiling stays seamless as long as the cell
//!   size is a multiple of every repeat length.
//! - **Shared and owned** (milestone 7, scope item 9): every cell has the same triangles, so
//!   they share **one index buffer** (a [`TerrainGridId`]), and the cells using the same
//!   four layers share **one layer array** (a [`TerrainLayersId`]). Each cell owns only its
//!   vertices, its splat map and its uniform: about 1.76 MiB instead of 4.6 MiB.
//! - **Ids never reused** (D8 (b)): a cell's [`TerrainCellId`] comes from a counter that
//!   only goes up, so once a cell is removed its id can never name another cell's data.

use std::fmt;

use bytemuck::{Pod, Zeroable};

use super::texture::{TextureData, TextureFormat};

/// Layers of the terrain: one per channel of the splat map (RGBA).
pub const LAYER_COUNT: usize = 4;

/// The layers' size when none could be loaded to impose one.
pub const DEFAULT_LAYER_SIDE: u32 = 256;

/// A layer array registered with the renderer, shared by the cells using its layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TerrainLayersId(pub(super) u32);

/// A grid of triangles (an index buffer) registered with the renderer, shared by every
/// cell with that many samples per side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TerrainGridId(pub(super) u32);

/// A cell of terrain registered with the renderer: its own vertices, splat map and
/// uniform. Never reused: a removed cell's id names nothing, ever again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TerrainCellId(pub(super) u64);

impl TerrainCellId {
    /// An id made up by a test that needs one without a registry.
    #[cfg(test)]
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }
}

/// One terrain vertex: a height sample. No texture coordinates: the shader computes
/// them from the position.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct TerrainVertex {
    /// Relative to the cell's corner, in meters (the height is the world height).
    pub position: [f32; 3],
    /// Unit vector, from the heights (`rol_world::Heightmap::sample_normal`).
    pub normal: [f32; 3],
}

impl TerrainVertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 2] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];

    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<TerrainVertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &Self::ATTRIBUTES,
    };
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
}

/// A splat map giving the whole cell to layer 0: what a cell shows when its splat map
/// cannot be loaded.
#[cfg(test)]
pub fn splat_map_of_layer_0(width: u32, height: u32) -> TextureData {
    let rgba = [255, 0, 0, 0].repeat(width as usize * height as usize);
    TextureData::single_level(width, height, TextureFormat::Rgba8Linear, rgba)
        .expect("the splat map's size comes from a valid heightmap")
}

/// What one cell of terrain owns on the GPU: plain data, built on a loader thread.
#[derive(Debug, Clone, PartialEq)]
pub struct TerrainCellData {
    /// One per height sample, relative to the cell's corner; the triangles are its grid's.
    pub vertices: Vec<TerrainVertex>,
    /// Linear RGBA, one level, one texel per height sample.
    pub splat_map: TextureData,
    /// Meters per repeat of each layer's texture.
    pub repeat_lengths: [f32; LAYER_COUNT],
    /// Meters between height samples (= between splat texels).
    pub sample_spacing: f32,
}

impl TerrainCellData {
    /// The bytes the cell uploads (its vertices, splat map and uniform): what the memory
    /// budget counts. Logical bytes: what the driver really allocates (alignment, padding)
    /// is not reported on every platform.
    pub fn gpu_bytes(&self) -> u64 {
        let vertices = std::mem::size_of_val(self.vertices.as_slice());
        let splat: usize = self.splat_map.levels.iter().map(Vec::len).sum();
        (vertices + splat + size_of::<TerrainUniform>()) as u64
    }
}

impl LayerArray {
    /// The bytes of every level of every layer.
    pub fn gpu_bytes(&self) -> u64 {
        self.layers
            .iter()
            .flat_map(|layer| &layer.levels)
            .map(|level| level.len() as u64)
            .sum()
    }
}

/// The bytes of a grid's 32-bit indices.
pub fn grid_bytes(indices: &[u32]) -> u64 {
    std::mem::size_of_val(indices) as u64
}

/// Rust twin of `Terrain` in terrain.wgsl, in 16-byte blocks.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct TerrainUniform {
    pub repeat_lengths: [f32; 4],
    /// Cell-local x and z in meters to splat map coordinates: `local * scale + offset`.
    pub splat_scale: [f32; 2],
    pub splat_offset: [f32; 2],
}

impl TerrainUniform {
    pub fn new(terrain: &TerrainCellData) -> Self {
        let (width, height) = (
            terrain.splat_map.width as f32,
            terrain.splat_map.height as f32,
        );
        Self {
            repeat_lengths: terrain.repeat_lengths,
            splat_scale: [
                1.0 / (terrain.sample_spacing * width),
                1.0 / (terrain.sample_spacing * height),
            ],
            splat_offset: [0.5 / width, 0.5 / height],
        }
    }

    /// The splat map coordinate of a cell-local position: what the shader computes.
    #[cfg(test)]
    pub fn splat_coordinate(&self, local_x: f32, local_z: f32) -> [f32; 2] {
        [
            local_x * self.splat_scale[0] + self.splat_offset[0],
            local_z * self.splat_scale[1] + self.splat_offset[1],
        ]
    }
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
    fn terrain_vertex_is_tightly_packed() {
        assert_eq!(size_of::<TerrainVertex>(), 24);
        assert_eq!(TerrainVertex::LAYOUT.array_stride, 24);
        assert_eq!(TerrainVertex::ATTRIBUTES[1].offset, 12);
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

    /// The splat map is uploaded linear with a single level, and sample `i` reads the
    /// center of texel `i`: `(i + 0.5) / 257`.
    #[test]
    fn splat_coordinates_land_on_texel_centers() {
        let splat_map = splat_map_of_layer_0(257, 257);
        assert_eq!(splat_map.format, TextureFormat::Rgba8Linear);
        assert!(!splat_map.format.is_srgb());
        assert_eq!(splat_map.levels.len(), 1);
        assert_eq!(splat_map.levels[0][..8], [255, 0, 0, 0, 255, 0, 0, 0]);

        let terrain = TerrainCellData {
            vertices: Vec::new(),
            splat_map,
            repeat_lengths: [1.0, 2.0, 4.0, 8.0],
            sample_spacing: 1.0,
        };
        let uniform = TerrainUniform::new(&terrain);
        assert_eq!(uniform.repeat_lengths, [1.0, 2.0, 4.0, 8.0]);
        for i in [0, 1, 128, 256] {
            let [u, v] = uniform.splat_coordinate(i as f32, i as f32);
            let center = (i as f32 + 0.5) / 257.0;
            assert!(
                (u - center).abs() < 1e-6 && (v - center).abs() < 1e-6,
                "sample {i}"
            );
        }
        // 16-byte blocks: a vec4, then two vec2
        assert_eq!(size_of::<TerrainUniform>(), 32);
    }

    /// A full cell owns about 1.76 MiB: its vertices (66 049 x 24 B), its splat map
    /// (257^2 x 4 B) and its uniform; the shared grid's indices are 1.5 MiB once.
    #[test]
    fn a_full_cell_owns_about_1_76_mib() {
        let cell = TerrainCellData {
            vertices: vec![TerrainVertex::zeroed(); 257 * 257],
            splat_map: splat_map_of_layer_0(257, 257),
            repeat_lengths: [1.0; LAYER_COUNT],
            sample_spacing: 1.0,
        };
        assert_eq!(cell.gpu_bytes(), 66_049 * 24 + 66_049 * 4 + 32);
        let mib = cell.gpu_bytes() as f64 / f64::from(1 << 20);
        assert!((mib - 1.764).abs() < 0.001, "{mib}");
        let indices: Vec<u32> = rol_world::Heightmap::grid_triangles(257)
            .flatten()
            .collect();
        assert_eq!(grid_bytes(&indices), 256 * 256 * 6 * 4);
        let layers =
            LayerArray::new(vec![layer(4, TextureFormat::Rgba8Srgb); LAYER_COUNT]).expect("valid");
        // four layers of 4 x 4 RGBA texels with their mip levels (2 x 2 and 1 x 1)
        assert_eq!(layers.gpu_bytes(), 4 * (16 + 4 + 1) * 4);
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
