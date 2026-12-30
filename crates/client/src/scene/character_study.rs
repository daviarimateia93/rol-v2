//! Review the original rigs and held item on terrain under the game's chase camera.

use glam::{Vec2, Vec3};
use rol_world::Ground;

use super::animation::camera_hides_own;
use super::animation::{CharacterAssets, PlacedMesh, Pose};
use super::batch::MeshBatchBuilder;
use super::lod::Frustum;
use crate::render::skin::JointMatrix;

pub struct CharacterStudy {
    assets: CharacterAssets,
    poses: [Pose; 3],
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
    pub fn new(assets: CharacterAssets, start: Vec2, camera_yaw: f32) -> Self {
        let facing = Vec2::new(-camera_yaw.sin(), -camera_yaw.cos());
        let side = Vec2::new(facing.y, -facing.x);
        let monster_positions = [
            start + facing * 2.1 + side * 1.3,
            start + facing * 2.45 - side * 1.4,
        ];
        Self {
            assets,
            poses: Default::default(),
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
        feet + Vec3::Y * self.assets.player.camera_height
    }

    pub fn update(&mut self, time: f32, feet: Vec3, distance_from_aim: f32, ground: &impl Ground) {
        self.hidden = camera_hides_own(self.hidden, distance_from_aim);
        self.palettes.clear();
        let delta = self
            .previous
            .replace(feet)
            .map_or(Vec3::ZERO, |previous| feet - previous);
        let travel = Vec2::new(delta.x, delta.z).length();
        let motion = if (0.0001..=2.0).contains(&travel) {
            self.yaw = delta.x.atan2(delta.z);
            self.traveled =
                (self.traveled + travel).rem_euclid(self.assets.player.asset.walk_stride);
            Some(self.traveled)
        } else {
            if travel > 2.0 {
                self.traveled = 0.0;
            }
            None
        };
        let own = self.assets.player.place_loop(
            &mut self.poses[0],
            feet,
            self.yaw,
            motion,
            time,
            &mut self.palettes,
        );
        self.placed[0] = Some(own);
        for (index, ((monster, pose), at)) in self
            .assets
            .monsters
            .iter()
            .zip(&mut self.poses[1..])
            .zip(self.monster_positions)
            .enumerate()
        {
            self.placed[index + 1] = ground.height(at.x, at.y).map(|height| {
                monster.place_loop(
                    pose,
                    Vec3::new(at.x, height, at.y),
                    self.monster_yaw,
                    None,
                    time,
                    &mut self.palettes,
                )
            });
        }
        self.placed[3] =
            self.assets.held.values().next().map(|(_, bounds)| {
                own.attach(&self.poses[0], self.assets.player.asset.hand, *bounds)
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
            Some(&self.assets.player.mesh),
            Some(&self.assets.monsters[0].mesh),
            Some(&self.assets.monsters[1].mesh),
            self.assets.held.values().next().map(|(mesh, _)| mesh),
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
