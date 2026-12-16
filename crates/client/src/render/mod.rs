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
mod gpu_timer;
mod image;
pub mod lines;
mod mesh;
mod readback;
mod renderer;
mod stream_buffer;
pub mod text;
mod viewpoint;

pub use context::{GpuContext, WindowSurface};
pub use image::Image;
pub use lines::LineVertex;
pub use readback::OffscreenTarget;
pub use renderer::{Lighting, MeshInstance, RenderFrame, Renderer};
// the background color, which the acceptance tests compare pixels against
#[cfg(test)]
pub use renderer::CLEAR_COLOR;
pub use text::GlyphInstance;
pub use viewpoint::Viewpoint;
