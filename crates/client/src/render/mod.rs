//! Layer 1, platform: the GPU (docs/CONVENTIONS.md, section 7.1).
//!
//! The connection to the GPU, the pipelines and their shaders, the precision
//! techniques of a large world (camera-relative rendering, reversed-Z), the frame
//! statistics measured on the GPU and reading images back. It **knows nothing
//! about the game**: every frame it draws a [`RenderFrame`], plain data extracted
//! by the layers above, and it never reads game state. In the other direction, no
//! layer above uses wgpu types except `app`, which owns the window and the frame
//! loop.

mod context;
#[cfg(test)]
mod coverage;
pub mod far_props;
mod gpu_shadow;
mod gpu_sky;
mod gpu_terrain;
mod gpu_texture;
mod gpu_timer;
mod image;
pub mod impostor;
pub mod lines;
mod material;
mod mesh;
pub mod particles;
mod post;
mod readback;
mod renderer;
pub mod shadow;
pub mod skin;
pub mod sky;
mod stream_buffer;
pub mod terrain;
pub mod text;
pub mod texture;
mod viewpoint;

pub use context::{GpuContext, WindowSurface};
pub use far_props::{FarCopy, FarDraw, FarFrame, FarPropInstance, FarRecordsId, FarWrite};
pub use gpu_timer::GpuTimes;
pub use image::Image;
pub use impostor::{ImpostorData, ImpostorDraw, ImpostorId};
pub use lines::LineVertex;
pub use material::{AlphaMode, Material, MaterialId, MemoryUsage, Registrar, TextureId};
pub use mesh::{Bounds, MeshData, MeshId, Vertex, bounds_of, transformed_bounds};
// the plain-data id bookkeeping, a `Registrar` for tests without a GPU
#[cfg(test)]
pub use material::Registry;
pub use post::PostSettings;
#[cfg(test)]
pub use post::tone_map;
pub use readback::OffscreenTarget;
pub use renderer::{
    DrawCounts, DrawKind, KindCounts, Lighting, MeshBatch, MeshDraw, MeshInstance, MeshPlacement,
    RenderFrame, Renderer, ShadowCasters, ShadowFrame, TerrainDecal, TerrainFrame, TerrainRing,
    TextureFiltering,
};
// the shadow passes' counts by cascade, for the stress report's tests (milestone 12)
#[cfg(test)]
pub use renderer::ShadowCounts;
pub use sky::{Fog, Sky};
pub use terrain::{
    TerrainBatch, TerrainCellId, TerrainHorizonId, TerrainLayersId, TerrainNodeInstance,
    TerrainSource,
};
pub use text::GlyphInstance;
pub use texture::TextureData;
pub use viewpoint::Viewpoint;
