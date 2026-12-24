//! Streaming the region's cells (milestone 7): which cells are in memory follows the
//! character, loaded on threads and handed to the renderer a few per frame, never making
//! a frame wait for the disk (docs/CONVENTIONS.md, section 9).
//!
//! Every frame [`Streamer::update`]:
//! 1. asks the **ring** (`rol_world::Ring`, D5) what to load and unload around the center,
//!    and unloads what it drops: a loaded cell leaves the ground and the renderer, a cell
//!    still loading is **discarded** when it arrives;
//! 2. sends each wanted cell to the **loader** (a pool of threads reading its file,
//!    decoding it and building its vertices), never twice;
//! 3. collects the cells that finished **without waiting** (`try_recv`); a cell that failed
//!    to load, or whose thread panicked, is logged with an error naming its file and has
//!    **no ground** (D14): treated as not loaded, drawn as missing;
//! 4. registers the finished cells **by priority** (distance to the center, then
//!    coordinates; never in the order they arrived, which depends on the threads) at most
//!    the **upload cap** per frame, under the **memory budget** (D6): when the next cell
//!    would go over it, farther cells are unloaded first, farthest first; if the ring
//!    itself does not fit, its farthest cells are not loaded and a warning is logged once.
//!
//! A cell's two products are kept apart (expert review on D5): its **ground** (the
//! heightmap the queries answer from) and its **drawn data** (what the renderer uploads),
//! since milestone 8 loads them at different radii.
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
use rol_world::{CellCoord, Heightmap, LoadedCells, RegionGrid, RegionManifest, Ring, priority};

pub use pool::{Finished, Polled, Pool};

use super::cooked::read_cell;
use crate::render::terrain::{LAYER_COUNT, TerrainCellData};
use crate::render::texture::TextureFormat;
use crate::render::{Registrar, TerrainCellId, TerrainGridId, TerrainLayersId, TextureData};
use crate::scene::CellShown;
use crate::scene::terrain::terrain_vertices;

/// The rings of D5: load within 500 m of the character, unload beyond 600 m.
pub const RING: Ring = Ring {
    load_radius: 500.0,
    unload_radius: 600.0,
};
/// The terrain cells' GPU memory budget (D6 (a)): 64 MiB of logical bytes uploaded.
pub const BUDGET: u64 = 64 << 20;
/// Cells registered with the renderer per frame at most (D7 (i)): one cell, about 1.76 MiB
/// uploaded. A constant the pull request measures.
pub const UPLOAD_CAP: usize = 1;
/// Loader threads.
pub const LOADER_THREADS: usize = 2;

/// What a cell becomes once loaded: its ground and its drawn data, kept apart.
#[derive(Debug, Clone, PartialEq)]
pub struct CellProducts {
    /// Its heights, for the ground queries.
    pub ground: Heightmap,
    /// What the renderer uploads.
    pub drawn: TerrainCellData,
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
        let side = self.manifest.samples_per_side;
        let splat = read
            .take_splat()
            .ok_or_else(|| error("the cell has no splat map to draw it with".to_owned()))?;
        let splat_map = TextureData::single_level(side, side, TextureFormat::Rgba8Linear, splat)
            .map_err(|reason| error(reason.to_string()))?;
        Ok(CellProducts {
            drawn: TerrainCellData {
                vertices: terrain_vertices(&ground),
                splat_map,
                repeat_lengths: self.repeat_lengths,
                sample_spacing: self.manifest.spacing,
            },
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
    /// Arrived, waiting for its turn to be registered.
    Ready(Box<CellProducts>),
    Loaded {
        id: TerrainCellId,
        bytes: u64,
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
    grid_id: TerrainGridId,
    cells: BTreeMap<CellCoord, CellState>,
    /// The loaded cells' GPU bytes, as registered.
    memory: u64,
    warned_budget: bool,
}

impl<L: Loader> Streamer<L> {
    /// Streams `grid`'s cells through `loader`, registering them drawn with `layers` and
    /// `grid_id` (registered before).
    pub fn new(
        loader: L,
        grid: RegionGrid,
        settings: StreamingSettings,
        layers: TerrainLayersId,
        grid_id: TerrainGridId,
    ) -> Self {
        Self {
            loader,
            grid,
            settings,
            layers,
            grid_id,
            cells: BTreeMap::new(),
            memory: 0,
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
        self.step(center, ground, registrar, true, usize::MAX);
    }

    /// One frame of streaming around `center` (see the module's documentation).
    pub fn update(
        &mut self,
        center: Vec2,
        ground: &mut LoadedCells,
        registrar: &mut impl Registrar,
    ) {
        let (wait, cap) = (self.settings.wait_for_loads, self.settings.upload_cap);
        self.step(center, ground, registrar, wait, cap);
    }

    fn step(
        &mut self,
        center: Vec2,
        ground: &mut LoadedCells,
        registrar: &mut impl Registrar,
        wait: bool,
        cap: usize,
    ) {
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
            self.drop_cell(cell, ground, registrar);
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
            self.register(cell, center, ground, registrar);
        }
    }

    /// The ring dropped a cell.
    fn drop_cell(
        &mut self,
        cell: CellCoord,
        ground: &mut LoadedCells,
        registrar: &mut impl Registrar,
    ) {
        match self.cells.get(&cell) {
            Some(CellState::Loaded { .. }) => self.unload(cell, ground, registrar),
            Some(CellState::Loading) => {
                self.cells.insert(cell, CellState::Discarded);
            }
            Some(CellState::Discarded) | None => {}
            Some(_) => {
                self.cells.remove(&cell);
            }
        }
    }

    /// Unloads a loaded cell: its ground and its drawn data. Memory is freed, so the cells
    /// that did not fit are asked for again.
    fn unload(
        &mut self,
        cell: CellCoord,
        ground: &mut LoadedCells,
        registrar: &mut impl Registrar,
    ) {
        if let Some(CellState::Loaded { id, bytes }) = self.cells.remove(&cell) {
            ground.remove(cell);
            let removed = registrar.remove_terrain_cell(id);
            debug_assert!(removed, "cell {cell} was registered as {id:?}");
            self.memory -= bytes;
            self.cells
                .retain(|_, state| !matches!(state, CellState::OverBudget));
        }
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

    /// Registers a cell that arrived, within the budget.
    fn register(
        &mut self,
        cell: CellCoord,
        center: Vec2,
        ground: &mut LoadedCells,
        registrar: &mut impl Registrar,
    ) {
        let Some(CellState::Ready(products)) = self.cells.remove(&cell) else {
            return;
        };
        let bytes = products.drawn.gpu_bytes();
        while self.memory + bytes > self.settings.budget {
            // the farthest loaded cell farther than this one makes room
            let victim = self
                .cells
                .iter()
                .filter(|(_, state)| matches!(state, CellState::Loaded { .. }))
                .map(|(&loaded, _)| loaded)
                .filter(|&loaded| priority(&self.grid, center, loaded, cell).is_gt())
                .max_by(|&a, &b| priority(&self.grid, center, a, b));
            match victim {
                Some(victim) => self.unload(victim, ground, registrar),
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
        let CellProducts { ground: map, drawn } = *products;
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
        let id = registrar.add_terrain_cell(&drawn, self.layers, self.grid_id);
        self.memory += bytes;
        self.cells.insert(cell, CellState::Loaded { id, bytes });
    }

    /// The loaded cells and their renderer ids, by coordinate.
    pub fn loaded(&self) -> impl Iterator<Item = (CellCoord, TerrainCellId)> + '_ {
        self.cells.iter().filter_map(|(&cell, state)| match state {
            CellState::Loaded { id, .. } => Some((cell, *id)),
            _ => None,
        })
    }

    /// The cells to outline (`C`): loaded, or on their way (loading or arrived).
    pub fn shown(&self) -> impl Iterator<Item = (CellCoord, CellShown)> + '_ {
        self.cells.iter().filter_map(|(&cell, state)| match state {
            CellState::Loaded { .. } => Some((cell, CellShown::Loaded)),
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
            loaded: count(|state| matches!(state, CellState::Loaded { .. })),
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
