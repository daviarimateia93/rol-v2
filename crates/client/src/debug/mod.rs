//! Layer 2, tools: developer debug tools built on the renderer (docs/CONVENTIONS.md,
//! section 7.1). Debug lines, debug text and frame statistics.
//!
//! Everything here is *immediate mode*: any code adds shapes or text during a
//! frame, the renderer draws them, and the collectors are cleared for the next
//! frame. The tools know the renderer's data types (line vertices, glyph instances)
//! but nothing about the game: what to draw is decided by the layers above.

pub mod lines;
pub mod stats;
pub mod text;

pub use lines::DebugLines;
pub use text::DebugText;
