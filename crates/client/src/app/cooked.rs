//! The cooked region on disk, read side (milestone 7, D2 (b) and D12; milestone 9, D2 (c)):
//! the region's manifest, one file per cell (`rol_world::format`) and the region's horizon
//! map (`rol_world::horizon`), under the cooked root (`target/cooked/`).
//!
//! **The client only reads them**: the cooker (`rol-assets`, `cargo xtask cook`; `cargo xtask
//! run` cooks, then starts the client) writes them, and the game's binary never carries the
//! generator. The client's check is by headers and versions only: the manifest must be of
//! the version this client reads, and every cell's and the horizon map's header must agree
//! with it (the same source stamp). It cannot tell a manifest made by an older generator
//! (it does not know the cooker's stamp); `cargo xtask run` cooks first, so it is current.
//!
//! **What a missing or bad cooked file does** (milestone 9, scope item 2): the manifest and
//! the horizon map stop the start with an error naming the file and the cook command, as
//! does a missing spawn cell (`super::session`); any other cell is no ground (milestone 7,
//! D14 (b)).

use std::path::{Path, PathBuf};

use rol_world::{Cell, CellCoord, HorizonMap, RegionManifest};

use super::assets::{AssetLoadError, resolve};
pub use rol_cooked::keys::{REGION, cell_key, horizon_key, manifest_key};

/// What cooks the region, named by the errors that stop the start.
pub const COOK_COMMAND: &str = "cargo xtask cook";

/// The error of a cooked file that cannot be read.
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

/// The same error, telling how to cook the file again: for the files without which the
/// region cannot start.
fn startup_error(
    kind: &'static str,
    key: &str,
    path: Option<&Path>,
    reason: impl std::fmt::Display,
) -> AssetLoadError {
    cooked_error(
        kind,
        key,
        path,
        format!("{reason} (cook the region with `{COOK_COMMAND}`)"),
    )
}

/// Reads the cooked region's manifest. The error names the file and the cook command: a
/// missing manifest, or one of another version, means the region was never cooked or was
/// cooked by another version of the cooker.
pub fn read_manifest(root: &Path, region: &str) -> Result<RegionManifest, AssetLoadError> {
    let key = manifest_key(region);
    let path =
        resolve(root, &key).map_err(|error| cooked_error("region manifest", &key, None, error))?;
    let bytes = std::fs::read(&path)
        .map_err(|error| startup_error("region manifest", &key, Some(&path), error))?;
    RegionManifest::decode(&bytes)
        .map_err(|error| startup_error("region manifest", &key, Some(&path), error))
}

/// Reads the cooked region's horizon map, decoded and checked against the region's
/// manifest. The error names the file and the cook command: without its horizon map the
/// region cannot be drawn (milestone 8, D15), so the start fails on it.
pub fn read_horizon_map(
    root: &Path,
    region: &str,
    manifest: &RegionManifest,
) -> Result<HorizonMap, AssetLoadError> {
    let key = horizon_key(region);
    let path =
        resolve(root, &key).map_err(|error| cooked_error("horizon map", &key, None, error))?;
    let bytes = std::fs::read(&path)
        .map_err(|error| startup_error("horizon map", &key, Some(&path), error))?;
    HorizonMap::decode(&bytes)
        .and_then(|map| manifest.check_horizon(map.header()).map(|()| map))
        .map_err(|error| startup_error("horizon map", &key, Some(&path), error))
}

/// Reads a cooked cell: the file of `cell` under `root`, decoded and checked against the
/// region's manifest. The error names the file.
pub fn read_cell(
    root: &Path,
    region: &str,
    manifest: &RegionManifest,
    cell: CellCoord,
) -> Result<Cell, AssetLoadError> {
    let key = cell_key(region, cell.x, cell.z);
    let path: PathBuf =
        resolve(root, &key).map_err(|error| cooked_error("cell", &key, None, error))?;
    let bytes =
        std::fs::read(&path).map_err(|error| cooked_error("cell", &key, Some(&path), error))?;
    let decoded = Cell::decode(&bytes, cell, rol_world::Sections::ALL)
        .and_then(|decoded| manifest.check(decoded.header()).map(|()| decoded))
        .and_then(|decoded| {
            manifest
                .check_props(decoded.props().unwrap_or_default())
                .map(|()| decoded)
        })
        .map_err(|error| cooked_error("cell", &key, Some(&path), error))?;
    Ok(decoded)
}

/// Reads only a cooked cell's props (its heights are decoded, its splat map skipped), checked
/// against the region's manifest: the stress scene looks for the densest spot of the region
/// with them (milestone 10). The error names the file.
pub fn read_cell_props(
    root: &Path,
    region: &str,
    manifest: &RegionManifest,
    cell: CellCoord,
) -> Result<Vec<rol_world::Prop>, AssetLoadError> {
    let key = cell_key(region, cell.x, cell.z);
    let path: PathBuf =
        resolve(root, &key).map_err(|error| cooked_error("cell", &key, None, error))?;
    let bytes =
        std::fs::read(&path).map_err(|error| cooked_error("cell", &key, Some(&path), error))?;
    let sections = rol_world::Sections {
        splat: false,
        props: true,
    };
    let decoded = Cell::decode(&bytes, cell, sections)
        .and_then(|decoded| manifest.check(decoded.header()).map(|()| decoded))
        .map_err(|error| cooked_error("cell", &key, Some(&path), error))?;
    let props = decoded.props().unwrap_or_default().to_vec();
    manifest
        .check_props(&props)
        .map_err(|error| cooked_error("cell", &key, Some(&path), error))?;
    Ok(props)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::OnceLock;

    use rol_assets::cook::{cook_region, write_atomically};
    use rol_assets::region::{RegionDescription, TEST_REGION};
    use rol_assets::terrain::generate_cell;
    use rol_world::{CellRect, HeightStep};

    use super::*;
    use crate::app::assets::cooked_root;

    /// A directory of its own for one test, emptied first.
    pub fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("rol-client-cooked-{}", std::process::id()))
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temporary directory");
        dir
    }

    /// The textures, cooked by the cooker once per test process (milestone 10): their source
    /// keys. Since milestone 11 the props cook first, as `cargo xtask cook` does: their cooked
    /// materials say how each texture is used (D2).
    pub fn cooked_textures() -> &'static [String] {
        static KEYS: OnceLock<Vec<String>> = OnceLock::new();
        KEYS.get_or_init(|| {
            let (assets, root) = (rol_assets::asset_root(), cooked_root());
            let kinds = rol_assets::prop_cook::cook_props(&assets, &root, false)
                .expect("the props cook")
                .0;
            let materials = rol_assets::character_cook::cook_characters(&assets, &root, false)
                .expect("the characters cook");
            let uses = rol_assets::texture_cook::plan_uses_for_materials(&root, &kinds, &materials)
                .expect("the textures' uses");
            rol_assets::texture_cook::cook_textures(&assets, &root, &uses, false)
                .expect("the textures cook")
                .0
        })
    }

    /// Everything a session reads, cooked once per test process: the textures, the props and
    /// the region (the captures and the acceptance tests start from it).
    pub fn cooked_everything() {
        cooked_textures();
        crate::app::props::tests::cooked_props();
        cooked_test_region();
    }

    /// The cooked test region's manifest, the region cooked under the cooked root by the
    /// cooker once per test process (milestone 9, D2: the tests cook through the
    /// dev-dependency, so `cargo xtask check` needs no manual step), then read back as the
    /// client reads it.
    pub fn cooked_test_region() -> &'static RegionManifest {
        static MANIFEST: OnceLock<RegionManifest> = OnceLock::new();
        MANIFEST.get_or_init(|| {
            let root = cooked_root();
            cook_region(&root, REGION, &RegionDescription::test_region(), false)
                .expect("the region cooks");
            read_manifest(&root, REGION).expect("the manifest reads")
        })
    }

    /// Cooks `description` under `root` (a test's own directory) and reads its manifest.
    pub fn cook_into(root: &Path, description: &RegionDescription) -> RegionManifest {
        cook_region(root, REGION, description, false).expect("the region cooks");
        read_manifest(root, REGION).expect("the manifest reads")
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

    /// A small region of 2 x 1 cells, for tests that cook their own.
    pub fn small_region() -> RegionDescription {
        let mut description = RegionDescription::test_region();
        description.grid.extent = CellRect::new(CellCoord::new(-1, 0), 2, 1);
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

    /// A cell whose header disagrees with the manifest is refused when read, with the
    /// file named.
    #[test]
    fn a_cell_disagreeing_with_the_manifest_is_refused_naming_the_file() {
        let root = scratch_dir("manifest");
        let manifest = cook_into(&root, &small_region());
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
        let cell_path = resolve(&root, &cell_key(REGION, cell.x, cell.z)).expect("a valid key");
        write_atomically(&cell_path, &other.encode()).expect("write");
        let error = read_cell(&root, REGION, &manifest, cell).expect_err("another step");
        let message = error.to_string();
        assert!(message.contains("height step"), "{message}");
        assert!(
            message.contains(&cell_path.display().to_string()),
            "{message}"
        );
    }

    /// The files the start cannot do without stop it with an error naming the file and the
    /// cook command (milestone 9, scope item 2): a missing manifest, one of another version,
    /// a missing horizon map, one of another source.
    #[test]
    fn a_missing_or_stale_region_names_the_cook_command() {
        let root = scratch_dir("startup");
        let manifest_path = resolve(&root, &manifest_key(REGION)).expect("a valid key");
        let names_the_command = |error: AssetLoadError, path: &Path| {
            let message = error.to_string();
            assert!(message.contains(COOK_COMMAND), "{message}");
            assert!(message.contains(&path.display().to_string()), "{message}");
        };
        names_the_command(
            read_manifest(&root, REGION).expect_err("missing"),
            &manifest_path,
        );
        let manifest = cook_into(&root, &small_region());
        let mut old = manifest.encode();
        old[8..12].copy_from_slice(&1_u32.to_le_bytes());
        write_atomically(&manifest_path, &old).expect("write");
        let error = read_manifest(&root, REGION).expect_err("version 1");
        assert!(error.to_string().contains("version 1"), "{error}");
        names_the_command(error, &manifest_path);
        let horizon_path = resolve(&root, &horizon_key(REGION)).expect("a valid key");
        let mut other = manifest.clone();
        other.source = other.source.wrapping_add(1);
        let error = read_horizon_map(&root, REGION, &other).expect_err("another source");
        assert!(error.to_string().contains("source stamp"), "{error}");
        names_the_command(error, &horizon_path);
        std::fs::remove_file(&horizon_path).expect("remove");
        names_the_command(
            read_horizon_map(&root, REGION, &manifest).expect_err("missing"),
            &horizon_path,
        );
    }

    /// A cell's props are checked against the region's prop table when read (a kind past
    /// it would load a kind with no name).
    #[test]
    fn a_cell_with_a_prop_outside_the_table_is_refused_naming_the_file() {
        let root = scratch_dir("props");
        let manifest = cook_into(&root, &small_region());
        let cell = CellCoord::new(0, 0);
        let path = resolve(&root, &cell_key(REGION, cell.x, cell.z)).expect("a valid key");
        let read = read_cell(&root, REGION, &manifest, cell).expect("reads");
        let mut props = read.props().expect("props").to_vec();
        props.push(rol_world::Prop {
            kind: 9,
            position: [1.0, 0.0, 1.0],
            yaw: 0.0,
            scale: 1.0,
        });
        let bad = read.with_props(props).expect("valid values");
        write_atomically(&path, &bad.encode()).expect("write");
        let message = read_cell(&root, REGION, &manifest, cell)
            .expect_err("kind 9")
            .to_string();
        assert!(
            message.contains("past the region's 3 prop kinds"),
            "{message}"
        );
        assert!(message.contains(&path.display().to_string()), "{message}");
    }
}
