//! What the cooker writes and the game reads (milestone 9, D1 (b)): the cooked data's
//! formats (meshes, materials and, since milestone 10, textures and the region's far props; since milestone 11, impostors) and where each file goes, shared by the cooker (`rol-assets`) and the client.
//!
//! The same split as `rol-protocol` for the network: the client reads what the cooker
//! writes without ever linking the cooker (its glTF reader, its simplifier, its
//! generators). Plain data and pure functions: bytes in, bytes out, no file is opened here
//! (like `rol-world`). The region's own formats (cells, manifest, horizon map) stay in
//! `rol-world`, which the server reads too.

mod bytes;
pub mod character;
pub mod far_props;
pub mod impostor;
pub mod keys;
pub mod material;
pub mod mesh;
pub mod texture;

pub use bytes::CookedError;
pub use far_props::{FarCell, FarProp, FarProps};
pub use impostor::CookedImpostor;
pub use material::{CookedMaterial, MaterialAlpha};
pub use mesh::{CookedMesh, MeshLevel, MeshVertex};
pub use texture::{CookedTexture, TextureData, TextureFormat};
