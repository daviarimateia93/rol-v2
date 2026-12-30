//! Where cooked and source files live: **logical keys** (milestone 4, D5) and the one
//! function that turns a key into a path under a root, [`resolve`], plus the keys of the
//! cooked region's files. The cooker writes and the client reads under the same keys.
//!
//! A key is relative, with `/` separators on every platform (`"textures/ground.png"`,
//! `"region/cell_0_0.cell"`): split into its components and joined with `Path::join`, so
//! no path is built by hand and a key can never leave its root. Joining paths opens no
//! file.

use std::fmt;
use std::path::{Path, PathBuf};

/// The key of the test region's directory under the cooked root.
pub const REGION: &str = "region";

/// The key of a region's manifest.
pub fn manifest_key(region: &str) -> String {
    format!("{region}/region.manifest")
}

/// The key of the file of cell `(x, z)` (its coordinate in the region's grid).
pub fn cell_key(region: &str, x: i32, z: i32) -> String {
    format!("{region}/cell_{x}_{z}.cell")
}

/// The key of a region's horizon map.
pub fn horizon_key(region: &str) -> String {
    format!("{region}/region.horizon")
}

/// The key of a region's far props (milestone 10): its cells' props drawn far away.
pub fn far_props_key(region: &str) -> String {
    format!("{region}/region.farprops")
}

/// The directory of the props' sources under the asset root, and of their cooked files
/// under the cooked root.
pub const PROPS: &str = "props";

/// The directory of character and held-item assets.
pub const CHARACTERS: &str = "characters";

pub fn character_key(kind: &str) -> String {
    format!("{CHARACTERS}/{kind}.character")
}

pub fn character_material_key(kind: &str, material: &str) -> String {
    format!("{CHARACTERS}/{kind}/{material}.material")
}

pub fn character_item_key(item: &str) -> String {
    format!("{CHARACTERS}/items/{item}.mesh")
}

/// The key of a prop kind's cooked mesh, under the cooked root.
pub fn prop_mesh_key(kind: &str) -> String {
    format!("{PROPS}/{kind}.mesh")
}

/// The key of a prop kind's cooked material `material`, under the cooked root.
pub fn prop_material_key(kind: &str, material: &str) -> String {
    format!("{PROPS}/{kind}/{material}.material")
}

/// The key of a prop kind's cooked impostor (milestone 11), under the cooked root.
pub fn prop_impostor_key(kind: &str) -> String {
    format!("{PROPS}/{kind}.impostor")
}

/// The directory of the source textures under the asset root, and of their cooked files
/// under the cooked root (milestone 10).
pub const TEXTURES: &str = "textures";

/// The key of a texture's cooked file under the cooked root, from its source's key (what the
/// scene and the materials name, milestone 4's keys): the same path with `.texture` in place
/// of the source's extension (`textures/ground.png` is cooked to `textures/ground.texture`).
pub fn cooked_texture_key(source_key: &str) -> String {
    let (folder, file) = source_key.rsplit_once('/').unwrap_or(("", source_key));
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    if folder.is_empty() {
        format!("{stem}.texture")
    } else {
        format!("{folder}/{stem}.texture")
    }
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

impl std::error::Error for AssetKeyError {}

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

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn the_region_files_have_valid_keys() {
        let root = Path::new("cooked");
        let cell = cell_key(REGION, -3, 12);
        assert_eq!(cell, "region/cell_-3_12.cell");
        assert_eq!(prop_mesh_key("tree"), "props/tree.mesh");
        assert_eq!(
            prop_material_key("tree", "bark"),
            "props/tree/bark.material"
        );
        assert_eq!(
            cooked_texture_key("textures/ground.png"),
            "textures/ground.texture"
        );
        assert_eq!(
            cooked_texture_key("props/tree/bark.v2.png"),
            "props/tree/bark.v2.texture"
        );
        assert_eq!(cooked_texture_key("a.png"), "a.texture");
        assert_eq!(
            cooked_texture_key("textures/plain"),
            "textures/plain.texture"
        );
        assert_eq!(far_props_key(REGION), "region/region.farprops");
        assert_eq!(prop_impostor_key("tree"), "props/tree.impostor");
        for key in [
            far_props_key(REGION),
            cooked_texture_key("textures/ground.png"),
            manifest_key(REGION),
            horizon_key(REGION),
            cell,
            prop_mesh_key("rock"),
            prop_material_key("rock", "stone"),
        ] {
            assert!(resolve(root, &key).is_ok(), "{key}");
        }
    }
}
