//! The cooked region on disk (milestone 7, D2 (b) and D12): the region's manifest and one
//! file per cell, in our own format (`rol_world::format`), under the **cooked root**
//! (`target/cooked/`, next to the asset root and found the same way: ignored by git,
//! cloned into every worktree, cleaned by `cargo clean`).
//!
//! The cells are **cooked data**, made from the generator's code and seed (the source), not
//! committed: [`ensure_region`], the single entry point, writes the manifest and every cell
//! that is missing or was made by another version of the generator, before the first
//! frame. Milestone 9's cooker will write the same files, and the generator leaves the
//! client then.
//!
//! **Atomic writes**: a file is written under a unique temporary name, then renamed over
//! the final one. A rename within a directory is atomic, so no reader ever sees half a
//! file, even with parallel tests or two sessions generating the same cell at once.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rol_world::format::CELL_HEADER_SIZE;
use rol_world::{Cell, CellCoord, CellHeader, RegionManifest};

use super::assets::{AssetLoadError, resolve};
use super::generated_terrain::{generate_cell, region_manifest};
use crate::scene::TerrainDescription;

/// The key of the test region's directory under the cooked root.
pub const REGION: &str = "region";

/// The key of a region's manifest.
pub fn manifest_key(region: &str) -> String {
    format!("{region}/region.manifest")
}

/// The key of a cell's file.
pub fn cell_key(region: &str, cell: CellCoord) -> String {
    format!("{region}/cell_{}_{}.cell", cell.x, cell.z)
}

/// Writes `bytes` to `path` atomically: a temporary file in the same directory, then a
/// rename over `path`.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::other("a file to write is in a directory"))?;
    std::fs::create_dir_all(directory)?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    // unique within this process (the counter) and between processes (the process id)
    let temporary = directory.join(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let written = File::create(&temporary).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    match written.and_then(|()| std::fs::rename(&temporary, path)) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            Err(error)
        }
    }
}

/// The error of a cooked file that cannot be read or written.
fn cooked_error(
    kind: &'static str,
    key: &str,
    path: Option<&Path>,
    reason: impl ToString,
) -> AssetLoadError {
    AssetLoadError {
        kind,
        key: key.to_owned(),
        path: path.map(Path::to_path_buf),
        reason: reason.to_string(),
    }
}

/// Reads the first bytes of a file, up to `count`.
fn read_start(path: &Path, count: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(count);
    File::open(path)?
        .take(count as u64)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Whether the cell file at `path` is up to date for `manifest`: it exists and decodes
/// whole as `cell` (a damaged body under a good header is cooked again, review of PR #16),
/// and its header agrees with the manifest (same source stamp). The header alone is read
/// first, so a stale cell is not decoded.
fn is_current(path: &Path, cell: CellCoord, manifest: &RegionManifest) -> bool {
    let header_is_current = read_start(path, CELL_HEADER_SIZE)
        .ok()
        .and_then(|bytes| CellHeader::decode(&bytes).ok())
        .is_some_and(|header| header.coord == cell && manifest.check(&header).is_ok());
    header_is_current
        && std::fs::read(path)
            .ok()
            .is_some_and(|bytes| Cell::decode(&bytes, cell, true).is_ok())
}

/// Makes sure the region `description` describes is cooked under `root` in the directory
/// `region`: writes its manifest if missing or different, and generates every cell that is
/// missing or out of date (another generator version). Returns the manifest. Blocks: only
/// before the first frame (docs/CONVENTIONS.md, section 9) and in tests.
pub fn ensure_region(
    root: &Path,
    region: &str,
    description: &TerrainDescription,
) -> Result<RegionManifest, AssetLoadError> {
    let manifest = region_manifest(description);
    let key = manifest_key(region);
    let path =
        resolve(root, &key).map_err(|error| cooked_error("region manifest", &key, None, error))?;
    let written = std::fs::read(&path)
        .ok()
        .and_then(|bytes| RegionManifest::decode(&bytes).ok());
    if written.as_ref() != Some(&manifest) {
        write_atomically(&path, &manifest.encode())
            .map_err(|error| cooked_error("region manifest", &key, Some(&path), error))?;
    }
    let mut generated = 0;
    for cell in manifest.extent.cells() {
        let key = cell_key(region, cell);
        let path = resolve(root, &key).map_err(|error| cooked_error("cell", &key, None, error))?;
        if !is_current(&path, cell, &manifest) {
            write_atomically(&path, &generate_cell(cell).encode())
                .map_err(|error| cooked_error("cell", &key, Some(&path), error))?;
            generated += 1;
        }
    }
    if generated > 0 {
        log::info!(
            "cooked {generated} cell(s) of the region in {}",
            path.parent()
                .map_or_else(|| root.display().to_string(), |p| p.display().to_string())
        );
    }
    Ok(manifest)
}

/// Reads a cooked cell: the file of `cell` under `root`, decoded and checked against the
/// region's manifest. The error names the file.
pub fn read_cell(
    root: &Path,
    region: &str,
    manifest: &RegionManifest,
    cell: CellCoord,
) -> Result<Cell, AssetLoadError> {
    let key = cell_key(region, cell);
    let path: PathBuf =
        resolve(root, &key).map_err(|error| cooked_error("cell", &key, None, error))?;
    let bytes =
        std::fs::read(&path).map_err(|error| cooked_error("cell", &key, Some(&path), error))?;
    let decoded = Cell::decode(&bytes, cell, true)
        .and_then(|decoded| manifest.check(decoded.header()).map(|()| decoded))
        .map_err(|error| cooked_error("cell", &key, Some(&path), error))?;
    Ok(decoded)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use rol_world::{CellRect, HeightStep};

    use super::*;
    use crate::app::assets::cooked_root;
    use crate::scene::terrain::TEST_REGION;

    /// A directory of its own for one test, emptied first.
    pub fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("rol-client-cooked-{}", std::process::id()))
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temporary directory");
        dir
    }

    /// The cooked test region's ground over `cells` (cooked first if needed), as the
    /// tests that need the real terrain read it.
    pub fn cooked_ground(cells: CellRect) -> rol_world::LoadedCells {
        let description = TerrainDescription::test_region();
        let root = cooked_root();
        let manifest = ensure_region(&root, REGION, &description).expect("the region cooks");
        let mut ground = rol_world::LoadedCells::new(manifest.grid());
        for cell in cells.cells() {
            let read = read_cell(&root, REGION, &manifest, cell).expect("the cell reads");
            let map = read
                .heightmap(manifest.spacing, manifest.grid().corner(cell))
                .expect("a valid cell");
            ground.insert(cell, map).expect("its own cell");
        }
        ground
    }

    /// The cooked test region's cell `cell`, splat map included.
    pub fn cooked_cell(cell: CellCoord) -> Cell {
        let description = TerrainDescription::test_region();
        let root = cooked_root();
        let manifest = ensure_region(&root, REGION, &description).expect("the region cooks");
        read_cell(&root, REGION, &manifest, cell).expect("the cell reads")
    }

    /// A small region of 2 x 1 cells, for tests that write their own.
    pub fn small_region() -> TerrainDescription {
        let mut description = TerrainDescription::test_region();
        description.region.extent = CellRect::new(CellCoord::new(-1, 0), 2, 1);
        description
    }

    /// Every cell of the test region, cooked under the cooked root, decodes to the
    /// generator's samples.
    #[test]
    fn the_cooked_test_region_decodes_to_the_generator_samples() {
        let description = TerrainDescription::test_region();
        let root = cooked_root();
        let manifest = ensure_region(&root, REGION, &description).expect("the region cooks");
        assert_eq!(manifest.grid(), TEST_REGION);
        assert_eq!(manifest.extent.cells().count(), 64);
        for cell in manifest.extent.cells() {
            let read = read_cell(&root, REGION, &manifest, cell).expect("the cell reads");
            assert!(
                read == generate_cell(cell),
                "cell {cell} differs from its generator"
            );
        }
    }

    /// A cell made by another version of the generator (another source stamp), or a bad
    /// file, is made again; a current one is left alone.
    #[test]
    fn a_cell_cooked_by_another_generator_version_is_regenerated() {
        let root = scratch_dir("stale");
        let description = small_region();
        let manifest = ensure_region(&root, REGION, &description).expect("cooks");
        let path = |cell| resolve(&root, &cell_key(REGION, cell)).expect("a valid key");
        let (old, bad, current) = (
            CellCoord::new(-1, 0),
            CellCoord::new(0, 0),
            CellCoord::new(0, 0),
        );
        let step = HeightStep::new(-8).expect("valid");
        let stale = Cell::from_steps(
            old,
            257,
            step,
            manifest.source + 1,
            &vec![0; 259 * 259],
            None,
        )
        .expect("valid");
        write_atomically(&path(old), &stale.encode()).expect("write");
        assert!(!is_current(&path(old), old, &manifest));
        let modified = |cell| {
            std::fs::metadata(path(cell))
                .and_then(|m| m.modified())
                .expect("a file")
        };
        let before = modified(current);
        ensure_region(&root, REGION, &description).expect("cooks");
        assert_eq!(
            read_cell(&root, REGION, &manifest, old).expect("reads"),
            generate_cell(old)
        );
        assert_eq!(
            modified(current),
            before,
            "a current cell is not written again"
        );
        // a damaged body under a good header is cooked again too
        let mut damaged = generate_cell(old).encode();
        damaged.truncate(damaged.len() - 100);
        write_atomically(&path(old), &damaged).expect("write");
        assert!(!is_current(&path(old), old, &manifest));
        ensure_region(&root, REGION, &description).expect("cooks");
        assert_eq!(
            read_cell(&root, REGION, &manifest, old).expect("reads"),
            generate_cell(old)
        );
        std::fs::write(path(bad), b"garbage").expect("write");
        let error = read_cell(&root, REGION, &manifest, bad).expect_err("bad bytes");
        assert!(
            error.to_string().contains(&path(bad).display().to_string()),
            "{error}"
        );
        ensure_region(&root, REGION, &description).expect("cooks");
        assert_eq!(
            read_cell(&root, REGION, &manifest, bad).expect("reads"),
            generate_cell(bad)
        );
    }

    /// A reader polling a file while it is rewritten many times never sees half of it.
    #[test]
    fn a_cooked_file_is_written_atomically() {
        let root = scratch_dir("atomic");
        let path = root.join("region").join("file.cell");
        let (small, large) = (vec![1_u8; 1000], vec![2_u8; 400_000]);
        write_atomically(&path, &small).expect("write");
        let done = Arc::new(AtomicBool::new(false));
        let reader = {
            let (path, done) = (path.clone(), Arc::clone(&done));
            std::thread::spawn(move || {
                let mut reads = 0;
                while !done.load(Ordering::Relaxed) || reads < 10 {
                    let bytes = std::fs::read(&path).expect("the file is always there");
                    let whole = (bytes.len() == 1000 && bytes.iter().all(|&b| b == 1))
                        || (bytes.len() == 400_000 && bytes.iter().all(|&b| b == 2));
                    assert!(whole, "read {} bytes of a half-written file", bytes.len());
                    reads += 1;
                }
                reads
            })
        };
        for round in 0..40 {
            write_atomically(&path, if round % 2 == 0 { &large } else { &small }).expect("write");
        }
        done.store(true, Ordering::Relaxed);
        assert!(reader.join().expect("the reader finishes") >= 10);
        // no temporary file is left behind
        let names: Vec<_> = std::fs::read_dir(path.parent().expect("a directory"))
            .expect("readable")
            .map(|entry| entry.expect("an entry").file_name())
            .collect();
        assert_eq!(names, ["file.cell"]);
    }

    /// The manifest is written once and read back; a cell whose header disagrees with it
    /// is refused when read, with the file named.
    #[test]
    fn a_cell_disagreeing_with_the_manifest_is_refused_naming_the_file() {
        let root = scratch_dir("manifest");
        let description = small_region();
        let manifest = ensure_region(&root, REGION, &description).expect("cooks");
        let path = resolve(&root, &manifest_key(REGION)).expect("a valid key");
        let read =
            RegionManifest::decode(&std::fs::read(&path).expect("written")).expect("decodes");
        assert_eq!(read, manifest);
        let cell = CellCoord::new(0, 0);
        let other = Cell::from_steps(
            cell,
            257,
            HeightStep::new(-7).expect("valid"),
            manifest.source,
            &vec![0; 259 * 259],
            None,
        )
        .expect("valid");
        let cell_path = resolve(&root, &cell_key(REGION, cell)).expect("a valid key");
        write_atomically(&cell_path, &other.encode()).expect("write");
        let error = read_cell(&root, REGION, &manifest, cell).expect_err("another step");
        let message = error.to_string();
        assert!(message.contains("height step"), "{message}");
        assert!(
            message.contains(&cell_path.display().to_string()),
            "{message}"
        );
    }
}
