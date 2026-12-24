//! Reading cooked props (milestone 9): a prop kind's cooked mesh and materials, read from the
//! cooked root (`rol-cooked`'s formats, written by the cooker), checked, and registered with
//! the renderer as one mesh (a part per level and submesh) and a material per submesh.

use std::path::Path;

use rol_cooked::keys::{prop_mesh_key, resolve};
use rol_cooked::{CookedMaterial, CookedMesh};

use super::assets::AssetLoadError;
use crate::render::{Material, MeshData, Registrar, Vertex, bounds_of};
use crate::scene::props::PropKindDrawn;

/// Reads `key` under `root` and decodes it with `decode`, or says why not (naming the file).
fn read<T, E: std::fmt::Display>(
    root: &Path,
    key: &str,
    kind: &'static str,
    decode: impl FnOnce(&[u8]) -> Result<T, E>,
) -> Result<T, AssetLoadError> {
    let error = |path: Option<&Path>, reason: String| AssetLoadError {
        kind,
        key: key.to_owned(),
        path: path.map(Path::to_path_buf),
        reason,
    };
    let path = resolve(root, key).map_err(|e| error(None, e.to_string()))?;
    let bytes = std::fs::read(&path).map_err(|e| error(Some(&path), e.to_string()))?;
    decode(&bytes).map_err(|e| error(Some(&path), e.to_string()))
}

/// A prop kind's cooked mesh and its materials, one per submesh, read from `root`.
pub fn read_prop_kind(
    root: &Path,
    kind: &str,
) -> Result<(CookedMesh, Vec<CookedMaterial>), AssetLoadError> {
    let mesh = read(root, &prop_mesh_key(kind), "prop mesh", CookedMesh::decode)?;
    let materials = mesh
        .submeshes
        .iter()
        .map(|key| read(root, key, "prop material", CookedMaterial::decode))
        .collect::<Result<_, _>>()?;
    Ok((mesh, materials))
}

/// A cooked mesh as the renderer's mesh: the same vertices and indices, and its parts level
/// by level, each level's submeshes in order (`PropKindDrawn::part`).
pub fn mesh_data(mesh: &CookedMesh) -> MeshData {
    MeshData {
        vertices: mesh
            .vertices
            .iter()
            .map(|vertex| Vertex {
                position: vertex.position,
                normal: vertex.normal,
                uv: vertex.uv,
            })
            .collect(),
        indices: mesh.indices.clone(),
        parts: mesh
            .levels
            .iter()
            .flat_map(|level| level.ranges.iter().cloned())
            .collect(),
    }
}

/// Registers a prop kind read by [`read_prop_kind`]: its mesh and its materials (flat: a
/// cooked material's texture is not read before milestone 10's cooked textures, D16 (b)).
pub fn register_prop_kind(
    mesh: &CookedMesh,
    materials: &[CookedMaterial],
    registrar: &mut impl Registrar,
) -> PropKindDrawn {
    let data = mesh_data(mesh);
    let bounds = bounds_of(data.vertices.iter().map(|v| glam::Vec3::from(v.position)));
    PropKindDrawn {
        mesh: registrar.add_mesh(&data),
        materials: materials
            .iter()
            .map(|material| {
                registrar.add_material(Material {
                    base_color: None,
                    tint: material.tint.into(),
                    uv_scale: material.uv_scale.into(),
                })
            })
            .collect(),
        level_errors: mesh.levels.iter().map(|level| level.error).collect(),
        bounds,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::assets::cooked_root;
    use crate::render::Registry;

    /// The cooked test props, cooked by the cooker once per test process.
    pub fn cooked_props() -> &'static [String] {
        static KINDS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
        KINDS.get_or_init(|| {
            rol_assets::prop_cook::cook_props(&rol_assets::asset_root(), &cooked_root(), false)
                .expect("the props cook")
                .0
        })
    }

    #[test]
    fn the_cooked_props_read_and_register() {
        assert_eq!(cooked_props(), ["bush", "rock", "tree"]);
        let (mesh, materials) = read_prop_kind(&cooked_root(), "tree").expect("reads");
        assert_eq!(materials.len(), 2);
        let data = mesh_data(&mesh);
        assert_eq!(data.check(), Ok(()));
        assert_eq!(data.parts.len(), mesh.levels.len() * 2);
        let mut registry = Registry::default();
        let kind = register_prop_kind(&mesh, &materials, &mut registry);
        assert_eq!(kind.materials.len(), 2);
        assert_eq!(kind.level_errors[0], 0.0);
        assert!(kind.bounds.1.y > 4.5);
        let leaves = registry.material(kind.materials[1]).expect("registered");
        assert_eq!(leaves.tint, glam::Vec3::new(0.05, 0.20, 0.05));
    }

    #[test]
    fn a_missing_prop_kind_is_an_error_naming_its_file() {
        let error = read_prop_kind(&cooked_root(), "no-such-prop").expect_err("missing");
        assert!(error.to_string().contains("no-such-prop.mesh"), "{error}");
    }
}
