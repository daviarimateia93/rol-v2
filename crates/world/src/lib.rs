//! The world's data and its queries: what the ground is, shared by the client (drawing it,
//! picking with the mouse), the simulation (walking on it, milestone 6), the cooker
//! (milestone 9) and the server (milestone 12).
//!
//! Plain data and pure functions (docs/CONVENTIONS.md, sections 4 and 6): no IO, no
//! threads, no global state, the same answer for the same input. The crate interprets
//! bytes but never opens files: whoever reads a file hands the bytes over.
//!
//! World convention: right-handed, +Y up, 1 unit = 1 meter.
//!
//! The world is a region: a grid of cells ([`grid`]), each stored in a versioned cell file
//! ([`format`]) and its ground one [`Heightmap`]. The cells loaded now answer the ground
//! queries together ([`LoadedCells`]), and the [`Ring`] says which cells to load around a
//! center (milestone 7). The [`HorizonMap`] holds the whole region at a low resolution, for
//! drawing the terrain far away (milestone 8).

pub mod format;
pub mod grid;
mod ground;
mod heightmap;
pub mod horizon;
mod pyramid;
mod raycast;
mod region;
mod rings;

pub use format::{
    Cell, CellHeader, FormatError, HeightStep, PropKind, PropPlacement, RegionManifest, Sections,
    TerrainLayer,
};
pub use grid::{CellCoord, CellRect, RegionGrid};
pub use ground::Ground;
pub use heightmap::{HeightEncoding, Heightmap, HeightmapError, square_gradients};
pub use horizon::{
    HorizonBuildError, HorizonBuilder, HorizonContribution, HorizonHeader, HorizonLayout,
    HorizonMap,
};
pub use pyramid::RangePyramid;
pub use raycast::RayHit;
pub use region::{CellLookup, InsertError, LoadedCells};
pub use rings::{Ring, RingChanges, priority};
