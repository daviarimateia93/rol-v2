//! The world's data and its queries: what the ground is, shared by the client (drawing it,
//! picking with the mouse), the simulation (walking on it, milestone 6), the cooker
//! (milestone 9) and the server (milestone 12).
//!
//! Plain data and pure functions (docs/CONVENTIONS.md, sections 4 and 6): no IO, no
//! threads, no global state, the same answer for the same input. The crate interprets
//! bytes but never opens files: whoever reads a file hands the samples over.
//!
//! World convention: right-handed, +Y up, 1 unit = 1 meter.
//!
//! For now the world is one [`Heightmap`]: the heights of one cell of terrain. Later
//! milestones grow it into the `Cell` of the glossary (props, navmesh, zones) and a grid
//! of cells streamed in rings (milestone 7).

mod heightmap;
mod raycast;

pub use heightmap::{HeightEncoding, Heightmap, HeightmapError, square_gradients};
pub use raycast::RayHit;
