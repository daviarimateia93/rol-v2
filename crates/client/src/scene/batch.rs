//! Grouping the frame's copies of meshes into instanced draws (milestone 9, D12 (a)): every
//! copy is pushed with its mesh, part, material and placement; [`MeshBatchBuilder::finish`]
//! sorts them by (kind, mesh, part, material) and gives the renderer one draw per group, each
//! over a contiguous range of placements. Plain data, rebuilt every frame in the same
//! memory (no allocation once warmed up, docs/CONVENTIONS.md, section 9).
//!
//! The order is deterministic: by the key, then in the order the copies were pushed (the
//! push index is part of the sort key, so an unstable sort, which sorts in place without
//! scratch memory, gives the same order as a stable one), so the same frame always gives the
//! same draws.

use glam::{Mat4, Vec4};

use crate::render::{
    DrawKind, MaterialId, MeshBatch, MeshDraw, MeshId, MeshInstance, MeshPlacement,
};

/// One copy waiting to be grouped: its group, the order it was pushed in and its placement.
#[derive(Debug, Clone, Copy, PartialEq)]
struct BatchEntry {
    key: (DrawKind, MeshId, u32, MaterialId),
    index: u32,
    placement: MeshPlacement,
}

/// Collects a frame's copies of meshes and groups them into draws.
#[derive(Debug, Default)]
pub struct MeshBatchBuilder {
    copies: Vec<BatchEntry>,
    placements: Vec<MeshPlacement>,
    draws: Vec<MeshDraw>,
}

impl MeshBatchBuilder {
    /// Starts a new frame, keeping the memory.
    pub fn clear(&mut self) {
        self.copies.clear();
        self.placements.clear();
        self.draws.clear();
    }

    /// One copy of part `part` of `mesh`, with `material`, placed by `model` (world space),
    /// with a debug tint (`tint.w` 0 for none); `kind` says what it shows, for the statistics.
    pub fn push(
        &mut self,
        kind: DrawKind,
        mesh: MeshId,
        part: u32,
        material: MaterialId,
        model: Mat4,
        tint: Vec4,
    ) {
        let index = self.copies.len() as u32;
        self.copies.push(BatchEntry {
            key: (kind, mesh, part, material),
            index,
            placement: MeshPlacement { model, tint },
        });
    }

    /// One of the scene's objects (the cubes, the character): its mesh's only part.
    pub fn push_instance(&mut self, instance: &MeshInstance) {
        self.push(
            DrawKind::Object,
            instance.mesh,
            0,
            instance.material,
            instance.model,
            Vec4::ZERO,
        );
    }

    /// Groups the copies pushed since [`Self::clear`] into draws.
    pub fn finish(&mut self) {
        // in place, no scratch memory (a stable sort allocates above a few dozen entries);
        // the push index keeps a group's copies in the order they were pushed
        self.copies
            .sort_unstable_by_key(|copy| (copy.key, copy.index));
        self.placements.clear();
        self.draws.clear();
        for copy in &self.copies {
            let index = self.placements.len() as u32;
            self.placements.push(copy.placement);
            let (kind, mesh, part, material) = copy.key;
            match self.draws.last_mut() {
                Some(draw)
                    if (draw.kind, draw.mesh, draw.part, draw.material) == copy.key
                        && draw.instances.end == index =>
                {
                    draw.instances.end += 1;
                }
                _ => self.draws.push(MeshDraw {
                    kind,
                    mesh,
                    part,
                    material,
                    instances: index..index + 1,
                }),
            }
        }
    }

    /// The grouped batch, after [`Self::finish`].
    pub fn batch(&self) -> MeshBatch<'_> {
        MeshBatch {
            placements: &self.placements,
            draws: &self.draws,
        }
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;

    fn at(x: f32) -> Mat4 {
        Mat4::from_translation(Vec3::new(x, 0.0, 0.0))
    }

    /// Copies of the same (mesh, part, material) become one draw over contiguous
    /// placements, in a deterministic order, whatever order they were pushed in.
    #[test]
    fn copies_are_grouped_into_one_draw_per_kind_mesh_part_and_material() {
        let (cube, tree) = (MeshId::from_index(0), MeshId::from_index(3));
        let (white, bark, leaves) = (
            MaterialId::from_index(0),
            MaterialId::from_index(5),
            MaterialId::from_index(6),
        );
        let mut builder = MeshBatchBuilder::default();
        builder.push(DrawKind::Prop, tree, 1, leaves, at(1.0), Vec4::ZERO);
        builder.push(DrawKind::Object, cube, 0, white, at(2.0), Vec4::ZERO);
        builder.push(DrawKind::Prop, tree, 0, bark, at(3.0), Vec4::ZERO);
        builder.push(DrawKind::Prop, tree, 1, leaves, at(4.0), Vec4::ONE);
        builder.push(DrawKind::Prop, tree, 0, bark, at(5.0), Vec4::ZERO);
        builder.finish();
        let batch = builder.batch();
        let summary: Vec<_> = batch
            .draws
            .iter()
            .map(|draw| {
                (
                    draw.kind,
                    draw.mesh,
                    draw.part,
                    draw.material,
                    draw.instances.clone(),
                )
            })
            .collect();
        // objects before props, then by mesh, part and material
        assert_eq!(
            summary,
            [
                (DrawKind::Object, cube, 0, white, 0..1),
                (DrawKind::Prop, tree, 0, bark, 1..3),
                (DrawKind::Prop, tree, 1, leaves, 3..5),
            ]
        );
        // each range holds its copies, in the order they were pushed
        let xs: Vec<f32> = batch
            .placements
            .iter()
            .map(|placement| placement.model.w_axis.x)
            .collect();
        assert_eq!(xs, [2.0, 3.0, 5.0, 1.0, 4.0]);
        assert_eq!(batch.placements[4].tint, Vec4::ONE);
    }

    /// Cleared and refilled, the builder gives the same batch and allocates nothing more.
    #[test]
    fn a_frame_rebuilt_in_the_same_memory_gives_the_same_batch() {
        let mut builder = MeshBatchBuilder::default();
        let fill = |builder: &mut MeshBatchBuilder| {
            builder.clear();
            for k in 0..100 {
                let mesh = MeshId::from_index(k % 3);
                builder.push(
                    DrawKind::Object,
                    mesh,
                    0,
                    MaterialId::from_index(k % 2),
                    at(k as f32),
                    Vec4::ZERO,
                );
            }
            builder.finish();
        };
        fill(&mut builder);
        let first = (
            builder.batch().placements.to_vec(),
            builder.batch().draws.to_vec(),
        );
        let capacities = (
            builder.copies.capacity(),
            builder.placements.capacity(),
            builder.draws.capacity(),
        );
        fill(&mut builder);
        assert_eq!(builder.batch().placements, first.0.as_slice());
        assert_eq!(builder.batch().draws, first.1.as_slice());
        assert_eq!(
            (
                builder.copies.capacity(),
                builder.placements.capacity(),
                builder.draws.capacity()
            ),
            capacities
        );
        assert_eq!(builder.batch().draws.len(), 6);
    }
}
