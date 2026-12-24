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

/// The key of a cell's file.
pub fn cell_key(region: &str, cell: rol_world::CellCoord) -> String {
    format!("{region}/cell_{}_{}.cell", cell.x, cell.z)
}

/// The key of a region's horizon map.
pub fn horizon_key(region: &str) -> String {
    format!("{region}/region.horizon")
}

/// The directory of the props' sources under the asset root, and of their cooked files
/// under the cooked root.
pub const PROPS: &str = "props";

/// The key of a prop kind's source: `props/<kind>.glb` under the asset root.
pub fn prop_source_key(kind: &str) -> String {
    format!("{PROPS}/{kind}.glb")
}

/// The key of a prop kind's cooked mesh, under the cooked root.
pub fn prop_mesh_key(kind: &str) -> String {
    format!("{PROPS}/{kind}.mesh")
}

/// The key of a prop kind's cooked material `material`, under the cooked root.
pub fn prop_material_key(kind: &str, material: &str) -> String {
    format!("{PROPS}/{kind}/{material}.material")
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
    use rol_world::CellCoord;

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
        let cell = cell_key(REGION, CellCoord::new(-3, 12));
        assert_eq!(cell, "region/cell_-3_12.cell");
        assert_eq!(prop_mesh_key("tree"), "props/tree.mesh");
        assert_eq!(
            prop_material_key("tree", "bark"),
            "props/tree/bark.material"
        );
        for key in [
            manifest_key(REGION),
            horizon_key(REGION),
            cell,
            prop_source_key("rock"),
            prop_mesh_key("rock"),
            prop_material_key("rock", "stone"),
        ] {
            assert!(resolve(root, &key).is_ok(), "{key}");
        }
    }
}
