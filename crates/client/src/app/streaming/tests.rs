//! The streaming logic without a GPU: a hand-driven loader (the test decides when each cell
//! arrives, and whether it fails or panics) and a [`Registry`] for the renderer; then the
//! real loader threads, and real cell files end to end.

use std::collections::{BTreeSet, VecDeque};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use rol_world::{CellRect, Ground, Prop, PropKind};

use super::*;
use crate::render::terrain::LayerArray;
use crate::render::{Registry, TextureData};
use crate::scene::terrain::{cell_pyramid, cell_source};

/// Cells of 4 m (5 x 5 samples), a region of 16 x 16 of them around the origin.
const SIDE: u32 = 5;
const GRID: RegionGrid = RegionGrid {
    extent: CellRect::new(CellCoord::new(-8, -8), 16, 16),
    cell_size: 4.0,
};
/// About one and a half cells around the center.
const TEST_RING: Ring = Ring {
    load_radius: 6.0,
    unload_radius: 8.0,
};

/// A cell's products: flat ground at a height telling the cells apart.
fn products(cell: CellCoord) -> CellProducts {
    let height = (cell.x * 100 + cell.z) as f32;
    let outer = (SIDE + 2) as usize;
    let bordered = vec![height; outer * outer];
    let ground = Heightmap::with_border(SIDE, 1.0, GRID.corner(cell), bordered.clone())
        .expect("a valid cell");
    let splat = [255, 0, 0, 0].repeat((SIDE * SIDE) as usize);
    CellProducts {
        drawn: cell_source(&bordered, &ground, splat, [1.0; LAYER_COUNT]).expect("valid"),
        bounds: cell_pyramid(&ground),
        ground,
        props: Vec::new(),
    }
}

/// One frame of streaming: the update phase, then the prepare phase.
fn frame<L: Loader>(
    streamer: &mut Streamer<L>,
    center: Vec2,
    ground: &mut LoadedCells,
    registry: &mut Registry,
) {
    streamer.update(center, ground);
    streamer.prepare(registry);
}

fn cell_bytes() -> u64 {
    products(CellCoord::new(0, 0)).drawn.gpu_bytes()
}

/// A loader the test drives: cells arrive when the test delivers them (or when a wait asks
/// for them, in the order they were sent).
#[derive(Default)]
struct ManualLoader {
    submitted: Vec<CellCoord>,
    pending: Vec<CellCoord>,
    arrived: VecDeque<Finished<CellCoord, CellResult>>,
    failing: BTreeSet<CellCoord>,
    panicking: BTreeSet<CellCoord>,
    lost: bool,
    /// The props' kinds each cell has (milestone 9); none if absent.
    cell_kinds: std::collections::BTreeMap<CellCoord, Vec<u16>>,
    /// Prop kinds submitted, in order; loading; arrived; failing.
    props_submitted: Vec<u16>,
    props_pending: Vec<u16>,
    props_arrived: VecDeque<Finished<u16, PropResult>>,
    props_failing: BTreeSet<u16>,
    /// Cells whose ground arrives at another cell's place (its insert fails).
    misplaced: BTreeSet<CellCoord>,
    /// Each prop kind's materials (key, texture key) (milestone 10); a flat cube's if absent.
    kind_materials: std::collections::BTreeMap<u16, Vec<(String, Option<String>)>>,
    /// The prop kinds that come with an impostor (milestone 11).
    kind_impostors: BTreeSet<u16>,
    /// Textures submitted, in order; loading; arrived; failing (milestone 10).
    textures_submitted: Vec<String>,
    textures_pending: Vec<String>,
    textures_arrived: VecDeque<Finished<String, TextureResult>>,
    textures_failing: BTreeSet<String>,
}

impl ManualLoader {
    /// The cell's load finishes now.
    fn deliver(&mut self, cell: CellCoord) {
        let index = self
            .pending
            .iter()
            .position(|&pending| pending == cell)
            .unwrap_or_else(|| panic!("cell {cell} is not loading"));
        self.pending.remove(index);
        let output = if self.panicking.contains(&cell) {
            Err(format!("cell {cell} exploded"))
        } else if self.failing.contains(&cell) {
            Ok(Err(CellLoadError {
                cell,
                file: self.file(cell),
                reason: "not a cell file".to_owned(),
            }))
        } else {
            let mut products = if self.misplaced.contains(&cell) {
                products(CellCoord::new(cell.x + 1, cell.z))
            } else {
                products(cell)
            };
            for (index, &kind) in self.cell_kinds.get(&cell).into_iter().flatten().enumerate() {
                products.props.push(Prop {
                    kind,
                    position: [index as f32 * 0.5, 0.0, 1.0],
                    yaw: 0.0,
                    scale: 1.0,
                });
            }
            Ok(Ok(products))
        };
        self.arrived.push_back(Finished { job: cell, output });
    }

    /// Prop kind `kind`'s load finishes now: a cube, or an error if it is failing.
    fn deliver_prop(&mut self, kind: u16) {
        let index = self
            .props_pending
            .iter()
            .position(|&pending| pending == kind)
            .unwrap_or_else(|| panic!("prop kind {kind} is not loading"));
        self.props_pending.remove(index);
        let output = if self.props_failing.contains(&kind) {
            Err(crate::app::props::PropLoadError {
                kind: format!("kind {kind}"),
                file: format!("props/kind-{kind}.mesh"),
                reason: "not a cooked mesh".to_owned(),
            })
        } else {
            let mut products = prop_products();
            if self.kind_impostors.contains(&kind) {
                products.impostor = Some(crate::render::ImpostorData {
                    color: TextureData::white(),
                    normal: TextureData::white(),
                    frames: 1,
                    frame_size: 4,
                    margin: 1,
                    mip_limit: 0,
                    center: Vec3::ZERO,
                    radius: 1.0,
                });
            }
            if let Some(materials) = self.kind_materials.get(&kind) {
                products.materials = materials
                    .iter()
                    .map(|(key, texture)| (key.clone(), cooked_material(texture.as_deref())))
                    .collect();
            }
            Ok(products)
        };
        self.props_arrived.push_back(Finished {
            job: kind,
            output: Ok(output),
        });
    }

    /// Texture `key`'s load finishes now: a 4 x 4 one, or an error if it is failing.
    fn deliver_texture(&mut self, key: &str) {
        let index = self
            .textures_pending
            .iter()
            .position(|pending| pending == key)
            .unwrap_or_else(|| panic!("texture {key} is not loading"));
        self.textures_pending.remove(index);
        let output = if self.textures_failing.contains(key) {
            Err(crate::app::props::TextureLoadError {
                key: key.to_owned(),
                file: format!("{key}.texture"),
                reason: "not a cooked texture".to_owned(),
            })
        } else {
            Ok(TextureData::fallback_sized(4, 4)
                .expect("valid")
                .to_solid_bc7())
        };
        self.textures_arrived.push_back(Finished {
            job: key.to_owned(),
            output: Ok(output),
        });
    }

    fn deliver_all(&mut self) {
        for cell in self.pending.clone() {
            self.deliver(cell);
        }
    }
}

impl Loader for ManualLoader {
    fn submit(&mut self, cell: CellCoord) {
        self.submitted.push(cell);
        self.pending.push(cell);
    }

    fn poll(&mut self) -> Polled<Finished<CellCoord, CellResult>> {
        if self.lost {
            self.pending.clear();
            return Polled::Lost;
        }
        self.arrived
            .pop_front()
            .map_or(Polled::Pending, Polled::Ready)
    }

    fn wait(&mut self) -> Option<Finished<CellCoord, CellResult>> {
        if self.lost {
            self.pending.clear();
            return None;
        }
        if self.arrived.is_empty()
            && let Some(&first) = self.pending.first()
        {
            self.deliver(first);
        }
        self.arrived.pop_front()
    }

    fn in_flight(&self) -> usize {
        self.pending.len() + self.arrived.len()
    }

    fn file(&self, cell: CellCoord) -> String {
        format!("cells/{}_{}.cell", cell.x, cell.z)
    }

    fn submit_prop(&mut self, kind: u16) {
        self.props_submitted.push(kind);
        self.props_pending.push(kind);
    }

    fn poll_prop(&mut self) -> Polled<Finished<u16, PropResult>> {
        self.props_arrived
            .pop_front()
            .map_or(Polled::Pending, Polled::Ready)
    }

    fn wait_prop(&mut self) -> Option<Finished<u16, PropResult>> {
        if self.props_arrived.is_empty()
            && let Some(&first) = self.props_pending.first()
        {
            self.deliver_prop(first);
        }
        self.props_arrived.pop_front()
    }

    fn props_in_flight(&self) -> usize {
        self.props_pending.len() + self.props_arrived.len()
    }

    fn submit_texture(&mut self, key: &str) {
        self.textures_submitted.push(key.to_owned());
        self.textures_pending.push(key.to_owned());
    }

    fn poll_texture(&mut self) -> Polled<Finished<String, TextureResult>> {
        self.textures_arrived
            .pop_front()
            .map_or(Polled::Pending, Polled::Ready)
    }

    fn wait_texture(&mut self) -> Option<Finished<String, TextureResult>> {
        if self.textures_arrived.is_empty()
            && let Some(first) = self.textures_pending.first().cloned()
        {
            self.deliver_texture(&first);
        }
        self.textures_arrived.pop_front()
    }

    fn textures_in_flight(&self) -> usize {
        self.textures_pending.len() + self.textures_arrived.len()
    }
}

/// A cooked material of a white tint and the texture `texture` names, if any.
fn cooked_material(texture: Option<&str>) -> rol_cooked::CookedMaterial {
    rol_cooked::CookedMaterial {
        tint: [1.0; 3],
        uv_scale: [1.0; 2],
        base_color: texture.map(str::to_owned),
        source: 0,
    }
}

/// A prop kind's products: a cube of one level and one material.
fn prop_products() -> crate::app::props::PropKindProducts {
    let mesh = crate::render::MeshData::cube();
    crate::app::props::PropKindProducts {
        bounds: mesh.bounds(),
        mesh,
        materials: vec![("props/cube/flat.material".to_owned(), cooked_material(None))],
        level_errors: vec![0.0],
        impostor: None,
    }
}

/// A streamer over [`GRID`], its ground and a registry with the shared parts registered.
fn streamer(settings: StreamingSettings) -> (Streamer<ManualLoader>, LoadedCells, Registry) {
    let mut registry = Registry::default();
    let layers = registry.push_terrain_layers(
        &LayerArray::new(vec![TextureData::white(); LAYER_COUNT]).expect("valid"),
    );
    let streamer = Streamer::new(ManualLoader::default(), GRID, settings, layers);
    (streamer, LoadedCells::new(GRID), registry)
}

fn settings() -> StreamingSettings {
    StreamingSettings {
        ring: TEST_RING,
        budget: u64::MAX,
        upload_cap: 1,
        wait_for_loads: false,
    }
}

const CENTER: Vec2 = Vec2::new(1.0, 1.5);

fn loaded(streamer: &Streamer<ManualLoader>) -> BTreeSet<CellCoord> {
    streamer.loaded().map(|(cell, _)| cell).collect()
}

#[test]
fn cells_are_requested_nearest_first_and_never_twice() {
    let (mut streamer, mut ground, mut registry) = streamer(settings());
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    let wanted = TEST_RING.wanted(&GRID, CENTER);
    assert!(wanted.len() >= 9, "{wanted:?}");
    assert_eq!(streamer.loader_mut().submitted, wanted);
    // nothing arrived: nothing is loaded, and the frame did not wait
    assert_eq!(streamer.report().loading, wanted.len());
    assert_eq!(streamer.report().loaded, 0);
    assert!(ground.is_empty());
    for _ in 0..5 {
        frame(&mut streamer, CENTER, &mut ground, &mut registry);
    }
    assert_eq!(streamer.loader_mut().submitted, wanted, "requested twice");
}

/// At most the upload cap per frame, in priority order (distance, then coordinates)
/// whatever the order the cells arrived in.
#[test]
fn arrived_cells_are_registered_by_priority_under_the_upload_cap() {
    let (mut streamer, mut ground, mut registry) = streamer(settings());
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    let wanted = TEST_RING.wanted(&GRID, CENTER);
    // the farthest arrive first
    for &cell in wanted.iter().rev() {
        streamer.loader_mut().deliver(cell);
    }
    let mut order = Vec::new();
    for round in 0..wanted.len() {
        let before = loaded(&streamer);
        frame(&mut streamer, CENTER, &mut ground, &mut registry);
        let now = loaded(&streamer);
        let added: Vec<_> = now.difference(&before).copied().collect();
        assert_eq!(added.len(), 1, "frame {round}: {added:?}");
        order.extend(added);
    }
    assert_eq!(order, wanted);
    // the ground answers in every loaded cell, with that cell's heights
    for cell in &wanted {
        let corner = GRID.corner(*cell);
        let height = ground.height(corner.x + 1.5, corner.y + 2.5);
        assert_eq!(height, Some((cell.x * 100 + cell.z) as f32), "{cell}");
    }
    assert_eq!(
        registry.memory().terrain_cells,
        cell_bytes() * wanted.len() as u64
    );
    assert_eq!(
        streamer.report().cell_bytes,
        registry.memory().terrain_cells
    );
}

#[test]
fn cells_beyond_the_unload_radius_leave_the_ground_and_the_renderer() {
    let (mut streamer, mut ground, mut registry) = streamer(settings());
    streamer.load_ring_now(CENTER, &mut ground, &mut registry);
    let before: Vec<(CellCoord, TerrainCellId)> = streamer.loaded().collect();
    let moved = CENTER + Vec2::new(12.0, 0.0);
    frame(&mut streamer, moved, &mut ground, &mut registry);
    for (cell, id) in before {
        let kept = GRID.distance_to(moved, cell) <= TEST_RING.unload_radius;
        assert_eq!(ground.contains(cell), kept, "{cell}");
        assert_eq!(registry.has_terrain_cell(id), kept, "{cell}");
        assert_eq!(loaded(&streamer).contains(&cell), kept, "{cell}");
    }
    assert_eq!(
        registry.memory().terrain_cells,
        cell_bytes() * loaded(&streamer).len() as u64
    );
}

/// A cell dropped while loading is thrown away when it arrives; wanted again before it
/// arrives, it is not asked for twice.
#[test]
fn a_cell_dropped_while_loading_is_discarded_when_it_arrives() {
    let (mut streamer, mut ground, mut registry) = streamer(settings());
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    let far = CENTER + Vec2::new(40.0, 0.0);
    frame(&mut streamer, far, &mut ground, &mut registry);
    // the first cells are still in flight, discarded
    let first = TEST_RING.wanted(&GRID, CENTER);
    for &cell in &first {
        streamer.loader_mut().deliver(cell);
    }
    streamer.loader_mut().deliver_all();
    for _ in 0..20 {
        frame(&mut streamer, far, &mut ground, &mut registry);
    }
    let around_far: BTreeSet<_> = TEST_RING.wanted(&GRID, far).into_iter().collect();
    assert_eq!(loaded(&streamer), around_far);
    assert!(first.iter().all(|cell| !ground.contains(*cell)));
    assert_eq!(streamer.in_flight(), 0);

    // back and forth before the load arrives: one request only
    let (mut streamer, mut ground, mut registry) = self::streamer(settings());
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    frame(&mut streamer, far, &mut ground, &mut registry);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    let requests = streamer
        .loader_mut()
        .submitted
        .iter()
        .filter(|cell| first.contains(cell))
        .count();
    assert_eq!(requests, first.len());
    streamer.loader_mut().deliver_all();
    for _ in 0..40 {
        frame(&mut streamer, CENTER, &mut ground, &mut registry);
    }
    assert_eq!(loaded(&streamer), first.iter().copied().collect());
}

/// A cell that fails to load, or whose loader panics, has no ground (D14), with an error
/// naming its file; it is not asked for again while in the ring, and no wait hangs on it.
#[test]
fn a_failed_load_or_a_panicking_loader_becomes_no_ground_naming_the_file() {
    let (mut streamer, mut ground, mut registry) = streamer(StreamingSettings {
        wait_for_loads: true,
        upload_cap: usize::MAX,
        ..settings()
    });
    let (bad, broken) = (CellCoord::new(0, 0), CellCoord::new(1, 0));
    streamer.loader_mut().failing.insert(bad);
    streamer.loader_mut().panicking.insert(broken);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    assert_eq!(streamer.in_flight(), 0);
    let failed: Vec<_> = streamer
        .failed()
        .map(|(cell, error)| (cell, error.clone()))
        .collect();
    assert_eq!(failed.len(), 2, "{failed:?}");
    for (cell, error) in &failed {
        assert!(
            error
                .to_string()
                .contains(&format!("cells/{}_{}.cell", cell.x, cell.z)),
            "{error}"
        );
    }
    assert!(failed[0].1.reason.contains("not a cell file"));
    assert!(
        failed[1]
            .1
            .reason
            .contains("panicked: cell (1, 0) exploded"),
        "{}",
        failed[1].1
    );
    for cell in [bad, broken] {
        let corner = GRID.corner(cell);
        assert_eq!(
            ground.height(corner.x + 1.0, corner.y + 1.0),
            None,
            "{cell}"
        );
        assert!(!loaded(&streamer).contains(&cell));
        // nothing for the terrain's level of detail: drawn from the horizon map
        // (milestone 8, D15 (a))
        assert_eq!(streamer.cell(cell), None, "{cell}");
    }
    // the others loaded; the failed ones are not asked for again
    assert_eq!(
        streamer.report().loaded,
        TEST_RING.wanted(&GRID, CENTER).len() - 2
    );
    let requests = streamer.loader_mut().submitted.len();
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    assert_eq!(streamer.loader_mut().submitted.len(), requests);
}

#[test]
fn a_lost_loader_fails_its_cells_and_no_wait_hangs() {
    for wait in [true, false] {
        let (mut streamer, mut ground, mut registry) = streamer(StreamingSettings {
            wait_for_loads: wait,
            ..settings()
        });
        streamer.loader_mut().lost = true;
        frame(&mut streamer, CENTER, &mut ground, &mut registry);
        let wanted = TEST_RING.wanted(&GRID, CENTER).len();
        assert_eq!(streamer.failed().count(), wanted, "wait {wait}");
        assert!(
            streamer
                .failed()
                .all(|(_, error)| error.reason.contains("loader threads stopped"))
        );
        assert!(ground.is_empty());
    }
}

/// The verification mode (D10): each frame waits for every load in flight, then registers
/// under the same cap as the window; startup registers the whole ring at once.
#[test]
fn the_verification_mode_waits_for_every_load_and_keeps_the_cap() {
    let (mut streamer, mut ground, mut registry) = streamer(StreamingSettings {
        wait_for_loads: true,
        ..settings()
    });
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    assert_eq!(streamer.in_flight(), 0);
    assert_eq!(streamer.report().loaded, 1);
    let wanted = TEST_RING.wanted(&GRID, CENTER);
    assert_eq!(streamer.report().loading, wanted.len() - 1);
    assert_eq!(loaded(&streamer), BTreeSet::from([wanted[0]]));

    let (mut streamer, mut ground, mut registry) = self::streamer(settings());
    streamer.load_ring_now(CENTER, &mut ground, &mut registry);
    assert_eq!(loaded(&streamer), wanted.iter().copied().collect());
    assert_eq!(streamer.in_flight(), 0);
}

/// Every loaded cell is registered with the shared layer array, and the terrain's level of
/// detail reads each loaded cell's id and pyramid (milestone 8; changed by design: the
/// shared grid of milestone 7 and the one instance per cell are gone).
#[test]
fn loaded_cells_share_one_layer_array_and_give_the_lod_their_bounds() {
    let (mut streamer, mut ground, mut registry) = streamer(settings());
    streamer.load_ring_now(CENTER, &mut ground, &mut registry);
    let layers: BTreeSet<_> = streamer
        .loaded()
        .map(|(_, id)| registry.terrain_cell_layers(id).expect("registered"))
        .collect();
    assert_eq!(layers.len(), 1, "{layers:?}");
    assert_eq!(streamer.loaded().count(), ground.len());
    for (cell, id) in streamer.loaded() {
        let (found, pyramid) = streamer.cell(cell).expect("loaded");
        assert_eq!(found, id);
        let height = (cell.x * 100 + cell.z) as f32;
        assert_eq!(pyramid.whole(), (height, height));
    }
    // a cell not loaded has nothing for the LOD: it is drawn from the horizon map
    assert_eq!(streamer.cell(CellCoord::new(7, 7)), None);
}

/// D6: when the next cell would go over the budget, farther cells are unloaded first,
/// farthest first; if the ring itself does not fit, its farthest cells are not loaded.
#[test]
fn the_budget_unloads_the_farthest_cells_first_and_leaves_out_what_does_not_fit() {
    let fits = 4;
    let budget = cell_bytes() * fits;
    let (mut streamer, mut ground, mut registry) = streamer(StreamingSettings {
        budget,
        upload_cap: usize::MAX,
        wait_for_loads: true,
        ..settings()
    });
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    let wanted = TEST_RING.wanted(&GRID, CENTER);
    assert_eq!(
        loaded(&streamer),
        wanted[..fits as usize].iter().copied().collect()
    );
    assert!(registry.memory().terrain_cells <= budget);
    // walking: the nearest cells ahead push the farthest behind out
    let moved = CENTER + Vec2::new(3.0, 0.0);
    for _ in 0..5 {
        frame(&mut streamer, moved, &mut ground, &mut registry);
        assert!(registry.memory().terrain_cells <= budget);
    }
    let wanted = TEST_RING.wanted(&GRID, moved);
    assert_eq!(
        loaded(&streamer),
        wanted[..fits as usize].iter().copied().collect()
    );
}

/// Along a scripted walk across the region the cells' memory never goes over the budget,
/// and the streamer's count is the renderer's.
#[test]
fn along_a_walk_the_cells_memory_never_goes_over_the_budget() {
    let budget = cell_bytes() * 7;
    let (mut streamer, mut ground, mut registry) = streamer(StreamingSettings {
        budget,
        upload_cap: 2,
        ..settings()
    });
    let mut most = 0;
    for step in 0..400 {
        let t = step as f32 / 400.0;
        let center = Vec2::new(-28.0 + 56.0 * t, 20.0 * (t * 9.0).sin());
        // cells arrive a few frames late, a few at a time
        if step % 3 == 0 {
            let pending = streamer.loader_mut().pending.clone();
            for cell in pending.into_iter().take(4) {
                streamer.loader_mut().deliver(cell);
            }
        }
        frame(&mut streamer, center, &mut ground, &mut registry);
        let memory = registry.memory().terrain_cells;
        assert!(memory <= budget, "step {step}: {memory} over {budget}");
        assert_eq!(streamer.report().cell_bytes, memory);
        assert_eq!(ground.len(), streamer.report().loaded);
        most = most.max(streamer.report().loaded);
    }
    assert_eq!(most, 7, "the walk should fill the budget");
}

/// A source whose loads wait until the test opens its gate, with real threads.
struct GatedSource {
    open: Mutex<bool>,
    opened: Condvar,
}

impl CellSource for GatedSource {
    fn load(&self, cell: CellCoord) -> Result<CellProducts, CellLoadError> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        while !*open {
            open = self
                .opened
                .wait(open)
                .unwrap_or_else(PoisonError::into_inner);
        }
        Ok(products(cell))
    }

    fn file(&self, cell: CellCoord) -> String {
        format!("gated {cell}")
    }
}

fn threaded(
    source: Arc<GatedSource>,
    wait: bool,
) -> (Streamer<ThreadedLoader>, LoadedCells, Registry) {
    let mut registry = Registry::default();
    let layers = registry.push_terrain_layers(
        &LayerArray::new(vec![TextureData::white(); LAYER_COUNT]).expect("valid"),
    );
    let settings = StreamingSettings {
        wait_for_loads: wait,
        ..settings()
    };
    let loader = ThreadedLoader::new(source, LOADER_THREADS);
    (
        Streamer::new(loader, GRID, settings, layers),
        LoadedCells::new(GRID),
        registry,
    )
}

/// CONVENTIONS 9: the window's frame never waits for a load. With every load held by a
/// gate, a frame returns at once (if it waited, it would never return).
#[test]
fn the_windows_frame_never_waits_for_a_load() {
    let source = Arc::new(GatedSource {
        open: Mutex::new(false),
        opened: Condvar::new(),
    });
    let (mut streamer, mut ground, mut registry) = threaded(Arc::clone(&source), false);
    let (done, finished) = std::sync::mpsc::channel();
    let frames = std::thread::spawn(move || {
        for _ in 0..30 {
            frame(&mut streamer, CENTER, &mut ground, &mut registry);
        }
        let _ = done.send(());
        (streamer, ground, registry)
    });
    let returned = finished.recv_timeout(Duration::from_secs(10)).is_ok();
    *source.open.lock().unwrap_or_else(PoisonError::into_inner) = true;
    source.opened.notify_all();
    assert!(returned, "a window frame waited for a load");
    let (streamer, ..) = frames.join().expect("the frames ran");
    assert_eq!(streamer.report().loaded, 0, "nothing could have loaded");
}

/// D10 with the real threads: a capture frame waits for every load in flight.
#[test]
fn a_capture_frame_waits_for_every_load_in_flight() {
    let source = Arc::new(GatedSource {
        open: Mutex::new(true),
        opened: Condvar::new(),
    });
    let (mut streamer, mut ground, mut registry) = threaded(source, true);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    assert_eq!(streamer.in_flight(), 0);
    let wanted = TEST_RING.wanted(&GRID, CENTER).len();
    assert_eq!(streamer.report().loaded + streamer.report().loading, wanted);
    assert_eq!(streamer.report().loaded, 1, "the cap still applies");
    for _ in 0..wanted {
        frame(&mut streamer, CENTER, &mut ground, &mut registry);
    }
    assert_eq!(streamer.report().loaded, wanted);
}

/// End to end, no GPU: the real loader threads read real cell files of a small region
/// written into a scratch directory; a center moved along a path across the cells loads
/// those ahead, unloads those behind, and the ground answers at every point of the path.
#[test]
fn real_cells_stream_along_a_path_and_the_ground_answers_everywhere() {
    use crate::app::cooked::REGION;
    use crate::app::cooked::tests::{cook_into, scratch_dir};
    use crate::scene::TerrainDescription;

    let root = scratch_dir("streaming end to end");
    let mut description = rol_assets::region::RegionDescription::test_region();
    description.grid.extent = CellRect::new(CellCoord::new(-1, 0), 3, 1);
    let manifest = cook_into(&root, &description);
    let grid = manifest.grid();
    let terrain = TerrainDescription::from_manifest(&manifest).expect("drawable");
    let source = Arc::new(CookedCells {
        root,
        region: REGION.to_owned(),
        manifest,
        repeat_lengths: terrain.repeat_lengths,
    });
    let mut registry = Registry::default();
    let layers = registry.push_terrain_layers(
        &LayerArray::new(vec![TextureData::white(); LAYER_COUNT]).expect("valid"),
    );
    let settings = StreamingSettings {
        ring: Ring {
            load_radius: 60.0,
            unload_radius: 100.0,
        },
        budget: BUDGET,
        upload_cap: UPLOAD_CAP,
        wait_for_loads: true,
    };
    let mut streamer = Streamer::new(
        ThreadedLoader::new(source, LOADER_THREADS),
        grid,
        settings,
        layers,
    );
    let mut ground = LoadedCells::new(grid);
    let (mut ever_loaded, mut unloads) = (BTreeSet::new(), 0);
    for step in 0..=60 {
        let center = Vec2::new(-200.0 + 600.0 * step as f32 / 60.0, 128.0);
        let before = loaded_cells(&streamer);
        frame(&mut streamer, center, &mut ground, &mut registry);
        let now = loaded_cells(&streamer);
        unloads += before.difference(&now).count();
        ever_loaded.extend(now.iter().copied());
        let height = ground.height(center.x, center.y);
        assert!(height.is_some(), "step {step}: no ground at {center}");
        assert_eq!(height, Ground::height(&ground, center.x, center.y));
        assert_eq!(streamer.failed().count(), 0);
    }
    assert_eq!(ever_loaded.len(), 3, "{ever_loaded:?}");
    assert!(unloads >= 1, "nothing was unloaded behind");
    // the cell the path left long ago is gone
    assert!(!ground.contains(CellCoord::new(-1, 0)));
}

fn loaded_cells<L: Loader>(streamer: &Streamer<L>) -> BTreeSet<CellCoord> {
    streamer.loaded().map(|(cell, _)| cell).collect()
}

/// Milestone 8, D4 (a): every cell levels 0 to 2 read (within 4 x R0 = 480 m of the LOD
/// center, the character) is inside the ring's load radius with a margin, so a cell the
/// selection splits is loaded and no lasting crack opens at the ring's edge. The 3D
/// distance is never less than the 2D one, so a 2D radius is enough.
#[test]
fn the_ring_loads_every_cell_level_2_reaches_with_a_margin() {
    use crate::scene::lod::{CELL_LEVEL, LodSettings};
    let reach = LodSettings::default().range(CELL_LEVEL - 1);
    assert_eq!(reach, 480.0);
    assert!(
        RING.load_radius >= reach + 20.0,
        "the ring loads to {} m, level 2 reaches {reach} m",
        RING.load_radius
    );
}

/// The prop table of the props tests: three kinds.
fn prop_kinds() -> Vec<PropKind> {
    ["rock", "tree", "bush"]
        .iter()
        .map(|&name| PropKind {
            name: name.to_owned(),
            draw_distance: 100.0,
            far_distance: None,
            impostor_distance: None,
        })
        .collect()
}

/// A streamer whose cells `kinds` names have props of those kinds.
fn streamer_with_props(
    settings: StreamingSettings,
    kinds: &[(CellCoord, Vec<u16>)],
) -> (Streamer<ManualLoader>, LoadedCells, Registry) {
    let (streamer, ground, registry) = streamer(settings);
    let mut streamer = streamer.with_prop_kinds(prop_kinds());
    streamer.loader_mut().cell_kinds = kinds.iter().cloned().collect();
    (streamer, ground, registry)
}

/// `[check: asset handle tests]`: two cells using a kind share one asset, loaded once, with
/// one count per (cell, kind) taken when the cell's data arrives (before it is placed); the
/// cell is placed with its terrain, its props drawn once the kind is ready (D10 (i)); the
/// asset is freed in the prepare phase only when the last cell lets go, and a later load
/// gets a new id.
#[test]
fn cells_share_a_kind_counted_once_each_and_free_it_with_the_last() {
    let (a, b) = (CellCoord::new(0, 0), CellCoord::new(1, 0));
    let (mut streamer, mut ground, mut registry) =
        streamer_with_props(settings(), &[(a, vec![1, 1, 1]), (b, vec![1, 2])]);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    streamer.loader_mut().deliver(a);
    streamer.loader_mut().deliver(b);
    // arrived: acquired at once, before being placed (the cap places one per frame)
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    assert_eq!(
        streamer.loader_mut().props_submitted,
        [1, 2],
        "loaded once each"
    );
    let (count, first_id) = streamer.prop_assets().count(1).expect("acquired");
    assert_eq!(count, 2, "one count per cell, not per prop");
    assert_eq!(streamer.prop_assets().count(2).map(|(n, _)| n), Some(1));
    // the cells are placed while their kinds load: props not drawn yet
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    assert!(loaded(&streamer).contains(&a) && loaded(&streamer).contains(&b));
    assert!(streamer.prop_kind(1).is_none());
    let cell_a = streamer
        .cell_props()
        .find(|cell| cell.corner == GRID.corner(a))
        .expect("a");
    assert_eq!(cell_a.bounds, None, "its kinds are not ready");
    // the kinds arrive: registered under the cap (one per frame), then the boxes appear
    streamer.loader_mut().deliver_prop(1);
    streamer.loader_mut().deliver_prop(2);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    let mesh_bytes = crate::render::MeshData::cube().gpu_bytes();
    assert_eq!(registry.memory().meshes, 2 * mesh_bytes);
    let (drawn, reach) = streamer.prop_kind(1).expect("ready");
    assert_eq!(reach.near, 100.0);
    let mesh = drawn.mesh;
    // each cell's box holds every one of its props
    for cell in streamer.cell_props() {
        let (low, high) = cell.bounds.expect("its kinds are ready");
        for prop in &cell.placements {
            let (a, b) = crate::scene::props::prop_world_bounds(
                crate::render::MeshData::cube().bounds(),
                prop,
                cell.corner,
            );
            assert!(a.cmpge(low).all() && b.cmple(high).all(), "{prop:?}");
        }
    }
    // the ring leaves both cells behind: the last release frees kind 1 in the prepare
    let far = Vec2::new(-30.0, -30.0);
    streamer.update(far, &mut ground);
    assert_eq!(
        streamer.prop_assets().count(1),
        None,
        "released by both cells"
    );
    assert_eq!(
        registry.memory().meshes,
        2 * mesh_bytes,
        "not before the prepare"
    );
    streamer.prepare(&mut registry);
    assert_eq!(registry.memory().meshes, 0);
    assert_eq!(registry.mesh_bounds(mesh), None);
    // back again: loaded anew, with a new id
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    streamer.loader_mut().deliver(a);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    let (_, second_id) = streamer.prop_assets().count(1).expect("acquired again");
    assert_ne!(second_id, first_id, "ids are never reused");
}

/// The materials and textures of the props tests (milestone 10): the rock (0) and the tree (1)
/// share a bark texture; the tree also has leaves; the bush (2) shares the tree's leaves
/// material.
fn textured_kinds(streamer: &mut Streamer<ManualLoader>) {
    let material = |key: &str, texture: Option<&str>| (key.to_owned(), texture.map(str::to_owned));
    streamer.loader_mut().kind_materials = [
        (
            0,
            vec![material(
                "props/rock/bark.material",
                Some("textures/bark.png"),
            )],
        ),
        (
            1,
            vec![
                material("props/tree/bark.material", Some("textures/bark.png")),
                material("props/tree/leaves.material", Some("textures/leaves.png")),
            ],
        ),
        (
            2,
            vec![material(
                "props/tree/leaves.material",
                Some("textures/leaves.png"),
            )],
        ),
    ]
    .into_iter()
    .collect();
}

/// `[check: asset handle tests]` (milestone 10): materials are entries of their own, shared by
/// key, and each holds its texture: two kinds sharing a texture load it once; a kind is drawn
/// only once its textures are registered; a texture is freed (in the prepare phase) only when
/// its last material is freed, a material only with its last kind; texture ids are never
/// reused.
#[test]
fn kinds_share_materials_and_textures_loaded_once_and_freed_with_the_last() {
    let (a, b) = (CellCoord::new(0, 0), CellCoord::new(1, 0));
    let (mut streamer, mut ground, mut registry) =
        streamer_with_props(settings(), &[(a, vec![0, 1]), (b, vec![2])]);
    textured_kinds(&mut streamer);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    streamer.loader_mut().deliver(a);
    streamer.loader_mut().deliver(b);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    for kind in [0, 1, 2] {
        streamer.loader_mut().deliver_prop(kind);
    }
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    // each texture asked for once, however many materials and kinds name it
    assert_eq!(
        streamer.loader_mut().textures_submitted,
        ["textures/bark.png", "textures/leaves.png"]
    );
    let assets = streamer.prop_assets();
    assert_eq!(assets.material_count("props/tree/leaves.material"), Some(2));
    assert_eq!(assets.texture("textures/bark.png"), Some((2, None)));
    assert_eq!(
        assets.texture("textures/leaves.png").map(|(n, _)| n),
        Some(1)
    );
    // no kind is drawn before its textures are there
    assert!(streamer.prop_kind(0).is_none() && streamer.prop_kind(1).is_none());
    let textures_before = registry.memory().textures;
    streamer.loader_mut().deliver_texture("textures/bark.png");
    for _ in 0..3 {
        frame(&mut streamer, CENTER, &mut ground, &mut registry);
    }
    assert!(
        streamer.prop_kind(0).is_some(),
        "the rock needs only the bark"
    );
    assert!(
        streamer.prop_kind(1).is_none(),
        "the tree waits for its leaves"
    );
    streamer.loader_mut().deliver_texture("textures/leaves.png");
    for _ in 0..3 {
        frame(&mut streamer, CENTER, &mut ground, &mut registry);
    }
    let texture_bytes = 2 * TextureData::fallback_sized(4, 4)
        .expect("valid")
        .to_solid_bc7()
        .bytes();
    assert_eq!(registry.memory().textures, textures_before + texture_bytes);
    let rock = streamer.prop_kind(0).expect("ready").0.clone();
    let tree = streamer.prop_kind(1).expect("ready").0.clone();
    let bush = streamer.prop_kind(2).expect("ready").0.clone();
    let bark = registry
        .material(rock.materials[0])
        .expect("registered")
        .base_color;
    assert_eq!(
        bark,
        registry
            .material(tree.materials[0])
            .expect("registered")
            .base_color
    );
    assert_ne!(
        rock.materials[0], tree.materials[0],
        "two materials sharing a texture"
    );
    assert_eq!(
        bush.materials[0], tree.materials[1],
        "the leaves material is shared"
    );
    let (_, Some(bark_id)) = streamer
        .prop_assets()
        .texture("textures/bark.png")
        .expect("there")
    else {
        panic!("the bark is registered");
    };
    assert_eq!(bark, Some(bark_id));
    // cell b leaves: the bush goes, its leaves stay with the tree
    let near_a = Vec2::new(-5.0, 2.0);
    streamer.update(near_a, &mut ground);
    streamer.prepare(&mut registry);
    assert!(streamer.prop_kind(2).is_none());
    assert_eq!(
        streamer
            .prop_assets()
            .material_count("props/tree/leaves.material"),
        Some(1)
    );
    assert!(registry.material(tree.materials[1]).is_some());
    // every cell leaves: the materials, then the textures, are freed in the prepare
    let far = Vec2::new(-30.0, -30.0);
    streamer.update(far, &mut ground);
    assert_eq!(streamer.prop_assets().texture("textures/bark.png"), None);
    assert!(registry.has_texture(bark_id), "not before the prepare");
    streamer.prepare(&mut registry);
    assert!(!registry.has_texture(bark_id));
    assert!(registry.material(rock.materials[0]).is_none());
    assert_eq!(registry.memory().textures, textures_before);
    // back again: the bark loaded anew, with a new id
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    streamer.loader_mut().deliver(a);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    streamer.loader_mut().deliver_prop(0);
    streamer.loader_mut().deliver_prop(1);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    streamer.loader_mut().deliver_texture("textures/bark.png");
    streamer.loader_mut().deliver_texture("textures/leaves.png");
    for _ in 0..3 {
        frame(&mut streamer, CENTER, &mut ground, &mut registry);
    }
    let (_, again) = streamer
        .prop_assets()
        .texture("textures/bark.png")
        .expect("there");
    assert!(
        again.is_some_and(|id| id != bark_id),
        "texture ids are never reused"
    );
}

/// `[check: asset handle tests]` (milestone 10): a texture that fails to load is logged naming
/// its file, and its materials sample the fallback checkerboard: the kind is still drawn.
#[test]
fn a_failed_texture_shows_the_fallback_and_never_stops_the_kind() {
    let a = CellCoord::new(0, 0);
    let (mut streamer, mut ground, mut registry) = streamer_with_props(settings(), &[(a, vec![1])]);
    textured_kinds(&mut streamer);
    streamer
        .loader_mut()
        .textures_failing
        .insert("textures/leaves.png".to_owned());
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    streamer.loader_mut().deliver(a);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    streamer.loader_mut().deliver_prop(1);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    streamer.loader_mut().deliver_texture("textures/bark.png");
    streamer.loader_mut().deliver_texture("textures/leaves.png");
    for _ in 0..3 {
        frame(&mut streamer, CENTER, &mut ground, &mut registry);
    }
    let (tree, _) = streamer.prop_kind(1).expect("drawn with the fallback");
    let leaves = registry
        .material(tree.materials[1])
        .expect("registered")
        .base_color;
    let bark = registry
        .material(tree.materials[0])
        .expect("registered")
        .base_color;
    assert!(leaves.is_some() && bark.is_some() && leaves != bark);
    assert_eq!(
        streamer
            .prop_assets()
            .texture("textures/leaves.png")
            .map(|(_, id)| id),
        Some(None),
        "failed: never registered"
    );
    let failed = streamer.prop_assets().failed_textures();
    assert_eq!(failed.len(), 1);
    assert!(
        failed[0]
            .to_string()
            .contains("textures/leaves.png.texture"),
        "{}",
        failed[0]
    );
}

/// A kind whose cells all leave while it loads is thrown away when it arrives; a cell
/// thrown away before it is placed releases its kinds.
#[test]
fn a_kind_nobody_wants_any_more_is_thrown_away_when_it_arrives() {
    let a = CellCoord::new(0, 0);
    let (mut streamer, mut ground, mut registry) = streamer_with_props(settings(), &[(a, vec![0])]);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    streamer.loader_mut().deliver(a);
    streamer.update(CENTER, &mut ground);
    assert_eq!(streamer.prop_assets().count(0).map(|(n, _)| n), Some(1));
    // gone before its kind arrives
    frame(
        &mut streamer,
        Vec2::new(-30.0, -30.0),
        &mut ground,
        &mut registry,
    );
    assert_eq!(streamer.prop_assets().count(0).map(|(n, _)| n), Some(0));
    streamer.loader_mut().deliver_prop(0);
    frame(
        &mut streamer,
        Vec2::new(-30.0, -30.0),
        &mut ground,
        &mut registry,
    );
    assert_eq!(streamer.prop_assets().count(0), None);
    assert_eq!(registry.memory().meshes, 0, "never registered");
}

/// A kind that fails is logged naming its file, its props are not drawn, and nothing of
/// it is freed (there is nothing); the cells keep their ground.
#[test]
fn a_failed_kind_is_not_drawn_and_never_freed() {
    let a = CellCoord::new(0, 0);
    let (mut streamer, mut ground, mut registry) =
        streamer_with_props(settings(), &[(a, vec![2, 0])]);
    streamer.loader_mut().props_failing.insert(2);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    streamer.loader_mut().deliver(a);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    streamer.loader_mut().deliver_prop(2);
    streamer.loader_mut().deliver_prop(0);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    let failed = streamer.prop_assets().failed();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].0, 2);
    assert!(
        failed[0].1.to_string().contains("props/kind-2.mesh"),
        "{}",
        failed[0].1
    );
    assert!(streamer.prop_kind(2).is_none());
    assert!(streamer.prop_kind(0).is_some());
    assert!(
        ground.height(1.0, 1.0).is_some(),
        "the cell keeps its ground"
    );
    // its box covers the props whose kind is ready
    let cell = streamer.cell_props().next().expect("a cell with props");
    assert!(cell.bounds.is_some());
    let meshes = registry.memory().meshes;
    frame(
        &mut streamer,
        Vec2::new(-30.0, -30.0),
        &mut ground,
        &mut registry,
    );
    assert_eq!(streamer.prop_assets().count(2), None);
    assert_eq!(
        registry.memory().meshes,
        meshes - crate::render::MeshData::cube().gpu_bytes()
    );
}

/// The kinds that arrive are registered by priority (the nearest cell that asked first), at
/// most the cap per frame; the window's frame never waits for them, a capture's does.
#[test]
fn kinds_are_registered_by_priority_under_the_cap_and_only_captures_wait() {
    let (near, far) = (CellCoord::new(0, 0), CellCoord::new(-2, 0));
    let (mut streamer, mut ground, mut registry) =
        streamer_with_props(settings(), &[(near, vec![2]), (far, vec![0])]);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    streamer.loader_mut().deliver(far);
    streamer.loader_mut().deliver(near);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    // the window does not wait: nothing arrived, nothing registered
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    assert!(streamer.prop_kind(0).is_none() && streamer.prop_kind(2).is_none());
    streamer.loader_mut().deliver_prop(0);
    streamer.loader_mut().deliver_prop(2);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    assert!(
        streamer.prop_kind(2).is_some(),
        "the nearer cell's kind first"
    );
    assert!(streamer.prop_kind(0).is_none(), "one per frame");
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    assert!(streamer.prop_kind(0).is_some());
    // a capture waits: its first frame has the kinds of the cells that arrived
    let mut waiting = settings();
    waiting.wait_for_loads = true;
    let (mut capture, mut ground, mut registry) = streamer_with_props(waiting, &[(near, vec![1])]);
    frame(&mut capture, CENTER, &mut ground, &mut registry);
    assert!(capture.prop_kind(1).is_some());
    assert_eq!(capture.report().props.ready, 1);
}

/// The cells that never reach the ground give their kinds back: over the budget, and a
/// ground that cannot be inserted (`streaming/mod.rs`'s two other exits).
#[test]
fn cells_over_the_budget_or_failing_to_insert_release_their_kinds() {
    let budget = cell_bytes();
    let wanted = TEST_RING.wanted(&GRID, CENTER);
    let kinds: Vec<(CellCoord, Vec<u16>)> = wanted.iter().map(|&cell| (cell, vec![0])).collect();
    let (mut streamer, mut ground, mut registry) = streamer_with_props(
        StreamingSettings {
            budget,
            upload_cap: usize::MAX,
            wait_for_loads: true,
            ..settings()
        },
        &kinds,
    );
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    assert_eq!(loaded(&streamer).len(), 1, "one cell fits");
    // every arrived cell acquired kind 0; all but the loaded one gave it back
    assert_eq!(streamer.prop_assets().count(0).map(|(n, _)| n), Some(1));
    // a ground that cannot be inserted: the cell fails and gives its kind back
    let (a, b) = (CellCoord::new(0, 0), CellCoord::new(-1, 0));
    let (mut streamer, mut ground, mut registry) =
        streamer_with_props(settings(), &[(a, vec![1]), (b, vec![1])]);
    streamer.loader_mut().misplaced.insert(a);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    streamer.loader_mut().deliver(a);
    streamer.loader_mut().deliver(b);
    // both acquired kind 1 on arrival (one load); the nearer, `a`, is placed in the same
    // frame, fails, and gives it back
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    assert_eq!(streamer.loader_mut().props_submitted, [1]);
    assert!(streamer.failed().any(|(cell, _)| cell == a));
    assert_eq!(streamer.prop_assets().count(1).map(|(n, _)| n), Some(1));
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    assert!(loaded(&streamer).contains(&b));
    assert_eq!(streamer.prop_assets().count(1).map(|(n, _)| n), Some(1));
}

/// `[check: far props tests]` (milestone 10): a kind held for the far props stays loaded and
/// registered when the last cell using it unloads; a kind not held is freed (above).
#[test]
fn a_held_kind_outlives_the_cells_using_it() {
    let a = CellCoord::new(0, 0);
    let (mut streamer, mut ground, mut registry) = streamer_with_props(settings(), &[(a, vec![1])]);
    streamer.hold_prop_kind(1);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    assert_eq!(
        streamer.loader_mut().props_submitted,
        [1],
        "loaded at once, no cell needed"
    );
    streamer.loader_mut().deliver(a);
    streamer.loader_mut().deliver_prop(1);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    assert_eq!(streamer.prop_assets().count(1).map(|(n, _)| n), Some(2));
    let mesh = streamer.prop_kind(1).expect("ready").0.mesh;
    // the ring leaves the cell behind: its count goes, the hold stays
    frame(
        &mut streamer,
        Vec2::new(-30.0, -30.0),
        &mut ground,
        &mut registry,
    );
    assert!(!loaded(&streamer).contains(&a));
    assert_eq!(streamer.prop_assets().count(1).map(|(n, _)| n), Some(1));
    assert_eq!(
        streamer.prop_kind(1).map(|(drawn, _)| drawn.mesh),
        Some(mesh)
    );
    assert!(registry.mesh_bounds(mesh).is_some(), "still registered");
    assert_eq!(
        streamer.loader_mut().props_submitted,
        [1],
        "never loaded again"
    );
}

/// The trees of the near and far test: two per cell; every third cell also has a rock,
/// which leaves its box unknown until the rock's kind is ready.
fn trees_and_rocks(cell: CellCoord) -> Vec<u16> {
    if (cell.x + cell.z).rem_euclid(3) == 0 {
        vec![1, 0, 1]
    } else {
        vec![1, 1]
    }
}

/// Every tree a frame draws, near or far, by its place (in sixteenths of a meter), with
/// how much of it: from the near path's copies of `mesh` (each covering its fade's share of a
/// pixel), and from the far props' records (`records`, the copies) and the instances written
/// (the props handed over), as meshes (whole) or impostors (milestone 11: the complement of
/// the cross-fade's share written in the record, whole without one).
fn trees_drawn(
    meshes: &crate::scene::batch::MeshBatchBuilder,
    far: &crate::render::FarFrame<'_>,
    records: &[crate::render::FarPropInstance],
    mesh: crate::render::MeshId,
) -> std::collections::BTreeMap<[i32; 2], f32> {
    let key = |x: f32, z: f32| [(x * 16.0).round() as i32, (z * 16.0).round() as i32];
    let mut drawn = std::collections::BTreeMap::new();
    let batch = meshes.batch();
    for draw in batch.draws.iter().filter(|draw| draw.mesh == mesh) {
        for placement in
            &batch.placements[draw.instances.start as usize..draw.instances.end as usize]
        {
            let at = placement.model.w_axis;
            *drawn.entry(key(at.x, at.z)).or_insert(0.0) += placement.fade;
        }
    }
    // the frame's instance buffer, as the GPU fills it
    let mut instances = vec![None; far.instance_count as usize];
    for copy in far.copies {
        for (offset, record) in records[copy.source.start as usize..copy.source.end as usize]
            .iter()
            .enumerate()
        {
            instances[copy.destination as usize + offset] = Some(*record);
        }
    }
    for write in far.writes {
        for (offset, instance) in far.written
            [write.instances.start as usize..write.instances.end as usize]
            .iter()
            .enumerate()
        {
            instances[write.destination as usize + offset] = Some(*instance);
        }
    }
    let meshes = far.draws.iter().filter(|draw| draw.mesh == mesh);
    for (draw, impostor) in meshes.map(|draw| (draw.instances.clone(), false)).chain(
        far.impostors
            .iter()
            .map(|draw| (draw.instances.clone(), true)),
    ) {
        for instance in &instances[draw.start as usize..draw.end as usize] {
            let instance = instance.expect("every instance filled");
            let x = instance.corner[0] + instance.position[0];
            let z = instance.corner[1] + instance.position[2];
            let share = if impostor && instance.has_fade() {
                1.0 - instance.fade
            } else {
                1.0
            };
            *drawn.entry(key(x, z)).or_insert(0.0) += share;
        }
    }
    drawn
}

/// `[check: far props tests]` (milestone 10, D10 (2)): stepping the streamer through cells
/// requested, arriving one per frame, their kinds becoming ready (a rock's late, leaving
/// some cells' boxes unknown) and the ring leaving, with the session's selection of near and
/// far props every frame: once the tree's kind is ready, every tree of the region (all within
/// its far distance) is drawn exactly once, by its cell's copies (near enough) or by the far
/// props (its cell not loaded, its box unknown, or the tree handed over beyond 6 m); before,
/// none is. Changed by design (milestone 11, `[check: prop selection tests]`): the tree has an
/// impostor from 4 m, so a tree in the cross-fade's band (3.6 to 4 m) is drawn twice, its mesh
/// covering a share `f` of each pixel and its impostor (a record the near path hands over
/// with `f`) the complement: "once" is the shares adding up to 1.
#[test]
fn near_and_far_props_draw_every_tree_exactly_once() {
    use crate::app::far_props::{PropSelection, region_index};
    use crate::render::{FarPropInstance, Registrar};
    use crate::scene::batch::MeshBatchBuilder;
    use crate::scene::far_props::{FarKind, FarKindCell};
    use crate::scene::lod::Frustum;
    use crate::scene::props::PropView;

    let cells: Vec<CellCoord> = (GRID.extent.min.z..GRID.extent.min.z + 16)
        .flat_map(|z| {
            (GRID.extent.min.x..GRID.extent.min.x + 16).map(move |x| CellCoord::new(x, z))
        })
        .collect();
    let (streamer, mut ground, mut registry) = streamer(settings());
    let mut streamer = streamer.with_prop_kinds(vec![
        PropKind {
            name: "rock".to_owned(),
            draw_distance: 100.0,
            far_distance: None,
            impostor_distance: None,
        },
        PropKind {
            name: "tree".to_owned(),
            draw_distance: 6.0,
            far_distance: Some(1000.0),
            impostor_distance: Some(4.0),
        },
    ]);
    streamer.loader_mut().kind_impostors.insert(1);
    streamer.loader_mut().cell_kinds = cells
        .iter()
        .map(|&cell| (cell, trees_and_rocks(cell)))
        .collect();
    // the region's far props: each cell's trees, where the loader puts them
    let mut records = Vec::new();
    let mut far_cells = vec![FarKindCell::of(&[], 0); cells.len()];
    let mut expected = std::collections::BTreeMap::new();
    for &cell in &cells {
        let corner = GRID.corner(cell);
        let these: Vec<FarPropInstance> = trees_and_rocks(cell)
            .iter()
            .enumerate()
            .filter(|&(_, &kind)| kind == 1)
            .map(|(index, _)| {
                FarPropInstance::new(corner, [index as f32 * 0.5, 0.0, 1.0], 0.0, 1.0)
            })
            .collect();
        for tree in &these {
            let at = [
                tree.corner[0] + tree.position[0],
                tree.corner[1] + tree.position[2],
            ];
            expected.insert(
                [(at[0] * 16.0).round() as i32, (at[1] * 16.0).round() as i32],
                1.0_f32,
            );
        }
        far_cells[region_index(&GRID, cell).expect("in the region")] =
            FarKindCell::of(&these, records.len() as u32);
        records.extend(these);
    }
    let far_kinds = vec![FarKind {
        kind: 1,
        records: registry.add_far_records(&records),
        cells: far_cells,
    }];
    streamer.hold_prop_kind(1);

    let mut selection = PropSelection::default();
    let mut meshes = MeshBatchBuilder::default();
    let frustum = Frustum::everything();
    // frames checked; and whether any drew trees near, handed over, from the far records and
    // cross-fading
    let (mut checked, mut near, mut handed, mut far) = (0, false, false, false);
    let mut crossed = false;
    let mut check = |streamer: &Streamer<ManualLoader>, center: Vec2, when: &str| {
        let view = PropView {
            frustum: &frustum,
            eye: Vec3::new(center.x, 1.0, center.y),
            pixels_per_meter: 600.0,
        };
        meshes.clear();
        selection.select(streamer, &far_kinds, &view, false, &mut meshes, &[]);
        meshes.finish();
        let Some((drawn, _)) = streamer.prop_kind(1) else {
            let far = selection.far_frame();
            assert!(
                far.draws.is_empty() && far.impostors.is_empty(),
                "{when}: far trees before the kind is ready"
            );
            return;
        };
        let frame = selection.far_frame();
        let found = trees_drawn(&meshes, &frame, &records, drawn.mesh);
        near |= meshes
            .batch()
            .draws
            .iter()
            .any(|draw| draw.mesh == drawn.mesh);
        handed |= !frame.written.is_empty();
        far |= !frame.copies.is_empty();
        crossed |= frame
            .written
            .iter()
            .any(|record| record.fade > 0.0 && record.fade < 1.0);
        let wrong: Vec<_> = expected
            .keys()
            .chain(found.keys())
            .filter(|&at| {
                (found.get(at).copied().unwrap_or(0.0) - expected.get(at).copied().unwrap_or(0.0))
                    .abs()
                    > 1e-5
            })
            .map(|at| (at, found.get(at).copied().unwrap_or(0.0)))
            .collect();
        assert!(wrong.is_empty(), "{when}: trees drawn not once: {wrong:?}");
        checked += 1;
    };
    let mut step = |streamer: &mut Streamer<ManualLoader>,
                    center: Vec2,
                    ground: &mut LoadedCells,
                    registry: &mut Registry,
                    when: &str| {
        frame(streamer, center, ground, registry);
        check(streamer, center, when);
    };
    step(
        &mut streamer,
        CENTER,
        &mut ground,
        &mut registry,
        "requested",
    );
    streamer.loader_mut().deliver_prop(1);
    step(
        &mut streamer,
        CENTER,
        &mut ground,
        &mut registry,
        "the tree ready",
    );
    // the cells arrive, placed one per frame; some wait for the rock
    let pending = streamer.loader_mut().pending.clone();
    assert!(pending.len() > 4, "{} cells requested", pending.len());
    for cell in pending {
        streamer.loader_mut().deliver(cell);
        step(
            &mut streamer,
            CENTER,
            &mut ground,
            &mut registry,
            "arriving",
        );
    }
    for _ in 0..4 {
        step(&mut streamer, CENTER, &mut ground, &mut registry, "placing");
    }
    assert!(
        streamer.cell_props().any(|cell| cell.bounds.is_none()),
        "some cells wait for the rock"
    );
    streamer.loader_mut().deliver_prop(0);
    for _ in 0..3 {
        step(
            &mut streamer,
            CENTER,
            &mut ground,
            &mut registry,
            "the rock ready",
        );
    }
    assert!(streamer.cell_props().all(|cell| cell.bounds.is_some()));
    // the ring moves away: the old cells unload, the new ones load
    let away = Vec2::new(-20.0, -18.0);
    step(&mut streamer, away, &mut ground, &mut registry, "moving");
    let pending = streamer.loader_mut().pending.clone();
    for cell in pending {
        streamer.loader_mut().deliver(cell);
        step(
            &mut streamer,
            away,
            &mut ground,
            &mut registry,
            "arriving away",
        );
    }
    for _ in 0..4 {
        step(
            &mut streamer,
            away,
            &mut ground,
            &mut registry,
            "settled away",
        );
    }
    drop(step);
    assert!(checked >= 10, "only {checked} frames checked");
    assert!(
        near && handed && far && crossed,
        "near {near}, handed over {handed}, far {far}, cross-fading {crossed}"
    );
}

/// `[check: asset handle tests]` (milestone 10): a kind whose cells all leave while it waits
/// for its textures releases its materials and their textures: the one already registered
/// is freed in the prepare phase, the one still loading is thrown away when it arrives,
/// never registered; and the kind itself is never registered.
#[test]
fn a_kind_left_waiting_for_its_textures_releases_them() {
    let a = CellCoord::new(0, 0);
    let (mut streamer, mut ground, mut registry) = streamer_with_props(settings(), &[(a, vec![1])]);
    textured_kinds(&mut streamer);
    let textures_before = registry.memory().textures;
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    streamer.loader_mut().deliver(a);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    streamer.loader_mut().deliver_prop(1);
    frame(&mut streamer, CENTER, &mut ground, &mut registry);
    // the bark arrives and is registered; the tree still waits for its leaves
    streamer.loader_mut().deliver_texture("textures/bark.png");
    for _ in 0..3 {
        frame(&mut streamer, CENTER, &mut ground, &mut registry);
    }
    assert!(streamer.prop_kind(1).is_none(), "waiting for the leaves");
    let Some((1, Some(bark))) = streamer.prop_assets().texture("textures/bark.png") else {
        panic!("the bark is registered");
    };
    assert_eq!(registry.memory().meshes, 0, "the kind is not registered");
    // the cell leaves: the kind, its materials and their textures are released
    let far = Vec2::new(-30.0, -30.0);
    frame(&mut streamer, far, &mut ground, &mut registry);
    assert!(streamer.prop_kind(1).is_none());
    assert_eq!(
        streamer
            .prop_assets()
            .material_count("props/tree/bark.material"),
        None
    );
    assert_eq!(streamer.prop_assets().texture("textures/bark.png"), None);
    assert!(!registry.has_texture(bark), "freed in the prepare");
    // the leaves arrive with nobody wanting them: thrown away
    streamer.loader_mut().deliver_texture("textures/leaves.png");
    for _ in 0..3 {
        frame(&mut streamer, far, &mut ground, &mut registry);
    }
    assert_eq!(streamer.prop_assets().texture("textures/leaves.png"), None);
    assert_eq!(
        registry.memory().textures,
        textures_before,
        "never registered"
    );
    assert_eq!(registry.memory().meshes, 0);
    assert!(streamer.prop_assets().failed_textures().is_empty());
}
