//! The cooker (milestone 9): turns the project's sources into the data the game loads.
//! Pure offline functions, bytes in and bytes out (docs/CONVENTIONS.md, section 4), and a
//! program (`cargo xtask cook`, `src/main.rs`) that writes the cooked files under
//! `target/cooked/`.
//!
//! The client never depends on this crate (only its tests do, as a dev-dependency, to cook
//! once per test process): it reads what the cooker writes through `rol-cooked` and
//! `rol-world`, and the game's binary never carries the generators, the glTF reader or the
//! simplifier.
//!
//! **Deterministic**: the same sources give the same bytes (docs/CONVENTIONS.md, section
//! 8), and the stamps that say whether a cooked file is current come from a hash of our own
//! ([`stable_hash`]), the same on every machine.

pub mod character_cook;
pub mod character_import;
pub mod cook;
pub mod glb;
pub mod import;
pub mod impostor;
pub mod masked_texture;
pub mod noise;
pub mod png_image;
pub mod prop_cook;
pub mod props;
pub mod region;
pub mod scatter;
pub mod simplify;
pub mod stable_hash;
pub mod terrain;
pub mod texture_cook;
pub mod textures;

use std::path::{Path, PathBuf};

/// The workspace root, found from where this crate was built (as the client finds it):
/// works with `cargo run` and `cargo test` from any directory.
fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/assets is two levels below the workspace root")
}

/// `assets/` at the workspace root: the committed sources.
pub fn asset_root() -> PathBuf {
    workspace_root().join("assets")
}

/// `target/cooked/` at the workspace root: what the cooker writes, ignored by git.
pub fn cooked_root() -> PathBuf {
    workspace_root().join("target").join("cooked")
}
