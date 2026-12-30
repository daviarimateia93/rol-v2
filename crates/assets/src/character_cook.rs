//! The character pass of `cargo xtask cook`. Character GLBs carry rigs and clips;
//! held-item GLBs share the material path and cook as rigid meshes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rol_cooked::character::CookedCharacter;
use rol_cooked::keys::{
    CHARACTERS, TEXTURES, character_item_key, character_key, character_material_key,
    cooked_texture_key, resolve,
};
use rol_cooked::{CookedMaterial, CookedMesh, CookedTexture, MeshLevel};

use super::character_import::import_character;
use super::cook::{CookError, write_atomically};
use super::import::{ImportedImage, ImportedMaterial, import_glb};
use super::stable_hash::StableHasher;
use super::texture_cook::{
    TextureUse, cook_color_texture, cook_masked_texture, plan_material, texture_stamp,
};

const CHARACTER_COOKER_VERSION: u32 = 1;

pub fn cook_characters(
    assets: &Path,
    cooked: &Path,
    force: bool,
) -> Result<Vec<String>, CookError> {
    let cooker = CharacterCooker {
        assets,
        cooked,
        force,
    };
    let mut materials = Vec::new();
    for kind in cooker.sources(CHARACTERS)? {
        materials.extend(cooker.character(&kind)?);
    }
    for kind in cooker.sources("characters/items")? {
        materials.extend(cooker.item(&kind)?);
    }
    materials.sort();
    materials.dedup();
    Ok(materials)
}

struct CharacterCooker<'a> {
    assets: &'a Path,
    cooked: &'a Path,
    force: bool,
}

impl CharacterCooker<'_> {
    fn sources(&self, directory: &str) -> Result<Vec<String>, CookError> {
        let folder = path(self.assets, directory)?;
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(problem(directory, Some(&folder), error)),
        };
        let mut kinds = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|error| problem(directory, Some(&folder), error))?;
            let file = entry.path();
            if file.extension().is_some_and(|extension| extension == "glb") {
                let name = file
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .ok_or_else(|| {
                        problem(directory, Some(&file), "expected a UTF-8 asset name")
                    })?;
                kinds.push(name.to_owned());
            }
        }
        kinds.sort();
        Ok(kinds)
    }

    fn character(&self, kind: &str) -> Result<Vec<String>, CookError> {
        let source_key = format!("{CHARACTERS}/{kind}.glb");
        let annotations_key = format!("{CHARACTERS}/{kind}.character.json");
        let source = read(self.assets, &source_key)?;
        let annotations = read(self.assets, &annotations_key)?;
        let stamp = character_stamp(&source, &annotations);
        let key = character_key(kind);
        if !self.force
            && let Ok(bytes) = read(self.cooked, &key)
            && let Ok(asset) = CookedCharacter::decode(&bytes)
            && self.is_current(kind, &asset.mesh, stamp)
        {
            return Ok(asset.mesh.submeshes);
        }
        let imported = import_character(&source, &annotations, kind, &source_key, stamp)
            .map_err(|error| problem(&source_key, None, error.reason))?;
        let encoded = imported
            .character
            .encode()
            .map_err(|error| problem(&key, None, error))?;
        let submeshes = imported.character.mesh.submeshes;
        self.materials(kind, &submeshes, &imported.materials, stamp)?;
        write(self.cooked, &key, &encoded)?;
        log::info!(
            "cooked character {kind}: {} joints, {} clips",
            imported.character.joints.len(),
            imported.character.clips.len()
        );
        Ok(submeshes)
    }

    fn item(&self, item: &str) -> Result<Vec<String>, CookError> {
        let kind = format!("items/{item}");
        let source_key = format!("{CHARACTERS}/{kind}.glb");
        let source = read(self.assets, &source_key)?;
        let stamp = character_stamp(&source, &[]);
        let key = character_item_key(item);
        if !self.force
            && let Ok(bytes) = read(self.cooked, &key)
            && let Ok(mesh) = CookedMesh::decode(&bytes)
            && self.is_current(&kind, &mesh, stamp)
        {
            return Ok(mesh.submeshes);
        }
        let imported = import_glb(&source, &source_key)
            .map_err(|error| problem(&source_key, None, error.reason))?;
        let mut keys = Vec::new();
        let mut materials = Vec::new();
        let mut indices = Vec::new();
        let mut ranges = Vec::new();
        for (material, part) in imported.submeshes {
            let end = u32::try_from(indices.len() + part.len())
                .map_err(|_| problem(&source_key, None, "too many item indices"))?;
            ranges.push(indices.len() as u32..end);
            indices.extend(part);
            keys.push(character_material_key(&kind, &material.name));
            materials.push(material);
        }
        let mesh = CookedMesh {
            vertices: imported.vertices,
            indices,
            submeshes: keys,
            levels: vec![MeshLevel { error: 0.0, ranges }],
            source: stamp,
        };
        mesh.check().map_err(|error| problem(&key, None, error))?;
        self.materials(&kind, &mesh.submeshes, &materials, stamp)?;
        write(self.cooked, &key, &mesh.encode())?;
        log::info!("cooked character item {item}");
        Ok(mesh.submeshes)
    }

    fn is_current(&self, kind: &str, mesh: &CookedMesh, stamp: u64) -> bool {
        mesh.source == stamp
            && mesh.submeshes.iter().all(|key| {
                read(self.cooked, key)
                    .ok()
                    .and_then(|bytes| CookedMaterial::decode(&bytes).ok())
                    .is_some_and(|material| {
                        material.source == stamp
                            && material.base_color.as_ref().is_none_or(|key| {
                                if key.starts_with(&format!("{CHARACTERS}/{kind}/")) {
                                    read(self.cooked, &cooked_texture_key(key))
                                        .ok()
                                        .is_some_and(|bytes| CookedTexture::decode(&bytes).is_ok())
                                } else {
                                    resolve(self.assets, key).is_ok_and(|path| path.is_file())
                                }
                            })
                    })
            })
    }

    fn materials(
        &self,
        kind: &str,
        keys: &[String],
        materials: &[ImportedMaterial],
        stamp: u64,
    ) -> Result<(), CookError> {
        let mut by_key = BTreeMap::new();
        let mut embedded = BTreeMap::<String, &[u8]>::new();
        let mut planned = BTreeMap::new();
        for (key, material) in keys.iter().zip(materials) {
            let color = match &material.base_color_texture {
                Some(ImportedImage::File(key)) => {
                    let in_texture_sweep = key.split_once('/').is_some_and(|(folder, name)| {
                        folder == TEXTURES && !name.contains('/') && name.ends_with(".png")
                    });
                    if !in_texture_sweep || !path(self.assets, key)?.is_file() {
                        return Err(problem(
                            key,
                            None,
                            "referenced character texture must be a PNG directly under assets/textures",
                        ));
                    }
                    Some(key.clone())
                }
                Some(ImportedImage::Embedded { name, png }) => {
                    let image = format!("{CHARACTERS}/{kind}/{name}.png");
                    if embedded
                        .insert(image.clone(), png)
                        .is_some_and(|known| known != png)
                    {
                        return Err(problem(
                            &image,
                            None,
                            "different embedded images have the same key",
                        ));
                    }
                    Some(image)
                }
                None => None,
            };
            let material = material.cooked(color, stamp);
            plan_material(&mut planned, key, &material)?;
            if by_key
                .insert(key, material.clone())
                .is_some_and(|known| known != material)
            {
                return Err(problem(key, None, "different materials have the same key"));
            }
        }
        for (key, source) in embedded {
            let (texture_use, _) = &planned[&key];
            let stamp = texture_stamp(source, *texture_use);
            let result = match texture_use {
                TextureUse::Opaque => cook_color_texture(source, stamp),
                TextureUse::Masked { cutoff } => cook_masked_texture(source, *cutoff, stamp),
            };
            let texture = result.map_err(|error| problem(&key, None, error))?;
            write(self.cooked, &cooked_texture_key(&key), &texture.encode())?;
        }
        for (key, material) in by_key {
            write(self.cooked, key, &material.encode())?;
        }
        Ok(())
    }
}

fn character_stamp(source: &[u8], annotations: &[u8]) -> u64 {
    StableHasher::new()
        .text("rol-v2 character")
        .u32(CHARACTER_COOKER_VERSION)
        .u64(source.len() as u64)
        .bytes(source)
        .bytes(annotations)
        .finish()
}

fn problem(key: &str, path: Option<&Path>, reason: impl ToString) -> CookError {
    CookError {
        kind: "character asset",
        key: key.to_owned(),
        path: path.map(Path::to_path_buf),
        reason: reason.to_string(),
    }
}

fn path(root: &Path, key: &str) -> Result<PathBuf, CookError> {
    resolve(root, key).map_err(|error| problem(key, None, error))
}

fn read(root: &Path, key: &str) -> Result<Vec<u8>, CookError> {
    let path = path(root, key)?;
    std::fs::read(&path).map_err(|error| problem(key, Some(&path), error))
}

fn write(root: &Path, key: &str, bytes: &[u8]) -> Result<(), CookError> {
    let path = path(root, key)?;
    write_atomically(&path, bytes).map_err(|error| problem(key, Some(&path), error))
}

#[cfg(test)]
mod tests;
