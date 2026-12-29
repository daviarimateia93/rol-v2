//! The region the server holds (milestone 13, D4 (a)): **every cell, read at startup**, before
//! the first connection. The server reads the same cooked files as the client, with
//! `Sections::GROUND` (no splat map, no props) and keeps each cell's core heights only (about
//! 258 MiB for the 8 km test region): the ground queries answer as the client's do.
//!
//! **A missing or bad cell is fatal** (milestone 7's note): the server never makes up flat
//! ground, so the startup fails naming the file, and the cook command when the region itself is
//! missing or of another version. Found at startup, never in play.

use std::path::{Path, PathBuf};

use rol_cooked::keys::{REGION, cell_key, manifest_key, resolve};
use rol_server::Area;
use rol_world::{Cell, CellCoord, Heightmap, LoadedCells, RegionManifest, Sections};

/// What cooks the region, named by the errors that stop the start.
pub const COOK_COMMAND: &str = "cargo xtask cook";

/// The region, ready for the space.
#[derive(Debug)]
pub struct LoadedRegion {
    pub manifest: RegionManifest,
    pub cells: LoadedCells,
}

impl LoadedRegion {
    /// What the handshake compares (D8 (a)): the manifest's `source` stamp, a hash of what made
    /// the ground (the terrain generator's version, the scatter rules' version, the seed).
    pub fn data_hash(&self) -> u64 {
        self.manifest.source
    }

    /// The rectangle the region covers.
    pub fn area(&self) -> Area {
        let (min, max) = self.manifest.grid().bounds();
        Area { min, max }
    }
}

/// Why the region could not be read: the file and the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionError {
    pub file: PathBuf,
    pub reason: String,
}

impl std::fmt::Display for RegionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.file.display(), self.reason)
    }
}

impl std::error::Error for RegionError {}

fn path_of(root: &Path, key: &str) -> Result<PathBuf, RegionError> {
    resolve(root, key).map_err(|error| RegionError {
        file: root.join(key),
        reason: error.to_string(),
    })
}

/// Reads the cooked region under `root`: its manifest, then every cell, on every core.
pub fn load_region(root: &Path) -> Result<LoadedRegion, RegionError> {
    let manifest_path = path_of(root, &manifest_key(REGION))?;
    let startup_error = |reason: String| RegionError {
        file: manifest_path.clone(),
        reason: format!("{reason} (cook the region with `{COOK_COMMAND}`)"),
    };
    let bytes = std::fs::read(&manifest_path).map_err(|error| startup_error(error.to_string()))?;
    let manifest =
        RegionManifest::decode(&bytes).map_err(|error| startup_error(error.to_string()))?;

    let coords: Vec<CellCoord> = manifest.extent.cells().collect();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let chunk = coords.len().div_ceil(threads).max(1);
    let loaded: Vec<Result<Vec<(CellCoord, Heightmap)>, RegionError>> =
        std::thread::scope(|scope| {
            let workers: Vec<_> = coords
                .chunks(chunk)
                .map(|chunk| {
                    let manifest = &manifest;
                    scope.spawn(move || {
                        chunk
                            .iter()
                            .map(|&coord| Ok((coord, read_cell(root, manifest, coord)?)))
                            .collect()
                    })
                })
                .collect();
            workers
                .into_iter()
                .map(|worker| worker.join().expect("a cell reader never panics"))
                .collect()
        });
    let mut cells = LoadedCells::new(manifest.grid());
    for chunk in loaded {
        for (coord, heightmap) in chunk? {
            cells
                .insert(coord, heightmap)
                .expect("a cell checked against the manifest is placed in its grid");
        }
    }
    Ok(LoadedRegion { manifest, cells })
}

/// One cell: decoded with its ground only, checked against the manifest, its core heights kept.
fn read_cell(
    root: &Path,
    manifest: &RegionManifest,
    coord: CellCoord,
) -> Result<Heightmap, RegionError> {
    let path = path_of(root, &cell_key(REGION, coord.x, coord.z))?;
    let error = |reason: String| RegionError {
        file: path.clone(),
        reason,
    };
    let bytes = std::fs::read(&path)
        .map_err(|e| error(format!("{e} (cook the region with `{COOK_COMMAND}`)")))?;
    let cell = Cell::decode(&bytes, coord, Sections::GROUND)
        .and_then(|cell| manifest.check(cell.header()).map(|()| cell))
        .map_err(|e| error(e.to_string()))?;
    cell.core_heightmap(manifest.spacing, manifest.grid().corner(coord))
        .map_err(|e| error(e.to_string()))
}

#[cfg(test)]
mod tests;
