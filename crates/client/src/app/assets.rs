//! Asset files: finding them, and loading the scene's textures and the terrain's layers at
//! startup.
//!
//! The scene names assets by **logical keys** such as `"textures/ground.png"`:
//! relative, with `/` separators on every platform, and not file system paths. One
//! function, [`resolve`], turns a key into a file under the asset root; when assets
//! come from versioned packages (milestone 24), only it changes. A key is split into
//! its components and joined with `Path::join`, so no path is built by hand and a key
//! can never leave the root.
//!
//! **Two roots** (milestone 7, D2 (b)): the asset root (`assets/`, committed source data)
//! and the cooked root (`target/cooked/`, data made from source by code, never committed:
//! the region's cells, `super::cooked`). Both are found the same way and take the same
//! logical keys.
//!
//! Loading happens once, before the first frame (docs/CONVENTIONS.md, section 9):
//! both the window and the capture mode go through [`register_materials`] and
//! [`load_layers`], so captures stay deterministic. Bad data stays visible and never
//! crashes: a texture that cannot be loaded is replaced by the fallback checkerboard, with
//! an error in the log naming the file and the reason. (A cell of terrain that cannot be
//! loaded is no ground, milestone 7, D14: `super::streaming`.)

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use crate::render::terrain::{DEFAULT_LAYER_SIDE, LAYER_COUNT, LayerArray, check_layer};
use crate::render::texture::load_color_texture;
use crate::render::{Material, MaterialId, Registrar, TextureData, TextureId};
use crate::scene::MaterialDescription;

/// The workspace root, found from where this crate was built. Works with `cargo run` and
/// `cargo test` from any directory; a moved binary will need other roots (milestone 24,
/// distribution).
fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/client is two levels below the workspace root")
}

/// `assets/` at the workspace root: the committed source assets.
pub fn asset_root() -> PathBuf {
    workspace_root().join("assets")
}

/// `target/cooked/` at the workspace root: data cooked from source by code (the region's
/// cells, milestone 7), ignored by git and cleaned by `cargo clean`. The second root next
/// to [`asset_root`], resolved the same way.
pub fn cooked_root() -> PathBuf {
    workspace_root().join("target").join("cooked")
}

/// Why a key cannot name a file under the asset root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetKeyError {
    Empty,
    Absolute,
    /// An empty, `.` or `..` component, or one with `\` or `:` (which a platform
    /// could read as a separator or a drive).
    BadComponent(String),
}

impl fmt::Display for AssetKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "the asset key is empty"),
            Self::Absolute => write!(f, "asset keys are relative to the asset root"),
            Self::BadComponent(component) => write!(
                f,
                "{component:?} is not allowed in an asset key (no empty, '.' or '..' parts, \
                 no '\\' or ':')"
            ),
        }
    }
}

/// The file a logical asset key names, under `root`.
pub fn resolve(root: &Path, key: &str) -> Result<PathBuf, AssetKeyError> {
    if key.is_empty() {
        return Err(AssetKeyError::Empty);
    }
    if key.starts_with(['/', '\\']) {
        return Err(AssetKeyError::Absolute);
    }
    let mut path = root.to_path_buf();
    for component in key.split('/') {
        let bad = component.is_empty()
            || component == "."
            || component == ".."
            || component.contains(['\\', ':']);
        if bad {
            return Err(AssetKeyError::BadComponent(component.to_owned()));
        }
        path.push(component);
    }
    Ok(path)
}

/// An asset that could not be loaded as what it should be, naming what it is, the key,
/// the file and the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetLoadError {
    /// "texture", "heightmap", "splat map"...
    pub kind: &'static str,
    pub key: String,
    pub path: Option<PathBuf>,
    pub reason: String,
}

impl fmt::Display for AssetLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot load {} {:?}", self.kind, self.key)?;
        if let Some(path) = &self.path {
            write!(f, " ({})", path.display())?;
        }
        write!(f, ": {}", self.reason)
    }
}

/// Reads the file `key` names, or says why it cannot (`kind` names what it should be).
/// Returns the file's path too, for the errors found while decoding it.
fn read_asset(
    root: &Path,
    key: &str,
    kind: &'static str,
) -> Result<(PathBuf, Vec<u8>), AssetLoadError> {
    let error = |path: Option<&Path>, reason: String| AssetLoadError {
        kind,
        key: key.to_owned(),
        path: path.map(Path::to_path_buf),
        reason,
    };
    let path = resolve(root, key).map_err(|reason| error(None, reason.to_string()))?;
    let bytes = std::fs::read(&path).map_err(|reason| error(Some(&path), reason.to_string()))?;
    Ok((path, bytes))
}

/// The error for a file that was read but holds the wrong thing.
fn bad_asset(
    kind: &'static str,
    key: &str,
    path: PathBuf,
    reason: impl fmt::Display,
) -> AssetLoadError {
    AssetLoadError {
        kind,
        key: key.to_owned(),
        path: Some(path),
        reason: reason.to_string(),
    }
}

/// Reads and decodes the color texture `key` names.
pub fn load_texture(root: &Path, key: &str) -> Result<TextureData, AssetLoadError> {
    let (path, bytes) = read_asset(root, key, "texture")?;
    load_color_texture(&bytes).map_err(|reason| bad_asset("texture", key, path, reason))
}

/// The loaded texture, or the fallback checkerboard with the error in the log.
pub fn or_fallback(loaded: Result<TextureData, AssetLoadError>) -> TextureData {
    match loaded {
        Ok(texture) => texture,
        Err(error) => {
            log::error!("{error}; showing the fallback checkerboard instead");
            TextureData::fallback()
        }
    }
}

/// Loads the table's textures (each key once) and registers them, then its
/// materials, in table order, so material `i` gets the id `i` the scene already
/// uses. Returns the ids given.
pub fn register_materials(
    table: &[MaterialDescription],
    mut load: impl FnMut(&str) -> TextureData,
    registrar: &mut impl Registrar,
) -> Vec<MaterialId> {
    let mut textures: BTreeMap<&str, TextureId> = BTreeMap::new();
    for key in table.iter().filter_map(|material| material.texture) {
        if !textures.contains_key(key) {
            let texture = load(key);
            log::info!(
                "texture {key:?}: {} x {}, {} mip levels",
                texture.width,
                texture.height,
                texture.levels.len()
            );
            textures.insert(key, registrar.add_texture(&texture));
        }
    }
    table
        .iter()
        .enumerate()
        .map(|(index, description)| {
            let id = registrar.add_material(Material {
                base_color: description.texture.map(|key| textures[key]),
                tint: description.tint,
                uv_scale: description.uv_scale,
            });
            // the scene names materials by table index before registering them
            assert_eq!(
                id,
                MaterialId::from_index(index as u32),
                "material ids must equal the table's indices"
            );
            id
        })
        .collect()
}

/// The terrain's layers as one texture array: each loaded by `load`. Every layer must
/// have the size and format of the first one that loaded; a layer that fails, or does
/// not match, becomes the fallback checkerboard at the layers' size (256 x 256 if none
/// loaded), with the error in the log.
pub fn load_layers(
    keys: &[&str; LAYER_COUNT],
    mut load: impl FnMut(&str) -> Result<TextureData, AssetLoadError>,
) -> LayerArray {
    let loaded: Vec<_> = keys.iter().map(|key| load(key)).collect();
    let reference = loaded.iter().find_map(|layer| layer.as_ref().ok()).cloned();
    let (width, height) = reference
        .as_ref()
        .map_or((DEFAULT_LAYER_SIDE, DEFAULT_LAYER_SIDE), |layer| {
            (layer.width, layer.height)
        });
    let fallback = || {
        TextureData::fallback_sized(width, height)
            .expect("the layers' size comes from a valid texture")
    };
    let layers = loaded
        .into_iter()
        .enumerate()
        .map(|(index, layer)| match (layer, &reference) {
            (Ok(layer), Some(reference)) => match check_layer(index, &layer, reference) {
                Ok(()) => layer,
                Err(error) => {
                    log::error!(
                        "terrain layer {:?}: {error}; showing the fallback checkerboard instead",
                        keys[index]
                    );
                    fallback()
                }
            },
            (Ok(layer), None) => layer,
            (Err(error), _) => {
                log::error!("{error}; showing the fallback checkerboard instead");
                fallback()
            }
        })
        .collect();
    LayerArray::new(layers).expect("every layer was checked or replaced by a matching fallback")
}

#[cfg(test)]
mod tests {
    use glam::{Vec2, Vec3};

    use super::*;
    use crate::render::Registry;
    use crate::render::texture::{TextureFormat, encode_png};
    use crate::scene::Scene;

    #[test]
    fn key_resolves_to_its_components_under_the_root() {
        let root = Path::new("some").join("root");
        assert_eq!(
            resolve(&root, "textures/ground.png"),
            Ok(root.join("textures").join("ground.png"))
        );
        assert_eq!(resolve(&root, "a.png"), Ok(root.join("a.png")));
    }

    #[test]
    fn keys_that_could_leave_the_root_are_refused() {
        let root = Path::new("root");
        let cases = [
            ("", AssetKeyError::Empty),
            ("/etc/passwd", AssetKeyError::Absolute),
            ("\\windows\\x.png", AssetKeyError::Absolute),
            ("../secret.png", AssetKeyError::BadComponent("..".into())),
            (
                "textures/../../x.png",
                AssetKeyError::BadComponent("..".into()),
            ),
            (
                "textures//x.png",
                AssetKeyError::BadComponent(String::new()),
            ),
            ("textures/", AssetKeyError::BadComponent(String::new())),
            ("./x.png", AssetKeyError::BadComponent(".".into())),
            ("C:/x.png", AssetKeyError::BadComponent("C:".into())),
            (
                "textures\\x.png",
                AssetKeyError::BadComponent("textures\\x.png".into()),
            ),
        ];
        for (key, expected) in cases {
            assert_eq!(resolve(root, key), Err(expected), "{key:?}");
        }
    }

    /// A directory of its own for one test, emptied first.
    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("rol-client-tests-{}", std::process::id()))
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("textures")).expect("temporary directory");
        dir
    }

    #[test]
    fn texture_loads_from_its_key() {
        let root = scratch_dir("loads");
        let png = encode_png(
            2,
            2,
            png::ColorType::Rgb,
            png::BitDepth::Eight,
            &[9; 12],
            None,
        );
        std::fs::write(root.join("textures").join("a.png"), png).expect("write");
        let texture = load_texture(&root, "textures/a.png").expect("loads");
        assert_eq!((texture.width, texture.height), (2, 2));
        assert_eq!(texture.levels[0], [9, 9, 9, 255].repeat(4));
    }

    #[test]
    fn missing_or_bad_file_gives_the_fallback_and_an_error_naming_the_file() {
        let root = scratch_dir("fallback");
        std::fs::write(root.join("textures").join("bad.png"), b"not an image").expect("write");

        // the OS words a missing file in its own way: only our own reason is checked
        for (file, reason) in [("missing.png", None), ("bad.png", Some("not a PNG"))] {
            let key = format!("textures/{file}");
            let error = load_texture(&root, &key).expect_err("cannot load");
            let message = error.to_string();
            assert!(message.contains(&key), "{message}");
            let path = root.join("textures").join(file);
            assert!(message.contains(&path.display().to_string()), "{message}");
            if let Some(reason) = reason {
                assert!(message.contains(reason), "{message}");
            }
            assert_eq!(or_fallback(Err(error)), TextureData::fallback());
        }

        let error = load_texture(&root, "../x.png").expect_err("bad key");
        assert!(error.to_string().contains("\"../x.png\""), "{error}");
        assert_eq!(error.path, None);
    }

    fn description(texture: Option<&'static str>) -> MaterialDescription {
        MaterialDescription {
            texture,
            tint: Vec3::ONE,
            uv_scale: Vec2::ONE,
        }
    }

    #[test]
    fn registering_the_table_gives_ids_equal_to_the_indices() {
        let scene = Scene::default();
        let mut registry = Registry::default();
        let mut loaded = Vec::new();
        let ids = register_materials(
            &scene.materials,
            |key| {
                loaded.push(key.to_owned());
                TextureData::white()
            },
            &mut registry,
        );
        let expected: Vec<_> = (0..scene.materials.len() as u32)
            .map(MaterialId::from_index)
            .collect();
        assert_eq!(ids, expected);
        assert_eq!(registry.material_count(), scene.materials.len());
        // changed by design (milestone 5): the slab's ground texture left the table
        assert_eq!(loaded.len(), 2, "{loaded:?}");

        // and each material keeps its description
        for (index, material) in scene.materials.iter().enumerate() {
            let registered = registry.material(ids[index]).expect("registered");
            assert_eq!(registered.tint, material.tint);
            assert_eq!(registered.uv_scale, material.uv_scale);
            assert_eq!(registered.base_color.is_some(), material.texture.is_some());
        }
    }

    #[test]
    fn a_texture_shared_by_materials_is_loaded_once() {
        let table = [
            description(Some("textures/a.png")),
            description(None),
            description(Some("textures/a.png")),
        ];
        let mut registry = Registry::default();
        let mut loads = 0;
        register_materials(
            &table,
            |_| {
                loads += 1;
                TextureData::white()
            },
            &mut registry,
        );
        assert_eq!(loads, 1);
        let first = registry.material(MaterialId::from_index(0)).expect("0");
        let third = registry.material(MaterialId::from_index(2)).expect("2");
        assert_eq!(first.base_color, third.base_color);
        let flat = registry.material(MaterialId::from_index(1)).expect("1");
        assert_eq!(registry.bound_texture(flat), registry.white());
    }

    #[test]
    fn every_scene_texture_is_a_file_under_assets_textures() {
        let root = asset_root();
        let scene = Scene::default();
        let materials = scene.materials.iter().filter_map(|m| m.texture);
        for key in materials.chain(scene.terrain.layers) {
            let path = resolve(&root, key).expect("a valid key");
            assert!(path.starts_with(root.join("textures")), "{key}");
            assert!(path.is_file(), "{key} names no file: {}", path.display());
        }
    }

    fn color_texture(side: u32) -> TextureData {
        TextureData::from_rgba8(
            side,
            side,
            TextureFormat::Rgba8Srgb,
            vec![99; (side * side * 4) as usize],
        )
        .expect("valid")
    }

    #[test]
    fn a_layer_that_fails_or_does_not_match_becomes_the_fallback_at_the_layers_size() {
        let keys = ["a", "b", "c", "d"];
        let layers = load_layers(&keys, |key| match key {
            "b" => Err(AssetLoadError {
                kind: "texture",
                key: key.to_owned(),
                path: None,
                reason: "missing".into(),
            }),
            "c" => Ok(color_texture(64)),
            _ => Ok(color_texture(128)),
        });
        let fallback = TextureData::fallback_sized(128, 128).expect("valid");
        assert_eq!(layers.layers()[0], color_texture(128));
        assert_eq!(layers.layers()[1], fallback, "a missing layer");
        assert_eq!(layers.layers()[2], fallback, "a layer of another size");
        assert_eq!(layers.layers()[3], color_texture(128));

        // with no layer at all, the fallback is 256 x 256
        let layers = load_layers(&keys, |key| {
            Err(AssetLoadError {
                kind: "texture",
                key: key.to_owned(),
                path: None,
                reason: "missing".into(),
            })
        });
        assert_eq!(layers.first().width, DEFAULT_LAYER_SIDE);
        assert_eq!(
            layers.first(),
            &TextureData::fallback_sized(256, 256).expect("valid")
        );
    }

    /// The terrain's layers load from the committed files without falling back to anything.
    #[test]
    fn the_terrain_layers_load_from_the_committed_files() {
        let root = asset_root();
        for key in crate::scene::TerrainDescription::test_region().layers {
            let layer = load_texture(&root, key).expect("the layer loads");
            assert_eq!((layer.width, layer.height), (256, 256), "{key}");
        }
    }

    /// Milestone 7: the cooked root sits next to the asset root, under `target/`, which git
    /// ignores.
    #[test]
    fn the_cooked_root_is_under_target_next_to_the_asset_root() {
        let (assets, cooked) = (asset_root(), cooked_root());
        assert_eq!(assets.parent(), cooked.parent().and_then(Path::parent));
        assert!(cooked.ends_with(Path::new("target").join("cooked")));
        let ignored = std::fs::read_to_string(workspace_root().join(".gitignore"))
            .expect("the workspace has a .gitignore");
        assert!(
            ignored.lines().any(|line| line.trim() == "/target"),
            "{ignored}"
        );
    }

    /// Files the operating system leaves in folders (Finder's `.DS_Store`, Windows'
    /// `Thumbs.db`): never assets. No asset may be a hidden file.
    fn is_os_file(path: &Path) -> bool {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with('.') || name.eq_ignore_ascii_case("Thumbs.db"))
    }

    /// Every file under `dir`, as `/`-separated paths relative to `root`, leaving
    /// out the files the operating system writes there.
    fn files_under(root: &Path, dir: &Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("readable directory") {
            let path = entry.expect("directory entry").path();
            if is_os_file(&path) {
                continue;
            }
            if path.is_dir() {
                files_under(root, &path, found);
            } else {
                let relative = path.strip_prefix(root).expect("under the root");
                let parts: Vec<_> = relative
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy().into_owned())
                    .collect();
                found.push(parts.join("/"));
            }
        }
    }

    /// CONVENTIONS 8: every asset records its source and license, in a table of
    /// `assets/README.md` whose first column is the file in backticks.
    #[test]
    fn every_asset_is_listed_with_its_source_and_license() {
        let root = asset_root();
        let readme =
            std::fs::read_to_string(root.join("README.md")).expect("assets/README.md exists");
        let rows: Vec<Vec<&str>> = readme
            .lines()
            .filter(|line| line.starts_with('|'))
            .map(|line| line.trim_matches('|').split('|').map(str::trim).collect())
            .collect();

        let mut files = Vec::new();
        files_under(&root, &root, &mut files);
        files.retain(|file| file != "README.md");
        assert!(!files.is_empty(), "no assets found in {}", root.display());
        for file in files {
            let listed = format!("`{file}`");
            let row = rows
                .iter()
                .find(|cells| cells.first() == Some(&listed.as_str()))
                .unwrap_or_else(|| panic!("{file} is not listed in assets/README.md"));
            assert!(
                row.len() >= 3 && !row[1].is_empty() && !row[2].is_empty(),
                "{file} needs a source and a license in assets/README.md"
            );
        }
    }
}
