//! Textures on the CPU, as the renderer takes them: plain data, testable without a GPU; only
//! the upload (`render::gpu_texture`) uses wgpu.
//!
//! Since milestone 10 the types and milestone 4's mip builder live in `rol-cooked` (the
//! cooker builds the mipmaps offline and compresses them; the client builds its cells' splat
//! and normal maps with the same builder at run time), and the client no longer decodes PNG:
//! it reads cooked textures (`app::assets`). See `rol_cooked::texture` for the concepts
//! (texels, mip levels, sRGB, block compression).

pub use rol_cooked::texture::{TextureData, TextureError, TextureFormat};
