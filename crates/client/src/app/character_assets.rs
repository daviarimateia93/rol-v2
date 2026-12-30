//! Load and register the authored character study at startup, through the cooked assets.

use std::collections::BTreeMap;
use std::path::Path;

use glam::Vec2;
use rol_cooked::character::CookedCharacter;
use rol_cooked::keys::{character_item_key, character_key};
use rol_cooked::{CookedMaterial, CookedMesh};

use super::assets::load_texture;
use super::props::{AssetSource, CookedFiles, material_of, mesh_data};
use crate::render::skin::VertexSkin;
use crate::render::{GpuContext, MaterialId, Renderer, TextureId};
use crate::scene::character_study::{CharacterStudy, CharacterVisual, MeshParts};

pub fn load_study(
    root: &Path,
    context: &GpuContext,
    renderer: &mut Renderer,
    start: Vec2,
    yaw: f32,
    show_item: bool,
) -> Result<CharacterStudy, String> {
    let mut loader = Loader {
        root,
        files: CookedFiles {
            root: root.to_owned(),
        },
        context,
        renderer,
        textures: BTreeMap::new(),
    };
    let own = loader.character("trail-scout")?;
    let monsters = [
        loader.character("mossback")?,
        loader.character("mossback-guard")?,
    ];
    let held = if show_item {
        let key = character_item_key("waystaff");
        let mesh =
            CookedMesh::decode(&loader.read(&key)?).map_err(|error| format!("{key}: {error}"))?;
        let data = mesh_data(&mesh);
        let bounds = data.bounds();
        let materials = loader.materials(&mesh.submeshes)?;
        let mesh = loader.renderer.add_mesh(&context.device, &data);
        Some((MeshParts { mesh, materials }, bounds))
    } else {
        None
    };
    Ok(CharacterStudy::new(own, monsters, held, start, yaw))
}

struct Loader<'a> {
    root: &'a Path,
    files: CookedFiles,
    context: &'a GpuContext,
    renderer: &'a mut Renderer,
    textures: BTreeMap<String, TextureId>,
}

impl Loader<'_> {
    fn read(&self, key: &str) -> Result<Vec<u8>, String> {
        self.files
            .read(key)
            .map_err(|error| format!("{}: {error}; run cargo xtask cook", self.files.file(key)))
    }

    fn character(&mut self, kind: &str) -> Result<CharacterVisual, String> {
        let key = character_key(kind);
        let asset = CookedCharacter::decode(&self.read(&key)?)
            .map_err(|error| format!("{key}: {error}"))?;
        let weights = asset
            .weights
            .iter()
            .map(|vertex| VertexSkin {
                joints: vertex.joints.map(u32::from),
                weights: vertex.weights,
            })
            .collect::<Vec<_>>();
        let mesh = self
            .renderer
            .add_skinned_mesh(
                &self.context.device,
                &mesh_data(&asset.mesh),
                &weights,
                asset.joints.len(),
            )
            .map_err(|error| format!("{key}: {error}"))?;
        let materials = self.materials(&asset.mesh.submeshes)?;
        Ok(CharacterVisual::new(asset, MeshParts { mesh, materials }))
    }

    fn materials(&mut self, keys: &[String]) -> Result<Vec<MaterialId>, String> {
        keys.iter()
            .map(|key| {
                let decoded = CookedMaterial::decode(&self.read(key)?)
                    .map_err(|error| format!("{key}: {error}"))?;
                let texture = decoded
                    .base_color
                    .as_ref()
                    .map(|key| self.texture(key))
                    .transpose()?;
                Ok(self
                    .renderer
                    .add_material(&self.context.device, material_of(&decoded, texture)))
            })
            .collect()
    }

    fn texture(&mut self, key: &str) -> Result<TextureId, String> {
        if let Some(id) = self.textures.get(key) {
            return Ok(*id);
        }
        let data = load_texture(self.root, key).map_err(|error| error.to_string())?;
        let id = self
            .renderer
            .add_texture(&self.context.device, &self.context.queue, &data);
        self.textures.insert(key.to_owned(), id);
        Ok(id)
    }
}
