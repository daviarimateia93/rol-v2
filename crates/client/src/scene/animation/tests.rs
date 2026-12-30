use rol_cooked::character::{Channel, Clip, IMPACT_MARKER, Joint, Marker, RigNode, SkinWeights};
use rol_cooked::{CookedMesh, MeshLevel, MeshVertex};

use super::*;

pub(crate) fn test_character() -> CookedCharacter {
    let transform = |x, y| Transform {
        translation: [x, y, 0.0],
        ..Transform::IDENTITY
    };
    CookedCharacter {
        mesh: CookedMesh {
            vertices: [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]]
                .map(|position| MeshVertex {
                    position,
                    normal: [0.0, 0.0, 1.0],
                    uv: [0.0; 2],
                })
                .into(),
            indices: vec![0, 1, 2],
            submeshes: vec!["character.material".to_owned()],
            levels: vec![MeshLevel {
                error: 0.0,
                ranges: std::iter::once(0..3).collect(),
            }],
            source: 0,
        },
        mesh_bind: transform(0.25, 0.0),
        nodes: vec![
            RigNode {
                parent: None,
                rest: Transform::IDENTITY,
            },
            RigNode {
                parent: Some(0),
                rest: transform(0.0, 1.0),
            },
        ],
        joints: vec![
            Joint {
                node: 1,
                inverse_bind: matrix(transform(0.25, -1.0)).to_cols_array(),
            },
            Joint {
                node: 0,
                inverse_bind: matrix(transform(0.25, 0.0)).to_cols_array(),
            },
        ],
        weights: vec![
            SkinWeights {
                joints: [0, 1, 0, 0],
                weights: [0.5, 0.5, 0.0, 0.0]
            };
            3
        ],
        camera: Anchor {
            node: 0,
            offset: transform(0.0, 1.6),
        },
        hand: Anchor {
            node: 1,
            offset: transform(0.125, 0.0),
        },
        clips: vec![Clip {
            source_name: "raise-hand".to_owned(),
            duration: 1.0,
            channels: vec![Channel {
                node: 1,
                interpolation: Interpolation::Linear,
                track: Track::Translation(vec![
                    Key {
                        time: 0.0,
                        value: [0.0, 1.0, 0.0],
                    },
                    Key {
                        time: 1.0,
                        value: [0.0, 2.0, 0.0],
                    },
                ]),
            }],
            markers: vec![Marker {
                name: IMPACT_MARKER.to_owned(),
                time: 0.5,
            }],
        }],
        roles: [0; 4],
        walk_stride: 1.0,
    }
}

#[test]
fn sampled_joints_and_sockets_match_the_reference_pose() {
    let asset = test_character();
    asset.check().unwrap();
    let mut pose = Pose::default();
    let mut palette = Vec::new();
    pose.rest(&asset);
    assert_eq!(pose.append_palette(&mut palette), 0);
    assert_eq!(palette, [Mat4::IDENTITY.to_cols_array_2d(); 2]);
    assert_eq!(
        pose.anchor(asset.camera).w_axis.truncate(),
        Vec3::new(0.0, 1.6, 0.0)
    );

    pose.sample(&asset, Role::Attack, 0.5);
    assert_eq!(pose.append_palette(&mut palette), 2);
    assert_eq!(
        Mat4::from_cols_array_2d(&palette[2]).w_axis.truncate(),
        Vec3::new(0.0, 0.5, 0.0)
    );
    assert_eq!(Mat4::from_cols_array_2d(&palette[3]), Mat4::IDENTITY);
    assert_eq!(
        pose.anchor(asset.hand).w_axis.truncate(),
        Vec3::new(0.125, 1.5, 0.0)
    );
    let bounds = pose.bounds(&JointBounds::new(&asset), matrix(asset.mesh_bind));
    assert_eq!(
        bounds,
        (Vec3::new(0.25, 0.0, 0.0), Vec3::new(1.25, 1.5, 0.0))
    );
}

#[test]
fn step_keys_hold_until_the_next_keys_time() {
    let mut asset = test_character();
    asset.clips[0].channels[0].interpolation = Interpolation::Step;
    let mut pose = Pose::default();
    pose.sample(&asset, Role::Walk, 0.999);
    assert_eq!(pose.anchor(asset.hand).w_axis.y, 1.0);
    pose.sample(&asset, Role::Walk, 1.0);
    assert_eq!(pose.anchor(asset.hand).w_axis.y, 2.0);
}
