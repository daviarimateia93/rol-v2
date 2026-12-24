//! Props (milestone 9): static objects placed in the world (a rock, a tree), each an
//! instance of a **prop kind**, drawn from its cooked mesh at one of its levels of detail.
//! This module is presentation: it turns placed props into copies of meshes for the frame's
//! batch (`super::batch`). Which files they come from, and loading them, is `app`'s.

use glam::{Mat4, Vec4};
#[cfg(test)]
use glam::{Quat, Vec3};

use super::batch::MeshBatchBuilder;
use crate::render::{Bounds, MaterialId, MeshId};

/// A prop kind ready to draw: its registered mesh (one part per level and submesh, level by
/// level), one material per submesh, each level's error in meters (level 0's is 0) and the
/// mesh's bounding box in object space.
#[derive(Debug, Clone, PartialEq)]
pub struct PropKindDrawn {
    pub mesh: MeshId,
    pub materials: Vec<MaterialId>,
    pub level_errors: Vec<f32>,
    pub bounds: Bounds,
}

impl PropKindDrawn {
    /// The mesh part of `submesh` at `level`.
    pub fn part(&self, level: u32, submesh: u32) -> u32 {
        level * self.materials.len() as u32 + submesh
    }

    /// One copy of the kind at `level` (clamped to its coarsest), placed by `model`: a copy
    /// of each submesh with its material.
    pub fn push_copy(&self, batch: &mut MeshBatchBuilder, level: u32, model: Mat4, tint: Vec4) {
        let level = level.min(self.level_errors.len() as u32 - 1);
        for (submesh, &material) in self.materials.iter().enumerate() {
            batch.push(
                self.mesh,
                self.part(level, submesh as u32),
                material,
                model,
                tint,
            );
        }
    }
}

/// Where a prop is: its origin (where it meets the ground), its rotation about +y (radians)
/// and its uniform scale.
#[cfg(test)]
pub fn prop_model(position: Vec3, yaw: f32, scale: f32) -> Mat4 {
    Mat4::from_scale_rotation_translation(Vec3::splat(scale), Quat::from_rotation_y(yaw), position)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_is_one_draw_per_submesh_at_its_level() {
        let kind = PropKindDrawn {
            mesh: MeshId::from_index(4),
            materials: vec![MaterialId::from_index(7), MaterialId::from_index(8)],
            level_errors: vec![0.0, 0.1, 0.4],
            bounds: (Vec3::NEG_ONE, Vec3::ONE),
        };
        assert_eq!(kind.part(2, 1), 5);
        let mut batch = MeshBatchBuilder::default();
        kind.push_copy(&mut batch, 1, Mat4::IDENTITY, Vec4::ZERO);
        // past the coarsest level: the coarsest
        kind.push_copy(&mut batch, 9, Mat4::IDENTITY, Vec4::ZERO);
        batch.finish();
        let parts: Vec<(u32, MaterialId)> = batch
            .batch()
            .draws
            .iter()
            .map(|draw| (draw.part, draw.material))
            .collect();
        assert_eq!(
            parts,
            [
                (2, MaterialId::from_index(7)),
                (3, MaterialId::from_index(8)),
                (4, MaterialId::from_index(7)),
                (5, MaterialId::from_index(8)),
            ]
        );
    }

    #[test]
    fn a_props_model_scales_turns_then_moves() {
        let model = prop_model(Vec3::new(10.0, 2.0, -3.0), std::f32::consts::FRAC_PI_2, 2.0);
        let moved = model.transform_point3(Vec3::X);
        // +x turned a quarter about +y is -z, scaled by 2, then moved
        assert!(moved.distance(Vec3::new(10.0, 2.0, -5.0)) < 1e-5, "{moved}");
        assert_eq!(
            model.transform_point3(Vec3::ZERO),
            Vec3::new(10.0, 2.0, -3.0)
        );
    }
}
