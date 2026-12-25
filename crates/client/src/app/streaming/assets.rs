//! The prop kinds' assets, counted (milestone 9, D10 (b) with (i)): a prop kind's cooked mesh
//! and materials are loaded **once** however many props and cells use them (deduplicated by
//! kind), kept while a cell uses them and freed when the last one lets go.
//!
//! - **Explicit counts**: a cell **acquires** each of its kinds once (one count per (cell,
//!   kind), not per prop) when its data arrives from the loader, so the assets start loading
//!   early, before the cell is placed; it **releases** them when it is unloaded or thrown
//!   away. Every change of count is a call a test can follow (milestone 7's explicit cell
//!   removal is the same idea), where a counting handle (`Arc`) would free wherever the last
//!   clone happened to drop.
//! - **Loading states**: a kind is loading (a job on the loader threads), arrived (prepared,
//!   waiting for its turn to be registered), registered, or failed (logged naming its file;
//!   its props are not drawn).
//! - **Registered by priority under a cap per frame** in the prepare phase, nearest first
//!   (the distance of the nearest cell that asked for it), like the cells; a capture waits
//!   for the loads (milestone 7, D10), the window never does.
//! - **Freed in the prepare phase**: a count of zero frees the kind's GPU data there, never in
//!   the middle of an update. The table is shaped so "zero = evictable" can become an LRU
//!   under a budget (milestone 10), keeping a kind a little longer against thrashing at the
//!   ring's edge.
//! - **Deduplicated by key, released by id** (D10 (b)): an entry is keyed by its asset key
//!   (the kind's cooked mesh, `props/<name>.mesh`); `acquire` gives an opaque
//!   [`PropAssetId`], which the cell keeps and gives back to `release`. Ids are never
//!   reused (milestone 7, D8 (b)): each time a kind is loaded anew it gets a new one.
//! - **A kind holds its mesh and its materials**: they are loaded, registered and freed
//!   together. Materials become entries of their own, shared between kinds by key, when
//!   they hold textures (milestone 10's cooked textures).

use std::collections::BTreeMap;

use rol_world::PropKind;

use super::pool::Finished;
use super::{Loader, PropResult};
use crate::app::props::{PropKindProducts, PropLoadError};
use crate::render::Registrar;
use crate::scene::props::PropKindDrawn;

/// Prop kinds registered with the renderer per frame at most: a kind is a few hundred KiB.
pub const PROP_UPLOAD_CAP: usize = 1;

/// A prop kind's assets as loaded once: an opaque id, never given to another load.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PropAssetId(u64);

#[derive(Debug)]
enum State {
    Loading,
    Arrived(Box<PropKindProducts>),
    Registered { drawn: PropKindDrawn, bytes: u64 },
    Failed(#[cfg_attr(not(test), allow(dead_code))] PropLoadError),
}

#[derive(Debug)]
struct Entry {
    id: PropAssetId,
    /// The kind's index in the region's table: what the loader's job names.
    kind: u16,
    /// The cells using it.
    count: u32,
    state: State,
    /// The nearest distance (squared) of a cell that asked for it: the order of registration.
    priority: f32,
}

/// What the overlay shows of the props' assets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PropAssetsReport {
    /// Kinds registered.
    pub ready: usize,
    /// Kinds loading or waiting to be registered.
    pub loading: usize,
    /// The registered kinds' GPU bytes.
    pub bytes: u64,
}

/// The prop kinds' assets of a region (see the module's documentation).
#[derive(Debug)]
pub struct PropAssets {
    /// The region's prop table: a cell's props name kinds by index into it.
    kinds: Vec<PropKind>,
    /// By asset key.
    entries: BTreeMap<String, Entry>,
    /// The key of each id given and not released for good.
    ids: BTreeMap<PropAssetId, String>,
    next_id: u64,
    /// Registered kinds whose count fell to zero: freed by the next prepare.
    removals: Vec<PropKindDrawn>,
    upload_cap: usize,
}

impl PropAssets {
    pub fn new(kinds: Vec<PropKind>, upload_cap: usize) -> Self {
        Self {
            kinds,
            entries: BTreeMap::new(),
            ids: BTreeMap::new(),
            next_id: 0,
            removals: Vec::new(),
            upload_cap,
        }
    }

    /// The region's prop table.
    pub fn kinds(&self) -> &[PropKind] {
        &self.kinds
    }

    /// The asset key of kind `kind` (its cooked mesh), if the table has it.
    fn key_of(&self, kind: u16) -> Option<String> {
        self.kinds
            .get(usize::from(kind))
            .map(|kind| rol_cooked::keys::prop_mesh_key(&kind.name))
    }

    /// A cell asks for kind `kind` (its distance squared `priority`): counted, and loaded if
    /// nobody had it. The id is what the cell releases.
    pub fn acquire(&mut self, kind: u16, priority: f32, loader: &mut impl Loader) -> PropAssetId {
        let key = self.key_of(kind).unwrap_or_default();
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.count += 1;
            entry.priority = entry.priority.min(priority);
            return entry.id;
        }
        let id = PropAssetId(self.next_id);
        self.next_id += 1;
        loader.submit_prop(kind);
        self.ids.insert(id, key.clone());
        self.entries.insert(
            key,
            Entry {
                id,
                kind,
                count: 1,
                state: State::Loading,
                priority,
            },
        );
        id
    }

    /// Removes an entry for good (its id too).
    fn forget(&mut self, key: &str) -> Option<Entry> {
        let entry = self.entries.remove(key)?;
        self.ids.remove(&entry.id);
        Some(entry)
    }

    /// A cell lets go of the asset `id` it acquired. At zero a registered kind is freed by the
    /// next prepare; one still loading is thrown away when it arrives (unless asked for again).
    pub fn release(&mut self, id: PropAssetId) {
        let Some(key) = self.ids.get(&id).cloned() else {
            debug_assert!(false, "{id:?} released without being acquired");
            return;
        };
        let entry = self.entries.get_mut(&key).expect("an id names an entry");
        entry.count -= 1;
        if entry.count > 0 {
            return;
        }
        match &entry.state {
            // its result is still on the way: the entry waits for it, with no users
            State::Loading => {}
            State::Registered { .. } => {
                if let Some(Entry {
                    state: State::Registered { drawn, .. },
                    ..
                }) = self.forget(&key)
                {
                    self.removals.push(drawn);
                }
            }
            State::Arrived(_) | State::Failed(_) => {
                self.forget(&key);
            }
        }
    }

    /// A kind came back from the loader.
    pub fn arrived(&mut self, finished: Finished<u16, PropResult>, file: impl Fn(u16) -> String) {
        let kind = finished.job;
        let Some(key) = self.key_of(kind) else {
            return;
        };
        let Some(entry) = self.entries.get_mut(&key) else {
            return;
        };
        if entry.count == 0 {
            // nobody wants it any more
            self.forget(&key);
            return;
        }
        let loaded = finished.output.unwrap_or_else(|panic| {
            Err(PropLoadError {
                kind: self
                    .kinds
                    .get(usize::from(kind))
                    .map_or_else(String::new, |k| k.name.clone()),
                file: file(kind),
                reason: format!("its loader thread panicked: {panic}"),
            })
        });
        entry.state = match loaded {
            Ok(products) => State::Arrived(Box::new(products)),
            Err(error) => {
                log::error!("{error}; its props are not drawn");
                State::Failed(error)
            }
        };
    }

    /// The loader is gone: every kind still loading fails.
    pub fn lost(&mut self) {
        let (kinds, ids) = (&self.kinds, &mut self.ids);
        self.entries.retain(|_, entry| {
            let kind = entry.kind;
            if !matches!(entry.state, State::Loading) {
                return true;
            }
            if entry.count == 0 {
                ids.remove(&entry.id);
                return false;
            }
            let error = PropLoadError {
                kind: kinds
                    .get(usize::from(kind))
                    .map_or_else(String::new, |k| k.name.clone()),
                file: String::new(),
                reason: "the loader threads stopped".to_owned(),
            };
            log::error!("{error}; its props are not drawn");
            entry.state = State::Failed(error);
            true
        });
    }

    /// The prepare phase: frees the kinds nobody uses, then registers the arrived ones,
    /// nearest first, at most the cap (`uncapped`: all of them, before the first frame).
    pub fn prepare(&mut self, registrar: &mut impl Registrar, uncapped: bool) {
        for drawn in self.removals.drain(..) {
            PropKindProducts::unregister(&drawn, registrar);
        }
        // nearest first, then by the kind's index in the table
        let mut arrived: Vec<(f32, u16, String)> = self
            .entries
            .iter()
            .filter(|(_, entry)| matches!(entry.state, State::Arrived(_)))
            .map(|(key, entry)| (entry.priority, entry.kind, key.clone()))
            .collect();
        arrived.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let cap = if uncapped {
            usize::MAX
        } else {
            self.upload_cap
        };
        for (_, _, key) in arrived.into_iter().take(cap) {
            let entry = self.entries.get_mut(&key).expect("listed above");
            let state = std::mem::replace(&mut entry.state, State::Loading);
            let State::Arrived(products) = state else {
                unreachable!("listed as arrived");
            };
            entry.state = State::Registered {
                drawn: products.register(registrar),
                bytes: products.gpu_bytes(),
            };
        }
    }

    /// Kind `kind` ready to draw, with its draw distance; `None` while it loads, or if it
    /// failed or nobody uses it.
    pub fn drawn(&self, kind: u16) -> Option<(&PropKindDrawn, f32)> {
        match &self.entries.get(&self.key_of(kind)?)?.state {
            State::Registered { drawn, .. } => {
                Some((drawn, self.kinds.get(usize::from(kind))?.draw_distance))
            }
            _ => None,
        }
    }

    /// Where kind `kind` stands for a cell's box: `None` while it loads, `Some(bounds)`
    /// once registered (`Some(None)` if it failed, or nobody has it: its props are left out).
    pub fn resolved(&self, kind: u16) -> Option<Option<crate::render::Bounds>> {
        let key = self.key_of(kind).unwrap_or_default();
        match self.entries.get(&key).map(|entry| &entry.state) {
            Some(State::Loading | State::Arrived(_)) => None,
            Some(State::Registered { drawn, .. }) => Some(Some(drawn.bounds)),
            Some(State::Failed(_)) | None => Some(None),
        }
    }

    pub fn report(&self) -> PropAssetsReport {
        let mut report = PropAssetsReport::default();
        for entry in self.entries.values() {
            match &entry.state {
                State::Registered { bytes, .. } => {
                    report.ready += 1;
                    report.bytes += bytes;
                }
                State::Loading | State::Arrived(_) => report.loading += 1,
                State::Failed(_) => {}
            }
        }
        report
    }

    /// A kind's count and id, for the tests.
    #[cfg(test)]
    pub fn count(&self, kind: u16) -> Option<(u32, PropAssetId)> {
        self.entries
            .get(&self.key_of(kind)?)
            .map(|entry| (entry.count, entry.id))
    }

    /// The kinds that failed, for the tests.
    #[cfg(test)]
    pub fn failed(&self) -> Vec<(u16, &PropLoadError)> {
        self.entries
            .values()
            .filter_map(|entry| match &entry.state {
                State::Failed(error) => Some((entry.kind, error)),
                _ => None,
            })
            .collect()
    }
}
