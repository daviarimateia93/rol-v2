//! The cooked region on disk (milestone 7, D2 (b) and D12): the region's manifest, one
//! file per cell, in our own format (`rol_world::format`), and the region's **horizon
//! map** (milestone 8, D2: `rol_world::horizon`), under the **cooked root**
//! (`target/cooked/`, next to the asset root and found the same way: ignored by git,
//! cloned into every worktree, cleaned by `cargo clean`).
//!
//! The cells are **cooked data**, made from the generator's code and seed (the source), not
//! committed: [`ensure_region`], the single entry point, writes the manifest, every cell
//! that is missing or was made by another version of the generator, and the horizon map,
//! before the first frame. Milestone 9's cooker will write the same files, and the
//! generator leaves the client then.
//!
//! - **Up to date by the header** (milestone 8, D11 (i)): a cell or the horizon map is
//!   current when its header agrees with the manifest (the same source stamp). Its body is
//!   not read: decoding all 1 024 cells of the 8 km region (about 408 MB) at every start
//!   would cost more than anything else the start does. A damaged body under a good header
//!   is not cooked again; it fails when it loads, naming its file (no ground for a cell, no
//!   start for the horizon map), until `target/cooked/` is deleted.
//! - **In parallel**: the first cooking generates every cell on all the machine's cores
//!   (scoped threads, a shared counter handing out cells). Each cell gives the horizon map
//!   its contribution as it is generated, so the horizon map is built from world positions
//!   without reading every cooked cell back, and no thread ever holds all the cells.
//! - **Atomic writes**: a file is written under a unique temporary name, then renamed over
//!   the final one. A rename within a directory is atomic, so no reader ever sees half a
//!   file, even with parallel tests or two sessions generating the same cell at once.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

use rol_world::format::CELL_HEADER_SIZE;
use rol_world::horizon::HORIZON_HEADER_SIZE;
use rol_world::{
    Cell, CellCoord, CellHeader, HorizonBuilder, HorizonContribution, HorizonHeader, HorizonLayout,
    HorizonMap, RegionManifest,
};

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

/// The key of a region's horizon map.
pub fn horizon_key(region: &str) -> String {
    format!("{region}/region.horizon")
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

/// Whether the cell file at `path` is up to date for `manifest`: its header (only the
/// header is read, D11 (i)) is `cell`'s and agrees with the manifest (same source stamp).
fn is_current(path: &Path, cell: CellCoord, manifest: &RegionManifest) -> bool {
    read_start(path, CELL_HEADER_SIZE)
        .ok()
        .and_then(|bytes| CellHeader::decode(&bytes).ok())
        .is_some_and(|header| header.coord == cell && manifest.check(&header).is_ok())
}

/// Whether the horizon map at `path` is up to date: its header (only) agrees with the
/// manifest and has the layout wanted.
fn horizon_is_current(path: &Path, manifest: &RegionManifest, layout: HorizonLayout) -> bool {
    read_start(path, HORIZON_HEADER_SIZE)
        .ok()
        .and_then(|bytes| HorizonHeader::decode(&bytes).ok())
        .is_some_and(|header| header.layout == layout && manifest.check_horizon(&header).is_ok())
}

/// The layout of the horizon map `description` asks for.
fn horizon_layout(
    manifest: &RegionManifest,
    description: &TerrainDescription,
    key: &str,
) -> Result<HorizonLayout, AssetLoadError> {
    HorizonLayout::for_region(manifest, description.horizon_stride).ok_or_else(|| {
        cooked_error(
            "horizon map",
            key,
            None,
            format!(
                "a stride of {} does not divide a cell's {} squares",
                description.horizon_stride,
                manifest.samples_per_side - 1
            ),
        )
    })
}

/// Generates `cells` on all the machine's cores, writing the files of those `write` says,
/// and returns their horizon map contributions when `layout` is given.
fn cook_cells(
    root: &Path,
    region: &str,
    cells: &[CellCoord],
    write: impl Fn(CellCoord) -> bool + Sync,
    layout: Option<HorizonLayout>,
) -> Result<Vec<HorizonContribution>, AssetLoadError> {
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .clamp(1, cells.len().max(1));
    let work = || -> Result<Vec<HorizonContribution>, AssetLoadError> {
        let mut contributions = Vec::new();
        while let Some(&cell) = cells.get(next.fetch_add(1, Ordering::Relaxed)) {
            let generated = generate_cell(cell);
            if write(cell) {
                let key = cell_key(region, cell);
                let path =
                    resolve(root, &key).map_err(|error| cooked_error("cell", &key, None, error))?;
                write_atomically(&path, &generated.encode())
                    .map_err(|error| cooked_error("cell", &key, Some(&path), error))?;
            }
            if let Some(layout) = layout {
                let contribution = layout.contribution(&generated).map_err(|error| {
                    cooked_error("horizon map", &horizon_key(region), None, error)
                })?;
                contributions.push(contribution);
            }
        }
        Ok(contributions)
    };
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        let mut contributions = Vec::with_capacity(cells.len());
        for worker in workers {
            contributions.extend(worker.join().expect("the generator does not panic")?);
        }
        Ok(contributions)
    })
}

/// Makes sure the region `description` describes is cooked under `root` in the directory
/// `region`: writes its manifest if missing or different, generates every cell that is
/// missing or out of date (another generator version), and the horizon map if missing or
/// out of date (from every cell, generated again in memory). Returns the manifest. Blocks:
/// only before the first frame (docs/CONVENTIONS.md, section 9) and in tests.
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

    let horizon = horizon_key(region);
    let horizon_path = resolve(root, &horizon)
        .map_err(|error| cooked_error("horizon map", &horizon, None, error))?;
    let layout = horizon_layout(&manifest, description, &horizon)?;
    let mut stale = std::collections::BTreeSet::new();
    for cell in manifest.extent.cells() {
        let key = cell_key(region, cell);
        let path = resolve(root, &key).map_err(|error| cooked_error("cell", &key, None, error))?;
        if !is_current(&path, cell, &manifest) {
            stale.insert(cell);
        }
    }
    let horizon_stale = !horizon_is_current(&horizon_path, &manifest, layout);
    // the horizon map needs every cell's contribution: all generated again, in memory
    let cells: Vec<CellCoord> = if horizon_stale {
        manifest.extent.cells().collect()
    } else {
        stale.iter().copied().collect()
    };
    if cells.is_empty() {
        return Ok(manifest);
    }
    let started = Instant::now();
    let contributions = cook_cells(
        root,
        region,
        &cells,
        |cell| stale.contains(&cell),
        horizon_stale.then_some(layout),
    )?;
    if horizon_stale {
        let mut builder = HorizonBuilder::new(layout, manifest.step, manifest.source);
        let built = contributions
            .iter()
            .try_for_each(|contribution| builder.add(contribution))
            .and_then(|()| builder.finish())
            .map_err(|error| cooked_error("horizon map", &horizon, Some(&horizon_path), error))?;
        write_atomically(&horizon_path, &built.encode())
            .map_err(|error| cooked_error("horizon map", &horizon, Some(&horizon_path), error))?;
    }
    log::info!(
        "cooked {} cell(s){} of the region in {} in {:.2} s",
        stale.len(),
        if horizon_stale {
            " and the horizon map"
        } else {
            ""
        },
        path.parent()
            .map_or_else(|| root.display().to_string(), |p| p.display().to_string()),
        started.elapsed().as_secs_f64()
    );
    Ok(manifest)
}

/// Reads the cooked region's horizon map, decoded and checked against the region's
/// manifest. The error names the file: without its horizon map the region cannot be drawn
/// (milestone 8, D15), so the start fails on it.
pub fn read_horizon_map(
    root: &Path,
    region: &str,
    manifest: &RegionManifest,
) -> Result<HorizonMap, AssetLoadError> {
    let key = horizon_key(region);
    let path =
        resolve(root, &key).map_err(|error| cooked_error("horizon map", &key, None, error))?;
    let bytes = std::fs::read(&path)
        .map_err(|error| cooked_error("horizon map", &key, Some(&path), error))?;
    HorizonMap::decode(&bytes)
        .and_then(|map| manifest.check_horizon(map.header()).map(|()| map))
        .map_err(|error| cooked_error("horizon map", &key, Some(&path), error))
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
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, OnceLock};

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

    /// The cooked test region's manifest, the region cooked under the cooked root once per
    /// test process (milestone 8: checking 1 024 cells' headers is cheap, but not 13 times).
    pub fn cooked_test_region() -> &'static RegionManifest {
        static MANIFEST: OnceLock<RegionManifest> = OnceLock::new();
        MANIFEST.get_or_init(|| {
            ensure_region(&cooked_root(), REGION, &TerrainDescription::test_region())
                .expect("the region cooks")
        })
    }

    /// The cooked test region's ground over `cells` (cooked first if needed), as the
    /// tests that need the real terrain read it.
    pub fn cooked_ground(cells: CellRect) -> rol_world::LoadedCells {
        let root = cooked_root();
        let manifest = cooked_test_region();
        let mut ground = rol_world::LoadedCells::new(manifest.grid());
        for cell in cells.cells() {
            let read = read_cell(&root, REGION, manifest, cell).expect("the cell reads");
            let map = read
                .heightmap(manifest.spacing, manifest.grid().corner(cell))
                .expect("a valid cell");
            ground.insert(cell, map).expect("its own cell");
        }
        ground
    }

    /// The cooked test region's cell `cell`, splat map included.
    pub fn cooked_cell(cell: CellCoord) -> Cell {
        read_cell(&cooked_root(), REGION, cooked_test_region(), cell).expect("the cell reads")
    }

    /// A fixed sample of the test region's cells: its four corners, the four around the
    /// origin, the spawn's neighbors and a diagonal across it.
    pub fn sample_cells() -> Vec<CellCoord> {
        let mut cells: Vec<CellCoord> = [
            (-16, -16),
            (15, -16),
            (-16, 15),
            (15, 15),
            (-1, -1),
            (0, -1),
            (-1, 0),
            (0, 0),
            (1, 0),
            (0, 1),
        ]
        .map(|(x, z)| CellCoord::new(x, z))
        .into();
        cells.extend((-16..16).step_by(5).map(|k| CellCoord::new(k, -k - 1)));
        cells
    }

    /// A small region of 2 x 1 cells, for tests that write their own.
    pub fn small_region() -> TerrainDescription {
        let mut description = TerrainDescription::test_region();
        description.region.extent = CellRect::new(CellCoord::new(-1, 0), 2, 1);
        description
    }

    /// The test region, cooked under the cooked root, decodes to the generator's samples.
    /// Changed by design (milestone 8, D11 (a)): with 1 024 cells, a fixed sample of them
    /// (every cell was compared when there were 64).
    #[test]
    fn the_cooked_test_region_decodes_to_the_generator_samples() {
        let root = cooked_root();
        let manifest = cooked_test_region();
        assert_eq!(manifest.grid(), TEST_REGION);
        assert_eq!(manifest.extent.cells().count(), 1024);
        for cell in sample_cells() {
            let read = read_cell(&root, REGION, manifest, cell).expect("the cell reads");
            assert!(
                read == generate_cell(cell),
                "cell {cell} differs from its generator"
            );
        }
    }

    /// The cooked horizon map equals the cooked cells decimated, read back from their
    /// files, on a sample of cells: every 8th sample bit for bit (their edges and the
    /// corners four cells share included), and a texel inside a cell the average of the
    /// cell's texels around it (milestone 8, D2 (a), D3 (a)).
    #[test]
    fn the_cooked_horizon_map_is_the_cells_decimated() {
        let root = cooked_root();
        let manifest = cooked_test_region();
        let horizon = read_horizon_map(&root, REGION, manifest).expect("the horizon map reads");
        let layout = horizon.layout();
        assert_eq!((layout.samples_x(), layout.samples_z()), (1025, 1025));
        assert_eq!(layout.spacing(manifest.spacing), 8.0);
        let samples_x = layout.samples_x() as usize;
        let stride = layout.stride as usize;
        let squares = layout.squares_per_cell as usize;
        let side = manifest.samples_per_side as usize;
        for coord in sample_cells() {
            let cell = read_cell(&root, REGION, manifest, coord).expect("the cell reads");
            let heights = cell
                .heightmap(manifest.spacing, manifest.grid().corner(coord))
                .expect("a valid cell");
            let first_x = (coord.x - manifest.extent.min.x) as usize * squares;
            let first_z = (coord.z - manifest.extent.min.z) as usize * squares;
            for b in 0..=squares {
                for a in 0..=squares {
                    let at = (first_z + b) * samples_x + first_x + a;
                    let sample = heights.sample((a * stride) as u32, (b * stride) as u32);
                    assert_eq!(
                        horizon.heights()[at].to_bits(),
                        sample.to_bits(),
                        "cell {coord}, horizon sample ({a}, {b})"
                    );
                }
            }
            // a texel well inside the cell: the 9 x 9 texels around it, edges half
            let splat = cell.splat().expect("a splat map");
            let (a, b) = (squares / 2, squares / 2 + 1);
            let (center_x, center_z) = (a * stride, b * stride);
            let mut sums = [0_u32; 5];
            for p in center_z - 4..=center_z + 4 {
                for q in center_x - 4..=center_x + 4 {
                    let edge = |d: usize| if d == 4 { 1 } else { 2 };
                    let weight = edge(p.abs_diff(center_z)) * edge(q.abs_diff(center_x));
                    for channel in 0..4 {
                        sums[channel] += weight * u32::from(splat[(p * side + q) * 4 + channel]);
                    }
                    sums[4] += weight;
                }
            }
            let expected: Vec<u8> = (0..4)
                .map(|channel| ((sums[channel] + sums[4] / 2) / sums[4]) as u8)
                .collect();
            let at = ((first_z + b) * samples_x + first_x + a) * 4;
            assert_eq!(horizon.splat()[at..at + 4], expected[..], "cell {coord}");
        }
    }

    /// FNV-1a, 64 bits: a hash defined by its algorithm, so its value never changes between
    /// Rust releases or platforms (std's `DefaultHasher` makes no such promise).
    fn fnv1a(chunks: &[&[u8]]) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in chunks.iter().flat_map(|chunk| chunk.iter()) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    /// A cell's digest: its header without the source stamp (bytes 0 to 40), its heights
    /// (`HGTS`'s samples) and its splat map (`SPLT`), whatever other sections it has.
    fn cell_digest(cell: &Cell) -> u64 {
        let header = cell.encode();
        let samples: Vec<u8> = cell
            .samples()
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        let splat = cell.splat().expect("a splat map");
        fnv1a(&[&header[..40], &samples, splat])
    }

    /// The horizon map's digest: its layout, its heights in steps and its splat map.
    fn horizon_digest(horizon: &HorizonMap) -> u64 {
        let layout = horizon.layout();
        let dims: Vec<u8> = [layout.samples_x(), layout.samples_z(), layout.stride]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let steps: Vec<u8> = horizon
            .steps()
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        fnv1a(&[&dims, &steps, horizon.splat()])
    }

    /// What milestone 8's generator wrote, recorded before milestone 9 moves it into the
    /// cooker (milestone 9, scope item 2): the digests of the sample cells and of the
    /// horizon map. The cooker's test compares its output with these numbers, not with
    /// itself.
    pub const MILESTONE_8_CELL_DIGESTS: [u64; 17] = [
        0x82c2_c83f_ce8b_fd2b,
        0xf1f7_35d8_3bd9_21b5,
        0xe7eb_8a88_db89_e939,
        0x7583_4027_a1a5_ee75,
        0x258c_59ed_4854_a368,
        0x3fb7_3109_37b2_03ba,
        0x8622_6033_366f_1d36,
        0x73aa_a03c_a333_fb0f,
        0x13c0_6664_0ad6_c371,
        0x8739_4cc3_52bc_9966,
        0xe7eb_8a88_db89_e939,
        0xc7e7_b1d2_ad12_8698,
        0x61cb_41c6_cb62_f1b6,
        0x8622_6033_366f_1d36,
        0x68c2_b6a8_cd5b_5721,
        0x4ead_b7d7_de54_699a,
        0x7c59_ae78_2574_43ab,
    ];
    pub const MILESTONE_8_HORIZON_DIGEST: u64 = 0x2a2d_df7d_915d_91a3;

    #[test]
    fn the_region_matches_milestone_8s_digests() {
        let digests: Vec<u64> = sample_cells()
            .into_iter()
            .map(|cell| cell_digest(&generate_cell(cell)))
            .collect();
        let horizon = read_horizon_map(&cooked_root(), REGION, cooked_test_region())
            .expect("the horizon map reads");
        assert_eq!(
            (digests.as_slice(), horizon_digest(&horizon)),
            (
                MILESTONE_8_CELL_DIGESTS.as_slice(),
                MILESTONE_8_HORIZON_DIGEST
            ),
            "{digests:#x?} {:#x}",
            horizon_digest(&horizon)
        );
    }

    /// A cell made by another version of the generator (another source stamp), or a
    /// missing one, is made again; a current one is left alone. Changed by design
    /// (milestone 8, D11 (i)): only the header says whether a cell is current, so a damaged
    /// body under a good header is no longer cooked again: it fails when it is read,
    /// naming its file.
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
        // a damaged body under a good header is left: it fails when read, naming its file
        let mut damaged = generate_cell(old).encode();
        damaged.truncate(damaged.len() - 100);
        write_atomically(&path(old), &damaged).expect("write");
        assert!(is_current(&path(old), old, &manifest));
        ensure_region(&root, REGION, &description).expect("cooks");
        let error = read_cell(&root, REGION, &manifest, old).expect_err("a damaged body");
        assert!(
            error.to_string().contains(&path(old).display().to_string()),
            "{error}"
        );
        // a missing cell is cooked again
        std::fs::remove_file(path(old)).expect("remove");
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

    /// The horizon map is written with the cells, from the generator, and agrees with its
    /// manifest; a missing or stale one (another source stamp) is written again, a current
    /// one is left alone; a damaged one is refused when read, naming its file (the start
    /// then fails, D15).
    #[test]
    fn the_horizon_map_is_written_with_the_cells_and_rewritten_when_stale() {
        let root = scratch_dir("horizon");
        let description = small_region();
        let manifest = ensure_region(&root, REGION, &description).expect("cooks");
        let path = resolve(&root, &horizon_key(REGION)).expect("a valid key");
        let horizon = read_horizon_map(&root, REGION, &manifest).expect("written");
        let layout = HorizonLayout::for_region(&manifest, 8).expect("valid");
        let mut builder = HorizonBuilder::new(layout, manifest.step, manifest.source);
        for cell in manifest.extent.cells() {
            let contribution = layout.contribution(&generate_cell(cell)).expect("valid");
            builder.add(&contribution).expect("agrees");
        }
        assert_eq!(horizon, builder.finish().expect("complete"));
        let modified = || {
            std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .expect("a file")
        };
        let before = modified();
        ensure_region(&root, REGION, &description).expect("cooks");
        assert_eq!(
            modified(),
            before,
            "a current horizon map is not written again"
        );
        // stale: another source stamp in its header
        let mut stale = horizon.encode();
        stale[48..56].copy_from_slice(&(manifest.source + 1).to_le_bytes());
        write_atomically(&path, &stale).expect("write");
        ensure_region(&root, REGION, &description).expect("cooks");
        assert_eq!(
            read_horizon_map(&root, REGION, &manifest),
            Ok(horizon.clone())
        );
        // missing
        std::fs::remove_file(&path).expect("remove");
        ensure_region(&root, REGION, &description).expect("cooks");
        assert_eq!(
            read_horizon_map(&root, REGION, &manifest),
            Ok(horizon.clone())
        );
        // damaged under a good header: refused when read, naming the file
        let mut damaged = horizon.encode();
        damaged.truncate(damaged.len() - 100);
        write_atomically(&path, &damaged).expect("write");
        ensure_region(&root, REGION, &description).expect("cooks");
        let error = read_horizon_map(&root, REGION, &manifest).expect_err("damaged");
        let message = error.to_string();
        assert!(message.contains(&path.display().to_string()), "{message}");
        assert!(message.contains("horizon map"), "{message}");
        // missing when read
        std::fs::remove_file(&path).expect("remove");
        let error = read_horizon_map(&root, REGION, &manifest).expect_err("missing");
        assert!(
            error.to_string().contains(&path.display().to_string()),
            "{error}"
        );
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
