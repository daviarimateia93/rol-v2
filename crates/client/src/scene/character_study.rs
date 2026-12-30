//! Review the original rigs and held item on terrain under the game's chase camera.

use glam::{Mat4, Vec2, Vec3, Vec4};
use rol_cooked::character::{CookedCharacter, Role};
use rol_world::Ground;

use super::animation::{JointBounds, Pose, matrix};
use super::batch::MeshBatchBuilder;
use super::lod::Frustum;
use crate::render::skin::JointMatrix;
use crate::render::{Bounds, DrawKind, MaterialId, MeshId, MeshPlacement, transformed_bounds};

pub struct MeshParts {
    pub mesh: MeshId,
    pub materials: Vec<MaterialId>,
}

impl MeshParts {
    fn push(&self, batch: &mut MeshBatchBuilder, model: Mat4, palette: u32) {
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

pub struct CharacterVisual {
    asset: CookedCharacter,
    mesh: MeshParts,
    influences: JointBounds,
    pose: Pose,
    camera_height: f32,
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
            pose,
            camera_height,
        }
    }

    fn place(
        &mut self,
        feet: Vec3,
        yaw: f32,
        motion: Option<f32>,
        time: f32,
        palettes: &mut Vec<JointMatrix>,
    ) -> PlacedMesh {
        let (role, elapsed) = match motion {
            Some(distance) => (
                Role::Walk,
                distance / self.asset.walk_stride * self.asset.clip(Role::Walk).duration,
            ),
            None => (Role::Idle, time),
        };
        self.pose.sample(
            &self.asset,
            role,
            elapsed.rem_euclid(self.asset.clip(role).duration),
        );
        let actor = Mat4::from_translation(feet) * Mat4::from_rotation_y(yaw);
        let model = actor * matrix(self.asset.mesh_bind);
        PlacedMesh {
            actor,
            model,
            bounds: self.pose.bounds(&self.influences, model),
            palette: self.pose.append_palette(palettes),
        }
    }
}

#[derive(Clone, Copy)]
struct PlacedMesh {
    actor: Mat4,
    model: Mat4,
    bounds: Bounds,
    palette: u32,
}

pub struct CharacterStudy {
    own: CharacterVisual,
    monsters: [CharacterVisual; 2],
    held: Option<(MeshParts, Bounds)>,
    monster_positions: [Vec2; 2],
    monster_yaw: f32,
    previous: Option<Vec3>,
    traveled: f32,
    yaw: f32,
    hidden: bool,
    placed: [Option<PlacedMesh>; 4],
    palettes: Vec<JointMatrix>,
}

impl CharacterStudy {
    pub fn new(
        own: CharacterVisual,
        monsters: [CharacterVisual; 2],
        held: Option<(MeshParts, Bounds)>,
        start: Vec2,
        camera_yaw: f32,
    ) -> Self {
        let facing = Vec2::new(-camera_yaw.sin(), -camera_yaw.cos());
        let side = Vec2::new(facing.y, -facing.x);
        let monster_positions = [
            start + facing * 2.1 + side * 1.3,
            start + facing * 2.45 - side * 1.4,
        ];
        Self {
            own,
            monsters,
            held,
            monster_positions,
            monster_yaw: camera_yaw,
            previous: None,
            traveled: 0.0,
            yaw: camera_yaw,
            hidden: false,
            placed: [None; 4],
            palettes: Vec::new(),
        }
    }

    pub fn aim_point(&self, feet: Vec3) -> Vec3 {
        feet + Vec3::Y * self.own.camera_height
    }

    pub fn update(&mut self, time: f32, feet: Vec3, distance_from_aim: f32, ground: &impl Ground) {
        self.hidden = if self.hidden {
            distance_from_aim <= 1.1
        } else {
            distance_from_aim < 1.0
        };
        self.palettes.clear();
        let delta = self
            .previous
            .replace(feet)
            .map_or(Vec3::ZERO, |previous| feet - previous);
        let travel = Vec2::new(delta.x, delta.z).length();
        let motion = if (0.0001..=2.0).contains(&travel) {
            self.yaw = delta.x.atan2(delta.z);
            self.traveled = (self.traveled + travel).rem_euclid(self.own.asset.walk_stride);
            Some(self.traveled)
        } else {
            if travel > 2.0 {
                self.traveled = 0.0;
            }
            None
        };
        let own = self
            .own
            .place(feet, self.yaw, motion, time, &mut self.palettes);
        self.placed[0] = Some(own);
        for (index, (monster, at)) in self
            .monsters
            .iter_mut()
            .zip(self.monster_positions)
            .enumerate()
        {
            self.placed[index + 1] = ground.height(at.x, at.y).map(|height| {
                monster.place(
                    Vec3::new(at.x, height, at.y),
                    self.monster_yaw,
                    None,
                    time,
                    &mut self.palettes,
                )
            });
        }
        self.placed[3] = self.held.as_ref().map(|(_, bounds)| {
            let model = own.actor * self.own.pose.anchor(self.own.asset.hand);
            PlacedMesh {
                actor: own.actor,
                model,
                bounds: transformed_bounds(model, *bounds),
                palette: 0,
            }
        });
    }

    pub fn palettes(&self) -> &[JointMatrix] {
        &self.palettes
    }

    pub fn highest_caster(&self) -> f32 {
        self.placed
            .iter()
            .flatten()
            .map(|mesh| mesh.bounds.1.y)
            .fold(f32::NEG_INFINITY, f32::max)
    }

    pub fn extract(&self, batch: &mut MeshBatchBuilder, frustum: &Frustum, main_pass: bool) {
        let meshes = [
            Some(&self.own.mesh),
            Some(&self.monsters[0].mesh),
            Some(&self.monsters[1].mesh),
            self.held.as_ref().map(|(mesh, _)| mesh),
        ];
        for (index, (mesh, placed)) in meshes.into_iter().zip(self.placed).enumerate() {
            if let (Some(mesh), Some(placed)) = (mesh, placed)
                && !(main_pass && self.hidden && (index == 0 || index == 3))
                && frustum.intersects(placed.bounds.0, placed.bounds.1)
            {
                mesh.push(batch, placed.model, placed.palette);
            }
        }
    }
}
