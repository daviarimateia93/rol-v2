//! Cooking the props (milestone 9, scope items 3 and 4): every `.glb` under `assets/props/`
//! is a **prop kind** (named by its file: `tree.glb` is the kind `tree`), imported
//! (`super::import`) and written as one cooked mesh (`props/<kind>.mesh`) and one cooked
//! material per submesh (`props/<kind>/<material>.material`), formats of `rol-cooked`.
//!
//! A material's base color texture (milestone 10) is written into the cooked material as its
//! source's key: an image file under the asset root (cooked by the textures' sweep,
//! `super::texture_cook`, and shared by every kind naming it), or an image embedded in the
//! `.glb`, cooked here under the kind's key (`props/<kind>/<image>.png`, cooked to
//! `props/<kind>/<image>.texture`).
//!
//! Only what is stale is cooked again: every file is stamped with a stable hash of the
//! props cooker's version and the source's bytes, and a cooked file whose stamp is another
//! is written again.

use std::path::Path;

use rol_cooked::keys::{PROPS, cooked_texture_key, prop_material_key, prop_mesh_key, resolve};
use rol_cooked::{CookedMaterial, CookedMesh, MaterialAlpha, MeshLevel};

use super::cook::{CookError, write_atomically};
use super::import::{ImportedImage, ImportedMesh, import_glb};
use super::simplify::{PROP_SETTINGS, lod_chain};
use super::stable_hash::StableHasher;
use super::texture_cook::{TextureUse, cook_color_texture, cook_masked_texture, texture_stamp};

/// The props cooker's version: part of every cooked prop's stamp. Raise it whenever what it
/// writes for the same source changes (2: the levels of detail, `super::simplify`; 3: the
/// base color textures, milestone 10; 4: the materials' alpha and sides, `ROLMATL` version 2,
/// milestone 11).
pub const PROP_COOKER_VERSION: u32 = 4;

/// The source key of an image embedded in kind `kind`'s `.glb`, named `image`: under the
/// kind's own folder, as if a file (`props/tree/leaf-cluster.png`), cooked to
/// `props/tree/leaf-cluster.texture`.
pub fn embedded_image_key(kind: &str, image: &str) -> String {
    format!("{PROPS}/{kind}/{image}.png")
}

/// The key of a prop kind's source: `props/<kind>.glb` under the asset root (an authoring
/// key: the client never reads sources, so it lives here, not in `rol-cooked`).
pub fn prop_source_key(kind: &str) -> String {
    format!("{PROPS}/{kind}.glb")
}

/// The prop kinds under `assets_root`: the stems of the `.glb` files in `props/`, sorted.
pub fn prop_kinds(assets_root: &Path) -> Result<Vec<String>, CookError> {
    let directory = assets_root.join(PROPS);
    let entries = std::fs::read_dir(&directory).map_err(|error| CookError {
        kind: "props",
        key: PROPS.to_owned(),
        path: Some(directory.clone()),
        reason: error.to_string(),
    })?;
    let mut kinds: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "glb"))
        .filter_map(|path| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
        })
        .collect();
    kinds.sort();
    Ok(kinds)
}

/// The stamp of a prop cooked from `source`.
pub fn prop_stamp(source: &[u8]) -> u64 {
    StableHasher::new()
        .text("rol-v2 prop")
        .u32(PROP_COOKER_VERSION)
        .bytes(source)
        .finish()
}

/// A prop's cooked mesh, its materials (by key) and the images embedded in its `.glb` (by
/// source key, with their PNG bytes).
pub type CookedProp = (
    CookedMesh,
    Vec<(String, CookedMaterial)>,
    Vec<(String, Vec<u8>)>,
);

/// The cooked mesh and materials of an imported prop: its chain of levels of detail
/// (`super::simplify`, the props' settings), level 0 the source's triangles; each level's
/// submeshes' indices one after the other, the levels one after the other, over one
/// vertex buffer. A material's base color texture is its source's key; the images embedded
/// in the `.glb` come back to be cooked under the kind's key.
pub fn cooked_prop(kind: &str, imported: &ImportedMesh, source: u64) -> CookedProp {
    let submeshes: Vec<Vec<u32>> = imported
        .submeshes
        .iter()
        .map(|(_, indices)| indices.clone())
        .collect();
    let chain = lod_chain(&imported.vertices, &submeshes, &PROP_SETTINGS);
    let mut indices = Vec::new();
    let mut levels = Vec::new();
    for level in &chain {
        let ranges = level
            .submeshes
            .iter()
            .map(|submesh| {
                let first = indices.len() as u32;
                indices.extend_from_slice(submesh);
                first..indices.len() as u32
            })
            .collect();
        levels.push(MeshLevel {
            error: level.error,
            ranges,
        });
    }
    let mut keys = Vec::new();
    let mut materials = Vec::new();
    let mut embedded = Vec::new();
    for (material, _) in &imported.submeshes {
        let key = prop_material_key(kind, &material.name);
        keys.push(key.clone());
        let base_color = material
            .base_color_texture
            .as_ref()
            .map(|image| match image {
                ImportedImage::File(key) => key.clone(),
                ImportedImage::Embedded { name, png } => {
                    let key = embedded_image_key(kind, name);
                    if !embedded.iter().any(|(known, _)| *known == key) {
                        embedded.push((key.clone(), png.clone()));
                    }
                    key
                }
            });
        materials.push((
            key,
            CookedMaterial {
                tint: material.tint,
                uv_scale: material.uv_scale,
                base_color,
                alpha_factor: material.alpha_factor,
                alpha: material.alpha,
                double_sided: material.double_sided,
                source,
            },
        ));
    }
    let mesh = CookedMesh {
        vertices: imported.vertices.clone(),
        indices,
        submeshes: keys,
        levels,
        source,
    };
    (mesh, materials, embedded)
}

/// The stamp a cooked file carries, from its header: after the magic and version, at
/// `offset`; `None` if the file is missing or shorter.
fn stamp_of(path: &Path, offset: usize) -> Option<u64> {
    let bytes = std::fs::read(path).ok()?;
    let stamp = bytes.get(offset..offset + 8)?;
    Some(u64::from_le_bytes(stamp.try_into().ok()?))
}

/// Where a cooked mesh's and a cooked material's stamp is.
const MESH_STAMP_OFFSET: usize = 24;
const MATERIAL_STAMP_OFFSET: usize = 12;

/// Whether a cooked prop is current: its mesh and every material it names carry `stamp`, and
/// the images embedded in its `.glb` are cooked.
fn is_current(cooked_root: &Path, mesh_path: &Path, stamp: u64) -> bool {
    if stamp_of(mesh_path, MESH_STAMP_OFFSET) != Some(stamp) {
        return false;
    }
    let Some(mesh) = std::fs::read(mesh_path)
        .ok()
        .and_then(|bytes| CookedMesh::decode(&bytes).ok())
    else {
        return false;
    };
    mesh.submeshes.iter().all(|key| {
        let Ok(path) = resolve(cooked_root, key) else {
            return false;
        };
        if stamp_of(&path, MATERIAL_STAMP_OFFSET) != Some(stamp) {
            return false;
        }
        // an embedded image's cooked texture, under the kind's folder
        let texture = std::fs::read(&path)
            .ok()
            .and_then(|bytes| CookedMaterial::decode(&bytes).ok())
            .and_then(|material| material.base_color);
        texture.is_none_or(|texture| {
            !texture.starts_with(&format!("{PROPS}/"))
                || resolve(cooked_root, &cooked_texture_key(&texture))
                    .is_ok_and(|path| path.is_file())
        })
    })
}

/// Cooks every prop kind under `assets_root` into `cooked_root` whose files are missing or
/// stale (`force`: all of them). Returns the kinds and how many were cooked.
pub fn cook_props(
    assets_root: &Path,
    cooked_root: &Path,
    force: bool,
) -> Result<(Vec<String>, usize), CookError> {
    let kinds = prop_kinds(assets_root)?;
    let mut cooked = 0;
    for kind in &kinds {
        let source_key = prop_source_key(kind);
        let error =
            |what: &'static str, key: &str, path: Option<&Path>, reason: String| CookError {
                kind: what,
                key: key.to_owned(),
                path: path.map(Path::to_path_buf),
                reason,
            };
        let source_path = resolve(assets_root, &source_key)
            .map_err(|e| error("prop", &source_key, None, e.to_string()))?;
        let source = std::fs::read(&source_path)
            .map_err(|e| error("prop", &source_key, Some(&source_path), e.to_string()))?;
        let stamp = prop_stamp(&source);
        let mesh_key = prop_mesh_key(kind);
        let mesh_path = resolve(cooked_root, &mesh_key)
            .map_err(|e| error("prop mesh", &mesh_key, None, e.to_string()))?;
        // current: the mesh and every material it names carry the source's stamp. Checked
        // before importing, so an up-to-date prop costs no simplification
        if !force && is_current(cooked_root, &mesh_path, stamp) {
            continue;
        }
        let imported = import_glb(&source, &source_key)
            .map_err(|e| error("prop", &source_key, Some(&source_path), e.reason))?;
        let (mesh, materials, embedded) = cooked_prop(kind, &imported, stamp);
        // a texture named by URI must be a source the textures' sweep cooks
        for (key, material) in &materials {
            if let Some(texture) = &material.base_color
                && !embedded.iter().any(|(embedded, _)| embedded == texture)
                && !resolve(assets_root, texture).is_ok_and(|path| path.is_file())
            {
                return Err(error(
                    "prop",
                    &source_key,
                    Some(&source_path),
                    format!("material {key:?} names the texture {texture:?}, which is no file"),
                ));
            }
        }
        for (key, png) in &embedded {
            // cooked for its use: masked if a masked material names it (milestone 11)
            let cutoff = materials
                .iter()
                .find_map(|(_, material)| match material.alpha {
                    MaterialAlpha::Mask { cutoff } if material.base_color.as_ref() == Some(key) => {
                        Some(cutoff)
                    }
                    _ => None,
                });
            let cooked = match cutoff {
                Some(cutoff) => cook_masked_texture(
                    png,
                    cutoff,
                    texture_stamp(png, TextureUse::Masked { cutoff }),
                ),
                None => cook_color_texture(png, texture_stamp(png, TextureUse::Opaque)),
            }
            .map_err(|e| error("embedded texture", key, Some(&source_path), e.to_string()))?;
            let cooked_key = cooked_texture_key(key);
            let path = resolve(cooked_root, &cooked_key)
                .map_err(|e| error("cooked texture", &cooked_key, None, e.to_string()))?;
            write_atomically(&path, &cooked.encode())
                .map_err(|e| error("cooked texture", &cooked_key, Some(&path), e.to_string()))?;
        }
        let mut material_paths = Vec::new();
        for (key, material) in materials {
            let path = resolve(cooked_root, &key)
                .map_err(|e| error("prop material", &key, None, e.to_string()))?;
            material_paths.push((key, path, material));
        }
        for (key, path, material) in material_paths {
            write_atomically(&path, &material.encode())
                .map_err(|e| error("prop material", &key, Some(&path), e.to_string()))?;
        }
        write_atomically(&mesh_path, &mesh.encode())
            .map_err(|e| error("prop mesh", &mesh_key, Some(&mesh_path), e.to_string()))?;
        log::info!(
            "cooked prop {kind}: {} vertices, {} submesh(es), levels (triangles, error): {}",
            mesh.vertices.len(),
            mesh.submeshes.len(),
            mesh.levels
                .iter()
                .map(|level| {
                    let triangles: u32 = level.ranges.iter().map(|r| (r.end - r.start) / 3).sum();
                    format!("({triangles}, {:.3} m)", level.error)
                })
                .collect::<Vec<_>>()
                .join(" ")
        );
        cooked += 1;
    }
    Ok((kinds, cooked))
}

#[cfg(test)]
mod tests {
    use rol_cooked::keys::prop_material_key;

    use super::*;
    use crate::cook::tests::scratch_dir;

    /// The test props cook to meshes and materials that read back; a second cooking writes
    /// nothing; a changed source, or force, cooks again.
    #[test]
    fn the_test_props_cook_and_only_stale_ones_again() {
        let (assets, cooked) = (scratch_dir("props-assets"), scratch_dir("props-cooked"));
        write_test_props(&assets);
        let (kinds, count) = cook_props(&assets, &cooked, false).expect("cooks");
        assert_eq!(kinds, ["bush", "rock", "tree"]);
        assert_eq!(count, 3);
        let read = |key: &str| std::fs::read(resolve(&cooked, key).expect("key")).expect("a file");
        let tree = CookedMesh::decode(&read(&prop_mesh_key("tree"))).expect("a mesh");
        assert_eq!(
            tree.submeshes,
            [
                prop_material_key("tree", "bark"),
                prop_material_key("tree", "leaves")
            ]
        );
        // changed by design (milestone 11, D4 (b)): the leaf cards cannot be reduced, so the
        // chain is short (its real last level is the impostor)
        assert!(tree.levels.len() >= 2, "{} levels", tree.levels.len());
        assert_eq!(tree.levels[0].error, 0.0);
        assert!(
            tree.levels
                .windows(2)
                .all(|pair| pair[1].error >= pair[0].error)
        );
        // changed by design (milestone 10): the leaves name their texture, the tint is white;
        // changed by design (milestone 11): the leaf texture, masked at 0.5 and double-sided
        let leaves = CookedMaterial::decode(&read(&tree.submeshes[1])).expect("a material");
        assert_eq!(leaves.tint, [1.0, 1.0, 1.0]);
        assert_eq!(leaves.base_color.as_deref(), Some("textures/leaves.png"));
        assert_eq!(leaves.alpha, MaterialAlpha::Mask { cutoff: 0.5 });
        assert!(leaves.double_sided);
        let bark = CookedMaterial::decode(&read(&tree.submeshes[0])).expect("a material");
        assert_eq!(
            (bark.alpha, bark.double_sided),
            (MaterialAlpha::Opaque, false)
        );
        assert_eq!(cook_props(&assets, &cooked, false).expect("cooks").1, 0);
        assert_eq!(cook_props(&assets, &cooked, true).expect("cooks").1, 3);
        // a changed source: only that kind
        let mut rock = crate::props::rock();
        rock.materials[0].base_color = [0.5, 0.5, 0.5, 1.0];
        std::fs::write(
            resolve(&assets, "props/rock.glb").expect("key"),
            crate::glb::write_glb(&rock),
        )
        .expect("write");
        assert_eq!(cook_props(&assets, &cooked, false).expect("cooks").1, 1);
        // a missing material file: its kind again
        std::fs::remove_file(resolve(&cooked, &tree.submeshes[0]).expect("key")).expect("remove");
        assert_eq!(cook_props(&assets, &cooked, false).expect("cooks").1, 1);
    }

    /// The test props and the textures they name, under `assets`.
    fn write_test_props(assets: &Path) {
        std::fs::create_dir_all(assets.join(PROPS)).expect("directory");
        std::fs::create_dir_all(assets.join(rol_cooked::keys::TEXTURES)).expect("directory");
        for (key, bytes) in crate::props::test_props() {
            std::fs::write(resolve(assets, key).expect("key"), bytes).expect("write");
        }
        for (key, rgba) in crate::textures::generated() {
            let png = crate::png_image::encode_rgba_png(
                crate::textures::SIDE,
                crate::textures::SIDE,
                &rgba,
            );
            std::fs::write(resolve(assets, &key).expect("key"), png).expect("write");
        }
    }

    /// `[check: gltf texture import tests]` (milestone 10): an image embedded in a `.glb` is
    /// cooked under its kind's key and its material names it; a material naming a texture
    /// file that is not there is refused naming the prop and the texture.
    #[test]
    fn embedded_images_are_cooked_and_missing_textures_refused() {
        use crate::glb::GlbImage;
        use rol_cooked::CookedTexture;

        let (assets, cooked) = (
            scratch_dir("embedded-assets"),
            scratch_dir("embedded-cooked"),
        );
        write_test_props(&assets);
        let mut rock = crate::props::rock();
        let png = crate::png_image::encode_rgba_png(8, 8, &[120; 256]);
        rock.materials[0].base_color_texture = Some(GlbImage::Embedded {
            name: "Moss Patch".into(),
            png,
        });
        let rock_path = resolve(&assets, "props/rock.glb").expect("key");
        std::fs::write(&rock_path, crate::glb::write_glb(&rock)).expect("write");
        cook_props(&assets, &cooked, false).expect("cooks");
        let read = |key: &str| std::fs::read(resolve(&cooked, key).expect("key")).expect("a file");
        let stone =
            CookedMaterial::decode(&read(&prop_material_key("rock", "stone"))).expect("a material");
        assert_eq!(
            stone.base_color.as_deref(),
            Some("props/rock/moss-patch.png")
        );
        let texture =
            CookedTexture::decode(&read("props/rock/moss-patch.texture")).expect("a texture");
        assert_eq!((texture.width, texture.height), (8, 8));
        // the cooked texture gone: the kind is cooked again
        std::fs::remove_file(resolve(&cooked, "props/rock/moss-patch.texture").expect("key"))
            .expect("remove");
        assert_eq!(cook_props(&assets, &cooked, false).expect("cooks").1, 1);
        // a texture file that is not there
        rock.materials[0].base_color_texture =
            Some(GlbImage::Uri("../textures/missing.png".into()));
        std::fs::write(&rock_path, crate::glb::write_glb(&rock)).expect("write");
        let error = cook_props(&assets, &cooked, false).expect_err("missing texture");
        let message = error.to_string();
        assert!(
            message.contains("props/rock.glb") && message.contains("textures/missing.png"),
            "{message}"
        );
    }

    /// The same source gives the same bytes; a mesh too large for 16-bit indices is cooked
    /// with 32-bit ones (D19 (a)).
    #[test]
    fn cooking_is_deterministic_and_large_meshes_get_wide_indices() {
        let (key, bytes) = &crate::props::test_props()[1];
        assert_eq!(*key, "props/tree.glb");
        let cook = || {
            let imported = import_glb(bytes, key).expect("imports");
            cooked_prop("tree", &imported, prop_stamp(bytes)).0.encode()
        };
        assert!(cook() == cook());
        let mut large = import_glb(bytes, key).expect("imports");
        let extra = large.vertices[0];
        large.vertices.resize(70_000, extra);
        large.submeshes[0].1.extend_from_slice(&[0, 69_999, 1]);
        let (mesh, ..) = cooked_prop("tree", &large, 1);
        assert_eq!(mesh.index_width(), 4);
        assert_eq!(CookedMesh::decode(&mesh.encode()), Ok(mesh));
    }

    /// `[check: foliage levels tests]` (D4 (b)): the tree's leaf cards stay in every level of
    /// its chain, only the trunk is simplified, and each level's error is measured (growing).
    #[test]
    fn the_leaf_cards_stay_in_every_level() {
        let (key, bytes) = &crate::props::test_props()[1];
        let imported = import_glb(bytes, key).expect("imports");
        let cards = imported.submeshes[1].1.len() as u32;
        assert_eq!(cards / 6, crate::props::TREE_CARDS, "two triangles a card");
        let (mesh, ..) = cooked_prop("tree", &imported, 1);
        assert!(mesh.levels.len() >= 2, "{} levels", mesh.levels.len());
        let trunk0 = mesh.levels[0].ranges[0].len();
        for (index, level) in mesh.levels.iter().enumerate() {
            assert_eq!(
                level.ranges[1].len() as u32,
                cards,
                "level {index} keeps every card"
            );
            if index > 0 {
                assert!(
                    level.ranges[0].len() < trunk0,
                    "level {index}: the trunk is simplified"
                );
            }
        }
        assert_eq!(mesh.levels[0].error, 0.0);
        assert!(
            mesh.levels
                .windows(2)
                .all(|pair| pair[1].error >= pair[0].error)
        );
        // the bush: its cards alone, whatever its chain
        let (key, bytes) = &crate::props::test_props()[2];
        let bush = import_glb(bytes, key).expect("imports");
        let (mesh, ..) = cooked_prop("bush", &bush, 1);
        assert!(
            mesh.levels
                .iter()
                .all(|level| level.ranges[0].len() as u32 == crate::props::BUSH_CARDS * 6)
        );
    }
}
