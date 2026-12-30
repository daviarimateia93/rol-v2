use gltf::binary::Header;
use rol_cooked::character::IMPACT_MARKER;

use super::*;

pub(crate) const KIND: &str = "test-rig";
pub(crate) const FILE: &str = "characters/test-rig.glb";

/// A triangle with one active joint, a hierarchy whose palette order is reversed, and
/// one translation track. Both exporters can name the same action differently.
pub(crate) fn fixture(action: &str, two_skins: bool) -> Vec<u8> {
    fixture_with_animations(&[action], two_skins)
}

pub(crate) fn fixture_with_animations(actions: &[&str], two_skins: bool) -> Vec<u8> {
    let document = r#"{
        "asset": {"version": "2.0"},
        "scene": 0, "scenes": [{"nodes": [0, 2]}],
        "nodes": [
            {"name": "CameraAnchor", "children": [1]},
            {"name": "HandSocket", "translation": [0, 1, 0]},
            {"name": "Actor", "mesh": 0, "skin": 0, "translation": [0.25, 0, 0]}
        ],
        "skins": [{"joints": [1, 0]}EXTRA_SKIN],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": 0, "NORMAL": 1, "JOINTS_0": 2, "WEIGHTS_0": 3},
            "material": 0
        }]}],
        "materials": [{"name": "Cape", "alphaMode": "MASK", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
        "textures": [{"source": 0}], "images": [{"uri": "../textures/cape.png"}],
        "animations": [ANIMATIONS],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5121, "count": 3, "type": "VEC4"},
            {"bufferView": 3, "componentType": 5121, "count": 3, "type": "VEC4", "normalized": true},
            {"bufferView": 4, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0], "max": [1]},
            {"bufferView": 5, "componentType": 5126, "count": 2, "type": "VEC3"}
        ],
        "buffers": [{"byteLength": 128}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 36},
            {"buffer": 0, "byteOffset": 72, "byteLength": 12},
            {"buffer": 0, "byteOffset": 84, "byteLength": 12},
            {"buffer": 0, "byteOffset": 96, "byteLength": 8},
            {"buffer": 0, "byteOffset": 104, "byteLength": 24}
        ]
    }"#
    .replace("ANIMATIONS", &actions.iter().map(|action| {
        r#"{"name": "ACTION", "channels": [{"sampler": 0, "target": {"node": 1, "path": "translation"}}],
        "samplers": [{"input": 4, "output": 5, "interpolation": "LINEAR"}]}"#.replace("ACTION", action)
    }).collect::<Vec<_>>().join(","))
    .replace("EXTRA_SKIN", if two_skins { r#", {"joints": [0]}"# } else { "" });
    let mut bin = Vec::new();
    let mut floats =
        |values: &[f32]| bin.extend(values.iter().flat_map(|value| value.to_le_bytes()));
    floats(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    floats(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
    bin.extend_from_slice(&[0; 12]);
    bin.extend_from_slice(&[255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0]);
    bin.extend(
        [0.0_f32, 1.0, 0.0, 1.0, 0.0, 0.0, 2.0, 0.0]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    gltf::Glb {
        header: Header {
            magic: *b"glTF",
            version: 2,
            length: 0,
        },
        json: document.into_bytes().into(),
        bin: Some(bin.into()),
    }
    .to_vec()
    .unwrap()
}

pub(crate) fn annotations(action: &str) -> String {
    r#"{
        "version": 1,
        "camera": "CameraAnchor", "hand": "HandSocket", "walk_stride": 1.2,
        "roles": {"idle": "ACTION", "walk": "ACTION", "attack": "ACTION", "death": "ACTION"},
        "markers": {"ACTION": [
            {"name": "impact", "time": 0.4},
            {"name": "contact", "time": 0.4},
            {"name": "ready", "time": 0.2}
        ]}
    }"#
    .replace("ACTION", action)
}

#[test]
fn the_skinned_asset_cooks_deterministically() {
    let source = fixture("Prototype", false);
    let annotations = annotations("Prototype");
    let cook = || {
        import_character(&source, annotations.as_bytes(), KIND, FILE, 5)
            .unwrap()
            .character
    };
    let first = cook();
    assert_eq!(first.mesh.vertices[0].position, [0.0; 3]);
    assert_eq!(first.mesh_bind.translation, [0.25, 0.0, 0.0]);
    assert_eq!(first.joints[0].node, 1);
    assert_eq!(first.joints[1].node, 0);
    assert_eq!(first.joints[0].inverse_bind, Mat4::IDENTITY.to_cols_array());
    assert_eq!(first.nodes[1].parent, Some(0));
    assert_eq!((first.camera.node, first.hand.node), (0, 1));
    let bytes = first.encode().unwrap();
    assert_eq!(first, CookedCharacter::decode(&bytes).unwrap());
    assert_eq!(bytes, cook().encode().unwrap());
}

#[test]
fn an_unsupported_skin_names_its_source() {
    let result = import_character(
        &fixture("Export", true),
        annotations("Export").as_bytes(),
        KIND,
        FILE,
        5,
    );
    let error = result.err().expect("two skins must be refused").to_string();
    assert!(
        error.contains(FILE) && error.contains("exactly one skin"),
        "{error}"
    );
}

#[test]
fn equivalent_clip_annotations_cook_to_the_same_markers() {
    let cook = |name: &str| {
        import_character(
            &fixture(name, false),
            annotations(name).as_bytes(),
            KIND,
            FILE,
            5,
        )
        .unwrap()
        .character
    };
    let first = cook("BlenderAction");
    let second = cook("ExportedAction");
    for role in Role::ALL {
        let (a, b) = (first.clip(role), second.clip(role));
        assert_ne!(a.source_name, b.source_name);
        assert_eq!(a.markers, b.markers);
        assert_eq!(
            a.markers
                .iter()
                .map(|m| m.name.as_str())
                .collect::<Vec<_>>(),
            ["ready", IMPACT_MARKER, "contact"]
        );
    }
    for bad in [
        annotations("Missing"),
        annotations("Export").replace("0.4", "6.0"),
    ] {
        let error = import_character(&fixture("Export", false), bad.as_bytes(), KIND, FILE, 5)
            .err()
            .expect("invalid annotations must fail the cook");
        assert!(error.to_string().contains(FILE));
    }
}
