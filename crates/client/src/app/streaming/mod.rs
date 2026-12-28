//! Streaming the region's cells (milestone 7): which cells are in memory follows the
//! character, loaded on threads and handed to the renderer a few per frame, never making
//! a frame wait for the disk (docs/CONVENTIONS.md, section 9).
//!
//! Every frame, in the **update** phase, [`Streamer::update`] changes which cells are in
//! the world (the ground); then, in the **prepare** phase, [`Streamer::prepare`] uploads
//! and frees their GPU data (docs/CONVENTIONS.md, section 7.1, rule 3: nothing updates the
//! world from inside rendering). The update:
//! 1. asks the **ring** (`rol_world::Ring`, D5) what to load and unload around the center,
//!    and unloads what it drops: a loaded cell leaves the ground and the renderer, a cell
//!    still loading is **discarded** when it arrives;
//! 2. sends each wanted cell to the **loader** (a pool of threads reading its file,
//!    decoding it and building its textures and its min/max pyramid), never twice;
//! 3. collects the cells that finished **without waiting** (`try_recv`); a cell that failed
//!    to load, or whose thread panicked, is logged with an error naming its file and has
//!    **no ground** (D14): treated as not loaded, and drawn from the horizon map like any
//!    cell not loaded (milestone 8, D15 (a): the horizon map is real data, not invented
//!    ground);
//! 4. places the finished cells in the ground **by priority** (distance to the center,
//!    then coordinates; never in the order they arrived, which depends on the threads) at
//!    most the **upload cap** per frame, under the **memory budget** (D6): when the next
//!    cell would go over it, farther cells are unloaded first, farthest first; if the ring
//!    itself does not fit, its farthest cells are not loaded and a warning is logged once.
//!
//! The prepare registers the cells placed this frame with the renderer and frees the GPU
//! data of the cells unloaded, so a cell is drawn from the frame its ground appears.
//!
//! A cell's products are kept apart (expert review on D5): its **ground** (the heightmap
//! the queries answer from), its **drawn data** (what the renderer uploads) and its
//! **bounds** (the min/max pyramid the terrain's level of detail selects with). One ring
//! serves them all (milestone 8: the horizon map draws everything beyond it).
//!
//! **Props** (milestone 9): a cell's props section is decoded on the loader thread with the
//! rest of the cell. When the cell arrives it acquires its prop kinds' assets
//! (`assets::PropAssets`: counted, loaded once on the same loader threads as jobs of their
//! own, registered by priority under a cap per frame), and releases them when it is
//! unloaded or thrown away. A cell is placed when its terrain arrives; its props are drawn
//! once their kinds are ready (D10 (i)), a frame or more later only for a kind not loaded
//! before. Its props' box (around all of them, for culling) is computed then, from the kinds'
//! bounds, never written in the cell.
//!
//! Before the first frame the whole ring around the spawn is loaded on the same path,
//! waiting and with no cap ([`Streamer::load_ring_now`]). In the verification mode (D10)
//! each frame waits for every load in flight, then registers under the same cap, so a
//! capture is the same image every run; the window never waits.

mod assets;
mod pool;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use glam::{Vec2, Vec3};
use rol_world::{
    CellCoord, Heightmap, LoadedCells, Prop, PropKind, RangePyramid, RegionGrid, RegionManifest,
    Ring, priority,
};

pub use assets::{PROP_UPLOAD_CAP, PropAssetId, PropAssets, PropAssetsReport};
pub use pool::{Finished, Polled, Pool};

use super::cooked::read_cell;
use super::props::{
    AssetSource, PropKindProducts, PropLoadError, TextureLoadError, load_prop_kind,
    load_prop_texture,
};
use crate::render::terrain::{LAYER_COUNT, TerrainSourceData};
use crate::render::{Bounds, Registrar, TerrainCellId, TerrainLayersId, TextureData};
use crate::scene::CellShown;
use crate::scene::props::{PropKindDrawn, PropReach, prop_world_bounds};
use crate::scene::terrain::{cell_pyramid, cell_source};

/// The rings of D5: load within 500 m of the character, unload beyond 600 m.
pub const RING: Ring = Ring {
    load_radius: 500.0,
    unload_radius: 600.0,
};
/// The terrain cells' GPU memory budget (D6 (a)): 64 MiB of logical bytes uploaded.
pub const BUDGET: u64 = 64 << 20;
/// Cells registered with the renderer per frame at most (D7 (i)): one cell, about 0.76 MiB
/// uploaded since milestone 8. A constant the pull request measures.
pub const UPLOAD_CAP: usize = 1;
/// Loader threads.
pub const LOADER_THREADS: usize = 2;

/// What a cell becomes once loaded: its ground, its drawn data and its bounds, kept apart.
#[derive(Debug, Clone, PartialEq)]
pub struct CellProducts {
    /// Its heights, for the ground queries.
    pub ground: Heightmap,
    /// What the renderer uploads.
    pub drawn: TerrainSourceData,
    /// Its min/max pyramid, for the terrain's level of detail.
    pub bounds: RangePyramid,
    /// Its props (milestone 9), positions relative to its corner.
    pub props: Vec<Prop>,
}

/// The distinct kinds of some props, sorted.
fn distinct_kinds(props: &[Prop]) -> Vec<u16> {
    let mut kinds: Vec<u16> = props.iter().map(|prop| prop.kind).collect();
    kinds.sort_unstable();
    kinds.dedup();
    kinds
}

/// A loaded cell's props (milestone 9): where they are, the kinds they use (each acquired
/// once), and the box around all of them in world space, once every kind is ready.
#[derive(Debug, Clone, PartialEq)]
pub struct CellProps {
    /// The cell's corner, in world space (x, z): the props' positions are relative to it.
    pub corner: Vec2,
    pub placements: Vec<Prop>,
    /// The distinct kinds of `placements`, sorted.
    pub kinds: Vec<u16>,
    /// What the cell acquired for them, given back when it leaves.
    pub assets: Vec<PropAssetId>,
    pub bounds: Option<Bounds>,
}

impl CellProps {
    fn new(corner: Vec2, placements: Vec<Prop>, assets: Vec<PropAssetId>) -> Self {
        Self {
            corner,
            kinds: distinct_kinds(&placements),
            placements,
            assets,
            bounds: None,
        }
    }

    /// The box around every prop whose kind is ready, once none of its kinds is still
    /// loading (`resolved`: `None` while loading, `Some(None)` for a kind that failed, whose
    /// props are left out).
    fn compute_bounds(&self, resolved: impl Fn(u16) -> Option<Option<Bounds>>) -> Option<Bounds> {
        let kinds: Vec<Option<Bounds>> = self
            .kinds
            .iter()
            .map(|&kind| resolved(kind))
            .collect::<Option<_>>()?;
        let mut bounds = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for prop in &self.placements {
            let index = self
                .kinds
                .binary_search(&prop.kind)
                .expect("its kinds are listed");
            if let Some(kind) = kinds[index] {
                let (low, high) = prop_world_bounds(kind, prop, self.corner);
                bounds = (bounds.0.min(low), bounds.1.max(high));
            }
        }
        Some(bounds)
    }
}

/// A cell that could not be loaded, naming its file and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellLoadError {
    pub cell: CellCoord,
    /// The file (or whatever the source reads the cell from).
    pub file: String,
    pub reason: String,
}

impl fmt::Display for CellLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "cannot load cell {} ({}): {}",
            self.cell, self.file, self.reason
        )
    }
}

/// Where cells come from: the cooked files today, packages later (milestone 25). The
/// streamer only knows this seam. `Send + Sync`: the loader threads share it.
pub trait CellSource: Send + Sync + 'static {
    /// Reads, decodes and prepares a cell (on a loader thread).
    fn load(&self, cell: CellCoord) -> Result<CellProducts, CellLoadError>;
    /// What the cell is read from, for errors (a panic's).
    fn file(&self, cell: CellCoord) -> String;
}

/// The cooked region's files (`super::cooked`).
pub struct CookedCells {
    pub root: PathBuf,
    pub region: String,
    pub manifest: RegionManifest,
    /// Meters per repeat of each layer's texture (the scene's description).
    pub repeat_lengths: [f32; LAYER_COUNT],
}

impl CellSource for CookedCells {
    fn load(&self, cell: CellCoord) -> Result<CellProducts, CellLoadError> {
        let error = |reason: String| CellLoadError {
            cell,
            file: self.file(cell),
            reason,
        };
        let mut read =
            read_cell(&self.root, &self.region, &self.manifest, cell).map_err(|error| {
                CellLoadError {
                    cell,
                    file: error
                        .path
                        .as_ref()
                        .map_or_else(|| error.key.clone(), |path| path.display().to_string()),
                    reason: error.reason,
                }
            })?;
        let corner = self.manifest.grid().corner(cell);
        let ground = read
            .heightmap(self.manifest.spacing, corner)
            .map_err(|reason| error(reason.to_string()))?;
        let splat = read
            .take_splat()
            .ok_or_else(|| error("the cell has no splat map to draw it with".to_owned()))?;
        let props = read.take_props().unwrap_or_default();
        let drawn = cell_source(
            &read.bordered_heights(),
            &ground,
            splat,
            self.repeat_lengths,
        )
        .map_err(|reason| error(reason.to_string()))?;
        Ok(CellProducts {
            drawn,
            bounds: cell_pyramid(&ground),
            ground,
            props,
        })
    }

    fn file(&self, cell: CellCoord) -> String {
        let key = super::cooked::cell_key(&self.region, cell.x, cell.z);
        super::assets::resolve(&self.root, &key).map_or(key, |path| path.display().to_string())
    }
}

/// What a loader gives back for a cell.
pub type CellResult = Result<CellProducts, CellLoadError>;
/// What a loader gives back for a prop kind (milestone 9).
pub type PropResult = Result<PropKindProducts, PropLoadError>;
/// What a loader gives back for a texture of a prop's material (milestone 10).
pub type TextureResult = Result<TextureData, TextureLoadError>;

/// Loads cells (and, from milestone 9, prop kinds) somewhere else than the frame: the
/// threaded pool in the game, a hand-driven one in the tests, so the streaming logic is
/// tested without threads. The prop kinds' methods do nothing by default: a loader of
/// cells without props never gets a prop job.
pub trait Loader {
    fn submit(&mut self, cell: CellCoord);
    /// A finished cell, without waiting.
    fn poll(&mut self) -> Polled<Finished<CellCoord, CellResult>>;
    /// The next finished cell, waiting; `None` when nothing is in flight or the loader is
    /// gone.
    fn wait(&mut self) -> Option<Finished<CellCoord, CellResult>>;
    fn in_flight(&self) -> usize;
    /// What the cell is read from, for errors.
    fn file(&self, cell: CellCoord) -> String;
    /// Loads prop kind `kind` (an index into the region's prop table).
    fn submit_prop(&mut self, _kind: u16) {}
    /// A finished prop kind, without waiting.
    fn poll_prop(&mut self) -> Polled<Finished<u16, PropResult>> {
        Polled::Pending
    }
    /// The next finished prop kind, waiting; `None` when none is in flight.
    fn wait_prop(&mut self) -> Option<Finished<u16, PropResult>> {
        None
    }
    fn props_in_flight(&self) -> usize {
        0
    }
    /// What prop kind `kind` is read from, for errors.
    fn prop_file(&self, kind: u16) -> String {
        format!("prop kind {kind}")
    }
    /// Loads the texture its source key `key` names (milestone 10: a prop material's).
    fn submit_texture(&mut self, _key: &str) {}
    /// A finished texture, without waiting.
    fn poll_texture(&mut self) -> Polled<Finished<String, TextureResult>> {
        Polled::Pending
    }
    /// The next finished texture, waiting; `None` when none is in flight.
    fn wait_texture(&mut self) -> Option<Finished<String, TextureResult>> {
        None
    }
    fn textures_in_flight(&self) -> usize {
        0
    }
    /// What texture `key` is read from, for errors.
    fn texture_file(&self, key: &str) -> String {
        key.to_owned()
    }
}

/// A job of the loader threads: a cell, a prop kind's mesh and materials, or a texture.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Job {
    Cell(CellCoord),
    Prop(u16),
    Texture(String),
}

/// What a job gives back.
enum Output {
    Cell(CellResult),
    Prop(PropResult),
    Texture(TextureResult),
}

/// The game's loader: a [`Pool`] of threads loading cells from a [`CellSource`] and prop
/// kinds from an [`AssetSource`], as jobs of their own on the same threads (milestone 9).
/// Results of one kind that arrive while the other is asked for wait in their own queue.
pub struct ThreadedLoader {
    pool: Pool<Job, Output>,
    source: Arc<dyn CellSource>,
    assets: Arc<dyn AssetSource>,
    /// The region's prop kinds' names, by index.
    kinds: Arc<Vec<String>>,
    cells: std::collections::VecDeque<Finished<CellCoord, CellResult>>,
    props: std::collections::VecDeque<Finished<u16, PropResult>>,
    textures: std::collections::VecDeque<Finished<String, TextureResult>>,
    cells_in_flight: usize,
    props_in_flight: usize,
    textures_in_flight: usize,
    lost: bool,
}

impl ThreadedLoader {
    /// A loader of cells only (no prop kinds).
    #[cfg(test)]
    pub fn new(source: Arc<dyn CellSource>, threads: usize) -> Self {
        /// No assets: never read, since no prop kind is ever submitted.
        struct NoAssets;
        impl AssetSource for NoAssets {
            fn read(&self, key: &str) -> Result<Vec<u8>, String> {
                Err(format!("no assets to read {key} from"))
            }
            fn file(&self, key: &str) -> String {
                key.to_owned()
            }
        }
        Self::with_props(source, Arc::new(NoAssets), Vec::new(), threads)
    }

    /// A loader of cells and of the prop kinds `kinds` names (the region's prop table).
    pub fn with_props(
        source: Arc<dyn CellSource>,
        assets: Arc<dyn AssetSource>,
        kinds: Vec<String>,
        threads: usize,
    ) -> Self {
        let kinds = Arc::new(kinds);
        let (cell_worker, asset_worker, names) =
            (Arc::clone(&source), Arc::clone(&assets), Arc::clone(&kinds));
        let work = move |job: &Job| match job {
            Job::Cell(cell) => Output::Cell(cell_worker.load(*cell)),
            Job::Prop(kind) => {
                let name = names.get(usize::from(*kind)).map_or("", String::as_str);
                Output::Prop(load_prop_kind(asset_worker.as_ref(), name))
            }
            Job::Texture(key) => Output::Texture(load_prop_texture(asset_worker.as_ref(), key)),
        };
        Self {
            pool: Pool::new("loader", threads, work),
            source,
            assets,
            kinds,
            cells: Default::default(),
            props: Default::default(),
            textures: Default::default(),
            cells_in_flight: 0,
            props_in_flight: 0,
            textures_in_flight: 0,
            lost: false,
        }
    }

    /// Puts a finished job in its queue.
    fn route(&mut self, finished: Finished<Job, Output>) {
        let Finished { job, output } = finished;
        match job {
            Job::Cell(cell) => self.cells.push_back(Finished {
                job: cell,
                output: output.map(|output| match output {
                    Output::Cell(result) => result,
                    _ => unreachable!("a cell job gives a cell"),
                }),
            }),
            Job::Prop(kind) => self.props.push_back(Finished {
                job: kind,
                output: output.map(|output| match output {
                    Output::Prop(result) => result,
                    _ => unreachable!("a prop job gives a prop kind"),
                }),
            }),
            Job::Texture(key) => self.textures.push_back(Finished {
                job: key,
                output: output.map(|output| match output {
                    Output::Texture(result) => result,
                    _ => unreachable!("a texture job gives a texture"),
                }),
            }),
        }
    }

    /// Moves every finished job to its queue, without waiting; false if the threads are gone.
    fn drain(&mut self) -> bool {
        loop {
            match self.pool.poll() {
                Polled::Ready(finished) => self.route(finished),
                Polled::Pending => return true,
                Polled::Lost => {
                    self.lost = true;
                    return false;
                }
            }
        }
    }

    /// Waits for finished jobs until `ready` says a queue has what is wanted; false if the
    /// threads are gone.
    fn wait_until(&mut self, ready: impl Fn(&Self) -> bool) -> bool {
        while !ready(self) {
            match self.pool.wait() {
                Some(finished) => self.route(finished),
                None => {
                    self.lost = true;
                    return false;
                }
            }
        }
        true
    }
}

impl Loader for ThreadedLoader {
    fn submit(&mut self, cell: CellCoord) {
        self.pool.submit(Job::Cell(cell));
        self.cells_in_flight += 1;
    }

    fn poll(&mut self) -> Polled<Finished<CellCoord, CellResult>> {
        if self.cells.is_empty() && !self.lost {
            self.drain();
        }
        match self.cells.pop_front() {
            Some(finished) => {
                self.cells_in_flight -= 1;
                Polled::Ready(finished)
            }
            None if self.lost => {
                self.cells_in_flight = 0;
                Polled::Lost
            }
            None => Polled::Pending,
        }
    }

    fn wait(&mut self) -> Option<Finished<CellCoord, CellResult>> {
        if self.cells_in_flight == 0 {
            return None;
        }
        if !self.lost {
            self.wait_until(|loader| !loader.cells.is_empty());
        }
        let finished = self.cells.pop_front();
        match &finished {
            Some(_) => self.cells_in_flight -= 1,
            None => self.cells_in_flight = 0,
        }
        finished
    }

    fn in_flight(&self) -> usize {
        self.cells_in_flight
    }

    fn file(&self, cell: CellCoord) -> String {
        self.source.file(cell)
    }

    fn submit_prop(&mut self, kind: u16) {
        self.pool.submit(Job::Prop(kind));
        self.props_in_flight += 1;
    }

    fn poll_prop(&mut self) -> Polled<Finished<u16, PropResult>> {
        if self.props.is_empty() && !self.lost {
            self.drain();
        }
        match self.props.pop_front() {
            Some(finished) => {
                self.props_in_flight -= 1;
                Polled::Ready(finished)
            }
            None if self.lost => {
                self.props_in_flight = 0;
                Polled::Lost
            }
            None => Polled::Pending,
        }
    }

    fn wait_prop(&mut self) -> Option<Finished<u16, PropResult>> {
        if self.props_in_flight == 0 {
            return None;
        }
        if !self.lost {
            self.wait_until(|loader| !loader.props.is_empty());
        }
        let finished = self.props.pop_front();
        match &finished {
            Some(_) => self.props_in_flight -= 1,
            None => self.props_in_flight = 0,
        }
        finished
    }

    fn props_in_flight(&self) -> usize {
        self.props_in_flight
    }

    fn prop_file(&self, kind: u16) -> String {
        let name = self.kinds.get(usize::from(kind)).map_or("", String::as_str);
        self.assets.file(&rol_cooked::keys::prop_mesh_key(name))
    }

    fn submit_texture(&mut self, key: &str) {
        self.pool.submit(Job::Texture(key.to_owned()));
        self.textures_in_flight += 1;
    }

    fn poll_texture(&mut self) -> Polled<Finished<String, TextureResult>> {
        if self.textures.is_empty() && !self.lost {
            self.drain();
        }
        match self.textures.pop_front() {
            Some(finished) => {
                self.textures_in_flight -= 1;
                Polled::Ready(finished)
            }
            None if self.lost => {
                self.textures_in_flight = 0;
                Polled::Lost
            }
            None => Polled::Pending,
        }
    }

    fn wait_texture(&mut self) -> Option<Finished<String, TextureResult>> {
        if self.textures_in_flight == 0 {
            return None;
        }
        if !self.lost {
            self.wait_until(|loader| !loader.textures.is_empty());
        }
        let finished = self.textures.pop_front();
        match &finished {
            Some(_) => self.textures_in_flight -= 1,
            None => self.textures_in_flight = 0,
        }
        finished
    }

    fn textures_in_flight(&self) -> usize {
        self.textures_in_flight
    }

    fn texture_file(&self, key: &str) -> String {
        self.assets.file(&rol_cooked::keys::cooked_texture_key(key))
    }
}

/// Where a cell is in its life.
#[derive(Debug)]
enum CellState {
    /// Sent to the loader.
    Loading,
    /// Sent to the loader, then dropped by the ring: thrown away when it arrives.
    Discarded,
    /// Arrived, waiting for its turn to be placed, with the props' assets it acquired.
    Ready(Box<CellProducts>, Vec<PropAssetId>),
    /// In the ground since this frame's update; its drawn data waits for the prepare phase.
    Placed {
        drawn: Box<TerrainSourceData>,
        bytes: u64,
        bounds: RangePyramid,
        props: CellProps,
    },
    Loaded {
        id: TerrainCellId,
        bytes: u64,
        bounds: RangePyramid,
        props: CellProps,
    },
    /// Could not be loaded: no ground. Not asked for again until it leaves the ring. The
    /// error is logged when the cell fails and kept here for the tests to check.
    Failed(#[cfg_attr(not(test), allow(dead_code))] CellLoadError),
    /// Did not fit the budget: asked for again once a cell is unloaded.
    OverBudget,
}

/// How the streamer behaves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreamingSettings {
    pub ring: Ring,
    /// GPU bytes the loaded cells may take.
    pub budget: u64,
    /// Cells registered per frame at most.
    pub upload_cap: usize,
    /// The verification mode (D10): each frame waits for every load in flight.
    pub wait_for_loads: bool,
}

impl Default for StreamingSettings {
    fn default() -> Self {
        Self {
            ring: RING,
            budget: BUDGET,
            upload_cap: UPLOAD_CAP,
            wait_for_loads: false,
        }
    }
}

/// What the overlay shows of the streaming.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StreamingReport {
    pub loaded: usize,
    /// Sent to the loader or arrived, not registered yet.
    pub loading: usize,
    /// The loaded cells' GPU bytes.
    pub cell_bytes: u64,
    pub budget: u64,
    /// The prop kinds' assets (milestone 9).
    pub props: PropAssetsReport,
}

/// Streams the cells of one region (see the module's documentation).
pub struct Streamer<L: Loader> {
    loader: L,
    grid: RegionGrid,
    settings: StreamingSettings,
    layers: TerrainLayersId,
    cells: BTreeMap<CellCoord, CellState>,
    /// The GPU bytes of the cells placed or loaded: what the renderer holds after the next
    /// prepare.
    memory: u64,
    /// Cells unloaded by the update whose GPU data the next prepare frees.
    removals: Vec<TerrainCellId>,
    warned_budget: bool,
    /// The prop kinds' assets the cells use (milestone 9).
    props: PropAssets,
}

impl<L: Loader> Streamer<L> {
    /// Streams `grid`'s cells through `loader`, registering them drawn with `layers`
    /// (registered before).
    pub fn new(
        loader: L,
        grid: RegionGrid,
        settings: StreamingSettings,
        layers: TerrainLayersId,
    ) -> Self {
        Self {
            loader,
            grid,
            settings,
            layers,
            cells: BTreeMap::new(),
            memory: 0,
            removals: Vec::new(),
            warned_budget: false,
            props: PropAssets::new(Vec::new(), PROP_UPLOAD_CAP),
        }
    }

    /// The region's prop table (milestone 9): a cell's props name kinds by index into it.
    pub fn with_prop_kinds(mut self, kinds: Vec<PropKind>) -> Self {
        self.props = PropAssets::new(kinds, PROP_UPLOAD_CAP);
        self
    }

    pub fn set_wait_for_loads(&mut self, wait: bool) {
        self.settings.wait_for_loads = wait;
    }

    /// Before the first frame: loads and registers the whole ring around `center`,
    /// waiting for it and with no upload cap.
    pub fn load_ring_now(
        &mut self,
        center: Vec2,
        ground: &mut LoadedCells,
        registrar: &mut impl Registrar,
    ) {
        self.step(center, ground, true, usize::MAX);
        self.prepare_capped(registrar, false);
    }

    /// The update phase of a frame of streaming around `center`: the ground's cells change
    /// (see the module's documentation).
    pub fn update(&mut self, center: Vec2, ground: &mut LoadedCells) {
        let (wait, cap) = (self.settings.wait_for_loads, self.settings.upload_cap);
        self.step(center, ground, wait, cap);
    }

    /// The prepare phase: frees the GPU data of the cells the update unloaded and registers
    /// the cells it placed.
    pub fn prepare(&mut self, registrar: &mut impl Registrar) {
        self.prepare_capped(registrar, true);
    }

    /// The prepare phase, with the prop kinds' upload cap (`capped`) or without it (before
    /// the first frame).
    fn prepare_capped(&mut self, registrar: &mut impl Registrar, capped: bool) {
        profiling::scope!("upload cells");
        for id in self.removals.drain(..) {
            let removed = registrar.remove_terrain_cell(id);
            debug_assert!(removed, "{id:?} was registered");
        }
        self.props.prepare(registrar, !capped);
        let placed: Vec<CellCoord> = self
            .cells
            .iter()
            .filter(|(_, state)| matches!(state, CellState::Placed { .. }))
            .map(|(&cell, _)| cell)
            .collect();
        for cell in placed {
            if let Some(CellState::Placed {
                drawn,
                bytes,
                bounds,
                props,
            }) = self.cells.remove(&cell)
            {
                let id = registrar.add_terrain_cell(&drawn, self.layers);
                self.cells.insert(
                    cell,
                    CellState::Loaded {
                        id,
                        bytes,
                        bounds,
                        props,
                    },
                );
            }
        }
        // the props' boxes, once their kinds are ready (the cells placed this frame included)
        let props = &self.props;
        for state in self.cells.values_mut() {
            if let CellState::Loaded { props: cell, .. } = state
                && cell.bounds.is_none()
                && !cell.placements.is_empty()
            {
                cell.bounds = cell.compute_bounds(|kind| props.resolved(kind));
            }
        }
    }

    fn step(&mut self, center: Vec2, ground: &mut LoadedCells, wait: bool, cap: usize) {
        profiling::scope!("stream cells");
        let present = |state: &CellState| !matches!(state, CellState::Discarded);
        let changes = self.settings.ring.changes(
            &self.grid,
            center,
            self.cells
                .iter()
                .filter(|(_, state)| present(state))
                .map(|(&cell, _)| cell),
            |cell| self.cells.get(&cell).is_some_and(present),
        );
        for cell in changes.unload {
            self.drop_cell(cell, ground);
        }
        for cell in changes.load {
            match self.cells.get(&cell) {
                None => {
                    self.loader.submit(cell);
                    self.cells.insert(cell, CellState::Loading);
                }
                // its load is still in flight: keep it this time
                Some(CellState::Discarded) => {
                    self.cells.insert(cell, CellState::Loading);
                }
                Some(_) => {}
            }
        }
        if wait {
            while self.loader.in_flight() > 0 {
                match self.loader.wait() {
                    Some(finished) => self.arrived(finished, center),
                    None => self.lost(),
                }
            }
            // the prop kinds the arrived cells asked for, and the textures the kinds' materials
            // asked for, too (a capture draws them)
            loop {
                if self.loader.props_in_flight() > 0 {
                    match self.loader.wait_prop() {
                        Some(finished) => self.prop_arrived(finished),
                        None => {
                            self.props.lost();
                            break;
                        }
                    }
                } else if self.loader.textures_in_flight() > 0 {
                    match self.loader.wait_texture() {
                        Some(finished) => self.texture_arrived(finished),
                        None => {
                            self.props.lost();
                            break;
                        }
                    }
                } else {
                    break;
                }
            }
        } else {
            loop {
                match self.loader.poll() {
                    Polled::Ready(finished) => self.arrived(finished, center),
                    Polled::Pending => break,
                    Polled::Lost => {
                        self.lost();
                        break;
                    }
                }
            }
            loop {
                match self.loader.poll_prop() {
                    Polled::Ready(finished) => self.prop_arrived(finished),
                    Polled::Pending => break,
                    Polled::Lost => {
                        self.props.lost();
                        break;
                    }
                }
            }
            loop {
                match self.loader.poll_texture() {
                    Polled::Ready(finished) => self.texture_arrived(finished),
                    Polled::Pending => break,
                    Polled::Lost => {
                        self.props.lost();
                        break;
                    }
                }
            }
        }
        let mut ready: Vec<CellCoord> = self
            .cells
            .iter()
            .filter(|(_, state)| matches!(state, CellState::Ready(..)))
            .map(|(&cell, _)| cell)
            .collect();
        ready.sort_by(|&a, &b| priority(&self.grid, center, a, b));
        for cell in ready.into_iter().take(cap) {
            self.place(cell, center, ground);
        }
    }

    /// A prop kind came back from the loader.
    fn prop_arrived(&mut self, finished: Finished<u16, PropResult>) {
        let file = self.loader.prop_file(finished.job);
        self.props.arrived(finished, file, &mut self.loader);
    }

    /// A texture of a prop's material came back from the loader (milestone 10).
    fn texture_arrived(&mut self, finished: Finished<String, TextureResult>) {
        let file = self.loader.texture_file(&finished.job);
        self.props.texture_arrived(finished, file);
    }

    /// Gives back the props' assets a cell acquired.
    fn release_props(&mut self, assets: &[PropAssetId]) {
        for &id in assets {
            self.props.release(id);
        }
    }

    /// The ring dropped a cell.
    fn drop_cell(&mut self, cell: CellCoord, ground: &mut LoadedCells) {
        match self.cells.get(&cell) {
            Some(CellState::Loaded { .. } | CellState::Placed { .. }) => self.unload(cell, ground),
            Some(CellState::Loading) => {
                self.cells.insert(cell, CellState::Discarded);
            }
            Some(CellState::Discarded) | None => {}
            Some(_) => {
                if let Some(CellState::Ready(_, assets)) = self.cells.remove(&cell) {
                    self.release_props(&assets);
                }
            }
        }
    }

    /// Unloads a placed or loaded cell: its ground now, its drawn data at the next prepare.
    /// Memory is freed, so the cells that did not fit are asked for again.
    fn unload(&mut self, cell: CellCoord, ground: &mut LoadedCells) {
        let bytes = match self.cells.remove(&cell) {
            Some(CellState::Loaded {
                id, bytes, props, ..
            }) => {
                self.removals.push(id);
                self.release_props(&props.assets);
                bytes
            }
            Some(CellState::Placed { bytes, props, .. }) => {
                self.release_props(&props.assets);
                bytes
            }
            Some(other) => {
                self.cells.insert(cell, other);
                return;
            }
            None => return,
        };
        ground.remove(cell);
        self.memory -= bytes;
        self.cells
            .retain(|_, state| !matches!(state, CellState::OverBudget));
    }

    /// A cell came back from the loader: it acquires its props' kinds now, so they start
    /// loading before it is placed.
    fn arrived(&mut self, finished: Finished<CellCoord, CellResult>, center: Vec2) {
        let cell = finished.job;
        match self.cells.get(&cell) {
            Some(CellState::Discarded) => {
                // dropped while loading
                self.cells.remove(&cell);
            }
            Some(CellState::Loading) => {
                let loaded = finished.output.unwrap_or_else(|panic| {
                    Err(CellLoadError {
                        cell,
                        file: self.loader.file(cell),
                        reason: format!("its loader thread panicked: {panic}"),
                    })
                });
                let state = match loaded {
                    Ok(products) => {
                        let middle =
                            self.grid.corner(cell) + Vec2::splat(self.grid.cell_size / 2.0);
                        let priority = middle.distance_squared(center);
                        let assets = distinct_kinds(&products.props)
                            .into_iter()
                            .map(|kind| self.props.acquire(kind, priority, &mut self.loader))
                            .collect();
                        CellState::Ready(Box::new(products), assets)
                    }
                    Err(error) => {
                        log::error!("{error}; the cell has no ground");
                        CellState::Failed(error)
                    }
                };
                self.cells.insert(cell, state);
            }
            // nothing else is waiting for a load
            _ => {}
        }
    }

    /// The loader is gone: every cell still loading fails.
    fn lost(&mut self) {
        let loading: Vec<CellCoord> = self
            .cells
            .iter()
            .filter(|(_, state)| matches!(state, CellState::Loading | CellState::Discarded))
            .map(|(&cell, _)| cell)
            .collect();
        for cell in loading {
            if matches!(self.cells.get(&cell), Some(CellState::Discarded)) {
                self.cells.remove(&cell);
            } else {
                let error = CellLoadError {
                    cell,
                    file: self.loader.file(cell),
                    reason: "the loader threads stopped".to_owned(),
                };
                log::error!("{error}; the cell has no ground");
                self.cells.insert(cell, CellState::Failed(error));
            }
        }
    }

    /// Places a cell that arrived in the ground, within the budget; the prepare registers it.
    fn place(&mut self, cell: CellCoord, center: Vec2, ground: &mut LoadedCells) {
        let Some(CellState::Ready(products, assets)) = self.cells.remove(&cell) else {
            return;
        };
        let bytes = products.drawn.gpu_bytes();
        while self.memory + bytes > self.settings.budget {
            // the farthest loaded cell farther than this one makes room
            let victim = self
                .cells
                .iter()
                .filter(|(_, state)| {
                    matches!(state, CellState::Loaded { .. } | CellState::Placed { .. })
                })
                .map(|(&loaded, _)| loaded)
                .filter(|&loaded| priority(&self.grid, center, loaded, cell).is_gt())
                .max_by(|&a, &b| priority(&self.grid, center, a, b));
            match victim {
                Some(victim) => self.unload(victim, ground),
                None => {
                    if !self.warned_budget {
                        log::warn!(
                            "the ring's cells do not fit the terrain budget of {:.1} MiB: its \
                             farthest cells are not loaded",
                            mib(self.settings.budget)
                        );
                        self.warned_budget = true;
                    }
                    self.release_props(&assets);
                    self.cells.insert(cell, CellState::OverBudget);
                    return;
                }
            }
        }
        let CellProducts {
            ground: map,
            drawn,
            bounds,
            props,
        } = *products;
        if let Err(error) = ground.insert(cell, map) {
            self.release_props(&assets);
            let error = CellLoadError {
                cell,
                file: self.loader.file(cell),
                reason: error.to_string(),
            };
            log::error!("{error}; the cell has no ground");
            self.cells.insert(cell, CellState::Failed(error));
            return;
        }
        self.memory += bytes;
        let corner = self.grid.corner(cell);
        self.cells.insert(
            cell,
            CellState::Placed {
                drawn: Box::new(drawn),
                bytes,
                bounds,
                props: CellProps::new(corner, props, assets),
            },
        );
    }

    /// The loaded cells and their renderer ids, by coordinate (after the prepare, every cell
    /// with ground).
    #[cfg(test)]
    pub fn loaded(&self) -> impl Iterator<Item = (CellCoord, TerrainCellId)> + '_ {
        self.cells.iter().filter_map(|(&cell, state)| match state {
            CellState::Loaded { id, .. } => Some((cell, *id)),
            _ => None,
        })
    }

    /// A loaded cell's renderer id and min/max pyramid, or `None` when it is not loaded (or
    /// only placed, its drawn data not registered yet): what the terrain's level of detail
    /// reads.
    pub fn cell(&self, cell: CellCoord) -> Option<(TerrainCellId, &RangePyramid)> {
        match self.cells.get(&cell)? {
            CellState::Loaded { id, bounds, .. } => Some((*id, bounds)),
            _ => None,
        }
    }

    /// The highest point of the loaded cells' ground and props (milestone 12: how far the
    /// shadow cascades stretch toward the sun, D4 (i)), or `None` with no cell loaded.
    pub fn highest_loaded(&self) -> Option<f32> {
        self.cells
            .values()
            .filter_map(|state| match state {
                CellState::Loaded { bounds, props, .. } => {
                    let ground = bounds.whole().1;
                    Some(props.bounds.map_or(ground, |(_, high)| high.y.max(ground)))
                }
                _ => None,
            })
            .reduce(f32::max)
    }

    /// The loaded cells' props (milestone 9), in coordinate order: what the props' selection
    /// reads.
    pub fn cell_props(&self) -> impl Iterator<Item = &CellProps> + '_ {
        self.cells.values().filter_map(|state| match state {
            CellState::Loaded { props, .. } if !props.placements.is_empty() => Some(props),
            _ => None,
        })
    }

    /// The region's grid of cells.
    pub fn grid(&self) -> RegionGrid {
        self.grid
    }

    /// The region's prop kinds, ready or not.
    pub fn prop_kind_count(&self) -> usize {
        self.props.kinds().len()
    }

    /// Prop kind `kind` ready to draw, with how far it reaches.
    pub fn prop_kind(&self, kind: u16) -> Option<(&PropKindDrawn, PropReach)> {
        self.props.drawn(kind)
    }

    /// Holds prop kind `kind` for good (milestone 10: the far props draw it whichever cells
    /// are loaded, so it is never freed); loaded like any kind.
    pub fn hold_prop_kind(&mut self, kind: u16) {
        self.props.acquire(kind, 0.0, &mut self.loader);
    }

    /// The prop kinds' assets, for the tests.
    #[cfg(test)]
    pub fn prop_assets(&self) -> &PropAssets {
        &self.props
    }

    /// The cells to outline (`C`): loaded, or on their way (loading or arrived).
    pub fn shown(&self) -> impl Iterator<Item = (CellCoord, CellShown)> + '_ {
        self.cells.iter().filter_map(|(&cell, state)| match state {
            CellState::Loaded { .. } | CellState::Placed { .. } => Some((cell, CellShown::Loaded)),
            CellState::Loading | CellState::Ready(..) => Some((cell, CellShown::Loading)),
            _ => None,
        })
    }

    /// The cells that failed to load (no ground) and why, by coordinate.
    #[cfg(test)]
    pub fn failed(&self) -> impl Iterator<Item = (CellCoord, &CellLoadError)> + '_ {
        self.cells.iter().filter_map(|(&cell, state)| match state {
            CellState::Failed(error) => Some((cell, error)),
            _ => None,
        })
    }

    /// The loader, for the tests to drive.
    #[cfg(test)]
    pub fn loader_mut(&mut self) -> &mut L {
        &mut self.loader
    }

    pub fn report(&self) -> StreamingReport {
        let count =
            |wanted: fn(&CellState) -> bool| self.cells.values().filter(|s| wanted(s)).count();
        StreamingReport {
            loaded: count(|state| {
                matches!(state, CellState::Loaded { .. } | CellState::Placed { .. })
            }),
            loading: count(|state| matches!(state, CellState::Loading | CellState::Ready(..))),
            cell_bytes: self.memory,
            budget: self.settings.budget,
            props: self.props.report(),
        }
    }

    /// Loads in flight (sent and not back yet, discarded ones included).
    #[cfg(test)]
    pub fn in_flight(&self) -> usize {
        self.loader.in_flight()
    }
}

/// Bytes in MiB (2^20 bytes).
pub fn mib(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1 << 20)
}
