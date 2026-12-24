//! What the cooker writes and the game reads (milestone 9, D1 (b)): the cooked data's
//! formats and where each file goes, shared by the cooker (`rol-assets`) and the client.
//!
//! The same split as `rol-protocol` for the network: the client reads what the cooker
//! writes without ever linking the cooker (its glTF reader, its simplifier, its
//! generators). Plain data and pure functions: bytes in, bytes out, no file is opened here
//! (like `rol-world`). The region's own formats (cells, manifest, horizon map) stay in
//! `rol-world`, which the server reads too.

pub mod keys;
