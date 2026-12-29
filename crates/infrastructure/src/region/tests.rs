use super::*;
use crate::test_region::{TestRegion, ramp_ground};

/// A directory of its own for one test, emptied first.
fn scratch_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("rol-infrastructure-region-{}", std::process::id()))
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    dir
}

#[test]
fn the_whole_region_is_loaded_with_its_ground() {
    let root = scratch_dir("whole");
    let region = TestRegion::small();
    region.write(&root, ramp_ground).expect("written");
    let loaded = load_region(&root).expect("loads");
    assert_eq!(loaded.cells.len(), 4);
    assert_eq!(loaded.data_hash(), region.source);
    assert_eq!(
        loaded.area(),
        Area {
            min: glam::Vec2::ZERO,
            max: glam::Vec2::splat(64.0)
        }
    );
    assert_eq!(loaded.cells.height(9.0, 13.0), Some(0.0));
    assert_eq!(loaded.cells.height(44.0, 60.0), Some(8.0));
    assert_eq!(loaded.cells.height(64.0, 64.0), Some(16.0));
    // the server keeps the core heights only
    assert!(loaded.cells.cells().all(|(_, map)| !map.has_border()));
}

#[test]
fn a_missing_region_stops_the_server_naming_the_cook_command() {
    let root = scratch_dir("missing");
    let error = load_region(&root).expect_err("no region");
    assert!(
        error
            .file
            .ends_with(Path::new("region").join("region.manifest"))
    );
    assert!(error.reason.contains(COOK_COMMAND), "{error}");
}

/// Milestone 7's note: a missing or bad cell is fatal on the server, never flat ground; the
/// startup fails naming the file.
#[test]
fn a_bad_cell_stops_the_server_at_startup() {
    let root = scratch_dir("bad");
    TestRegion::small()
        .write(&root, ramp_ground)
        .expect("written");
    let cell = resolve(&root, &cell_key(REGION, 1, 0)).expect("a key");
    let mut bytes = std::fs::read(&cell).expect("read");
    bytes.truncate(bytes.len() / 2);
    std::fs::write(&cell, bytes).expect("written");
    let error = load_region(&root).expect_err("a damaged cell");
    assert_eq!(error.file, cell, "{error}");

    let missing = resolve(&root, &cell_key(REGION, 0, 1)).expect("a key");
    TestRegion::small()
        .write(&root, ramp_ground)
        .expect("written");
    std::fs::remove_file(&missing).expect("removed");
    let error = load_region(&root).expect_err("a missing cell");
    assert_eq!(error.file, missing, "{error}");
    assert!(error.reason.contains(COOK_COMMAND), "{error}");
}

/// A cell of another source (another generator, rules or seed) than its manifest is bad too.
#[test]
fn a_cell_of_another_source_stops_the_server() {
    let root = scratch_dir("stale");
    TestRegion::small()
        .write(&root, ramp_ground)
        .expect("written");
    let stale = scratch_dir("stale-other");
    let other = TestRegion {
        source: 1,
        ..TestRegion::small()
    };
    other.write(&stale, ramp_ground).expect("written");
    let key = cell_key(REGION, 0, 0);
    std::fs::copy(
        resolve(&stale, &key).expect("a key"),
        resolve(&root, &key).expect("a key"),
    )
    .expect("copied");
    let error = load_region(&root).expect_err("a stale cell");
    assert!(error.reason.contains("source"), "{error}");
}
