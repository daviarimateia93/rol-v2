//! Reading cooked props (milestone 9): a prop kind's cooked mesh and materials, read from the
//! cooked root (`rol-cooked`'s formats, written by the cooker), checked, and registered with
//! the renderer as one mesh (a part per level and submesh) and a material per submesh. Since
//! milestone 10 a material names its base color texture: the asset table
//! (`super::streaming::assets`) loads each texture once, shared by every material naming it,
//! and registers a kind's materials once their textures are there ([`load_prop_texture`]
//! reads one on a loader thread).
//!
//! The streamer loads them on its loader threads (`super::streaming`): reading and decoding
//! the files and building the mesh's vertices there ([`load_prop_kind`]), registering them on
//! the frame thread. The bytes come through an [`AssetSource`], the mirror of the cells'
//! `CellSource`: loose cooked files today, packages later (milestone 33), without touching
//! the streamer.
//!
//! Since milestone 11 a kind may have an **impostor** (`props/<kind>.impostor` and its two
//! atlases): read with the kind on the loader thread, registered and freed with it. A kind
//! without the file has none (and is drawn as its mesh at every distance).

use std::fmt;
use std::path::PathBuf;

use rol_cooked::keys::{cooked_texture_key, prop_impostor_key, prop_mesh_key, resolve};
use rol_cooked::{CookedImpostor, CookedMaterial, CookedMesh, CookedTexture, MaterialAlpha};

use crate::render::{
    AlphaMode, Bounds, ImpostorData, Material, MeshData, Registrar, TextureData, TextureId, Vertex,
    bounds_of,
};
use crate::scene::props::PropKindDrawn;

/// Where assets' bytes come from (milestone 9, D10 (b), expert review): the cooked files
/// today, packages later. `Send + Sync`: the loader threads share it.
pub trait AssetSource: Send + Sync + 'static {
    /// The bytes of the asset `key` names.
    fn read(&self, key: &str) -> Result<Vec<u8>, String>;
    /// What `key` is read from, for errors.
    fn file(&self, key: &str) -> String;
    /// Whether the asset `key` names is there at all (milestone 11: a kind without an impostor
    /// has no impostor file, which is not an error; any other failure to read one is).
    fn contains(&self, key: &str) -> bool {
        self.read(key).is_ok()
    }
}

/// The cooked files under a root (`target/cooked/`).
pub struct CookedFiles {
    pub root: PathBuf,
}

impl AssetSource for CookedFiles {
    fn read(&self, key: &str) -> Result<Vec<u8>, String> {
        let path = resolve(&self.root, key).map_err(|error| error.to_string())?;
        std::fs::read(&path).map_err(|error| error.to_string())
    }

    fn file(&self, key: &str) -> String {
        resolve(&self.root, key).map_or_else(|_| key.to_owned(), |path| path.display().to_string())
    }

    fn contains(&self, key: &str) -> bool {
        resolve(&self.root, key).is_ok_and(|path| path.exists())
    }
}

/// A prop kind that could not be loaded: its name, the file at fault and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropLoadError {
    pub kind: String,
    pub file: String,
    pub reason: String,
}

impl fmt::Display for PropLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "cannot load prop kind {:?} ({}): {}",
            self.kind, self.file, self.reason
        )
    }
}

/// A prop kind as a loader thread prepares it: its mesh (a part per level and submesh), its
/// cooked materials by key (one per submesh, in order), each level's error and the mesh's
/// bounds; registering it is left to the frame thread, once its materials' textures are
/// there.
#[derive(Debug, Clone, PartialEq)]
pub struct PropKindProducts {
    pub mesh: MeshData,
    pub materials: Vec<(String, CookedMaterial)>,
    pub level_errors: Vec<f32>,
    pub bounds: Bounds,
    /// Its impostor, if it has one (milestone 11).
    pub impostor: Option<ImpostorData>,
}

impl PropKindProducts {
    /// The GPU bytes its mesh and impostor take.
    pub fn gpu_bytes(&self) -> u64 {
        self.mesh.gpu_bytes() + self.impostor.as_ref().map_or(0, ImpostorData::gpu_bytes)
    }

    /// Registers it alone, with its own textures, each loaded by `texture` (one per material
    /// naming one, not shared): a prop the acceptance tests draw at a fixed place, before
    /// the first frame.
    pub fn register_alone(
        &self,
        registrar: &mut impl Registrar,
        mut texture: impl FnMut(&str) -> TextureData,
    ) -> PropKindDrawn {
        PropKindDrawn {
            mesh: registrar.add_mesh(&self.mesh),
            materials: self
                .materials
                .iter()
                .map(|(_, cooked)| {
                    let id = cooked
                        .base_color
                        .as_deref()
                        .map(|key| registrar.add_texture(&texture(key)));
                    registrar.add_material(material_of(cooked, id))
                })
                .collect(),
            level_errors: self.level_errors.clone(),
            bounds: self.bounds,
            impostor: self
                .impostor
                .as_ref()
                .map(|impostor| registrar.add_impostor(impostor)),
        }
    }
}

/// A cooked material as the renderer's, its base color texture `texture` (registered).
pub fn material_of(material: &CookedMaterial, texture: Option<TextureId>) -> Material {
    Material {
        base_color: texture,
        tint: material.tint.into(),
        uv_scale: material.uv_scale.into(),
        alpha: match material.alpha {
            MaterialAlpha::Opaque => AlphaMode::Opaque,
            MaterialAlpha::Mask { cutoff } => AlphaMode::Mask { cutoff },
        },
        alpha_factor: material.alpha_factor,
        double_sided: material.double_sided,
    }
}

/// A texture of a prop's material that could not be loaded: its key, the file and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextureLoadError {
    pub key: String,
    pub file: String,
    pub reason: String,
}

impl fmt::Display for TextureLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "cannot load texture {:?} ({}): {}",
            self.key, self.file, self.reason
        )
    }
}

/// Reads the cooked texture of the source texture `key` names from `source` (on a loader
/// thread): a 2D texture, every level.
pub fn load_prop_texture(
    source: &dyn AssetSource,
    key: &str,
) -> Result<TextureData, TextureLoadError> {
    let cooked_key = cooked_texture_key(key);
    let error = |reason: String| TextureLoadError {
        key: key.to_owned(),
        file: source.file(&cooked_key),
        reason,
    };
    let bytes = source.read(&cooked_key).map_err(error)?;
    let cooked = CookedTexture::decode(&bytes).map_err(|reason| error(reason.to_string()))?;
    if cooked.layers != 1 {
        return Err(error(format!(
            "{} layers, a 2D texture has one",
            cooked.layers
        )));
    }
    Ok(cooked.layer(0))
}

/// Reads prop kind `kind`'s cooked mesh and materials from `source` and prepares them (on a
/// loader thread).
pub fn load_prop_kind(
    source: &dyn AssetSource,
    kind: &str,
) -> Result<PropKindProducts, PropLoadError> {
    let error = |key: &str, reason: String| PropLoadError {
        kind: kind.to_owned(),
        file: source.file(key),
        reason,
    };
    let mesh_key = prop_mesh_key(kind);
    let bytes = source
        .read(&mesh_key)
        .map_err(|reason| error(&mesh_key, reason))?;
    let mesh = CookedMesh::decode(&bytes).map_err(|reason| error(&mesh_key, reason.to_string()))?;
    let materials = mesh
        .submeshes
        .iter()
        .map(|key| {
            let bytes = source.read(key).map_err(|reason| error(key, reason))?;
            CookedMaterial::decode(&bytes)
                .map(|material| (key.clone(), material))
                .map_err(|reason| error(key, reason.to_string()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let data = mesh_data(&mesh);
    let bounds = bounds_of(data.vertices.iter().map(|v| glam::Vec3::from(v.position)));
    Ok(PropKindProducts {
        mesh: data,
        materials,
        level_errors: mesh.levels.iter().map(|level| level.error).collect(),
        bounds,
        impostor: load_impostor(source, kind)?,
    })
}

/// Reads kind `kind`'s impostor and its atlases from `source` (milestone 11): `None` if it has
/// no impostor file; an error naming the file if the file cannot be read or is bad, or an atlas
/// is.
fn load_impostor(
    source: &dyn AssetSource,
    kind: &str,
) -> Result<Option<ImpostorData>, PropLoadError> {
    let key = prop_impostor_key(kind);
    if !source.contains(&key) {
        return Ok(None);
    }
    let error = |key: &str, reason: String| PropLoadError {
        kind: kind.to_owned(),
        file: source.file(key),
        reason,
    };
    let bytes = source.read(&key).map_err(|reason| error(&key, reason))?;
    let impostor =
        CookedImpostor::decode(&bytes).map_err(|reason| error(&key, reason.to_string()))?;
    let atlas = |key: &str| {
        load_prop_texture(source, key).map_err(|failed| PropLoadError {
            kind: kind.to_owned(),
            file: failed.file,
            reason: failed.reason,
        })
    };
    let (color, normal) = (atlas(&impostor.color)?, atlas(&impostor.normal)?);
    let side = impostor.atlas_side();
    for (name, texture) in [("color", &color), ("normal", &normal)] {
        if (texture.width, texture.height) != (side, side) {
            return Err(error(
                &key,
                format!(
                    "its {name} atlas is {} x {}, its layout needs {side} x {side}",
                    texture.width, texture.height
                ),
            ));
        }
    }
    Ok(Some(ImpostorData {
        color,
        normal,
        frames: impostor.frames,
        frame_size: impostor.frame_size,
        margin: impostor.margin,
        mip_limit: impostor.mip_limit,
        center: impostor.center.into(),
        radius: impostor.radius,
    }))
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::assets::cooked_root;
    use crate::render::Registry;

    /// The cooked test props and their impostors, cooked by the cooker once per test process.
    pub fn cooked_props() -> &'static [String] {
        static KINDS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
        KINDS.get_or_init(|| {
            // the props, then their textures (milestone 11, D2), then the impostors baked from
            // both
            crate::app::cooked::tests::cooked_textures();
            let kinds = rol_assets::prop_cook::prop_kinds(&rol_assets::asset_root())
                .expect("the prop kinds");
            rol_assets::impostor::cook_impostors(
                &cooked_root(),
                &rol_assets::impostor::IMPOSTOR_SETTINGS,
                false,
            )
            .expect("the impostors bake");
            kinds
        })
    }

    fn cooked_files() -> CookedFiles {
        cooked_props();
        CookedFiles {
            root: cooked_root(),
        }
    }

    /// The cooked test props load, their materials naming their textures (milestone 10), and
    /// each texture loads cooked from its source key.
    #[test]
    fn the_cooked_props_and_their_textures_load() {
        assert_eq!(cooked_props(), ["bush", "rock", "tree"]);
        crate::app::cooked::tests::cooked_textures();
        let products = load_prop_kind(&cooked_files(), "tree").expect("loads");
        assert_eq!(products.materials.len(), 2);
        // milestone 11: the tree's impostor loads with it, its atlases of its layout; the rock
        // has none
        let impostor = products
            .impostor
            .as_ref()
            .expect("the tree has an impostor");
        assert_eq!((impostor.color.width, impostor.frames), (512, 8));
        assert_eq!(
            impostor.normal.format,
            crate::render::texture::TextureFormat::Bc7Linear
        );
        assert_eq!(impostor.sampled_levels(), impostor.mip_limit + 1);
        let rock = load_prop_kind(&cooked_files(), "rock").expect("loads");
        assert!(rock.impostor.is_none());
        assert_eq!(products.mesh.check(), Ok(()));
        assert_eq!(products.mesh.parts.len(), products.level_errors.len() * 2);
        assert!(products.bounds.1.y > 4.5);
        let (key, leaves) = &products.materials[1];
        assert_eq!(key, "props/tree/leaves.material");
        // changed by design (milestone 11): the leaf cards' texture
        assert_eq!(leaves.base_color.as_deref(), Some("textures/leaves.png"));
        let texture = load_prop_texture(&cooked_files(), "textures/leaves.png").expect("loads");
        assert_eq!(
            texture.format,
            crate::render::texture::TextureFormat::Bc7Srgb
        );
        assert_eq!((texture.width, texture.height), (256, 256));
        let mut registry = Registry::default();
        let mut loaded = Vec::new();
        let drawn = products.register_alone(&mut registry, |key| {
            loaded.push(key.to_owned());
            texture.clone()
        });
        assert_eq!(loaded, ["textures/prop-bark.png", "textures/leaves.png"]);
        assert_eq!(drawn.materials.len(), 2);
        let impostor = drawn.impostor.expect("registered with the kind");
        assert!(registry.has_impostor(impostor));
        assert_eq!(
            registry.memory().impostors,
            products
                .impostor
                .as_ref()
                .map_or(0, ImpostorData::gpu_bytes)
        );
        let leaves = registry.material(drawn.materials[1]).expect("registered");
        assert_eq!(leaves.tint, glam::Vec3::ONE);
        // milestone 11: masked at 0.5, double-sided
        assert_eq!(leaves.alpha, AlphaMode::Mask { cutoff: 0.5 });
        assert!(leaves.double_sided);
        assert!(leaves.base_color.is_some());
        let error = load_prop_texture(&cooked_files(), "textures/missing.png").expect_err("none");
        let message = error.to_string();
        assert!(message.contains("textures/missing.texture"), "{message}");
    }

    #[test]
    fn a_missing_or_bad_prop_kind_is_an_error_naming_its_file() {
        let error = load_prop_kind(&cooked_files(), "no-such-prop").expect_err("missing");
        assert!(error.to_string().contains("no-such-prop.mesh"), "{error}");
        /// A source whose mesh is fine and whose materials are garbage.
        struct Garbled(CookedFiles);
        impl AssetSource for Garbled {
            fn read(&self, key: &str) -> Result<Vec<u8>, String> {
                if key.ends_with(".material") {
                    Ok(b"garbage".to_vec())
                } else {
                    self.0.read(key)
                }
            }
            fn file(&self, key: &str) -> String {
                self.0.file(key)
            }
        }
        let error = load_prop_kind(&Garbled(cooked_files()), "rock").expect_err("garbage");
        let message = error.to_string();
        assert!(message.contains("stone.material"), "{message}");
        assert!(message.contains("not a cooked material"), "{message}");
    }
}
