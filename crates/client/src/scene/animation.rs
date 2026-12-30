//! Samples cooked clips and resolves rigs in parent order. Anchors use the posed node
//! transforms, and weighted vertices use the palette in the GLB's joint order.

use std::collections::BTreeMap;

use glam::{Mat4, Quat, Vec3, Vec4};
use rol_cooked::character::{
    Anchor, Clip, CookedCharacter, Interpolation, Key, Role, Track, Transform,
};

use crate::render::skin::JointMatrix;
use crate::render::{Bounds, DrawKind, MaterialId, MeshId, MeshPlacement, transformed_bounds};

use super::batch::MeshBatchBuilder;

pub struct MeshParts {
    pub mesh: MeshId,
    pub materials: Vec<MaterialId>,
}

impl MeshParts {
    pub(super) fn push(&self, batch: &mut MeshBatchBuilder, model: Mat4, palette: u32) {
        for (part, &material) in self.materials.iter().enumerate() {
            batch.push(
                DrawKind::Object,
                self.mesh,
                part as u32,
                material,
                MeshPlacement {
                    model,
                    palette,
                    tint: Vec4::ZERO,
                    fade: 1.0,
                },
            );
        }
    }
}

pub struct CharacterAssets {
    pub player: CharacterVisual,
    pub monsters: [CharacterVisual; 2],
    pub held: BTreeMap<u16, (MeshParts, Bounds)>,
}

pub struct CharacterVisual {
    pub(super) asset: CookedCharacter,
    pub(super) mesh: MeshParts,
    influences: JointBounds,
    pub(super) camera_height: f32,
}

impl CharacterVisual {
    pub fn new(asset: CookedCharacter, mesh: MeshParts) -> Self {
        let influences = JointBounds::new(&asset);
        let mut pose = Pose::default();
        pose.rest(&asset);
        let camera_height = pose.anchor(asset.camera).w_axis.y;
        Self {
            asset,
            mesh,
            influences,
            camera_height,
        }
    }

    pub fn supports(&self, binding: &super::effects::ClipBinding) -> bool {
        binding.resolve(&self.asset).is_some()
    }

    pub(super) fn place_loop(
        &self,
        pose: &mut Pose,
        feet: Vec3,
        yaw: f32,
        motion: Option<f32>,
        time: f32,
        palettes: &mut Vec<JointMatrix>,
    ) -> PlacedMesh {
        let (role, time) = match motion {
            Some(distance) => (
                Role::Walk,
                distance / self.asset.walk_stride * self.asset.clip(Role::Walk).duration,
            ),
            None => (Role::Idle, time),
        };
        pose.sample(
            &self.asset,
            role,
            time.rem_euclid(self.asset.clip(role).duration),
        );
        self.place(pose, feet, yaw, palettes)
    }

    pub(super) fn place(
        &self,
        pose: &Pose,
        feet: Vec3,
        yaw: f32,
        palettes: &mut Vec<JointMatrix>,
    ) -> PlacedMesh {
        let actor = Mat4::from_translation(feet) * Mat4::from_rotation_y(yaw);
        let model = actor * matrix(self.asset.mesh_bind);
        PlacedMesh {
            actor,
            model,
            bounds: pose.bounds(&self.influences, model),
            palette: pose.append_palette(palettes),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PlacedMesh {
    actor: Mat4,
    pub model: Mat4,
    pub bounds: Bounds,
    pub palette: u32,
}

impl PlacedMesh {
    pub fn anchor_position(self, pose: &Pose, anchor: Anchor) -> Vec3 {
        (self.actor * pose.anchor(anchor)).w_axis.truncate()
    }

    pub fn attach(self, pose: &Pose, anchor: Anchor, bounds: Bounds) -> Self {
        let model = self.actor * pose.anchor(anchor);
        Self {
            model,
            bounds: transformed_bounds(model, bounds),
            palette: 0,
            ..self
        }
    }
}

pub(super) fn camera_hides_own(hidden: bool, distance: f32) -> bool {
    if hidden {
        distance <= 1.1
    } else {
        distance < 1.0
    }
}

pub fn matrix(transform: Transform) -> Mat4 {
    Mat4::from_scale_rotation_translation(
        Vec3::splat(transform.scale),
        Quat::from_array(transform.rotation).normalize(),
        Vec3::from(transform.translation),
    )
}

#[derive(Default)]
pub struct Pose {
    locals: Vec<Transform>,
    nodes: Vec<Mat4>,
    skin: Vec<JointMatrix>,
}

impl Pose {
    pub fn rest(&mut self, asset: &CookedCharacter) {
        self.reset_locals(asset);
        self.resolve(asset);
    }

    pub fn sample(&mut self, asset: &CookedCharacter, role: Role, time: f32) {
        self.sample_clip(asset, asset.clip(role), time);
    }

    pub(super) fn sample_clip(&mut self, asset: &CookedCharacter, clip: &Clip, time: f32) {
        self.reset_locals(asset);
        let time = time.clamp(0.0, clip.duration);
        for channel in &clip.channels {
            let local = &mut self.locals[usize::from(channel.node)];
            let interpolation = channel.interpolation;
            match &channel.track {
                Track::Translation(keys) => {
                    local.translation = sample_key(keys, interpolation, time, |a, b, amount| {
                        Vec3::from(a).lerp(Vec3::from(b), amount).to_array()
                    });
                }
                Track::Rotation(keys) => {
                    local.rotation = sample_key(keys, interpolation, time, |a, b, amount| {
                        Quat::from_array(a)
                            .normalize()
                            .slerp(Quat::from_array(b).normalize(), amount)
                            .to_array()
                    });
                }
                Track::Scale(keys) => {
                    local.scale = sample_key(keys, interpolation, time, |a, b, amount| {
                        a + (b - a) * amount
                    });
                }
            }
        }
        self.resolve(asset);
    }

    fn reset_locals(&mut self, asset: &CookedCharacter) {
        self.locals.clear();
        self.locals.extend(asset.nodes.iter().map(|node| node.rest));
    }

    fn resolve(&mut self, asset: &CookedCharacter) {
        self.nodes.clear();
        for (node, local) in asset.nodes.iter().zip(&self.locals) {
            let parent = node
                .parent
                .map_or(Mat4::IDENTITY, |index| self.nodes[usize::from(index)]);
            self.nodes.push(parent * matrix(*local));
        }
        // The renderer places the mesh with mesh_bind. Convert the posed joints back to
        // mesh space first, so this transform is applied once when drawing the character.
        let mesh_from_model = matrix(asset.mesh_bind).inverse();
        self.skin.clear();
        self.skin.extend(asset.joints.iter().map(|joint| {
            let model_from_joint = self.nodes[usize::from(joint.node)];
            (mesh_from_model * model_from_joint * Mat4::from_cols_array(&joint.inverse_bind))
                .to_cols_array_2d()
        }));
    }

    pub fn anchor(&self, anchor: Anchor) -> Mat4 {
        self.nodes[usize::from(anchor.node)] * matrix(anchor.offset)
    }

    pub fn append_palette(&self, out: &mut Vec<JointMatrix>) -> u32 {
        let first = u32::try_from(out.len()).expect("the frame has fewer than 2^32 joints");
        out.extend_from_slice(&self.skin);
        first
    }

    pub fn bounds(&self, influences: &JointBounds, model: Mat4) -> Bounds {
        // A weighted vertex stays inside the union of the bounds of all the joints it
        // blends. Transform those little boxes instead of skinning every vertex on CPU.
        self.skin
            .iter()
            .zip(&influences.0)
            .filter_map(|(matrix, bounds)| {
                bounds.map(|bounds| {
                    transformed_bounds(model * Mat4::from_cols_array_2d(matrix), bounds)
                })
            })
            .reduce(union)
            .expect("a checked mesh gives at least one joint a positive weight")
    }
}

pub struct JointBounds(Vec<Option<Bounds>>);

impl JointBounds {
    pub fn new(asset: &CookedCharacter) -> Self {
        let mut bounds = vec![None; asset.joints.len()];
        for (vertex, weights) in asset.mesh.vertices.iter().zip(&asset.weights) {
            let point = Vec3::from(vertex.position);
            for (&joint, weight) in weights.joints.iter().zip(weights.weights) {
                if weight > 0.0 {
                    let entry = &mut bounds[usize::from(joint)];
                    *entry =
                        Some(entry.map_or((point, point), |bounds| union(bounds, (point, point))));
                }
            }
        }
        Self(bounds)
    }
}

fn union(a: Bounds, b: Bounds) -> Bounds {
    (a.0.min(b.0), a.1.max(b.1))
}

fn sample_key<T: Copy>(
    keys: &[Key<T>],
    mode: Interpolation,
    time: f32,
    blend: impl Fn(T, T, f32) -> T,
) -> T {
    let right = keys.partition_point(|key| key.time <= time);
    let left = right.saturating_sub(1);
    let a = keys[left];
    if right == 0 || right == keys.len() || mode == Interpolation::Step {
        return a.value;
    }
    let b = keys[right];
    blend(a.value, b.value, (time - a.time) / (b.time - a.time))
}

#[cfg(test)]
pub(crate) mod tests;
