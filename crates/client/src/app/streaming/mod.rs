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
//! Before the first frame the whole ring around the spawn is loaded on the same path,
//! waiting and with no cap ([`Streamer::load_ring_now`]). In the verification mode (D10)
//! each frame waits for every load in flight, then registers under the same cap, so a
//! capture is the same image every run; the window never waits.

mod pool;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use glam::Vec2;
use rol_world::{
    CellCoord, Heightmap, LoadedCells, RangePyramid, RegionGrid, RegionManifest, Ring, priority,
};

pub use pool::{Finished, Polled, Pool};

use super::cooked::read_cell;
use crate::render::terrain::{LAYER_COUNT, TerrainSourceData};
use crate::render::{Registrar, TerrainCellId, TerrainLayersId};
use crate::scene::CellShown;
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

/// Where cells come from: the cooked files today, packages later (milestone 24). The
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
        })
    }

    fn file(&self, cell: CellCoord) -> String {
        let key = super::cooked::cell_key(&self.region, cell);
        super::assets::resolve(&self.root, &key).map_or(key, |path| path.display().to_string())
    }
}

/// What a loader gives back for a cell.
pub type CellResult = Result<CellProducts, CellLoadError>;

/// Loads cells somewhere else than the frame: the threaded pool in the game, a hand-driven
/// one in the tests, so the streaming logic is tested without threads.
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
}

/// The game's loader: a [`Pool`] of threads loading from a [`CellSource`].
pub struct ThreadedLoader {
    pool: Pool<CellCoord, CellResult>,
    source: Arc<dyn CellSource>,
}

impl ThreadedLoader {
    pub fn new(source: Arc<dyn CellSource>, threads: usize) -> Self {
        let worker = Arc::clone(&source);
        Self {
            pool: Pool::new("cell loader", threads, move |&cell| worker.load(cell)),
            source,
        }
    }
}

impl Loader for ThreadedLoader {
    fn submit(&mut self, cell: CellCoord) {
        self.pool.submit(cell);
    }

    fn poll(&mut self) -> Polled<Finished<CellCoord, CellResult>> {
        self.pool.poll()
    }

    fn wait(&mut self) -> Option<Finished<CellCoord, CellResult>> {
        self.pool.wait()
    }

    fn in_flight(&self) -> usize {
        self.pool.in_flight()
    }

    fn file(&self, cell: CellCoord) -> String {
        self.source.file(cell)
    }
}

/// Where a cell is in its life.
#[derive(Debug)]
enum CellState {
    /// Sent to the loader.
    Loading,
    /// Sent to the loader, then dropped by the ring: thrown away when it arrives.
    Discarded,
    /// Arrived, waiting for its turn to be placed.
    Ready(Box<CellProducts>),
    /// In the ground since this frame's update; its drawn data waits for the prepare phase.
    Placed {
        drawn: Box<TerrainSourceData>,
        bytes: u64,
        bounds: RangePyramid,
    },
    Loaded {
        id: TerrainCellId,
        bytes: u64,
        bounds: RangePyramid,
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
        }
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
        self.prepare(registrar);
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
        profiling::scope!("upload cells");
        for id in self.removals.drain(..) {
            let removed = registrar.remove_terrain_cell(id);
            debug_assert!(removed, "{id:?} was registered");
        }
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
            }) = self.cells.remove(&cell)
            {
                let id = registrar.add_terrain_cell(&drawn, self.layers);
                self.cells
                    .insert(cell, CellState::Loaded { id, bytes, bounds });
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
                    Some(finished) => self.arrived(finished),
                    None => self.lost(),
                }
            }
        } else {
            loop {
                match self.loader.poll() {
                    Polled::Ready(finished) => self.arrived(finished),
                    Polled::Pending => break,
                    Polled::Lost => {
                        self.lost();
                        break;
                    }
                }
            }
        }
        let mut ready: Vec<CellCoord> = self
            .cells
            .iter()
            .filter(|(_, state)| matches!(state, CellState::Ready(_)))
            .map(|(&cell, _)| cell)
            .collect();
        ready.sort_by(|&a, &b| priority(&self.grid, center, a, b));
        for cell in ready.into_iter().take(cap) {
            self.place(cell, center, ground);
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
                self.cells.remove(&cell);
            }
        }
    }

    /// Unloads a placed or loaded cell: its ground now, its drawn data at the next prepare.
    /// Memory is freed, so the cells that did not fit are asked for again.
    fn unload(&mut self, cell: CellCoord, ground: &mut LoadedCells) {
        let bytes = match self.cells.remove(&cell) {
            Some(CellState::Loaded { id, bytes, .. }) => {
                self.removals.push(id);
                bytes
            }
            Some(CellState::Placed { bytes, .. }) => bytes,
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

    /// A cell came back from the loader.
    fn arrived(&mut self, finished: Finished<CellCoord, CellResult>) {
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
                    Ok(products) => CellState::Ready(Box::new(products)),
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
        let Some(CellState::Ready(products)) = self.cells.remove(&cell) else {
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
                    self.cells.insert(cell, CellState::OverBudget);
                    return;
                }
            }
        }
        let CellProducts {
            ground: map,
            drawn,
            bounds,
        } = *products;
        if let Err(error) = ground.insert(cell, map) {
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
        self.cells.insert(
            cell,
            CellState::Placed {
                drawn: Box::new(drawn),
                bytes,
                bounds,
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

    /// The cells to outline (`C`): loaded, or on their way (loading or arrived).
    pub fn shown(&self) -> impl Iterator<Item = (CellCoord, CellShown)> + '_ {
        self.cells.iter().filter_map(|(&cell, state)| match state {
            CellState::Loaded { .. } | CellState::Placed { .. } => Some((cell, CellShown::Loaded)),
            CellState::Loading | CellState::Ready(_) => Some((cell, CellShown::Loading)),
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
            loading: count(|state| matches!(state, CellState::Loading | CellState::Ready(_))),
            cell_bytes: self.memory,
            budget: self.settings.budget,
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
