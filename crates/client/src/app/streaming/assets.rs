//! The prop kinds' assets, counted (milestone 9, D10 (b) with (i); milestone 10): a prop
//! kind's cooked mesh, its materials and their textures are loaded **once** however many props,
//! cells and kinds use them (deduplicated by key), kept while something uses them and freed
//! when the last user lets go.
//!
//! - **Three levels of entries, each counted explicitly**: a cell **acquires** each of its
//!   kinds once (one count per (cell, kind), not per prop) when its data arrives from the
//!   loader, and **releases** them when it is unloaded or thrown away; a kind, once its files
//!   arrive, acquires each of its **materials** (entries of their own, shared between kinds by
//!   key), and a material acquires its **texture** (shared between materials by key: two kinds
//!   sharing a bark texture load it once). A release at zero releases what the entry acquired.
//!   Every change of count is a call a test can follow (milestone 7's explicit cell removal is
//!   the same idea), where a counting handle (`Arc`) would free wherever the last clone
//!   happened to drop.
//! - **Loading states**: a kind or a texture is loading (a job on the loader threads), arrived
//!   (prepared, waiting for its turn to be registered), registered, or failed (logged naming
//!   its file). A failed kind's props are not drawn; a failed texture's materials sample the
//!   fallback checkerboard (milestone 4's rule), never stopping the kind.
//! - **Registered in the prepare phase**: the textures that arrived, then the kinds whose
//!   materials' textures are all there (or failed), nearest first (the distance of the nearest
//!   cell that asked for it), under a cap per frame, like the cells; a kind's materials are
//!   registered with it. A capture waits for the loads (milestone 7, D10), the window never
//!   does.
//! - **Freed in the prepare phase**: a count of zero frees the GPU data there, never in the
//!   middle of an update. The table is shaped so "zero = evictable" can become an LRU under a
//!   budget (milestone 20, D13 (a)), keeping a kind a little longer against thrashing at the
//!   ring's edge.
//! - **A kind's impostor** (milestone 11) is part of the kind: read with its files, registered
//!   with its mesh, freed with it.
//! - **Deduplicated by key, released by id** (D10 (b)): a kind's entry is keyed by its asset
//!   key (the kind's cooked mesh, `props/<name>.mesh`); `acquire` gives an opaque
//!   [`PropAssetId`], which the cell keeps and gives back to `release`. Ids are never reused
//!   (milestone 7, D8 (b)): each time a kind is loaded anew it gets a new one; the renderer's
//!   ids of meshes, materials and textures are never reused either.

use std::collections::BTreeMap;

use rol_cooked::CookedMaterial;
use rol_world::PropKind;

use super::pool::Finished;
use super::{Loader, PropResult, TextureResult};
use crate::app::props::{PropKindProducts, PropLoadError, TextureLoadError, material_of};
use crate::render::{ImpostorId, MaterialId, MeshId, Registrar, TextureData, TextureId};
use crate::scene::props::{PropKindDrawn, PropReach};

/// Prop kinds registered with the renderer per frame at most: a kind is a few hundred KiB.
/// Textures are not capped: a cooked one is under 100 KiB, and a kind waits for them.
pub const PROP_UPLOAD_CAP: usize = 1;

/// A prop kind's assets as loaded once: an opaque id, never given to another load.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct PropAssetId(u64);

#[derive(Debug)]
enum State {
    Loading,
    /// Its files arrived and its materials are acquired: waiting for their textures and its
    /// turn.
    Arrived(Box<PropKindProducts>),
    Registered {
        drawn: PropKindDrawn,
        bytes: u64,
    },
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
    /// The materials it acquired (once its files arrived), by key, one per submesh.
    materials: Vec<String>,
}

/// A material, shared between kinds by key (milestone 10).
#[derive(Debug)]
struct MaterialEntry {
    /// The kinds using it.
    count: u32,
    material: CookedMaterial,
    /// Registered with the first kind using it.
    registered: Option<MaterialId>,
}

#[derive(Debug)]
enum TextureState {
    Loading,
    Arrived(Box<TextureData>),
    Registered { id: TextureId, bytes: u64 },
    Failed(#[cfg_attr(not(test), allow(dead_code))] TextureLoadError),
}

/// A texture, shared between materials by key (milestone 10).
#[derive(Debug)]
struct TextureEntry {
    /// The materials using it.
    count: u32,
    state: TextureState,
}

/// GPU data whose last user let go: freed by the next prepare.
#[derive(Debug)]
enum Removal {
    Mesh(MeshId),
    Impostor(ImpostorId),
    Material(MaterialId),
    Texture(TextureId),
}

/// What the overlay shows of the props' assets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PropAssetsReport {
    /// Kinds registered.
    pub ready: usize,
    /// Kinds loading or waiting to be registered.
    pub loading: usize,
    /// The registered kinds' meshes' and textures' GPU bytes.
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
    /// By the cooked material's key.
    materials: BTreeMap<String, MaterialEntry>,
    /// By the texture's source key.
    textures: BTreeMap<String, TextureEntry>,
    removals: Vec<Removal>,
    /// The fallback checkerboard the materials of a failed texture sample: registered the
    /// first time one is needed, kept.
    fallback: Option<TextureId>,
    upload_cap: usize,
}

impl PropAssets {
    pub fn new(kinds: Vec<PropKind>, upload_cap: usize) -> Self {
        Self {
            kinds,
            entries: BTreeMap::new(),
            ids: BTreeMap::new(),
            next_id: 0,
            materials: BTreeMap::new(),
            textures: BTreeMap::new(),
            removals: Vec::new(),
            fallback: None,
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

    /// The name of kind `kind`, for errors.
    fn name_of(&self, kind: u16) -> String {
        self.kinds
            .get(usize::from(kind))
            .map_or_else(String::new, |kind| kind.name.clone())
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
                materials: Vec::new(),
            },
        );
        id
    }

    /// Removes an entry for good (its id too), releasing the materials it acquired.
    fn forget(&mut self, key: &str) -> Option<Entry> {
        let mut entry = self.entries.remove(key)?;
        self.ids.remove(&entry.id);
        for material in std::mem::take(&mut entry.materials) {
            self.release_material(&material);
        }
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
        if entry.count > 0 || matches!(entry.state, State::Loading) {
            // still used, or its result is still on the way: the entry waits for it
            return;
        }
        if let Some(Entry {
            state: State::Registered { drawn, .. },
            ..
        }) = self.forget(&key)
        {
            self.removals.push(Removal::Mesh(drawn.mesh));
            if let Some(impostor) = drawn.impostor {
                self.removals.push(Removal::Impostor(impostor));
            }
        }
    }

    /// A kind acquires material `key` (`material` as its files say), and so its texture.
    fn acquire_material(&mut self, key: &str, material: &CookedMaterial, loader: &mut impl Loader) {
        if let Some(entry) = self.materials.get_mut(key) {
            entry.count += 1;
            return;
        }
        if let Some(texture) = &material.base_color {
            self.acquire_texture(texture, loader);
        }
        self.materials.insert(
            key.to_owned(),
            MaterialEntry {
                count: 1,
                material: material.clone(),
                registered: None,
            },
        );
    }

    /// A kind lets go of material `key`: at zero it is freed, and its texture released.
    fn release_material(&mut self, key: &str) {
        let Some(entry) = self.materials.get_mut(key) else {
            debug_assert!(false, "material {key} released without being acquired");
            return;
        };
        entry.count -= 1;
        if entry.count > 0 {
            return;
        }
        let entry = self.materials.remove(key).expect("just found");
        if let Some(id) = entry.registered {
            self.removals.push(Removal::Material(id));
        }
        if let Some(texture) = &entry.material.base_color {
            self.release_texture(texture);
        }
    }

    /// A material acquires texture `key`: counted, and loaded if nobody had it.
    fn acquire_texture(&mut self, key: &str, loader: &mut impl Loader) {
        if let Some(entry) = self.textures.get_mut(key) {
            entry.count += 1;
            return;
        }
        loader.submit_texture(key);
        self.textures.insert(
            key.to_owned(),
            TextureEntry {
                count: 1,
                state: TextureState::Loading,
            },
        );
    }

    /// A material lets go of texture `key`: at zero a registered texture is freed by the next
    /// prepare; one still loading is thrown away when it arrives.
    fn release_texture(&mut self, key: &str) {
        let Some(entry) = self.textures.get_mut(key) else {
            debug_assert!(false, "texture {key} released without being acquired");
            return;
        };
        entry.count -= 1;
        if entry.count > 0 || matches!(entry.state, TextureState::Loading) {
            return;
        }
        if let Some(TextureEntry {
            state: TextureState::Registered { id, .. },
            ..
        }) = self.textures.remove(key)
        {
            self.removals.push(Removal::Texture(id));
        }
    }

    /// A kind came back from the loader (`file`: what it was read from, for a panic's error):
    /// its materials are acquired, and their textures asked for.
    pub fn arrived(
        &mut self,
        finished: Finished<u16, PropResult>,
        file: String,
        loader: &mut impl Loader,
    ) {
        let kind = finished.job;
        let Some(key) = self.key_of(kind) else {
            return;
        };
        let Some(entry) = self.entries.get(&key) else {
            return;
        };
        if entry.count == 0 {
            // nobody wants it any more
            self.forget(&key);
            return;
        }
        let loaded = finished.output.unwrap_or_else(|panic| {
            Err(PropLoadError {
                kind: self.name_of(kind),
                file,
                reason: format!("its loader thread panicked: {panic}"),
            })
        });
        let state = match loaded {
            Ok(products) => {
                for (material, cooked) in &products.materials {
                    self.acquire_material(material, cooked, loader);
                }
                let entry = self.entries.get_mut(&key).expect("found above");
                entry.materials = products
                    .materials
                    .iter()
                    .map(|(key, _)| key.clone())
                    .collect();
                State::Arrived(Box::new(products))
            }
            Err(error) => {
                log::error!("{error}; its props are not drawn");
                State::Failed(error)
            }
        };
        self.entries.get_mut(&key).expect("found above").state = state;
    }

    /// A texture came back from the loader (`file`: what it was read from, for a panic's
    /// error).
    pub fn texture_arrived(&mut self, finished: Finished<String, TextureResult>, file: String) {
        let key = finished.job;
        let Some(entry) = self.textures.get_mut(&key) else {
            return;
        };
        if entry.count == 0 {
            self.textures.remove(&key);
            return;
        }
        let loaded = finished.output.unwrap_or_else(|panic| {
            Err(TextureLoadError {
                key: key.clone(),
                file,
                reason: format!("its loader thread panicked: {panic}"),
            })
        });
        entry.state = match loaded {
            Ok(texture) => TextureState::Arrived(Box::new(texture)),
            Err(error) => {
                log::error!("{error}; its materials show the fallback checkerboard");
                TextureState::Failed(error)
            }
        };
    }

    /// The loader is gone: every kind and texture still loading fails.
    pub fn lost(&mut self) {
        let loading: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, entry)| matches!(entry.state, State::Loading))
            .map(|(key, _)| key.clone())
            .collect();
        for key in loading {
            let entry = &self.entries[&key];
            if entry.count == 0 {
                self.forget(&key);
                continue;
            }
            let error = PropLoadError {
                kind: self.name_of(entry.kind),
                file: String::new(),
                reason: "the loader threads stopped".to_owned(),
            };
            log::error!("{error}; its props are not drawn");
            self.entries.get_mut(&key).expect("listed").state = State::Failed(error);
        }
        self.textures.retain(|key, entry| {
            if !matches!(entry.state, TextureState::Loading) {
                return true;
            }
            if entry.count == 0 {
                return false;
            }
            let error = TextureLoadError {
                key: key.clone(),
                file: String::new(),
                reason: "the loader threads stopped".to_owned(),
            };
            log::error!("{error}; its materials show the fallback checkerboard");
            entry.state = TextureState::Failed(error);
            true
        });
    }

    /// Whether every texture kind `key`'s materials name is registered or failed.
    fn textures_resolved(&self, materials: &[String]) -> bool {
        materials.iter().all(|material| {
            self.materials[material]
                .material
                .base_color
                .as_ref()
                .is_none_or(|texture| {
                    !matches!(
                        self.textures[texture].state,
                        TextureState::Loading | TextureState::Arrived(_)
                    )
                })
        })
    }

    /// The prepare phase: frees what nobody uses, registers the textures that arrived, then
    /// the kinds whose textures are all there, nearest first, at most the cap (`uncapped`: all
    /// of them, before the first frame), with their materials.
    pub fn prepare(&mut self, registrar: &mut impl Registrar, uncapped: bool) {
        for removal in self.removals.drain(..) {
            let removed = match removal {
                Removal::Mesh(id) => registrar.remove_mesh(id),
                Removal::Impostor(id) => registrar.remove_impostor(id),
                Removal::Material(id) => registrar.remove_material(id),
                Removal::Texture(id) => registrar.remove_texture(id),
            };
            debug_assert!(removed, "a prop kind's asset is freed once");
        }
        for entry in self.textures.values_mut() {
            if let TextureState::Arrived(texture) = &entry.state {
                let id = registrar.add_texture(texture);
                entry.state = TextureState::Registered {
                    id,
                    bytes: texture.bytes(),
                };
            }
        }
        // nearest first, then by the kind's index in the table; only those ready to register
        let mut arrived: Vec<(f32, u16, String)> = self
            .entries
            .iter()
            .filter(|(_, entry)| {
                matches!(entry.state, State::Arrived(_)) && self.textures_resolved(&entry.materials)
            })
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
            let materials = entry.materials.clone();
            let ids = materials
                .iter()
                .map(|material| self.register_material(material, registrar))
                .collect();
            let kind = &self.kinds[usize::from(self.entries[&key].kind)];
            if kind.impostor_distance.is_some() && products.impostor.is_none() {
                log::warn!(
                    "prop kind {:?} has an impostor distance but no impostor (cook it with \
                     `cargo xtask cook`): drawn as its mesh at every distance",
                    kind.name
                );
            }
            let drawn = PropKindDrawn {
                mesh: registrar.add_mesh(&products.mesh),
                materials: ids,
                level_errors: products.level_errors.clone(),
                bounds: products.bounds,
                impostor: products
                    .impostor
                    .as_ref()
                    .map(|impostor| registrar.add_impostor(impostor)),
            };
            self.entries.get_mut(&key).expect("listed above").state = State::Registered {
                drawn,
                bytes: products.gpu_bytes(),
            };
        }
    }

    /// Material `key`'s id, registered now if no kind registered it yet: its texture's, or the
    /// fallback checkerboard if its texture failed.
    fn register_material(&mut self, key: &str, registrar: &mut impl Registrar) -> MaterialId {
        if let Some(id) = self.materials[key].registered {
            return id;
        }
        let texture = self.materials[key].material.base_color.clone();
        let texture = texture.map(|texture| match self.textures[&texture].state {
            TextureState::Registered { id, .. } => id,
            _ => *self
                .fallback
                .get_or_insert_with(|| registrar.add_texture(&TextureData::fallback())),
        });
        let entry = self.materials.get_mut(key).expect("acquired by its kind");
        let id = registrar.add_material(material_of(&entry.material, texture));
        entry.registered = Some(id);
        id
    }

    /// Kind `kind` ready to draw, with how far it reaches; `None` while it loads, or if it
    /// failed or nobody uses it.
    pub fn drawn(&self, kind: u16) -> Option<(&PropKindDrawn, PropReach)> {
        match &self.entries.get(&self.key_of(kind)?)?.state {
            State::Registered { drawn, .. } => {
                let kind = self.kinds.get(usize::from(kind))?;
                Some((
                    drawn,
                    PropReach {
                        near: kind.draw_distance,
                        far: kind.far_distance,
                        impostor: kind.impostor_distance,
                    },
                ))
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
        for entry in self.textures.values() {
            if let TextureState::Registered { bytes, .. } = entry.state {
                report.bytes += bytes;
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

    /// A material's count, for the tests.
    #[cfg(test)]
    pub fn material_count(&self, key: &str) -> Option<u32> {
        self.materials.get(key).map(|entry| entry.count)
    }

    /// A texture's count and, once registered, its id, for the tests.
    #[cfg(test)]
    pub fn texture(&self, key: &str) -> Option<(u32, Option<TextureId>)> {
        self.textures.get(key).map(|entry| {
            let id = match entry.state {
                TextureState::Registered { id, .. } => Some(id),
                _ => None,
            };
            (entry.count, id)
        })
    }

    /// The textures that failed, for the tests.
    #[cfg(test)]
    pub fn failed_textures(&self) -> Vec<&TextureLoadError> {
        self.textures
            .values()
            .filter_map(|entry| match &entry.state {
                TextureState::Failed(error) => Some(error),
                _ => None,
            })
            .collect()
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
