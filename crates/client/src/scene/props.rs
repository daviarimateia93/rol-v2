//! Props (milestone 9): static objects placed in the world (a rock, a tree), each an
//! instance of a **prop kind**, drawn from its cooked mesh at one of its levels of detail.
//! This module is presentation: it turns placed props into copies of meshes for the frame's
//! batch (`super::batch`). Which files they come from, and loading them, is `app`'s; it hands
//! the selection plain data (each loaded cell's props and the kinds ready to draw), never its
//! own types (docs/CONVENTIONS.md, section 7.1).
//!
//! **The selection**, every frame ([`select_props`]):
//! 1. **culling by hierarchy**: a cell's box around all its props first, against the view's
//!    frustum; then, in a cell that may show, each prop's box (the box of the sphere around
//!    its mesh) and its kind's **draw distance** (D11 (2));
//! 2. **its level of detail** (D11 (a), (i')): each level's error in meters (how far its
//!    surface may be from level 0's), seen from the eye at the distance of the prop's
//!    bounding sphere, is a size on screen; the coarsest level (the fewest triangles) whose
//!    error stays under [`ERROR_THRESHOLD`] pixels of a 720-line image is drawn, so a level
//!    switch moves the surface by under a pixel. No hysteresis: the level is a pure
//!    function of the view, so the same view always draws the same levels;
//! 3. **a copy of each submesh** pushed to the batch, tinted by its level with `L`.

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use rol_world::PropPlacement;

use super::batch::MeshBatchBuilder;
use crate::render::terrain::{LOD_TINT_AMOUNT, lod_tint};
use crate::render::{Bounds, MaterialId, MeshId, transformed_bounds};

/// The largest error a drawn level may show, in pixels of a 720-line image (milestone 9,
/// D11 (a)): a level switch moves the surface by under a pixel. Independent of the window's
/// size, so a capture and the window choose the same levels.
pub const ERROR_THRESHOLD: f32 = 1.0;
/// The image height the threshold is measured on.
const THRESHOLD_LINES: f32 = 720.0;
/// Levels counted by the overlay.
pub const MAX_PROP_LEVELS: usize = 8;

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
    /// The sphere around the mesh's box, in object space: its center and radius.
    pub fn sphere(&self) -> (Vec3, f32) {
        let (low, high) = self.bounds;
        ((low + high) / 2.0, (high - low).length() / 2.0)
    }

    /// The level to draw `distance` meters from the eye (D11 (a)): the coarsest (the fewest
    /// triangles) whose error still covers at most the threshold, with `pixels_per_meter`
    /// pixels of a 720-line image per meter one meter away. Level 0 (no error) when none
    /// coarser is good enough. The errors grow level by level.
    pub fn level_at(&self, distance: f32, pixels_per_meter: f32) -> u32 {
        // under the threshold: error / distance * pixels_per_meter <= threshold, written
        // without a division
        let budget = ERROR_THRESHOLD * distance.max(0.0);
        self.level_errors
            .iter()
            .rposition(|&error| error * pixels_per_meter <= budget)
            .unwrap_or(0) as u32
    }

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
pub fn prop_model(position: Vec3, yaw: f32, scale: f32) -> Mat4 {
    Mat4::from_scale_rotation_translation(Vec3::splat(scale), Quat::from_rotation_y(yaw), position)
}

/// The pixels a meter covers one meter from the eye, on a 720-line image seen with a vertical
/// field of view of `vertical_fov` radians: the scale that turns an error in meters at a
/// distance into pixels.
pub fn pixels_per_meter(vertical_fov: f32) -> f32 {
    THRESHOLD_LINES / (2.0 * (vertical_fov / 2.0).tan())
}

/// A loaded cell's props, as the selection reads them: the cell's corner (x, z in world
/// space; positions are relative to it), its props and the box around all of them (`None`
/// until their kinds are ready).
#[derive(Debug, Clone, Copy)]
pub struct PropCell<'a> {
    pub corner: Vec2,
    pub props: &'a [PropPlacement],
    pub bounds: Option<Bounds>,
}

/// Where the props are seen from: the view's frustum, the eye, and the scale of the error.
#[derive(Debug, Clone, Copy)]
pub struct PropView<'a> {
    pub frustum: &'a super::lod::Frustum,
    pub eye: Vec3,
    pub pixels_per_meter: f32,
}

/// What the selection did this frame, for the overlay and the tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PropStats {
    /// Props drawn, by level of detail.
    pub per_level: [u32; MAX_PROP_LEVELS],
    /// Props of a loaded cell not drawn: outside the view, past their draw distance, or in
    /// a cell outside the view.
    pub culled: u32,
}

impl PropStats {
    #[cfg(test)]
    pub fn drawn(&self) -> u32 {
        self.per_level.iter().sum()
    }
}

/// Selects the props to draw from `cells` and pushes their copies to `batch` (see the
/// module's documentation). `kind` gives a kind ready to draw and its draw distance; a
/// prop whose kind is not ready is skipped. `tint` colors the props by their level (`L`).
pub fn select_props<'a>(
    cells: impl IntoIterator<Item = PropCell<'a>>,
    kind: impl Fn(u16) -> Option<(&'a PropKindDrawn, f32)>,
    view: &PropView,
    tint: bool,
    batch: &mut MeshBatchBuilder,
) -> PropStats {
    let mut stats = PropStats::default();
    for cell in cells {
        let Some((low, high)) = cell.bounds else {
            continue;
        };
        if !view.frustum.intersects(low, high) {
            stats.culled += cell.props.len() as u32;
            continue;
        }
        for prop in cell.props {
            let Some((drawn, draw_distance)) = kind(prop.kind) else {
                continue;
            };
            let model = placement_model(prop, cell.corner);
            let (center, radius) = drawn.sphere();
            let (center, radius) = (model.transform_point3(center), radius * prop.scale);
            // the distance from the eye to the sphere (0 inside it)
            let distance = (center.distance(view.eye) - radius).max(0.0);
            let visible = distance <= draw_distance
                && view
                    .frustum
                    .intersects(center - Vec3::splat(radius), center + Vec3::splat(radius));
            if !visible {
                stats.culled += 1;
                continue;
            }
            let level = drawn.level_at(distance, view.pixels_per_meter);
            stats.per_level[(level as usize).min(MAX_PROP_LEVELS - 1)] += 1;
            let tint = if tint {
                lod_tint(level as f32).extend(LOD_TINT_AMOUNT)
            } else {
                Vec4::ZERO
            };
            drawn.push_copy(batch, level, model, tint);
        }
    }
    stats
}

/// A placed prop's model matrix, its position relative to its cell's `corner` (x, z).
pub fn placement_model(prop: &PropPlacement, corner: Vec2) -> Mat4 {
    let [x, y, z] = prop.position;
    prop_model(
        Vec3::new(corner.x + x, y, corner.y + z),
        prop.yaw,
        prop.scale,
    )
}

/// The world-space box of a placed prop whose kind's mesh has `bounds` (object space).
pub fn prop_world_bounds(bounds: Bounds, prop: &PropPlacement, corner: Vec2) -> Bounds {
    transformed_bounds(placement_model(prop, corner), bounds)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_4;

    use super::*;
    use crate::render::Viewpoint;
    use crate::scene::lod::Frustum;

    /// A kind of three levels (errors 0, 2 cm and 10 cm), a 2 m cube.
    fn kind() -> PropKindDrawn {
        PropKindDrawn {
            mesh: MeshId::from_index(4),
            materials: vec![MaterialId::from_index(7), MaterialId::from_index(8)],
            level_errors: vec![0.0, 0.02, 0.1],
            bounds: (Vec3::NEG_ONE, Vec3::ONE),
        }
    }

    fn prop(x: f32, z: f32) -> PropPlacement {
        PropPlacement {
            kind: 0,
            position: [x, 0.0, z],
            yaw: 0.3,
            scale: 1.0,
        }
    }

    /// Looking down -z from the origin, 2 m up.
    fn view() -> (Frustum, Vec3) {
        let viewpoint = Viewpoint {
            eye: Vec3::new(0.0, 2.0, 0.0),
            forward: Vec3::NEG_Z,
            vertical_fov: FRAC_PI_4,
        };
        (Frustum::of_view(&viewpoint, 16.0 / 9.0), viewpoint.eye)
    }

    /// The cell's box from its props, as the streamer computes it.
    fn cell<'a>(corner: Vec2, props: &'a [PropPlacement]) -> PropCell<'a> {
        let bounds =
            props
                .iter()
                .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(low, high), prop| {
                    let (a, b) = prop_world_bounds(kind().bounds, prop, corner);
                    (low.min(a), high.max(b))
                });
        PropCell {
            corner,
            props,
            bounds: Some(bounds),
        }
    }

    fn select(cells: &[PropCell], draw_distance: f32) -> (PropStats, MeshBatchBuilder) {
        let (frustum, eye) = view();
        let kind = kind();
        let mut batch = MeshBatchBuilder::default();
        let stats = select_props(
            cells.iter().copied(),
            |k| (k == 0).then_some((&kind, draw_distance)),
            &PropView {
                frustum: &frustum,
                eye,
                pixels_per_meter: pixels_per_meter(FRAC_PI_4),
            },
            false,
            &mut batch,
        );
        batch.finish();
        (stats, batch)
    }

    #[test]
    fn a_copy_is_one_draw_per_submesh_at_its_level() {
        let kind = kind();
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

    /// `[check: prop selection tests]`: a cell outside the view is culled whole; in a cell in
    /// view, a prop outside the view is culled alone, and a prop of a neighbor cell whose
    /// box reaches into the view is kept.
    #[test]
    fn props_outside_the_view_are_culled_by_cell_then_by_prop() {
        // ahead (-z) and behind (+z)
        let ahead = [prop(0.0, -10.0), prop(0.0, 30.0)];
        let behind = [prop(1.0, 20.0), prop(-1.0, 25.0)];
        // a cell whose corner is beside the view, its prop just inside the view's edge
        let beside = [prop(-0.2, 2.0)];
        let cells = [
            cell(Vec2::ZERO, &ahead),
            cell(Vec2::new(0.0, 0.0), &behind),
            cell(Vec2::new(-8.5, -12.0), &beside),
        ];
        let (stats, batch) = select(&cells, 1000.0);
        assert_eq!(stats.drawn(), 2, "{stats:?}");
        assert_eq!(stats.culled, 3);
        let xs: Vec<f32> = batch
            .batch()
            .placements
            .iter()
            .map(|placement| placement.model.w_axis.x)
            .collect();
        // two copies per prop (two submeshes): the one ahead and the one reaching in
        assert_eq!(xs.len(), 4);
        assert!(xs.contains(&0.0) && xs.contains(&-8.7));
    }

    /// Each drawn prop's level is the coarsest whose error, seen from the eye at the
    /// distance of its sphere, is under the threshold; a prop beyond its kind's draw
    /// distance is not drawn.
    #[test]
    fn the_level_follows_the_projected_error_and_the_draw_distance_cuts() {
        let kind = kind();
        let k = pixels_per_meter(FRAC_PI_4);
        // 869 pixels per meter one meter away on 720 lines
        assert!((k - 869.1).abs() < 0.1, "{k}");
        // 2 cm under a pixel from 17.4 m, 10 cm from 86.9 m
        assert_eq!(kind.level_at(10.0, k), 0);
        assert_eq!(kind.level_at(17.5, k), 1);
        assert_eq!(kind.level_at(86.0, k), 1);
        assert_eq!(kind.level_at(88.0, k), 2);
        assert_eq!(kind.level_at(10_000.0, k), 2, "the coarsest at most");
        assert_eq!(kind.level_at(0.0, k), 0);
        let near_and_far = [prop(0.0, -10.0), prop(0.0, -50.0), prop(0.0, -150.0)];
        let cells = [cell(Vec2::ZERO, &near_and_far)];
        let (stats, _) = select(&cells, 1000.0);
        assert_eq!(&stats.per_level[..3], &[1, 1, 1]);
        let (stats, _) = select(&cells, 100.0);
        assert_eq!(stats.drawn(), 2);
        assert_eq!(stats.culled, 1, "past the draw distance");
    }

    /// No hysteresis (D11 (i')): the same view gives the same instances whatever was
    /// selected before, in the same order.
    #[test]
    fn the_selection_is_a_pure_function_of_the_view() {
        let props: Vec<PropPlacement> = (0..50)
            .map(|k| prop((k % 7) as f32 - 3.0, -(k as f32) * 3.0))
            .collect();
        let cells = [cell(Vec2::ZERO, &props)];
        let (first, batch) = select(&cells, 1000.0);
        let first_batch = (
            batch.batch().placements.to_vec(),
            batch.batch().draws.to_vec(),
        );
        // a different frame in between (fewer props, another distance)
        let _ = select(&[cell(Vec2::ZERO, &props[..10])], 30.0);
        let (again, batch) = select(&cells, 1000.0);
        assert_eq!(first, again);
        assert_eq!(batch.batch().placements, first_batch.0.as_slice());
        assert_eq!(batch.batch().draws, first_batch.1.as_slice());
        // grouped by (mesh, part, material): one draw per level and submesh drawn
        assert!(first.drawn() > 0 && batch.batch().draws.len() <= 6);
    }

    /// `[check: prop tint and overlay text tests]`: with `L` each copy carries its level's
    /// tint (the terrain's colors, mixed in as much), without it none.
    #[test]
    fn the_level_tint_reaches_the_props() {
        let (frustum, eye) = view();
        let kind = kind();
        let props = [prop(0.0, -10.0), prop(0.0, -50.0)];
        let cells = [cell(Vec2::ZERO, &props)];
        let mut batch = MeshBatchBuilder::default();
        let view = PropView {
            frustum: &frustum,
            eye,
            pixels_per_meter: pixels_per_meter(FRAC_PI_4),
        };
        select_props(
            cells.iter().copied(),
            |_| Some((&kind, 1000.0)),
            &view,
            true,
            &mut batch,
        );
        batch.finish();
        let tints: Vec<Vec4> = batch.batch().placements.iter().map(|p| p.tint).collect();
        assert!(tints.contains(&lod_tint(0.0).extend(LOD_TINT_AMOUNT)));
        assert!(tints.contains(&lod_tint(1.0).extend(LOD_TINT_AMOUNT)));
        let (_, untinted) = select(&cells, 1000.0);
        assert!(
            untinted
                .batch()
                .placements
                .iter()
                .all(|p| p.tint == Vec4::ZERO)
        );
    }
}
