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
//! The ids are opaque, so milestone 7 can turn them into handles without changing
//! their users. Which id belongs to what is kept in a [`Registry`], plain data,
//! separate from the GPU resources, so it is testable without a GPU.

use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};

use super::mesh::{Bounds, MeshData, MeshId};
use super::terrain::{TerrainData, TerrainId};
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Material {
    /// `None`: the built-in white texture, so the tint alone is the color.
    pub base_color: Option<TextureId>,
    /// Linear RGB, multiplies the texture.
    pub tint: Vec3,
    /// How many times the texture repeats across a face, along u and v.
    pub uv_scale: Vec2,
}

/// Rust twin of `Material` in mesh.wgsl. Laid out in 16-byte blocks, so it can later
/// become one element of an array in a storage buffer with the same layout.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct MaterialUniform {
    /// Linear RGB; w unused.
    pub tint: [f32; 4],
    pub uv_scale: [f32; 2],
    pub unused: [f32; 2],
}

impl MaterialUniform {
    pub fn new(material: &Material) -> Self {
        Self {
            tint: material.tint.extend(1.0).to_array(),
            uv_scale: material.uv_scale.to_array(),
            unused: [0.0; 2],
        }
    }
}

/// Hands out texture, material, terrain and mesh ids and remembers the materials and
/// each mesh's bounding box. The renderer keeps one next to its GPU resources; the ids
/// are indices into both.
#[derive(Debug, Clone, PartialEq)]
pub struct Registry {
    texture_count: u32,
    white: TextureId,
    materials: Vec<Material>,
    terrain_count: u32,
    /// The bounding box of each registered mesh, in object space, by id.
    mesh_bounds: Vec<Bounds>,
}

impl Default for Registry {
    /// A registry holding only the built-in white texture.
    fn default() -> Self {
        Self {
            texture_count: 1,
            white: TextureId(0),
            materials: Vec::new(),
            terrain_count: 0,
            mesh_bounds: Vec::new(),
        }
    }
}

impl Registry {
    /// The id of the built-in white texture (registered first).
    pub fn white(&self) -> TextureId {
        self.white
    }

    pub fn next_texture_id(&mut self) -> TextureId {
        let id = TextureId(self.texture_count);
        self.texture_count += 1;
        id
    }

    pub fn next_terrain_id(&mut self) -> TerrainId {
        let id = TerrainId::from_index(self.terrain_count);
        self.terrain_count += 1;
        id
    }

    pub fn push_material(&mut self, material: Material) -> MaterialId {
        if let Some(texture) = material.base_color {
            // ids only come from this registry, so an unknown one is a bug
            assert!(
                texture.0 < self.texture_count,
                "material names an unregistered texture {texture:?}"
            );
        }
        let id = MaterialId(self.materials.len() as u32);
        self.materials.push(material);
        id
    }

    pub fn material(&self, id: MaterialId) -> Option<&Material> {
        self.materials.get(id.index())
    }

    /// Registers a mesh by its bounding box and gives its id.
    pub fn push_mesh(&mut self, bounds: Bounds) -> MeshId {
        let id = MeshId::from_index(self.mesh_bounds.len() as u32);
        self.mesh_bounds.push(bounds);
        id
    }

    /// A registered mesh's bounding box, in object space.
    pub fn mesh_bounds(&self, id: MeshId) -> Option<Bounds> {
        self.mesh_bounds.get(id.index()).copied()
    }

    #[cfg(test)]
    pub fn material_count(&self) -> usize {
        self.materials.len()
    }

    /// The texture a material's bind group samples: its own, or the white one.
    pub fn bound_texture(&self, material: &Material) -> TextureId {
        material.base_color.unwrap_or(self.white)
    }
}

/// Takes textures, materials, terrains and meshes and gives their ids back: the renderer,
/// which also uploads them to the GPU, or a bare [`Registry`], which only counts. Code
/// that registers through this trait can be tested without a GPU.
pub trait Registrar {
    fn add_texture(&mut self, texture: &TextureData) -> TextureId;
    fn add_material(&mut self, material: Material) -> MaterialId;
    fn add_terrain(&mut self, terrain: &TerrainData) -> TerrainId;
    fn add_mesh(&mut self, mesh: &MeshData) -> MeshId;
}

impl Registrar for Registry {
    fn add_texture(&mut self, _texture: &TextureData) -> TextureId {
        self.next_texture_id()
    }

    fn add_material(&mut self, material: Material) -> MaterialId {
        self.push_material(material)
    }

    fn add_terrain(&mut self, _terrain: &TerrainData) -> TerrainId {
        self.next_terrain_id()
    }

    fn add_mesh(&mut self, mesh: &MeshData) -> MeshId {
        self.push_mesh(mesh.bounds())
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
        }
    }

    #[test]
    fn uniform_carries_the_tint_and_uv_scale() {
        let material = Material {
            base_color: None,
            tint: Vec3::new(0.85, 0.25, 0.2),
            uv_scale: Vec2::new(20.0, 10.0),
        };
        let uniform = MaterialUniform::new(&material);
        assert_eq!(uniform.tint, [0.85, 0.25, 0.2, 1.0]);
        assert_eq!(uniform.uv_scale, [20.0, 10.0]);
        // 16-byte blocks: a vec4, then a vec2 and its padding
        assert_eq!(size_of::<MaterialUniform>(), 32);
    }

    #[test]
    fn material_without_texture_binds_the_white_texture() {
        let mut registry = Registry::default();
        let texture = registry.next_texture_id();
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

    #[test]
    #[should_panic(expected = "unregistered texture")]
    fn material_with_an_unknown_texture_is_a_bug() {
        let mut other = Registry::default();
        let _ = other.next_texture_id();
        let stray = other.next_texture_id();
        Registry::default().push_material(Material {
            base_color: Some(stray),
            ..flat(Vec3::ONE)
        });
    }
}
