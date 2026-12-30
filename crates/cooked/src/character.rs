//! The cooked character contract shared by the cooker and client. Mesh vertices stay in
//! mesh space. Nodes are evaluated in parent order, while weights index the joint list in
//! the source skin's palette order.

mod codec;

use std::collections::BTreeSet;

use crate::bytes::invalid;
use crate::{CookedError, CookedMesh};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub translation: [f32; 3],
    /// Unit quaternion, in x, y, z, w order.
    pub rotation: [f32; 4],
    pub scale: f32,
}

impl Transform {
    pub const IDENTITY: Self = Self {
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: 1.0,
    };

    fn is_valid(self) -> bool {
        finite(self.translation) && unit_rotation(self.rotation) && positive(self.scale)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RigNode {
    pub parent: Option<u16>,
    pub rest: Transform,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Joint {
    pub node: u16,
    /// The inverse bind matrix, in column-major order.
    pub inverse_bind: [f32; 16],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkinWeights {
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anchor {
    pub node: u16,
    pub offset: Transform,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interpolation {
    Step,
    Linear,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key<T> {
    pub time: f32,
    pub value: T,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Track {
    Translation(Vec<Key<[f32; 3]>>),
    Rotation(Vec<Key<[f32; 4]>>),
    Scale(Vec<Key<f32>>),
}

impl Track {
    fn code(&self) -> u16 {
        match self {
            Self::Translation(_) => 0,
            Self::Rotation(_) => 1,
            Self::Scale(_) => 2,
        }
    }

    fn is_valid(&self, duration: f32) -> bool {
        match self {
            Self::Translation(keys) => valid_keys(keys, duration, finite),
            Self::Rotation(keys) => valid_keys(keys, duration, unit_rotation),
            Self::Scale(keys) => valid_keys(keys, duration, positive),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    pub node: u16,
    pub interpolation: Interpolation,
    pub track: Track,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    pub name: String,
    pub time: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub source_name: String,
    pub duration: f32,
    pub channels: Vec<Channel>,
    /// Sorted by clip time, with source order retained for simultaneous markers.
    pub markers: Vec<Marker>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Idle,
    Walk,
    Attack,
    Death,
}

impl Role {
    pub const ALL: [Self; 4] = [Self::Idle, Self::Walk, Self::Attack, Self::Death];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Walk => "walk",
            Self::Attack => "attack",
            Self::Death => "death",
        }
    }
}

pub const IMPACT_MARKER: &str = "impact";

#[derive(Debug, Clone, PartialEq)]
pub struct CookedCharacter {
    pub mesh: CookedMesh,
    /// The mesh node's transform from mesh space to character space in the source scene.
    pub mesh_bind: Transform,
    pub nodes: Vec<RigNode>,
    pub joints: Vec<Joint>,
    pub weights: Vec<SkinWeights>,
    pub camera: Anchor,
    pub hand: Anchor,
    pub clips: Vec<Clip>,
    /// Clip indices in [`Role::ALL`] order.
    pub roles: [u16; 4],
    /// Authored distance of a full walk cycle in meters.
    pub walk_stride: f32,
}

impl CookedCharacter {
    pub fn clip(&self, role: Role) -> &Clip {
        &self.clips[usize::from(self.roles[role as usize])]
    }

    /// Validate all references and numeric data before writing or using the file.
    pub fn check(&self) -> Result<(), CookedError> {
        self.mesh.check()?;
        if self.mesh.indices.is_empty()
            || self
                .mesh
                .vertices
                .iter()
                .any(|v| !finite(v.position) || !finite(v.normal) || !finite(v.uv))
        {
            return Err(invalid(
                "character mesh",
                "needs triangles and finite vertices",
            ));
        }
        if !self.mesh_bind.is_valid() {
            return Err(invalid(
                "mesh bind transform",
                "invalid translation, rotation or scale",
            ));
        }
        check_count(self.nodes.len(), "rig nodes")?;
        for (index, node) in self.nodes.iter().enumerate() {
            if node
                .parent
                .is_some_and(|parent| usize::from(parent) >= index)
                || !node.rest.is_valid()
            {
                return Err(invalid(
                    "rig node",
                    format!("invalid parent or rest transform at {index}"),
                ));
            }
        }
        let has_node = |node| usize::from(node) < self.nodes.len();
        check_count(self.joints.len(), "skin joints")?;
        let mut nodes_in_palette = BTreeSet::new();
        for joint in &self.joints {
            let matrix = joint.inverse_bind;
            if !has_node(joint.node)
                || !nodes_in_palette.insert(joint.node)
                || !finite(matrix)
                || [matrix[3], matrix[7], matrix[11], matrix[15]] != [0.0, 0.0, 0.0, 1.0]
            {
                return Err(invalid(
                    "skin joint",
                    format!("invalid joint or inverse bind for node {}", joint.node),
                ));
            }
        }
        if self.weights.len() != self.mesh.vertices.len() {
            return Err(invalid("skin weights", "expected one record per vertex"));
        }
        for (index, weights) in self.weights.iter().enumerate() {
            if weights
                .joints
                .iter()
                .any(|&joint| usize::from(joint) >= self.joints.len())
                || !weights
                    .weights
                    .iter()
                    .all(|weight| (0.0..=1.0).contains(weight))
                || (weights.weights.iter().sum::<f32>() - 1.0).abs() > 0.001
            {
                return Err(invalid(
                    "skin weights",
                    format!("invalid influences of vertex {index}"),
                ));
            }
        }
        for (name, anchor) in [("camera anchor", self.camera), ("hand socket", self.hand)] {
            if !has_node(anchor.node) || !anchor.offset.is_valid() {
                return Err(invalid(name, "invalid node or offset"));
            }
        }

        check_count(self.clips.len(), "animation clips")?;
        let mut source_names = BTreeSet::new();
        for clip in &self.clips {
            if !valid_name(&clip.source_name)
                || !source_names.insert(&clip.source_name)
                || !positive(clip.duration)
            {
                return Err(invalid(
                    "animation clip",
                    format!("invalid name or duration: {:?}", clip.source_name),
                ));
            }
            check_count(clip.channels.len(), "animation channels")?;
            let mut channels = BTreeSet::new();
            for channel in &clip.channels {
                if !has_node(channel.node)
                    || !channels.insert((channel.node, channel.track.code()))
                    || !channel.track.is_valid(clip.duration)
                {
                    return Err(invalid(
                        "animation channel",
                        format!(
                            "invalid or duplicate track for node {} in {:?}",
                            channel.node, clip.source_name
                        ),
                    ));
                }
            }
            if clip.markers.len() > usize::from(u16::MAX)
                || clip
                    .markers
                    .iter()
                    .any(|m| !valid_name(&m.name) || !(0.0..=clip.duration).contains(&m.time))
                || clip.markers.windows(2).any(|m| m[0].time > m[1].time)
            {
                return Err(invalid(
                    "animation markers",
                    format!("invalid markers in {:?}", clip.source_name),
                ));
            }
        }
        if self
            .roles
            .iter()
            .any(|&clip| usize::from(clip) >= self.clips.len())
            || !positive(self.walk_stride)
        {
            return Err(invalid(
                "animation roles",
                "invalid clip index or walk stride",
            ));
        }
        let impacts = self
            .clip(Role::Attack)
            .markers
            .iter()
            .filter(|m| m.name == IMPACT_MARKER)
            .count();
        if impacts != 1 {
            return Err(invalid("attack clip", "expected exactly one impact marker"));
        }
        Ok(())
    }
}

fn check_count(count: usize, what: &'static str) -> Result<(), CookedError> {
    if (1..=usize::from(u16::MAX)).contains(&count) {
        Ok(())
    } else {
        Err(invalid(what, "expected between 1 and 65535 entries"))
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= usize::from(u16::MAX)
}

fn finite<const N: usize>(values: [f32; N]) -> bool {
    values.into_iter().all(f32::is_finite)
}

fn positive(value: f32) -> bool {
    value.is_finite() && value > 0.0
}

fn unit_rotation(rotation: [f32; 4]) -> bool {
    let squared = rotation.into_iter().map(|v| v * v).sum::<f32>();
    (squared - 1.0).abs() <= 0.001
}

fn valid_keys<T: Copy>(keys: &[Key<T>], duration: f32, valid_value: impl Fn(T) -> bool) -> bool {
    !keys.is_empty()
        && keys.len() <= u32::MAX as usize
        && keys
            .iter()
            .all(|key| (0.0..=duration).contains(&key.time) && valid_value(key.value))
        && keys.windows(2).all(|pair| pair[0].time < pair[1].time)
}
