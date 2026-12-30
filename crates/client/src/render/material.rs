//! Materials: what a surface is made of, apart from its shape (the mesh).
//!
//! A material is plain data: a base color texture, a tint that multiplies it and how
//! many times the texture repeats across a face. One shader draws every material;
//! no material has code of its own. This is glTF's base color (`baseColorTexture` x
//! `baseColorFactor`) plus the `scale` of its `KHR_texture_transform` extension, so the
//! cooker (milestone 9) can fill materials in from glTF files.
//!
//! The material's **data** is kept apart from **how it is bound** on the GPU
//! (`render::renderer`): today a bind group per material, later (indirect draws,
//! milestones 9 and 10) an index into arrays, without touching this file's types.
//! The ids are opaque, so they can become handles without changing their users
//! (reference-counted handles come with milestone 9's props, D8 (b)). Which id belongs to
//! what, and how many bytes each kind of asset uploaded, is kept in a [`Registry`], plain
//! data, separate from the GPU resources, so it is testable without a GPU.

use std::collections::BTreeMap;

use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};

use super::far_props::{FarPropInstance, FarRecordsId};
use super::impostor::{ImpostorData, ImpostorId};
use super::mesh::{Bounds, MeshData, MeshId};
use super::terrain::{
    LayerArray, TerrainCellId, TerrainHorizonId, TerrainLayersId, TerrainSourceData,
};
use super::texture::TextureData;

/// A texture registered with the renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextureId(u32);

/// A material registered with the renderer. Ids are given in registration order,
/// starting at 0, so whoever registers a table of materials in order can name them
/// before registering them (the scene does).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MaterialId(u32);

impl MaterialId {
    /// The id the `index`-th registered material gets.
    pub const fn from_index(index: u32) -> Self {
        Self(index)
    }

    pub fn index(self) -> usize {
        self.0 as usize
    }
}

impl TextureId {
    /// Where the texture sits in the renderer's list (registration order).
    pub(super) fn index(self) -> usize {
        self.0 as usize
    }
}

/// How a material treats its texture's alpha (milestone 11; glTF's `alphaMode`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum AlphaMode {
    /// Alpha is ignored: the surface covers whatever is behind it.
    #[default]
    Opaque,
    /// The surface is cut where its alpha is below `cutoff` (0 to 1): a leaf drawn on a card.
    /// Drawn by its own pipeline, after every opaque surface, writing to each pixel only the
    /// samples its alpha covers (`fs_masked` in mesh.wgsl).
    Mask { cutoff: f32 },
}

impl AlphaMode {
    pub fn is_masked(self) -> bool {
        matches!(self, Self::Mask { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Material {
    /// `None`: the built-in white texture, so the tint alone is the color.
    pub base_color: Option<TextureId>,
    /// Linear RGB, multiplies the texture.
    pub tint: Vec3,
    /// How many times the texture repeats across a face, along u and v.
    pub uv_scale: Vec2,
    /// Whether the texture's alpha cuts the surface (milestone 11).
    pub alpha: AlphaMode,
    /// The base color factor's alpha (milestone 11), multiplying the texture's.
    pub alpha_factor: f32,
    /// Whether its back faces are drawn too, lit with the normal reversed (milestone 11,
    /// glTF's rule).
    pub double_sided: bool,
}

/// Rust twin of `Material` in mesh.wgsl. Laid out in 16-byte blocks, so it can later
/// become one element of an array in a storage buffer with the same layout.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct MaterialUniform {
    /// Linear RGB; w the base color factor's alpha (milestone 11).
    pub tint: [f32; 4],
    pub uv_scale: [f32; 2],
    /// Where a masked material's alpha cuts it (milestone 11); -1 for an opaque one, so the
    /// masked pipeline (which draws a double-sided opaque material too) covers all of it.
    pub alpha_cutoff: f32,
    /// 1 for a double-sided material, 0 for one whose back faces are left out (milestone 11).
    pub double_sided: f32,
}

impl MaterialUniform {
    pub fn new(material: &Material) -> Self {
        Self {
            tint: material.tint.extend(material.alpha_factor).to_array(),
            uv_scale: material.uv_scale.to_array(),
            alpha_cutoff: match material.alpha {
                AlphaMode::Opaque => -1.0,
                AlphaMode::Mask { cutoff } => cutoff,
            },
            double_sided: f32::from(u8::from(material.double_sided)),
        }
    }
}

/// The bytes uploaded to the GPU, by kind of asset: logical bytes, computed from the sizes
/// uploaded (wgpu 31 reports no allocations on Metal, so this is the measure common to the
/// three platforms).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MemoryUsage {
    /// Color textures, every mip level.
    pub textures: u64,
    /// Meshes' vertices and indices.
    pub meshes: u64,
    /// The terrain's layer arrays.
    pub terrain_layers: u64,
    /// The terrain cells' own data: heights, splat and normal maps, uniforms.
    pub terrain_cells: u64,
    /// The horizon maps' (milestone 8): always loaded, outside the cells' budget.
    pub terrain_horizon: u64,
    /// Of the textures' and the layer arrays' bytes, those in a block-compressed format
    /// (BC7, milestone 10: a byte per texel, a quarter of RGBA8).
    pub compressed: u64,
    /// The region's far props' records (milestone 10), uploaded once.
    pub far_props: u64,
    /// The impostors' atlases (milestone 11), every level, color and normal.
    pub impostors: u64,
    /// The shadow maps (milestone 12): 4 bytes per texel, every cascade's layer. Not uploaded:
    /// drawn by the GPU every frame, counted by the renderer.
    pub shadow_maps: u64,
    /// Vertex influence buffers, also included in meshes.
    pub skin_weights: u64,
    /// Joint matrices from the latest frame and capacity of their shared GPU buffer.
    pub joint_palette: u64,
    pub joint_palette_buffer: u64,
    /// Logical bytes, including transient color samples.
    pub hdr_color: u64,
    pub bloom_targets: u64,
    pub particle_buffer: u64,
}

/// Hands out texture, material, mesh and terrain ids, remembers the materials and each
/// mesh's bounding box, and counts the bytes uploaded. The renderer keeps one next to its
/// GPU resources. Ids are never reused: textures, layer arrays and horizon maps are never
/// removed, so their ids are indices; materials and meshes are indices too, and a removed
/// one (a prop kind's, milestone 9) leaves its slot empty for good; terrain cells come and
/// go with ids from a counter that only goes up.
#[derive(Debug, Clone, PartialEq)]
pub struct Registry {
    /// Each texture's bytes and whether they are block-compressed, by id; `None` once removed
    /// (milestone 10: a prop kind's textures are freed with their last material).
    textures: Vec<Option<(u64, bool)>>,
    white: TextureId,
    /// Each material by id; `None` once removed.
    materials: Vec<Option<Material>>,
    /// The bounding box and GPU bytes of each registered mesh, by id; `None` once removed.
    meshes: Vec<Option<(Bounds, u64)>>,
    layer_sets: u32,
    horizons: u32,
    far_records: u32,
    /// Each impostor's bytes, by id; `None` once removed (milestone 11).
    impostors: Vec<Option<u64>>,
    /// The next terrain cell's id: only goes up.
    next_cell: u64,
    /// Each terrain cell registered and not removed: its bytes and layers.
    cells: BTreeMap<u64, (u64, TerrainLayersId)>,
    memory: MemoryUsage,
}

impl Default for Registry {
    /// A registry holding only the built-in white texture.
    fn default() -> Self {
        let white = TextureData::white();
        Self {
            textures: vec![Some((texture_bytes(&white), false))],
            white: TextureId(0),
            materials: Vec::new(),
            meshes: Vec::new(),
            layer_sets: 0,
            horizons: 0,
            far_records: 0,
            impostors: Vec::new(),
            next_cell: 0,
            cells: BTreeMap::new(),
            memory: MemoryUsage {
                textures: texture_bytes(&white),
                ..MemoryUsage::default()
            },
        }
    }
}

fn texture_bytes(texture: &TextureData) -> u64 {
    texture.levels.iter().map(|level| level.len() as u64).sum()
}

impl Registry {
    /// The id of the built-in white texture (registered first).
    pub fn white(&self) -> TextureId {
        self.white
    }

    pub fn push_texture(&mut self, texture: &TextureData) -> TextureId {
        let id = TextureId(self.textures.len() as u32);
        let (bytes, compressed) = (texture_bytes(texture), texture.format.is_compressed());
        self.textures.push(Some((bytes, compressed)));
        self.memory.textures += bytes;
        if compressed {
            self.memory.compressed += bytes;
        }
        id
    }

    /// Removes a texture (milestone 10); `false` if the id names no registered texture (or the
    /// built-in white one, which stays). Its id is never given again.
    pub fn remove_texture(&mut self, id: TextureId) -> bool {
        if id == self.white {
            return false;
        }
        match self.textures.get_mut(id.0 as usize).and_then(Option::take) {
            Some((bytes, compressed)) => {
                self.memory.textures -= bytes;
                if compressed {
                    self.memory.compressed -= bytes;
                }
                true
            }
            None => false,
        }
    }

    /// Whether the id names a registered texture (not removed).
    pub fn has_texture(&self, id: TextureId) -> bool {
        self.textures
            .get(id.0 as usize)
            .is_some_and(Option::is_some)
    }

    pub fn push_material(&mut self, material: Material) -> MaterialId {
        if let Some(texture) = material.base_color {
            // ids only come from this registry, so an unknown or removed one is a bug
            assert!(
                self.has_texture(texture),
                "material names an unregistered texture {texture:?}"
            );
        }
        let id = MaterialId(self.materials.len() as u32);
        self.materials.push(Some(material));
        id
    }

    /// A registered material, `None` for an id never given or removed.
    pub fn material(&self, id: MaterialId) -> Option<&Material> {
        self.materials.get(id.index())?.as_ref()
    }

    /// Removes a material; `false` if the id names no registered material.
    pub fn remove_material(&mut self, id: MaterialId) -> bool {
        self.materials
            .get_mut(id.index())
            .and_then(Option::take)
            .is_some()
    }

    /// Registers a mesh by its bounding box and size, and gives its id.
    pub fn push_mesh(&mut self, mesh: &MeshData) -> MeshId {
        self.push_mesh_with_skin(mesh, 0)
    }

    pub(super) fn push_mesh_with_skin(&mut self, mesh: &MeshData, skin_bytes: u64) -> MeshId {
        let id = MeshId::from_index(self.meshes.len() as u32);
        let bytes = mesh.gpu_bytes() + skin_bytes;
        self.meshes.push(Some((mesh.bounds(), bytes)));
        self.memory.meshes += bytes;
        id
    }

    /// Removes a mesh; `false` if the id names no registered mesh.
    pub fn remove_mesh(&mut self, id: MeshId) -> bool {
        match self.meshes.get_mut(id.index()).and_then(Option::take) {
            Some((_, bytes)) => {
                self.memory.meshes -= bytes;
                true
            }
            None => false,
        }
    }

    /// A registered mesh's bounding box, in object space.
    #[cfg(test)]
    pub fn mesh_bounds(&self, id: MeshId) -> Option<Bounds> {
        self.meshes.get(id.index())?.map(|(bounds, _)| bounds)
    }

    pub fn push_terrain_layers(&mut self, layers: &LayerArray) -> TerrainLayersId {
        let id = TerrainLayersId(self.layer_sets);
        self.layer_sets += 1;
        self.memory.terrain_layers += layers.gpu_bytes();
        if layers.first().format.is_compressed() {
            self.memory.compressed += layers.gpu_bytes();
        }
        id
    }

    /// Registers far props' records (milestone 10) and gives their id.
    pub fn push_far_records(&mut self, records: &[FarPropInstance]) -> FarRecordsId {
        let id = FarRecordsId(self.far_records);
        self.far_records += 1;
        self.memory.far_props += size_of_val(records) as u64;
        id
    }

    /// Registers a horizon map drawn with `layers` (registered) and gives its id.
    pub fn push_terrain_horizon(
        &mut self,
        horizon: &TerrainSourceData,
        layers: TerrainLayersId,
    ) -> TerrainHorizonId {
        assert!(
            layers.0 < self.layer_sets,
            "horizon map with unregistered layers {layers:?}"
        );
        let id = TerrainHorizonId(self.horizons);
        self.horizons += 1;
        self.memory.terrain_horizon += horizon.gpu_bytes();
        id
    }

    /// Registers a terrain cell drawn with `layers` (registered) and gives its id: one never
    /// given before.
    pub fn push_terrain_cell(
        &mut self,
        cell: &TerrainSourceData,
        layers: TerrainLayersId,
    ) -> TerrainCellId {
        // ids only come from this registry, so an unknown one is a bug
        assert!(
            layers.0 < self.layer_sets,
            "terrain cell with unregistered layers {layers:?}"
        );
        let id = TerrainCellId(self.next_cell);
        self.next_cell += 1;
        let bytes = cell.gpu_bytes();
        self.cells.insert(id.0, (bytes, layers));
        self.memory.terrain_cells += bytes;
        id
    }

    /// Removes a terrain cell; `false` if the id names no registered cell (a removed one).
    pub fn remove_terrain_cell(&mut self, id: TerrainCellId) -> bool {
        match self.cells.remove(&id.0) {
            Some((bytes, ..)) => {
                self.memory.terrain_cells -= bytes;
                true
            }
            None => false,
        }
    }

    /// Whether the id names a registered cell (not removed).
    #[cfg(test)]
    pub fn has_terrain_cell(&self, id: TerrainCellId) -> bool {
        self.cells.contains_key(&id.0)
    }

    /// The layers a registered cell is drawn with.
    #[cfg(test)]
    pub fn terrain_cell_layers(&self, id: TerrainCellId) -> Option<TerrainLayersId> {
        self.cells.get(&id.0).map(|&(_, layers)| layers)
    }

    /// The bytes uploaded, by kind, of everything registered and not removed.
    pub fn memory(&self) -> MemoryUsage {
        self.memory
    }

    #[cfg(test)]
    pub fn material_count(&self) -> usize {
        self.materials.len()
    }

    /// Registers an impostor (milestone 11) and gives its id.
    pub fn push_impostor(&mut self, impostor: &ImpostorData) -> ImpostorId {
        let id = ImpostorId(self.impostors.len() as u32);
        let bytes = impostor.gpu_bytes();
        self.impostors.push(Some(bytes));
        self.memory.impostors += bytes;
        id
    }

    /// Removes an impostor; `false` if the id names no registered impostor.
    pub fn remove_impostor(&mut self, id: ImpostorId) -> bool {
        match self.impostors.get_mut(id.index()).and_then(Option::take) {
            Some(bytes) => {
                self.memory.impostors -= bytes;
                true
            }
            None => false,
        }
    }

    /// Whether `id` names a registered impostor.
    pub fn has_impostor(&self, id: ImpostorId) -> bool {
        self.impostors.get(id.index()).is_some_and(Option::is_some)
    }

    /// The texture a material's bind group samples: its own, or the white one.
    pub fn bound_texture(&self, material: &Material) -> TextureId {
        material.base_color.unwrap_or(self.white)
    }
}

/// Takes textures, materials, meshes and terrain parts and gives their ids back: the
/// renderer, which also uploads them to the GPU, or a bare [`Registry`], which only counts.
/// Code that registers through this trait can be tested without a GPU.
pub trait Registrar {
    fn add_texture(&mut self, texture: &TextureData) -> TextureId;
    fn add_material(&mut self, material: Material) -> MaterialId;
    fn add_mesh(&mut self, mesh: &MeshData) -> MeshId;
    /// A layer array the sources using its layers share.
    fn add_terrain_layers(&mut self, layers: &LayerArray) -> TerrainLayersId;
    /// A horizon map, drawn with `layers`.
    fn add_terrain_horizon(
        &mut self,
        horizon: &TerrainSourceData,
        layers: TerrainLayersId,
    ) -> TerrainHorizonId;
    /// A cell's own data, drawn with `layers`.
    fn add_terrain_cell(
        &mut self,
        cell: &TerrainSourceData,
        layers: TerrainLayersId,
    ) -> TerrainCellId;
    /// Frees a cell's own data; `false` if the id names no registered cell.
    fn remove_terrain_cell(&mut self, id: TerrainCellId) -> bool;
    /// Frees a mesh (milestone 9: a prop kind's); `false` if the id names no registered mesh.
    fn remove_mesh(&mut self, id: MeshId) -> bool;
    /// Frees a material; `false` if the id names no registered material.
    fn remove_material(&mut self, id: MaterialId) -> bool;
    /// Frees a texture (milestone 10: a prop kind's); `false` if the id names no registered
    /// texture.
    fn remove_texture(&mut self, id: TextureId) -> bool;
    /// Far props' records, uploaded once (milestone 10).
    fn add_far_records(&mut self, records: &[FarPropInstance]) -> FarRecordsId;
    /// A prop kind's impostor (milestone 11).
    fn add_impostor(&mut self, impostor: &ImpostorData) -> ImpostorId;
    /// Frees an impostor; `false` if the id names no registered impostor.
    fn remove_impostor(&mut self, id: ImpostorId) -> bool;
}

impl Registrar for Registry {
    fn add_texture(&mut self, texture: &TextureData) -> TextureId {
        self.push_texture(texture)
    }

    fn add_material(&mut self, material: Material) -> MaterialId {
        self.push_material(material)
    }

    fn add_mesh(&mut self, mesh: &MeshData) -> MeshId {
        self.push_mesh(mesh)
    }

    fn add_terrain_layers(&mut self, layers: &LayerArray) -> TerrainLayersId {
        self.push_terrain_layers(layers)
    }

    fn add_terrain_horizon(
        &mut self,
        horizon: &TerrainSourceData,
        layers: TerrainLayersId,
    ) -> TerrainHorizonId {
        self.push_terrain_horizon(horizon, layers)
    }

    fn add_terrain_cell(
        &mut self,
        cell: &TerrainSourceData,
        layers: TerrainLayersId,
    ) -> TerrainCellId {
        self.push_terrain_cell(cell, layers)
    }

    fn remove_terrain_cell(&mut self, id: TerrainCellId) -> bool {
        Registry::remove_terrain_cell(self, id)
    }

    fn remove_mesh(&mut self, id: MeshId) -> bool {
        Registry::remove_mesh(self, id)
    }

    fn remove_material(&mut self, id: MaterialId) -> bool {
        Registry::remove_material(self, id)
    }

    fn remove_texture(&mut self, id: TextureId) -> bool {
        Registry::remove_texture(self, id)
    }

    fn add_far_records(&mut self, records: &[FarPropInstance]) -> FarRecordsId {
        self.push_far_records(records)
    }

    fn add_impostor(&mut self, impostor: &ImpostorData) -> ImpostorId {
        self.push_impostor(impostor)
    }

    fn remove_impostor(&mut self, id: ImpostorId) -> bool {
        Registry::remove_impostor(self, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(tint: Vec3) -> Material {
        Material {
            base_color: None,
            tint,
            uv_scale: Vec2::ONE,
            alpha: AlphaMode::Opaque,
            alpha_factor: 1.0,
            double_sided: false,
        }
    }

    #[test]
    fn uniform_carries_the_tint_and_uv_scale() {
        let material = Material {
            base_color: None,
            tint: Vec3::new(0.85, 0.25, 0.2),
            uv_scale: Vec2::new(20.0, 10.0),
            alpha: AlphaMode::Opaque,
            alpha_factor: 1.0,
            double_sided: false,
        };
        let uniform = MaterialUniform::new(&material);
        assert_eq!(uniform.tint, [0.85, 0.25, 0.2, 1.0]);
        assert_eq!(uniform.uv_scale, [20.0, 10.0]);
        assert_eq!((uniform.alpha_cutoff, uniform.double_sided), (-1.0, 0.0));
        // milestone 11: a masked material carries its cutoff, its factor's alpha and its sides
        let masked = Material {
            alpha: AlphaMode::Mask { cutoff: 0.4 },
            alpha_factor: 0.5,
            double_sided: true,
            ..material
        };
        let uniform = MaterialUniform::new(&masked);
        assert_eq!(
            (uniform.alpha_cutoff, uniform.tint[3], uniform.double_sided),
            (0.4, 0.5, 1.0)
        );
        assert!(masked.alpha.is_masked() && !material.alpha.is_masked());
        // 16-byte blocks: a vec4, then a vec2 and its padding
        assert_eq!(size_of::<MaterialUniform>(), 32);
    }

    #[test]
    fn material_without_texture_binds_the_white_texture() {
        let mut registry = Registry::default();
        let texture = registry.push_texture(&TextureData::white());
        assert_ne!(texture, registry.white());

        let plain = flat(Vec3::ONE);
        assert_eq!(registry.bound_texture(&plain), registry.white());
        let textured = Material {
            base_color: Some(texture),
            ..plain
        };
        assert_eq!(registry.bound_texture(&textured), texture);
        assert_eq!(registry.white().index(), 0);
        assert_eq!(texture.index(), 1);
    }

    #[test]
    fn material_ids_follow_registration_order() {
        let mut registry = Registry::default();
        for index in 0..3 {
            let id = registry.push_material(flat(Vec3::splat(index as f32)));
            assert_eq!(id, MaterialId::from_index(index));
            assert_eq!(id.index(), index as usize);
        }
        assert_eq!(registry.material_count(), 3);
        let second = registry
            .material(MaterialId::from_index(1))
            .expect("exists");
        assert_eq!(second.tint, Vec3::ONE);
        assert!(registry.material(MaterialId::from_index(3)).is_none());
    }

    #[test]
    fn mesh_ids_follow_registration_order_and_keep_their_bounds() {
        let mut registry = Registry::default();
        let cube = registry.add_mesh(&MeshData::cube());
        let capsule = registry.add_mesh(&MeshData::capsule(1.8, 0.35));
        assert_eq!(
            (cube, capsule),
            (MeshId::from_index(0), MeshId::from_index(1))
        );
        assert_eq!(
            registry.mesh_bounds(cube),
            Some((glam::Vec3::NEG_ONE, glam::Vec3::ONE))
        );
        let (_, top) = registry.mesh_bounds(capsule).expect("registered");
        assert!((top.y - 1.8).abs() < 1e-6);
        assert_eq!(registry.mesh_bounds(MeshId::from_index(2)), None);
    }

    /// Milestone 9: a removed mesh or material frees its bytes, its id names nothing any
    /// more, and the next registration gets a new id (never the removed one).
    #[test]
    fn removed_meshes_and_materials_free_their_bytes_and_ids_are_never_reused() {
        let mut registry = Registry::default();
        let cube = registry.add_mesh(&MeshData::cube());
        let capsule = registry.add_mesh(&MeshData::capsule(1.8, 0.35));
        let before = registry.memory().meshes;
        assert!(registry.remove_mesh(cube));
        assert!(!registry.remove_mesh(cube), "removed twice");
        assert_eq!(
            registry.memory().meshes,
            before - MeshData::cube().gpu_bytes()
        );
        assert_eq!(registry.mesh_bounds(cube), None);
        let again = registry.add_mesh(&MeshData::cube());
        assert!(again != cube && again != capsule);
        let material = registry.add_material(flat(Vec3::ONE));
        assert!(registry.remove_material(material));
        assert!(!registry.remove_material(material));
        assert!(registry.material(material).is_none());
        assert_ne!(registry.add_material(flat(Vec3::ONE)), material);
    }

    #[test]
    #[should_panic(expected = "unregistered texture")]
    fn material_with_an_unknown_texture_is_a_bug() {
        let mut other = Registry::default();
        let _ = other.push_texture(&TextureData::white());
        let stray = other.push_texture(&TextureData::white());
        Registry::default().push_material(Material {
            base_color: Some(stray),
            ..flat(Vec3::ONE)
        });
    }

    /// A source of `side` x `side` samples, its heights bordered.
    fn cell(side: u32) -> TerrainSourceData {
        use crate::render::terrain::{LAYER_COUNT, heights_texture, normal_map};
        let outer = side + 2;
        TerrainSourceData {
            heights: heights_texture(outer, outer, &vec![0.0; (outer * outer) as usize])
                .expect("valid"),
            height_offset: 1,
            splat_map: TextureData::linear_with_mipmaps(
                side,
                side,
                [255, 0, 0, 0].repeat((side * side) as usize),
            )
            .expect("valid"),
            normal_map: normal_map(side, side, &vec![Vec3::Y; (side * side) as usize])
                .expect("valid"),
            repeat_lengths: [1.0; LAYER_COUNT],
            sample_spacing: 1.0,
        }
    }

    /// `[check: asset handle tests]` (milestone 10): a removed texture frees its bytes, its id
    /// names nothing any more and is never given again; the built-in white one stays.
    #[test]
    fn removed_textures_free_their_bytes_and_ids_are_never_reused() {
        let mut registry = Registry::default();
        let before = registry.memory();
        let bc7 = TextureData::fallback_sized(16, 16)
            .expect("valid")
            .to_solid_bc7();
        let id = registry.add_texture(&bc7);
        assert!(registry.has_texture(id));
        assert!(registry.remove_texture(id));
        assert!(!registry.has_texture(id));
        assert!(!registry.remove_texture(id), "removed once");
        assert_eq!(registry.memory(), before);
        let later: Vec<_> = (0..5).map(|_| registry.add_texture(&bc7)).collect();
        assert!(later.iter().all(|&later| later != id));
        assert!(!registry.remove_texture(registry.white()));
    }

    /// `[check: texture memory test]` (milestone 10): the memory counted is what is uploaded:
    /// a BC7 texture a byte per texel (its levels under a block a whole block each), a quarter
    /// of RGBA8, counted as compressed too, and so is a BC7 layer array.
    #[test]
    fn bc7_textures_count_a_byte_per_texel_as_compressed() {
        use crate::render::terrain::LAYER_COUNT;
        let mut registry = Registry::default();
        let rgba = TextureData::fallback_sized(256, 256).expect("valid");
        let bc7 = rgba.to_solid_bc7();
        // 256² + 128² + ... + 4² texels, then the 2 x 2 and 1 x 1 levels a block each
        assert_eq!(texture_bytes(&bc7), 87_408);
        assert_eq!(texture_bytes(&rgba), 4 * 87_381);
        let before = registry.memory();
        registry.add_texture(&rgba);
        registry.add_texture(&bc7);
        let after = registry.memory();
        assert_eq!(after.textures - before.textures, 4 * 87_381 + 87_408);
        assert_eq!(after.compressed - before.compressed, 87_408);
        let layers = LayerArray::new(vec![bc7; LAYER_COUNT]).expect("valid");
        registry.add_terrain_layers(&layers);
        assert_eq!(registry.memory().terrain_layers, 4 * 87_408);
        assert_eq!(registry.memory().compressed, 5 * 87_408);
    }

    /// Milestone 7, D8 (b): a removed cell's id is detected, and no later registration gets
    /// it back; the memory accounting sums what was uploaded, by kind, and drops what was
    /// removed.
    #[test]
    fn removed_ids_are_never_reused_and_memory_follows_registrations() {
        use crate::render::terrain::LAYER_COUNT;
        let mut registry = Registry::default();
        let white = registry.memory().textures;
        assert_eq!(white, 4);
        let texture = TextureData::from_rgba8(
            4,
            4,
            crate::render::texture::TextureFormat::Rgba8Srgb,
            vec![1; 64],
        )
        .expect("valid");
        registry.add_texture(&texture);
        assert_eq!(registry.memory().textures, white + texture_bytes(&texture));
        let cube = MeshData::cube();
        registry.add_mesh(&cube);
        let cube_bytes = (cube.vertices.len() * size_of::<super::super::mesh::Vertex>()
            + cube.indices.len() * 2) as u64;
        assert_eq!(registry.memory().meshes, cube_bytes);
        let layers = LayerArray::new(vec![TextureData::white(); LAYER_COUNT]).expect("valid");
        let layers_id = registry.add_terrain_layers(&layers);
        assert_eq!(registry.memory().terrain_layers, 16);
        let horizon = cell(9);
        registry.add_terrain_horizon(&horizon, layers_id);
        assert_eq!(registry.memory().terrain_horizon, horizon.gpu_bytes());

        let (small, large) = (cell(3), cell(5));
        let first = registry.add_terrain_cell(&small, layers_id);
        let second = registry.add_terrain_cell(&large, layers_id);
        assert_eq!(
            registry.memory().terrain_cells,
            small.gpu_bytes() + large.gpu_bytes()
        );
        assert!(registry.remove_terrain_cell(first));
        assert!(!registry.has_terrain_cell(first));
        assert!(registry.has_terrain_cell(second));
        assert_eq!(registry.memory().terrain_cells, large.gpu_bytes());
        // removed: detected, and never given again
        assert!(!registry.remove_terrain_cell(first));
        let later: Vec<_> = (0..10)
            .map(|_| registry.add_terrain_cell(&small, layers_id))
            .collect();
        assert!(later.iter().all(|&id| id != first && id != second));
        assert!(!registry.has_terrain_cell(first));
        for id in later.iter().copied().chain([second]) {
            assert!(registry.remove_terrain_cell(id));
        }
        assert_eq!(registry.memory().terrain_cells, 0);
        // what is never removed stays counted
        assert_eq!(registry.memory().terrain_layers, 16);
        assert_eq!(registry.memory().terrain_horizon, horizon.gpu_bytes());
    }
}
