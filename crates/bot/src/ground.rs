//! The ground a bot program's bots predict on (milestone 14, D14 (a)): the whole cooked region,
//! read once at the program's start and shared by every bot, as the server reads it (each cell's
//! core heights only, about 258 MiB for the 8 km region; `rol-world` decodes, this reads the
//! files). The end-to-end tests hand the bots the server's small region instead.

use std::path::Path;

use rol_cooked::keys::{REGION, cell_key, manifest_key, resolve};
use rol_world::{Cell, LoadedCells, RegionManifest, Sections};

/// Reads every cell of the region cooked under `root`: a missing or bad one fails naming it.
pub fn load_ground(root: &Path) -> Result<LoadedCells, String> {
    let read = |key: &str| -> Result<(std::path::PathBuf, Vec<u8>), String> {
        let path = resolve(root, key).map_err(|error| format!("{key}: {error}"))?;
        let bytes = std::fs::read(&path).map_err(|error| {
            format!(
                "{}: {error} (cook the region with `cargo xtask cook`)",
                path.display()
            )
        })?;
        Ok((path, bytes))
    };
    let (path, bytes) = read(&manifest_key(REGION))?;
    let manifest =
        RegionManifest::decode(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut cells = LoadedCells::new(manifest.grid());
    for coord in manifest.extent.cells() {
        let (path, bytes) = read(&cell_key(REGION, coord.x, coord.z))?;
        let fail = |error: String| format!("{}: {error}", path.display());
        let cell = Cell::decode(&bytes, coord, Sections::GROUND)
            .and_then(|cell| manifest.check(cell.header()).map(|()| cell))
            .map_err(|error| fail(error.to_string()))?;
        let heightmap = cell
            .core_heightmap(manifest.spacing, manifest.grid().corner(coord))
            .map_err(|error| fail(error.to_string()))?;
        cells
            .insert(coord, heightmap)
            .map_err(|error| fail(format!("{error:?}")))?;
    }
    Ok(cells)
}
