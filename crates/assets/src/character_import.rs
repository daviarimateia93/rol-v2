//! Imports a skinned GLB and its versioned annotations into the character contract.
//! GLB node indices, parent-ordered rig nodes and the glTF joint palette are distinct.

mod annotations;

use std::collections::BTreeMap;

use glam::{Mat4, Quat, Vec3};
use gltf::animation::{Interpolation as GltfInterpolation, util::ReadOutputs};
use rol_cooked::character::{
    Anchor, Channel, Clip, CookedCharacter, Interpolation, Joint, Key, RigNode, Role, SkinWeights,
    Track, Transform,
};
use rol_cooked::keys::character_material_key;
use rol_cooked::{CookedMesh, MeshLevel};

use super::import::{ImportError, ImportedMaterial, read_material, read_primitive_geometry};
use annotations::Annotations;

pub struct ImportedCharacter {
    pub character: CookedCharacter,
    pub materials: Vec<ImportedMaterial>,
}

pub fn import_character(
    bytes: &[u8],
    annotations: &[u8],
    kind: &str,
    file: &str,
    stamp: u64,
) -> Result<ImportedCharacter, ImportError> {
    let fail = |reason| ImportError {
        file: file.to_owned(),
        reason,
    };
    let annotations = Annotations::parse(annotations).map_err(fail)?;
    let glb = gltf::Gltf::from_slice(bytes).map_err(|e| fail(e.to_string()))?;
    let blob = glb
        .blob
        .as_deref()
        .ok_or_else(|| fail("expected a GLB with a binary chunk".to_owned()))?;
    if glb.buffers().any(|buffer| {
        !matches!(buffer.source(), gltf::buffer::Source::Bin) || buffer.length() > blob.len()
    }) {
        return Err(fail(
            "all buffers must fit in the GLB binary chunk".to_owned(),
        ));
    }
    let mut skins = glb.skins();
    let skin = skins
        .next()
        .filter(|_| skins.next().is_none())
        .ok_or_else(|| fail("expected exactly one skin in the GLB".to_owned()))?;
    let scene = glb
        .default_scene()
        .or_else(|| glb.scenes().next())
        .ok_or_else(|| fail("the GLB has no scene".to_owned()))?;
    let hierarchy = Hierarchy::read(scene, glb.nodes().len()).map_err(fail)?;
    let mut meshes = hierarchy
        .source_nodes
        .iter()
        .filter_map(|node| node.mesh().map(|mesh| (node, mesh)));
    let (mesh_node, mesh) = meshes
        .next()
        .filter(|(node, _)| node.skin().is_some() && meshes.next().is_none())
        .ok_or_else(|| fail("expected one skinned mesh node in the default scene".to_owned()))?;
    let mesh_node_index =
        hierarchy.indices[mesh_node.index()].expect("the mesh node is in the hierarchy");
    let mesh_bind = transform(hierarchy.world[usize::from(mesh_node_index)])
        .map_err(|error| fail(format!("mesh bind transform: {error}")))?;
    let joints = read_skin(&skin, blob, &hierarchy).map_err(fail)?;
    let camera = hierarchy.anchor(&annotations.camera).map_err(fail)?;
    let hand = hierarchy.anchor(&annotations.hand).map_err(fail)?;
    let (clips, roles) = read_clips(
        &glb.document,
        blob,
        &hierarchy,
        mesh_node_index,
        &annotations,
    )
    .map_err(fail)?;
    let geometry = read_mesh(mesh, blob, kind, file, stamp)?;
    let character = CookedCharacter {
        mesh: geometry.mesh,
        mesh_bind,
        nodes: hierarchy.nodes,
        joints,
        weights: geometry.weights,
        camera,
        hand,
        clips,
        roles,
        walk_stride: annotations.walk_stride,
    };
    character.check().map_err(|error| fail(error.to_string()))?;
    Ok(ImportedCharacter {
        character,
        materials: geometry.materials,
    })
}

struct Hierarchy<'a> {
    nodes: Vec<RigNode>,
    source_nodes: Vec<gltf::Node<'a>>,
    indices: Vec<Option<u16>>,
    world: Vec<Mat4>,
}

impl<'a> Hierarchy<'a> {
    fn read(scene: gltf::Scene<'a>, count: usize) -> Result<Self, String> {
        let mut hierarchy = Self {
            nodes: Vec::new(),
            source_nodes: Vec::new(),
            indices: vec![None; count],
            world: Vec::new(),
        };
        let mut stack: Vec<_> = scene.nodes().map(|node| (node, None)).collect();
        stack.reverse();
        while let Some((node, parent)) = stack.pop() {
            let index = u16::try_from(hierarchy.nodes.len())
                .ok()
                .filter(|&i| i != u16::MAX)
                .ok_or("too many nodes for the character format")?;
            if hierarchy.indices[node.index()].replace(index).is_some() {
                return Err(format!(
                    "node {} is reached twice in the hierarchy",
                    node.index()
                ));
            }
            let matrix = Mat4::from_cols_array_2d(&node.transform().matrix());
            let rest =
                transform(matrix).map_err(|error| format!("node {:?}: {error}", node.name()))?;
            let world = parent.map_or(Mat4::IDENTITY, |parent| {
                hierarchy.world[usize::from(parent)]
            }) * matrix;
            let children: Vec<_> = node.children().collect();
            stack.extend(children.into_iter().rev().map(|child| (child, Some(index))));
            hierarchy.nodes.push(RigNode { parent, rest });
            hierarchy.source_nodes.push(node);
            hierarchy.world.push(world);
        }
        Ok(hierarchy)
    }

    fn index(&self, node: &gltf::Node<'_>) -> Result<u16, String> {
        self.indices[node.index()]
            .ok_or_else(|| format!("node {:?} is outside the selected scene", node.name()))
    }

    fn anchor(&self, name: &str) -> Result<Anchor, String> {
        let mut matches = self
            .source_nodes
            .iter()
            .filter(|node| node.name() == Some(name));
        let node = matches
            .next()
            .filter(|_| matches.next().is_none())
            .ok_or_else(|| format!("anchor {name:?} must name one node in the selected scene"))?;
        Ok(Anchor {
            node: self.index(node)?,
            offset: Transform::IDENTITY,
        })
    }
}

fn transform(matrix: Mat4) -> Result<Transform, String> {
    if !matrix.is_finite()
        || matrix.determinant() <= 0.0
        || [
            matrix.x_axis.w,
            matrix.y_axis.w,
            matrix.z_axis.w,
            matrix.w_axis.w,
        ] != [0.0, 0.0, 0.0, 1.0]
    {
        return Err("expected a finite affine transform with positive scale".to_owned());
    }
    let (scale, rotation, translation) = matrix.to_scale_rotation_translation();
    let scale = uniform_scale(scale.to_array())?;
    let rebuilt = Mat4::from_scale_rotation_translation(Vec3::splat(scale), rotation, translation);
    if !matrix.abs_diff_eq(rebuilt, 0.0001) {
        return Err("sheared node transforms are unsupported".to_owned());
    }
    Ok(Transform {
        translation: translation.to_array(),
        rotation: rotation.normalize().to_array(),
        scale,
    })
}

fn uniform_scale([x, y, z]: [f32; 3]) -> Result<f32, String> {
    if x.is_finite() && x > 0.0 && (x - y).abs() <= x * 0.0001 && (x - z).abs() <= x * 0.0001 {
        Ok(x)
    } else {
        Err("expected positive uniform scale".to_owned())
    }
}

fn read_skin(
    skin: &gltf::Skin<'_>,
    blob: &[u8],
    hierarchy: &Hierarchy<'_>,
) -> Result<Vec<Joint>, String> {
    let reader = skin.reader(|_| Some(blob));
    let mut inverse_bind = reader.read_inverse_bind_matrices();
    if skin.inverse_bind_matrices().is_some() && inverse_bind.is_none() {
        return Err("could not read inverse bind matrices".to_owned());
    }
    let mut joints = Vec::new();
    for joint in skin.joints() {
        let matrix = match &mut inverse_bind {
            Some(matrices) => {
                Mat4::from_cols_array_2d(&matrices.next().ok_or("missing inverse bind matrix")?)
            }
            None => Mat4::IDENTITY,
        };
        joints.push(Joint {
            node: hierarchy.index(&joint)?,
            inverse_bind: matrix.to_cols_array(),
        });
    }
    if inverse_bind.is_some_and(|mut matrices| matrices.next().is_some()) {
        return Err("more inverse bind matrices than joints".to_owned());
    }
    Ok(joints)
}

struct SkinnedGeometry {
    mesh: CookedMesh,
    weights: Vec<SkinWeights>,
    materials: Vec<ImportedMaterial>,
}

fn read_mesh(
    mesh: gltf::Mesh<'_>,
    blob: &[u8],
    kind: &str,
    file: &str,
    stamp: u64,
) -> Result<SkinnedGeometry, ImportError> {
    let fail = |reason| ImportError {
        file: file.to_owned(),
        reason,
    };
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut ranges = Vec::new();
    let mut weights = Vec::new();
    let mut materials = Vec::new();
    let mut submeshes = Vec::new();
    let name = mesh.name().unwrap_or("unnamed");
    for primitive in mesh.primitives() {
        let (local_vertices, local_indices) =
            read_primitive_geometry(&primitive, Some(blob), file, name)?;
        if primitive.get(&gltf::Semantic::Joints(1)).is_some()
            || primitive.get(&gltf::Semantic::Weights(1)).is_some()
        {
            return Err(fail(format!(
                "mesh {name:?} uses more than four joint influences"
            )));
        }
        let reader = primitive.reader(|_| Some(blob));
        let joints = reader
            .read_joints(0)
            .ok_or_else(|| fail(format!("mesh {name:?} has no JOINTS_0")))?
            .into_u16();
        let influences = reader
            .read_weights(0)
            .ok_or_else(|| fail(format!("mesh {name:?} has no WEIGHTS_0")))?
            .into_f32();
        if joints.len() != local_vertices.len() || influences.len() != local_vertices.len() {
            return Err(fail(format!(
                "mesh {name:?} has a different number of vertices and influences"
            )));
        }
        for (joints, influence) in joints.zip(influences) {
            let sum: f32 = influence.iter().sum();
            if !sum.is_finite() || sum <= 0.0 || influence.iter().any(|&value| value < 0.0) {
                return Err(fail(format!("mesh {name:?} has invalid skin weights")));
            }
            weights.push(SkinWeights {
                joints,
                weights: influence.map(|value| value / sum),
            });
        }
        let vertex_base = u32::try_from(vertices.len() + local_vertices.len())
            .map_err(|_| fail("too many character vertices".to_owned()))?
            - local_vertices.len() as u32;
        let end = u32::try_from(indices.len() + local_indices.len())
            .map_err(|_| fail("too many character indices".to_owned()))?;
        ranges.push(indices.len() as u32..end);
        vertices.extend(local_vertices);
        indices.extend(local_indices.into_iter().map(|index| vertex_base + index));
        let material = read_material(&primitive.material(), Some(blob), file)?;
        let key = character_material_key(kind, &material.name);
        if let Some(known) = submeshes.iter().position(|existing| existing == &key)
            && materials[known] != material
        {
            return Err(fail(format!("different materials have the key {key:?}")));
        }
        submeshes.push(key);
        materials.push(material);
    }
    Ok(SkinnedGeometry {
        mesh: CookedMesh {
            vertices,
            indices,
            submeshes,
            levels: vec![MeshLevel { error: 0.0, ranges }],
            source: stamp,
        },
        weights,
        materials,
    })
}

fn read_clips(
    document: &gltf::Document,
    blob: &[u8],
    hierarchy: &Hierarchy<'_>,
    mesh_node: u16,
    annotations: &Annotations,
) -> Result<(Vec<Clip>, [u16; 4]), String> {
    let mut clips = Vec::new();
    let mut by_name = BTreeMap::new();
    for animation in document.animations() {
        let name = animation
            .name()
            .ok_or("all exported animations need a source name")?;
        let index = u16::try_from(clips.len()).map_err(|_| "too many animations")?;
        if by_name.insert(name, index).is_some() {
            return Err(format!("animation name {name:?} occurs more than once"));
        }
        clips.push(
            read_clip(animation, name, blob, hierarchy, mesh_node, annotations)
                .map_err(|error| format!("animation {name:?}: {error}"))?,
        );
    }
    for name in annotations.markers.keys() {
        if !by_name.contains_key(name.as_str()) {
            return Err(format!(
                "marker annotations refer to missing animation {name:?}"
            ));
        }
    }
    let mut roles = [0; 4];
    for role in Role::ALL {
        let source = &annotations.roles[role as usize];
        roles[role as usize] = *by_name.get(source.as_str()).ok_or_else(|| {
            format!(
                "role {:?} refers to missing animation {source:?}",
                role.name()
            )
        })?;
    }
    Ok((clips, roles))
}

fn read_clip(
    animation: gltf::Animation<'_>,
    name: &str,
    blob: &[u8],
    hierarchy: &Hierarchy<'_>,
    mesh_node: u16,
    annotations: &Annotations,
) -> Result<Clip, String> {
    let mut channels = Vec::new();
    let mut duration = 0.0_f32;
    for channel in animation.channels() {
        let node = hierarchy.index(&channel.target().node())?;
        if node == mesh_node {
            return Err("animating the mesh node is unsupported; animate the rig nodes".to_owned());
        }
        let interpolation = match channel.sampler().interpolation() {
            GltfInterpolation::Linear => Interpolation::Linear,
            GltfInterpolation::Step => Interpolation::Step,
            GltfInterpolation::CubicSpline => {
                return Err("CUBICSPLINE is unsupported; export LINEAR or STEP keys".to_owned());
            }
        };
        let reader = channel.reader(|_| Some(blob));
        let times: Vec<f32> = reader
            .read_inputs()
            .ok_or("could not read channel times")?
            .collect();
        let last = times.last().copied().ok_or("channel has no keys")?;
        duration = duration.max(last);
        let output = reader
            .read_outputs()
            .ok_or("could not read channel values")?;
        let track = match output {
            ReadOutputs::Translations(values) => Track::Translation(keys(&times, values, Ok)?),
            ReadOutputs::Rotations(values) => {
                Track::Rotation(keys(&times, values.into_f32(), |value| {
                    let rotation = Quat::from_array(value);
                    if !rotation.is_normalized() && (rotation.length_squared() - 1.0).abs() > 0.001
                    {
                        return Err("rotation keys must be normalized quaternions".to_owned());
                    }
                    Ok(rotation.normalize().to_array())
                })?)
            }
            ReadOutputs::Scales(values) => Track::Scale(keys(&times, values, uniform_scale)?),
            ReadOutputs::MorphTargetWeights(_) => {
                return Err("morph target animation is unsupported".to_owned());
            }
        };
        channels.push(Channel {
            node,
            interpolation,
            track,
        });
    }
    let markers = annotations.markers.get(name).cloned().unwrap_or_default();
    Ok(Clip {
        source_name: name.to_owned(),
        duration,
        channels,
        markers,
    })
}

fn keys<I, T, U>(
    times: &[f32],
    values: I,
    convert: impl Fn(T) -> Result<U, String>,
) -> Result<Vec<Key<U>>, String>
where
    I: Iterator<Item = T> + ExactSizeIterator,
{
    if times.len() != values.len() {
        return Err("different counts of key times and values".to_owned());
    }
    times
        .iter()
        .zip(values)
        .map(|(&time, value)| {
            Ok(Key {
                time,
                value: convert(value)?,
            })
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests;
