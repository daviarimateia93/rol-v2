//! Writing the cooked region (moved from the client's `app::cooked` in milestone 9, scope
//! item 2): the region's manifest, one file per cell (`rol_world::format`), the region's
//! horizon map (`rol_world::horizon`) and, since milestone 10, its far props
//! (`rol_cooked::far_props`: each cell's props of the kinds drawn far away, taken from the
//! cells as they are generated, like the horizon map's contributions), under the cooked root
//! (`target/cooked/`: ignored by git, cloned into every worktree, cleaned by `cargo clean`).
//!
//! - **Only what is stale is cooked again**: a cell or the horizon map is current when its
//!   header agrees with the manifest (the same source stamp, milestone 8's D11 (i)). Its
//!   body is not read: decoding all 1 024 cells of the 8 km region (about 408 MB) every
//!   time would cost more than cooking. A damaged body under a good header fails when the
//!   client loads it, naming its file, until it is cooked again with `--force`.
//! - **In parallel**: the first cooking generates every cell on all the machine's cores
//!   (scoped threads, a shared counter handing out cells). Each cell gives the horizon map
//!   its contribution as it is generated, so the horizon map is built from world positions
//!   without reading every cooked cell back, and no thread ever holds all the cells.
//! - **Atomic writes, without `sync_all`** (milestone 9, D2 (ii)): a file is written under a
//!   unique temporary name, then renamed over the final one. A rename within a directory is
//!   atomic, so no reader ever sees half a file, even with parallel tests or two sessions
//!   cooking the same cell at once. Cooked files are a cache: after a power loss a file may
//!   have a good header and a damaged body, which fails when it loads until it is cooked
//!   again; not forcing every file to the disk saves about 3 s of the first cooking.

use std::collections::BTreeSet;
use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

use rol_cooked::keys::{cell_key, far_props_key, horizon_key, manifest_key, resolve};
use rol_cooked::{FarCell, FarProp, FarProps};
use rol_world::format::CELL_HEADER_SIZE;
use rol_world::horizon::HORIZON_HEADER_SIZE;
use rol_world::{
    CellCoord, CellHeader, HorizonBuilder, HorizonContribution, HorizonHeader, HorizonLayout,
    RegionManifest,
};

use super::region::RegionDescription;
use super::terrain::generate_cell;

/// A cooked file that could not be written, naming what it is, its key, its file and the
/// reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CookError {
    /// "cell", "horizon map", "region manifest"...
    pub kind: &'static str,
    pub key: String,
    pub path: Option<PathBuf>,
    pub reason: String,
}

impl fmt::Display for CookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot cook {} {:?}", self.kind, self.key)?;
        if let Some(path) = &self.path {
            write!(f, " ({})", path.display())?;
        }
        write!(f, ": {}", self.reason)
    }
}

impl std::error::Error for CookError {}

fn cook_error(
    kind: &'static str,
    key: &str,
    path: Option<&Path>,
    reason: impl ToString,
) -> CookError {
    CookError {
        kind,
        key: key.to_owned(),
        path: path.map(Path::to_path_buf),
        reason: reason.to_string(),
    }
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
    let written = File::create(&temporary).and_then(|mut file| file.write_all(bytes));
    match written.and_then(|()| std::fs::rename(&temporary, path)) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            Err(error)
        }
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
/// header is read) is `cell`'s and agrees with the manifest (same source stamp).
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

/// Whether the far props at `path` are up to date: their stamp is the manifest's (the whole
/// file is read: a stamp alone could hide a damaged file the client would refuse).
fn far_props_are_current(path: &Path, manifest: &RegionManifest) -> bool {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| FarProps::decode(&bytes).ok())
        .is_some_and(|far| far.source == manifest.source)
}

/// A cell's far props (milestone 10): its props of the kinds with a far representation in
/// `manifest`'s table, with their very values, grouped by kind (in the table's order, each
/// kind's props in the cell's order).
pub fn far_cell(manifest: &RegionManifest, cell: CellCoord, props: &[rol_world::Prop]) -> FarCell {
    let mut far: Vec<FarProp> = props
        .iter()
        .filter(|prop| {
            manifest
                .prop_kinds
                .get(usize::from(prop.kind))
                .is_some_and(|kind| kind.far_distance.is_some())
        })
        .map(|prop| FarProp {
            kind: prop.kind,
            position: prop.position,
            yaw: prop.yaw,
            scale: prop.scale,
        })
        .collect();
    // stable: a kind's props keep the cell's order
    far.sort_by_key(|prop| prop.kind);
    FarCell {
        x: cell.x,
        z: cell.z,
        props: far,
    }
}

/// What generating cells gives back besides their files: their horizon map contributions
/// and their far props, when asked for.
type CellResults = (Vec<HorizonContribution>, Vec<FarCell>);

/// Generates `cells` on all the machine's cores, writing the files of those `write` says,
/// and returns their horizon map contributions when `layout` is given and their far props
/// when `far` is true.
fn cook_cells(
    root: &Path,
    region: &str,
    manifest: &RegionManifest,
    cells: &[CellCoord],
    write: impl Fn(CellCoord) -> bool + Sync,
    layout: Option<HorizonLayout>,
    far: bool,
) -> Result<CellResults, CookError> {
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .clamp(1, cells.len().max(1));
    let work = || -> Result<CellResults, CookError> {
        let (mut contributions, mut far_cells) = (Vec::new(), Vec::new());
        while let Some(&cell) = cells.get(next.fetch_add(1, Ordering::Relaxed)) {
            let generated = generate_cell(cell);
            if let Some(props) = generated.props() {
                manifest.check_props(props).map_err(|error| {
                    cook_error("cell", &cell_key(region, cell.x, cell.z), None, error)
                })?;
            }
            if far {
                far_cells.push(far_cell(
                    manifest,
                    cell,
                    generated.props().unwrap_or_default(),
                ));
            }
            if write(cell) {
                let key = cell_key(region, cell.x, cell.z);
                let path =
                    resolve(root, &key).map_err(|error| cook_error("cell", &key, None, error))?;
                write_atomically(&path, &generated.encode())
                    .map_err(|error| cook_error("cell", &key, Some(&path), error))?;
            }
            if let Some(layout) = layout {
                let contribution = layout.contribution(&generated).map_err(|error| {
                    cook_error("horizon map", &horizon_key(region), None, error)
                })?;
                contributions.push(contribution);
            }
        }
        Ok((contributions, far_cells))
    };
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        let (mut contributions, mut far_cells) = (Vec::with_capacity(cells.len()), Vec::new());
        for worker in workers {
            let (more, far) = worker.join().expect("the generator does not panic")?;
            contributions.extend(more);
            far_cells.extend(far);
        }
        // the region's order, row by row, whatever thread made each cell
        far_cells.sort_by_key(|cell| (cell.z, cell.x));
        Ok((contributions, far_cells))
    })
}

/// What a cooking did.
#[derive(Debug, Clone, PartialEq)]
pub struct Cooked {
    pub manifest: RegionManifest,
    /// The cells written again.
    pub cells: usize,
    pub horizon: bool,
    /// Whether the far props were written again (milestone 10).
    pub far_props: bool,
}

/// The pixels a meter covers one meter from the eye on a 720-line image with the cameras'
/// vertical field of view of 45 degrees (the client's `pixels_per_meter`, milestone 9's
/// rule): 720 / (2 tan 22.5 degrees).
const PIXELS_PER_METER: f32 = 869.1;

/// The impostor distances of `manifest`'s prop table, checked (milestone 11, D7's conditions):
/// a kind with an impostor distance must have an impostor to bake (an error naming it), and a
/// distance short of where a frame's texel is under a pixel of a 720-line image is a warning
/// (returned), measured on the cooked impostor under `root` when it is there.
pub fn check_impostor_distances(
    manifest: &RegionManifest,
    root: &Path,
) -> Result<Vec<String>, CookError> {
    let mut warnings = Vec::new();
    for kind in &manifest.prop_kinds {
        let Some(distance) = kind.impostor_distance else {
            continue;
        };
        if super::impostor::impostor_settings(&kind.name).is_none() {
            return Err(cook_error(
                "prop table",
                &kind.name,
                None,
                format!(
                    "prop kind {:?} has an impostor distance of {distance} m but no impostor \
                     to bake (rol_assets::impostor::IMPOSTOR_SETTINGS)",
                    kind.name
                ),
            ));
        }
        let key = rol_cooked::keys::prop_impostor_key(&kind.name);
        let impostor = resolve(root, &key)
            .ok()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| rol_cooked::CookedImpostor::decode(&bytes).ok());
        if let Some(impostor) = impostor {
            let texel = 2.0 * impostor.radius / impostor.content() as f32;
            let sharp = texel * PIXELS_PER_METER;
            if distance < sharp {
                warnings.push(format!(
                    "prop kind {:?} turns into its impostor at {distance} m, where a frame's \
                     texel ({texel:.3} m) is still over a pixel of a 720-line image (from \
                     {sharp:.0} m): the impostor looks blurred there",
                    kind.name
                ));
            }
        }
    }
    Ok(warnings)
}

/// Cooks the region `description` describes under `root`, in the directory `region`:
/// writes its manifest if missing or different (its impostor distances checked first,
/// `check_impostor_distances`), every cell that is missing or out of date, and the horizon
/// map if missing or out of date (from every cell, generated again in memory). `force`
/// cooks everything again. Blocks until done.
pub fn cook_region(
    root: &Path,
    region: &str,
    description: &RegionDescription,
    force: bool,
) -> Result<Cooked, CookError> {
    let manifest = description.manifest();
    for warning in check_impostor_distances(&manifest, root)? {
        log::warn!("{warning}");
    }
    let key = manifest_key(region);
    let path =
        resolve(root, &key).map_err(|error| cook_error("region manifest", &key, None, error))?;
    let written = std::fs::read(&path)
        .ok()
        .and_then(|bytes| RegionManifest::decode(&bytes).ok());
    if force || written.as_ref() != Some(&manifest) {
        write_atomically(&path, &manifest.encode())
            .map_err(|error| cook_error("region manifest", &key, Some(&path), error))?;
    }

    let horizon = horizon_key(region);
    let horizon_path = resolve(root, &horizon)
        .map_err(|error| cook_error("horizon map", &horizon, None, error))?;
    let layout =
        HorizonLayout::for_region(&manifest, description.horizon_stride).ok_or_else(|| {
            cook_error(
                "horizon map",
                &horizon,
                None,
                format!(
                    "a stride of {} does not divide a cell's {} squares",
                    description.horizon_stride,
                    manifest.samples_per_side - 1
                ),
            )
        })?;
    let mut stale = BTreeSet::new();
    for cell in manifest.extent.cells() {
        let key = cell_key(region, cell.x, cell.z);
        let path = resolve(root, &key).map_err(|error| cook_error("cell", &key, None, error))?;
        if force || !is_current(&path, cell, &manifest) {
            stale.insert(cell);
        }
    }
    let horizon_stale = force || !horizon_is_current(&horizon_path, &manifest, layout);
    let far_key = far_props_key(region);
    let far_path =
        resolve(root, &far_key).map_err(|error| cook_error("far props", &far_key, None, error))?;
    let far_stale = force || !far_props_are_current(&far_path, &manifest);
    // the horizon map and the far props need every cell: all generated again, in memory
    let cells: Vec<CellCoord> = if horizon_stale || far_stale {
        manifest.extent.cells().collect()
    } else {
        stale.iter().copied().collect()
    };
    let done = |manifest| Cooked {
        manifest,
        cells: stale.len(),
        horizon: horizon_stale,
        far_props: far_stale,
    };
    if cells.is_empty() {
        return Ok(done(manifest));
    }
    let started = Instant::now();
    let (contributions, far_cells) = cook_cells(
        root,
        region,
        &manifest,
        &cells,
        |cell| stale.contains(&cell),
        horizon_stale.then_some(layout),
        far_stale,
    )?;
    if far_stale {
        let far = FarProps {
            source: manifest.source,
            cells: far_cells,
        };
        write_atomically(&far_path, &far.encode())
            .map_err(|error| cook_error("far props", &far_key, Some(&far_path), error))?;
    }
    if horizon_stale {
        let mut builder = HorizonBuilder::new(layout, manifest.step, manifest.source);
        let built = contributions
            .iter()
            .try_for_each(|contribution| builder.add(contribution))
            .and_then(|()| builder.finish())
            .map_err(|error| cook_error("horizon map", &horizon, Some(&horizon_path), error))?;
        write_atomically(&horizon_path, &built.encode())
            .map_err(|error| cook_error("horizon map", &horizon, Some(&horizon_path), error))?;
    }
    log::info!(
        "cooked {} cell(s){}{} of the region in {} in {:.2} s",
        stale.len(),
        if horizon_stale {
            ", the horizon map"
        } else {
            ""
        },
        if far_stale { ", the far props" } else { "" },
        path.parent()
            .map_or_else(|| root.display().to_string(), |p| p.display().to_string()),
        started.elapsed().as_secs_f64()
    );
    Ok(done(manifest))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, OnceLock};

    use rol_cooked::keys::REGION;
    use rol_world::{Cell, CellRect, HeightStep, HorizonMap};

    use super::*;
    use crate::region::TEST_REGION;
    use crate::stable_hash::StableHasher;

    /// A directory of its own for one test, emptied first.
    pub fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("rol-assets-cook-{}", std::process::id()))
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temporary directory");
        dir
    }

    /// The test region cooked under the cooked root, once per test process.
    pub fn cooked_test_region() -> &'static RegionManifest {
        static MANIFEST: OnceLock<RegionManifest> = OnceLock::new();
        MANIFEST.get_or_init(|| {
            cook_region(
                &crate::cooked_root(),
                REGION,
                &RegionDescription::test_region(),
                false,
            )
            .expect("the region cooks")
            .manifest
        })
    }

    fn path(root: &Path, key: &str) -> PathBuf {
        resolve(root, key).expect("a valid key")
    }

    fn read_cell(root: &Path, cell: CellCoord) -> Cell {
        let bytes =
            std::fs::read(path(root, &cell_key(REGION, cell.x, cell.z))).expect("a cell file");
        Cell::decode(&bytes, cell, rol_world::Sections::ALL).expect("a valid cell")
    }

    fn read_horizon(root: &Path) -> HorizonMap {
        let bytes = std::fs::read(path(root, &horizon_key(REGION))).expect("a horizon file");
        HorizonMap::decode(&bytes).expect("a valid horizon map")
    }

    /// A small region of 2 x 1 cells, for tests that write their own.
    fn small_region() -> RegionDescription {
        let mut description = RegionDescription::test_region();
        description.grid.extent = CellRect::new(CellCoord::new(-1, 0), 2, 1);
        description
    }

    /// A fixed sample of the test region's cells: its four corners, the four around the
    /// origin, the spawn's neighbors and a diagonal across it (milestone 8's).
    fn sample_cells() -> Vec<CellCoord> {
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
        StableHasher::new()
            .bytes(&header[..40])
            .bytes(&samples)
            .bytes(splat)
            .finish()
    }

    /// The horizon map's digest: its layout, its heights in steps and its splat map.
    fn horizon_digest(horizon: &HorizonMap) -> u64 {
        let layout = horizon.layout();
        let steps: Vec<u8> = horizon
            .steps()
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        StableHasher::new()
            .u32(layout.samples_x())
            .u32(layout.samples_z())
            .u32(layout.stride)
            .bytes(&steps)
            .bytes(horizon.splat())
            .finish()
    }

    /// What milestone 8's generator wrote, recorded in the client before the generator
    /// moved here (milestone 9, scope item 2): the digests of the sample cells and of the
    /// horizon map, the same algorithm (FNV-1a 64) over the same bytes. Comparing the moved
    /// generator with itself would prove nothing.
    const MILESTONE_8_CELL_DIGESTS: [u64; 17] = [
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
    const MILESTONE_8_HORIZON_DIGEST: u64 = 0x2a2d_df7d_915d_91a3;

    /// The cooked region's heights, splat maps and horizon map are byte for byte milestone
    /// 8's (only the stamp in the headers changed), read back from the cooked files.
    #[test]
    fn the_cooked_region_is_milestone_8s_byte_for_byte() {
        let root = crate::cooked_root();
        let manifest = cooked_test_region();
        assert_eq!(manifest.grid(), TEST_REGION);
        let digests: Vec<u64> = sample_cells()
            .into_iter()
            .map(|cell| cell_digest(&read_cell(&root, cell)))
            .collect();
        assert_eq!(digests, MILESTONE_8_CELL_DIGESTS, "{digests:#x?}");
        assert_eq!(
            horizon_digest(&read_horizon(&root)),
            MILESTONE_8_HORIZON_DIGEST
        );
    }

    /// The same sources give the same bytes: a region cooked twice, in two directories,
    /// gives identical files.
    #[test]
    fn the_same_sources_cook_to_the_same_bytes() {
        let (a, b) = (scratch_dir("same-a"), scratch_dir("same-b"));
        let description = small_region();
        let manifest = cook_region(&a, REGION, &description, false)
            .expect("cooks")
            .manifest;
        cook_region(&b, REGION, &description, false).expect("cooks");
        let mut keys = vec![manifest_key(REGION), horizon_key(REGION)];
        keys.extend(
            manifest
                .extent
                .cells()
                .map(|cell| cell_key(REGION, cell.x, cell.z)),
        );
        for key in keys {
            let bytes = |root: &Path| std::fs::read(path(root, &key)).expect("a file");
            assert!(bytes(&a) == bytes(&b), "{key} differs");
        }
    }

    /// `[check: far props tests]` (milestone 10): the far props hold every cell of the region,
    /// in the region's order, each with exactly its props of the kinds that have a far
    /// representation, with the very values of its `PROP` section, grouped by kind: a cell
    /// cooked alone gives the same records. Stale or missing far props are written again.
    #[test]
    fn the_far_props_hold_each_cells_far_kinds_as_its_props_say() {
        let root = scratch_dir("far-props");
        let description = small_region();
        let cooked = cook_region(&root, REGION, &description, false).expect("cooks");
        assert!(cooked.far_props);
        let manifest = cooked.manifest;
        let far_path = path(&root, &far_props_key(REGION));
        let far = FarProps::decode(&std::fs::read(&far_path).expect("a file")).expect("valid");
        assert_eq!(far.source, manifest.source);
        let cells: Vec<CellCoord> = manifest.extent.cells().collect();
        assert_eq!(
            far.cells
                .iter()
                .map(|cell| CellCoord::new(cell.x, cell.z))
                .collect::<Vec<_>>(),
            cells
        );
        let far_kinds: Vec<bool> = manifest
            .prop_kinds
            .iter()
            .map(|kind| kind.far_distance.is_some())
            .collect();
        assert!(far_kinds.contains(&true) && far_kinds.contains(&false));
        let mut held = 0;
        for (cell, far_cell) in cells.iter().zip(&far.cells) {
            let generated = generate_cell(*cell);
            let props = generated.props().unwrap_or_default();
            let mut expected: Vec<&rol_world::Prop> = props
                .iter()
                .filter(|prop| far_kinds[usize::from(prop.kind)])
                .collect();
            expected.sort_by_key(|prop| prop.kind);
            assert_eq!(far_cell.props.len(), expected.len(), "{cell:?}");
            for (far, prop) in far_cell.props.iter().zip(expected) {
                assert_eq!(
                    (far.kind, far.position, far.yaw, far.scale),
                    (prop.kind, prop.position, prop.yaw, prop.scale)
                );
            }
            assert_eq!(
                *far_cell,
                far_cell_of(&manifest, *cell),
                "{cell:?} cooked alone"
            );
            held += far_cell.props.len();
        }
        assert!(held > 0, "the small region has far props");
        // current: not written again; stale (another stamp) or missing: written again
        assert!(
            !cook_region(&root, REGION, &description, false)
                .expect("cooks")
                .far_props
        );
        let stale = FarProps {
            source: manifest.source.wrapping_add(1),
            ..far
        };
        write_atomically(&far_path, &stale.encode()).expect("write");
        assert!(
            cook_region(&root, REGION, &description, false)
                .expect("cooks")
                .far_props
        );
        std::fs::remove_file(&far_path).expect("remove");
        let again = cook_region(&root, REGION, &description, false).expect("cooks");
        assert!(again.far_props && again.cells == 0);
    }

    /// A cell's far props, from the cell generated alone.
    fn far_cell_of(manifest: &RegionManifest, cell: CellCoord) -> FarCell {
        far_cell(
            manifest,
            cell,
            generate_cell(cell).props().unwrap_or_default(),
        )
    }

    /// A cell made by another source (another stamp), or a missing one, is cooked again; a
    /// current one is left alone, unless forced. A damaged body under a good header is not
    /// cooked again (only the header says whether a cell is current, milestone 8, D11 (i)).
    #[test]
    fn only_stale_cells_are_cooked_again() {
        let root = scratch_dir("stale");
        let description = small_region();
        let cooked = cook_region(&root, REGION, &description, false).expect("cooks");
        assert_eq!((cooked.cells, cooked.horizon), (2, true));
        let manifest = cooked.manifest;
        let cell_path = |cell: CellCoord| path(&root, &cell_key(REGION, cell.x, cell.z));
        let (old, current) = (CellCoord::new(-1, 0), CellCoord::new(0, 0));
        let step = HeightStep::new(-8).expect("valid");
        let stale = Cell::from_steps(
            old,
            257,
            step,
            manifest.source.wrapping_add(1),
            &vec![0; 259 * 259],
            None,
        )
        .expect("valid");
        write_atomically(&cell_path(old), &stale.encode()).expect("write");
        assert!(!is_current(&cell_path(old), old, &manifest));
        let modified = |cell| {
            std::fs::metadata(cell_path(cell))
                .and_then(|m| m.modified())
                .expect("a file")
        };
        let before = modified(current);
        let again = cook_region(&root, REGION, &description, false).expect("cooks");
        assert_eq!((again.cells, again.horizon), (1, false));
        assert_eq!(read_cell(&root, old), generate_cell(old));
        assert_eq!(
            modified(current),
            before,
            "a current cell is not written again"
        );
        // nothing stale: nothing cooked
        let idle = cook_region(&root, REGION, &description, false).expect("cooks");
        assert_eq!((idle.cells, idle.horizon), (0, false));
        // a damaged body under a good header is left alone
        let mut damaged = generate_cell(old).encode();
        damaged.truncate(damaged.len() - 100);
        write_atomically(&cell_path(old), &damaged).expect("write");
        assert!(is_current(&cell_path(old), old, &manifest));
        let idle = cook_region(&root, REGION, &description, false).expect("cooks");
        assert_eq!(idle.cells, 0);
        // forced: everything again
        let forced = cook_region(&root, REGION, &description, true).expect("cooks");
        assert_eq!((forced.cells, forced.horizon), (2, true));
        assert_eq!(read_cell(&root, old), generate_cell(old));
        // a missing cell is cooked again
        std::fs::remove_file(cell_path(old)).expect("remove");
        assert_eq!(
            cook_region(&root, REGION, &description, false)
                .expect("cooks")
                .cells,
            1
        );
        assert_eq!(read_cell(&root, old), generate_cell(old));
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
    /// one is left alone.
    #[test]
    fn the_horizon_map_is_written_with_the_cells_and_rewritten_when_stale() {
        let root = scratch_dir("horizon");
        let description = small_region();
        let manifest = cook_region(&root, REGION, &description, false)
            .expect("cooks")
            .manifest;
        let horizon_path = path(&root, &horizon_key(REGION));
        let horizon = read_horizon(&root);
        assert_eq!(manifest.check_horizon(horizon.header()), Ok(()));
        let layout = HorizonLayout::for_region(&manifest, 8).expect("valid");
        let mut builder = HorizonBuilder::new(layout, manifest.step, manifest.source);
        for cell in manifest.extent.cells() {
            let contribution = layout.contribution(&generate_cell(cell)).expect("valid");
            builder.add(&contribution).expect("agrees");
        }
        assert_eq!(horizon, builder.finish().expect("complete"));
        let modified = || {
            std::fs::metadata(&horizon_path)
                .and_then(|m| m.modified())
                .expect("a file")
        };
        let before = modified();
        cook_region(&root, REGION, &description, false).expect("cooks");
        assert_eq!(
            modified(),
            before,
            "a current horizon map is not written again"
        );
        // stale: another source stamp in its header
        let mut stale = horizon.encode();
        stale[48..56].copy_from_slice(&manifest.source.wrapping_add(1).to_le_bytes());
        write_atomically(&horizon_path, &stale).expect("write");
        assert!(
            cook_region(&root, REGION, &description, false)
                .expect("cooks")
                .horizon
        );
        assert_eq!(read_horizon(&root), horizon);
        // missing
        std::fs::remove_file(&horizon_path).expect("remove");
        cook_region(&root, REGION, &description, false).expect("cooks");
        assert_eq!(read_horizon(&root), horizon);
    }

    /// The manifest written is the description's and reads back; an older manifest (another
    /// version) is written again.
    #[test]
    fn the_manifest_is_written_from_the_description() {
        let root = scratch_dir("manifest");
        let description = small_region();
        let manifest = cook_region(&root, REGION, &description, false)
            .expect("cooks")
            .manifest;
        assert_eq!(manifest, description.manifest());
        let manifest_path = path(&root, &manifest_key(REGION));
        let read = RegionManifest::decode(&std::fs::read(&manifest_path).expect("written"));
        assert_eq!(read, Ok(manifest.clone()));
        let mut old = manifest.encode();
        old[8..12].copy_from_slice(&1_u32.to_le_bytes());
        write_atomically(&manifest_path, &old).expect("write");
        cook_region(&root, REGION, &description, false).expect("cooks");
        let read = RegionManifest::decode(&std::fs::read(&manifest_path).expect("written"));
        assert_eq!(read, Ok(manifest));
    }
}
