//! The region's far props, read and registered before the first frame (milestone 10, D10 (a)
//! with (i)): one file next to the manifest (`rol_cooked::far_props`), always loaded, like the
//! horizon map. A missing or bad file fails the startup, naming it and the cook command: the
//! world beyond the loaded cells cannot be drawn without it.
//!
//! Each kind's far props become one list of records (`render::FarPropInstance`), cell by
//! cell, uploaded once; `scene::far_props` selects slices of it every frame.

use std::path::Path;

use rol_cooked::FarProps;
use rol_cooked::keys::far_props_key;
use rol_world::{CellCoord, RegionGrid, RegionManifest};

use super::assets::{AssetLoadError, resolve};
use super::cooked::COOK_COMMAND;
use super::streaming::{Loader, Streamer};
use crate::render::{FarPropInstance, Registrar};
use crate::scene::batch::MeshBatchBuilder;
use crate::scene::far_props::{FarKind, FarKindCell, FarSelection, FarStats, FixedImpostor};
use crate::scene::props::{HandedOver, PropCell, PropReach, PropStats, PropView, select_props};

/// The region's index of a cell (row by row), if the region has it.
pub fn region_index(grid: &RegionGrid, cell: CellCoord) -> Option<usize> {
    grid.extent.contains(cell).then(|| {
        let extent = grid.extent;
        (cell.z - extent.min.z) as usize * extent.width() as usize
            + (cell.x - extent.min.x) as usize
    })
}

/// Reads the region's far props, checked against its manifest: the same source stamp, every
/// cell in the region, every prop of a kind with a far representation. The error names the
/// file and the cook command.
pub fn read_far_props(
    root: &Path,
    region: &str,
    manifest: &RegionManifest,
) -> Result<FarProps, AssetLoadError> {
    let key = far_props_key(region);
    let error = |path: Option<&Path>, reason: String| AssetLoadError {
        kind: "far props",
        key: key.clone(),
        path: path.map(Path::to_path_buf),
        reason: format!("{reason} (cook the region with `{COOK_COMMAND}`)"),
    };
    let path = resolve(root, &key).map_err(|reason| error(None, reason.to_string()))?;
    let bytes = std::fs::read(&path).map_err(|reason| error(Some(&path), reason.to_string()))?;
    let far = FarProps::decode(&bytes).map_err(|reason| error(Some(&path), reason.to_string()))?;
    if far.source != manifest.source {
        return Err(error(
            Some(&path),
            format!(
                "its source stamp {:#x} is not the manifest's {:#x}",
                far.source, manifest.source
            ),
        ));
    }
    for cell in &far.cells {
        let coord = CellCoord::new(cell.x, cell.z);
        if !manifest.extent.contains(coord) {
            return Err(error(
                Some(&path),
                format!("cell {coord:?} is outside the region"),
            ));
        }
        if let Some(prop) = cell.props.iter().find(|prop| {
            manifest
                .prop_kinds
                .get(usize::from(prop.kind))
                .is_none_or(|kind| kind.far_distance.is_none())
        }) {
            return Err(error(
                Some(&path),
                format!(
                    "cell {coord:?} has a prop of kind {}, which has no far representation",
                    prop.kind
                ),
            ));
        }
    }
    Ok(far)
}

/// Each kind's far props as records, cell by cell, registered once (`registrar`): one
/// [`FarKind`] per kind with a far representation, every cell of the region in it.
pub fn register_far_props(
    far: &FarProps,
    manifest: &RegionManifest,
    registrar: &mut impl Registrar,
) -> Vec<FarKind> {
    let grid = manifest.grid();
    let cell_count = grid.extent.width() as usize * grid.extent.depth() as usize;
    manifest
        .prop_kinds
        .iter()
        .enumerate()
        .filter(|(_, kind)| kind.far_distance.is_some())
        .map(|(kind, _)| {
            let kind = kind as u16;
            let mut records: Vec<FarPropInstance> = Vec::new();
            let mut cells = vec![FarKindCell::of(&[], 0); cell_count];
            for cell in &far.cells {
                let coord = CellCoord::new(cell.x, cell.z);
                let Some(index) = region_index(&grid, coord) else {
                    continue;
                };
                let corner = grid.corner(coord);
                let these: Vec<FarPropInstance> = cell
                    .props
                    .iter()
                    .filter(|prop| prop.kind == kind)
                    .map(|prop| FarPropInstance::new(corner, prop.position, prop.yaw, prop.scale))
                    .collect();
                cells[index] = FarKindCell::of(&these, records.len() as u32);
                records.extend(these);
            }
            FarKind {
                kind,
                records: registrar.add_far_records(&records),
                cells,
            }
        })
        .collect()
}

/// A frame's selection of props, near and far (milestone 10, D10 (2)), as the session runs it
/// and the tests step it: the near path over the loaded cells, handing over the props beyond
/// their near distance, then the far props over the cells not drawn from their own props.
/// Its scratch memory is reused every frame.
#[derive(Debug, Default)]
pub struct PropSelection {
    handed_over: Vec<HandedOver>,
    /// By the region's index of a cell: whether it is drawn from its own props this frame.
    near_drawn: Vec<bool>,
    far: FarSelection,
    /// Every far kind's far distance instead of its own (a capture's setting, to see a fade
    /// near the camera; `None` in the game).
    pub far_reach: Option<f32>,
    /// Every kind with an impostor's impostor distance instead of its own (a capture's
    /// setting, milestone 11: the impostor seen near the camera; `None` in the game).
    pub impostor_reach: Option<f32>,
}

impl PropSelection {
    /// Selects the frame's props from `streamer`'s cells and `far_kinds`, pushing the near
    /// ones' copies to `meshes`; `tint` with `L`. `fixed` are copies drawn alone as their
    /// impostor (a capture's).
    pub fn select<L: Loader>(
        &mut self,
        streamer: &Streamer<L>,
        far_kinds: &[FarKind],
        view: &PropView,
        tint: bool,
        meshes: &mut MeshBatchBuilder,
        fixed: &[FixedImpostor],
    ) -> (PropStats, FarStats) {
        let grid = streamer.grid();
        let index_of = |corner: glam::Vec2| {
            let middle = corner + glam::Vec2::splat(grid.cell_size / 2.0);
            region_index(&grid, grid.cell_of(middle.x, middle.y)?)
        };
        let (far_reach, impostor_reach) = (self.far_reach, self.impostor_reach);
        let kind = |kind: u16| {
            streamer.prop_kind(kind).map(|(drawn, reach)| {
                let far = reach.far.map(|far| far_reach.unwrap_or(far));
                let impostor = reach
                    .impostor
                    .map(|distance| impostor_reach.unwrap_or(distance));
                (
                    drawn,
                    PropReach {
                        far,
                        impostor,
                        ..reach
                    },
                )
            })
        };
        let near = select_props(
            streamer.cell_props().filter_map(|cell| {
                Some(PropCell {
                    index: index_of(cell.corner)?,
                    corner: cell.corner,
                    props: &cell.placements,
                    bounds: cell.bounds,
                })
            }),
            kind,
            view,
            tint,
            meshes,
            &mut self.handed_over,
        );
        let cells = grid.extent.width() as usize * grid.extent.depth() as usize;
        self.near_drawn.clear();
        self.near_drawn.resize(cells, false);
        for cell in streamer.cell_props().filter(|cell| cell.bounds.is_some()) {
            if let Some(index) = index_of(cell.corner) {
                self.near_drawn[index] = true;
            }
        }
        let near_drawn = &self.near_drawn;
        let far = self.far.select(
            far_kinds,
            kind,
            |cell| near_drawn.get(cell).copied().unwrap_or(false),
            &self.handed_over,
            fixed,
            view,
            tint,
        );
        (near, far)
    }

    /// No props of the region this frame (`--no-props`): only `fixed`, the copies drawn alone
    /// as their impostor.
    pub fn clear(&mut self, view: &PropView, fixed: &[FixedImpostor]) {
        self.handed_over.clear();
        self.far
            .select(&[], |_| None, |_| false, &[], fixed, view, false);
    }

    /// The far props selected, as the renderer takes them.
    pub fn far_frame(&self) -> crate::render::FarFrame<'_> {
        self.far.frame()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::assets::cooked_root;
    use crate::app::cooked::REGION;
    use crate::app::cooked::tests::{cooked_test_region, scratch_dir};
    use crate::render::Registry;

    /// `[check: far props tests]`: the cooked region's far props read and register as one
    /// list per kind with a far representation (trees and rocks), each cell's slice holding
    /// exactly its props of the kind, every cell of the region indexed; their memory counted
    /// as a kind of its own.
    #[test]
    fn the_cooked_far_props_register_a_list_per_far_kind() {
        let manifest = cooked_test_region();
        let far = read_far_props(&cooked_root(), REGION, manifest).expect("the far props read");
        let mut registry = Registry::default();
        let kinds = register_far_props(&far, manifest, &mut registry);
        let names: Vec<&str> = kinds
            .iter()
            .map(|kind| manifest.prop_kinds[usize::from(kind.kind)].name.as_str())
            .collect();
        assert_eq!(names, ["rock", "tree"]);
        let total: usize = far.cells.iter().map(|cell| cell.props.len()).sum();
        let registered: u32 = kinds
            .iter()
            .flat_map(|kind| kind.cells.iter())
            .map(|cell| cell.range.end - cell.range.start)
            .sum();
        assert_eq!(registered as usize, total);
        assert_eq!(
            registry.memory().far_props,
            (total * size_of::<FarPropInstance>()) as u64
        );
        let grid = manifest.grid();
        for kind in &kinds {
            assert_eq!(kind.cells.len(), 32 * 32);
            for cell in &far.cells {
                let index = region_index(&grid, CellCoord::new(cell.x, cell.z)).expect("inside");
                let count = cell.props.iter().filter(|p| p.kind == kind.kind).count();
                let slice = &kind.cells[index].range;
                assert_eq!((slice.end - slice.start) as usize, count);
            }
        }
        // about 2 MiB of the file's 22-byte records for the test region (D10 (i))
        let mib = (total * 22) as f64 / f64::from(1 << 20);
        assert!((0.5..4.0).contains(&mib), "{mib} MiB");
    }

    /// A missing file, or one of another region's stamp, fails naming the file and the cook
    /// command.
    #[test]
    fn missing_or_stale_far_props_fail_naming_the_file() {
        let manifest = cooked_test_region();
        let root = scratch_dir("far-props-missing");
        let error = read_far_props(&root, REGION, manifest).expect_err("missing");
        let message = error.to_string();
        assert!(
            message.contains("region.farprops") && message.contains(COOK_COMMAND),
            "{message}"
        );
        let stale = FarProps {
            source: manifest.source.wrapping_add(1),
            cells: Vec::new(),
        };
        let path = resolve(&root, &far_props_key(REGION)).expect("key");
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folder");
        std::fs::write(&path, stale.encode()).expect("write");
        let error = read_far_props(&root, REGION, manifest).expect_err("stale");
        assert!(error.to_string().contains("source stamp"), "{error}");
    }

    #[test]
    fn region_indices_go_row_by_row() {
        let grid = cooked_test_region().grid();
        assert_eq!(region_index(&grid, CellCoord::new(-16, -16)), Some(0));
        assert_eq!(region_index(&grid, CellCoord::new(-15, -16)), Some(1));
        assert_eq!(region_index(&grid, CellCoord::new(-16, -15)), Some(32));
        assert_eq!(region_index(&grid, CellCoord::new(15, 15)), Some(1023));
        assert_eq!(region_index(&grid, CellCoord::new(16, 0)), None);
    }
}
