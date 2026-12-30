use super::*;
use crate::character::IMPACT_MARKER;
use crate::{MeshLevel, MeshVertex};

fn character() -> CookedCharacter {
    let mesh = CookedMesh {
        vertices: [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]]
            .map(|position| MeshVertex {
                position,
                normal: [0.0, 0.0, 1.0],
                uv: [0.0; 2],
            })
            .into(),
        indices: vec![0, 1, 2],
        submeshes: vec!["characters/test/cloth.material".to_owned()],
        levels: vec![MeshLevel {
            error: 0.0,
            ranges: std::iter::once(0..3).collect(),
        }],
        source: 1,
    };
    let root = RigNode {
        parent: None,
        rest: Transform::IDENTITY,
    };
    let child = RigNode {
        parent: Some(0),
        rest: Transform {
            translation: [0.0, 1.0, 0.0],
            ..Transform::IDENTITY
        },
    };
    let camera = Anchor {
        node: 0,
        offset: Transform::IDENTITY,
    };
    let hand = Anchor {
        node: 1,
        offset: Transform::IDENTITY,
    };
    let clip = Clip {
        source_name: "test_swing".to_owned(),
        duration: 1.0,
        channels: vec![Channel {
            node: 1,
            interpolation: Interpolation::Linear,
            track: Track::Translation(vec![
                Key {
                    time: 0.0,
                    value: child.rest.translation,
                },
                Key {
                    time: 1.0,
                    value: [0.0, 2.0, 0.0],
                },
            ]),
        }],
        markers: vec![
            Marker {
                name: IMPACT_MARKER.to_owned(),
                time: 0.5,
            },
            Marker {
                name: "step".to_owned(),
                time: 0.5,
            },
        ],
    };
    let identity = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    let skin = SkinWeights {
        joints: [0; 4],
        weights: [1.0, 0.0, 0.0, 0.0],
    };
    CookedCharacter {
        mesh,
        mesh_bind: Transform {
            translation: [0.25, 0.0, 0.0],
            ..Transform::IDENTITY
        },
        nodes: vec![root, child],
        joints: vec![
            Joint {
                node: 1,
                inverse_bind: identity,
            },
            Joint {
                node: 0,
                inverse_bind: identity,
            },
        ],
        weights: vec![skin; 3],
        camera,
        hand,
        clips: vec![clip],
        roles: [0; 4],
        walk_stride: 2.0,
    }
}

#[test]
fn cooked_character_round_trips_palette_order_bind_and_markers() {
    let asset = character();
    let bytes = asset.encode().unwrap();
    assert_eq!(CookedCharacter::decode(&bytes).unwrap(), asset);
    assert_eq!(asset.encode().unwrap(), bytes);
    for end in 0..bytes.len() {
        assert!(
            CookedCharacter::decode(&bytes[..end]).is_err(),
            "accepted truncated file of {end} bytes"
        );
    }
}

#[test]
fn invalid_skeletons_and_clips_are_refused() {
    let asset = character();
    type InvalidCase = (&'static str, fn(&mut CookedCharacter));
    let cases: [InvalidCase; 9] = [
        ("rig node", |a| a.nodes[0].parent = Some(1)),
        ("skin joint", |a| a.joints[0].node = 2),
        ("skin joint", |a| a.joints[0].inverse_bind[0] = f32::NAN),
        ("skin weights", |a| a.weights[0].joints[0] = 2),
        ("skin weights", |a| a.weights[0].weights[0] = 0.1),
        ("animation roles", |a| a.roles[2] = 1),
        ("animation channel", |a| a.clips[0].channels[0].node = 3),
        ("animation markers", |a| a.clips[0].markers[0].time = 1.1),
        ("attack clip", |a| a.clips[0].markers.remove(0).name.clear()),
    ];
    for (what, corrupt) in cases {
        let mut bad = asset.clone();
        corrupt(&mut bad);
        assert!(
            bad.encode().unwrap_err().to_string().contains(what),
            "{what}"
        );
        let bytes = bad.encode_file().unwrap();
        assert!(
            CookedCharacter::decode(&bytes)
                .unwrap_err()
                .to_string()
                .contains(what),
            "{what}"
        );
    }
}
