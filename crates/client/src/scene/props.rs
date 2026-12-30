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
//!
//! **How far each kind reaches** (milestone 10, D10 (2), D16 (b)): a kind is drawn from its
//! cells up to its draw distance, the **near distance**; a kind with a far representation
//! goes on from the region's far props (`super::far_props`) up to its **far distance**. One
//! rule by distance: a prop of a cell drawn here is drawn here within its kind's near
//! distance, and **handed over** to the far props beyond it (this selection already measures
//! every prop's distance, so a prop is never drawn by both or by neither). Where a kind ends
//! for good (the bushes at 150 m, the trees and rocks at their far distance), its last
//! [`FADE_SHARE`] of distance **fades**: each copy covers a falling share of each pixel's
//! samples, so it dissolves instead of popping. A hand-over never fades.
//!
//! **Impostors** (milestone 11, D7 (a), (ii), (1)): a kind with an impostor is drawn as it from
//! its **impostor distance** on, near and far alike: the impostor is the kind's last level.
//! Over the last [`FADE_SHARE`] before that distance the switch **cross-fades**: the mesh is
//! drawn covering a falling share `f` of each pixel's samples, and the impostor the rest (the
//! complement of the very same `f`, written into its record: one number for both halves, so
//! every sample is offered to exactly one). The impostor copies of the loaded cells are far
//! records handed to the far props' selection with their amount (`FarPropInstance::with_fade`),
//! one impostor path over records near and far. Still a pure function of the view.
//!
//! **Shadow casters** (milestone 12, D5 (b) with (1)): the same walk over the cells has a second
//! output, the copies casting into each shadow cascade. Every prop of the loaded cells within
//! the shadows' reach whose mesh is drawn at its distance casts, on screen or not (a tree behind
//! the camera still shadows the ground in view), **at the level the main view's rule gives it
//! from the eye** (an on-screen prop casts with exactly the mesh it is drawn with: a coarser
//! one would shadow it in stripes where the two differ), into every cascade whose box holds its
//! sphere. A fading bush casts fully until its end; the mesh half of a cross-fade casts fully;
//! impostors and far props never cast (D1 (b)).

use glam::{Mat4, Quat, Vec2, Vec3, Vec4};
use rol_world::Prop;

use super::batch::MeshBatchBuilder;
use super::lod::Frustum;
use crate::render::far_props::fade_amount;
use crate::render::terrain::{LOD_TINT_AMOUNT, lod_tint};
use crate::render::{
    Bounds, DrawKind, FarPropInstance, ImpostorId, MaterialId, MeshId, MeshPlacement,
    transformed_bounds,
};

/// The share of the distance where a kind ends over which its props fade out (milestone 10,
/// D16 (b)): 300 m of the trees' 3 km, 15 m of the bushes' 150 m.
pub const FADE_SHARE: f32 = 0.1;

/// How far a prop kind's props are drawn (milestone 10): from their cells up to `near`, then
/// from the region's far props up to `far`; with no far representation they end at `near`.
/// Since milestone 11, from `impostor` on they are drawn as the kind's impostor (if it has one,
/// and a far representation, whose records the impostors are drawn from).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PropReach {
    pub near: f32,
    pub far: Option<f32>,
    pub impostor: Option<f32>,
}

impl PropReach {
    /// Where the kind ends for good.
    pub fn end(&self) -> f32 {
        self.far.unwrap_or(self.near)
    }

    /// Where its fade begins and ends.
    pub fn fade(&self) -> (f32, f32) {
        (self.end() * (1.0 - FADE_SHARE), self.end())
    }

    /// Where the cross-fade from the mesh to the impostor begins and ends (milestone 11): the
    /// last [`FADE_SHARE`] before the impostor distance.
    pub fn impostor_band(&self) -> Option<(f32, f32)> {
        self.impostor
            .map(|distance| (distance * (1.0 - FADE_SHARE), distance))
    }
}

/// The region's prop kinds with `distance` as the impostor distance of every kind that has one
/// (`--impostor-distance`, milestone 12, the owner's addition to D1): a value for trying where
/// trees become impostors, the manifest left as cooked. Refused, naming the kind, beyond a
/// kind's draw distance (the manifest's own rule: the near path cross-fades to the impostor,
/// and every far cell lies beyond it) or when not positive.
pub fn with_impostor_distance(
    kinds: &[rol_world::format::PropKind],
    distance: f32,
) -> Result<Vec<rol_world::format::PropKind>, String> {
    kinds
        .iter()
        .map(|kind| match kind.impostor_distance {
            Some(_) if !(distance > 0.0 && distance <= kind.draw_distance) => Err(format!(
                "an impostor distance of {distance} m does not suit prop kind {:?}: it must be \
                 above 0 and at most its draw distance, {} m",
                kind.name, kind.draw_distance
            )),
            Some(_) => Ok(rol_world::format::PropKind {
                impostor_distance: Some(distance),
                ..kind.clone()
            }),
            None => Ok(kind.clone()),
        })
        .collect()
}

/// A prop the near path hands over to the far props (milestone 10): its kind, its cell (the
/// region's index of it) and the prop as a far record.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandedOver {
    pub kind: u16,
    pub cell: usize,
    pub instance: FarPropInstance,
}

/// The largest error a drawn level may show, in pixels of a 720-line image (milestone 9,
/// D11 (a)): a level switch moves the surface by under a pixel. Independent of the window's
/// size, so a capture and the window choose the same levels.
pub const ERROR_THRESHOLD: f32 = 1.0;
/// The image height the threshold is measured on.
const THRESHOLD_LINES: f32 = 720.0;
/// Levels counted by the overlay.
pub const MAX_PROP_LEVELS: usize = 8;

/// A prop kind ready to draw: its registered mesh (one part per level and submesh, level by
/// level), one material per submesh, each level's error in meters (level 0's is 0), the
/// mesh's bounding box in object space and its impostor, if it has one (milestone 11).
#[derive(Debug, Clone, PartialEq)]
pub struct PropKindDrawn {
    pub mesh: MeshId,
    pub materials: Vec<MaterialId>,
    pub level_errors: Vec<f32>,
    pub bounds: Bounds,
    pub impostor: Option<ImpostorId>,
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

    /// One copy of the kind at `level` (clamped to its coarsest), placed by `model`, covering
    /// `fade` of each pixel: a copy of each submesh with its material.
    pub fn push_copy(
        &self,
        batch: &mut MeshBatchBuilder,
        level: u32,
        model: Mat4,
        tint: Vec4,
        fade: f32,
    ) {
        let level = level.min(self.level_errors.len() as u32 - 1);
        for (submesh, &material) in self.materials.iter().enumerate() {
            batch.push(
                DrawKind::Prop,
                self.mesh,
                self.part(level, submesh as u32),
                material,
                MeshPlacement {
                    model,
                    tint,
                    fade,
                    palette: 0,
                },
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

/// A loaded cell's props, as the selection reads them: the region's index of the cell, its
/// corner (x, z in world space; positions are relative to it), its props and the box around
/// all of them (`None` until their kinds are ready).
#[derive(Debug, Clone, Copy)]
pub struct PropCell<'a> {
    pub index: usize,
    pub corner: Vec2,
    pub props: &'a [Prop],
    pub bounds: Option<Bounds>,
}

/// Where the props are seen from: the view's frustum, the eye, and the scale of the error.
#[derive(Debug, Clone, Copy)]
pub struct PropView<'a> {
    pub frustum: &'a super::lod::Frustum,
    pub eye: Vec3,
    pub pixels_per_meter: f32,
}

/// Where props cast shadows (milestone 12, D5 (b)): each cascade's box, and the shadows' reach
/// (meters from the eye).
#[derive(Debug, Clone, Copy)]
pub struct ShadowCasterView<'a> {
    pub cascades: &'a [Frustum],
    pub reach: f32,
}

/// The selection's second output (milestone 12): where props cast, and each cascade's copies.
pub struct ShadowCasting<'a, 'b> {
    pub view: ShadowCasterView<'a>,
    /// One per cascade of `view`, at least.
    pub batches: &'b mut [MeshBatchBuilder],
}

/// Whether a kind's mesh is drawn `distance` meters from the eye, wherever the view looks: not
/// handed over or ended, not faded out where the kind ends, not yet all impostor.
fn mesh_drawn_at(drawn: &PropKindDrawn, reach: PropReach, distance: f32) -> bool {
    if distance > reach.near {
        return false;
    }
    if let Some((start, end)) = reach.impostor_band()
        && drawn.impostor.is_some()
        && reach.far.is_some()
        && distance >= start
    {
        return fade_amount(distance, start, end) > 0.0;
    }
    if reach.far.is_none() {
        let (start, end) = reach.fade();
        return fade_amount(distance, start, end) > 0.0;
    }
    true
}

/// What the selection did this frame, for the overlay and the tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PropStats {
    /// Props drawn, by level of detail.
    pub per_level: [u32; MAX_PROP_LEVELS],
    /// Props of a loaded cell not drawn: outside the view, past their draw distance, or in
    /// a cell outside the view.
    pub culled: u32,
    /// Props handed over to the far props, beyond their kind's near distance (milestone 10).
    pub handed_over: u32,
    /// Props drawn as their impostor from here (milestone 11), the cross-fade's band included:
    /// handed to the far props' selection with their amount.
    pub impostors: u32,
}

impl PropStats {
    #[cfg(test)]
    pub fn drawn(&self) -> u32 {
        self.per_level.iter().sum()
    }
}

/// Selects the props to draw from `cells` and pushes their copies to `batch` (see the
/// module's documentation). `kind` gives a kind ready to draw and how far it reaches; a prop
/// whose kind is not ready is skipped. `tint` colors the props by their level (`L`). The
/// props beyond their kind's near distance that its far representation draws go to
/// `handed_over` (cleared first).
#[cfg(test)]
pub fn select_props<'a>(
    cells: impl IntoIterator<Item = PropCell<'a>>,
    kind: impl Fn(u16) -> Option<(&'a PropKindDrawn, PropReach)>,
    view: &PropView,
    tint: bool,
    batch: &mut MeshBatchBuilder,
    handed_over: &mut Vec<HandedOver>,
) -> PropStats {
    select_props_and_shadow_casters(cells, kind, view, tint, batch, handed_over, None)
}

/// [`select_props`], and with `casting` the shadow casters too (milestone 12, D5 (b)): one walk
/// over the cells with two outputs.
pub fn select_props_and_shadow_casters<'a>(
    cells: impl IntoIterator<Item = PropCell<'a>>,
    kind: impl Fn(u16) -> Option<(&'a PropKindDrawn, PropReach)>,
    view: &PropView,
    tint: bool,
    batch: &mut MeshBatchBuilder,
    handed_over: &mut Vec<HandedOver>,
    mut casting: Option<ShadowCasting>,
) -> PropStats {
    handed_over.clear();
    let mut stats = PropStats::default();
    for cell in cells {
        let Some((low, high)) = cell.bounds else {
            continue;
        };
        let cell_in_view = view.frustum.intersects(low, high);
        let cell_casts = casting.as_ref().is_some_and(|casting| {
            casting
                .view
                .cascades
                .iter()
                .any(|cascade| cascade.intersects(low, high))
        });
        if !cell_in_view && !cell_casts {
            stats.culled += cell.props.len() as u32;
            continue;
        }
        for prop in cell.props {
            let Some((drawn, reach)) = kind(prop.kind) else {
                continue;
            };
            let model = placement_model(prop, cell.corner);
            let (center, radius) = drawn.sphere();
            let (center, radius) = (model.transform_point3(center), radius * prop.scale);
            // the distance from the eye to the sphere (0 inside it)
            let distance = (center.distance(view.eye) - radius).max(0.0);
            let (sphere_low, sphere_high) =
                (center - Vec3::splat(radius), center + Vec3::splat(radius));
            // its shadow (milestone 12): within the reach, wherever its mesh is drawn, at the
            // main view's level, into every cascade whose box holds it
            if let Some(casting) = casting.as_mut()
                && cell_casts
                && distance <= casting.view.reach
                && mesh_drawn_at(drawn, reach, distance)
            {
                let level = drawn.level_at(distance, view.pixels_per_meter);
                for (cascade, batch) in casting.view.cascades.iter().zip(casting.batches.iter_mut())
                {
                    if cascade.intersects(sphere_low, sphere_high) {
                        drawn.push_copy(batch, level, model, Vec4::ZERO, 1.0);
                    }
                }
            }
            let in_view = cell_in_view && view.frustum.intersects(sphere_low, sphere_high);
            if !in_view {
                stats.culled += 1;
                continue;
            }
            if distance > reach.near {
                // beyond the near distance: the far props' (if it reaches that far)
                if reach.far.is_some_and(|far| distance <= far) {
                    stats.handed_over += 1;
                    handed_over.push(HandedOver {
                        kind: prop.kind,
                        cell: cell.index,
                        instance: FarPropInstance::new(
                            cell.corner,
                            prop.position,
                            prop.yaw,
                            prop.scale,
                        ),
                    });
                } else {
                    stats.culled += 1;
                }
                continue;
            }
            let level = drawn.level_at(distance, view.pixels_per_meter);
            let tint = if tint {
                lod_tint(level as f32).extend(LOD_TINT_AMOUNT)
            } else {
                Vec4::ZERO
            };
            // from the cross-fade's band on, the impostor (milestone 11): its record carries the
            // mesh's share `f`, and takes the complement of it
            if let Some((start, end)) = reach.impostor_band()
                && drawn.impostor.is_some()
                && reach.far.is_some()
                && distance >= start
            {
                let amount = fade_amount(distance, start, end);
                if amount > 0.0 {
                    stats.per_level[(level as usize).min(MAX_PROP_LEVELS - 1)] += 1;
                    drawn.push_copy(batch, level, model, tint, amount);
                }
                stats.impostors += 1;
                handed_over.push(HandedOver {
                    kind: prop.kind,
                    cell: cell.index,
                    instance: FarPropInstance::new(
                        cell.corner,
                        prop.position,
                        prop.yaw,
                        prop.scale,
                    )
                    .with_fade(amount),
                });
                continue;
            }
            // where the kind ends for good, it fades; a hand-over to the far props never does
            let fade = if reach.far.is_none() {
                let (start, end) = reach.fade();
                fade_amount(distance, start, end)
            } else {
                1.0
            };
            if fade <= 0.0 {
                stats.culled += 1;
                continue;
            }
            stats.per_level[(level as usize).min(MAX_PROP_LEVELS - 1)] += 1;
            drawn.push_copy(batch, level, model, tint, fade);
        }
    }
    stats
}

/// A placed prop's model matrix, its position relative to its cell's `corner` (x, z).
pub fn placement_model(prop: &Prop, corner: Vec2) -> Mat4 {
    let [x, y, z] = prop.position;
    prop_model(
        Vec3::new(corner.x + x, y, corner.y + z),
        prop.yaw,
        prop.scale,
    )
}

/// The world-space box of a placed prop whose kind's mesh has `bounds` (object space).
pub fn prop_world_bounds(bounds: Bounds, prop: &Prop, corner: Vec2) -> Bounds {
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
            impostor: None,
        }
    }

    fn prop(x: f32, z: f32) -> Prop {
        Prop {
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
    fn cell<'a>(corner: Vec2, props: &'a [Prop]) -> PropCell<'a> {
        let bounds =
            props
                .iter()
                .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(low, high), prop| {
                    let (a, b) = prop_world_bounds(kind().bounds, prop, corner);
                    (low.min(a), high.max(b))
                });
        PropCell {
            index: 0,
            corner,
            props,
            bounds: Some(bounds),
        }
    }

    /// A kind reaching `near` meters, from its cells only.
    fn near_only(near: f32) -> PropReach {
        PropReach {
            near,
            far: None,
            impostor: None,
        }
    }

    fn select(cells: &[PropCell], draw_distance: f32) -> (PropStats, MeshBatchBuilder) {
        let (stats, batch, _) = select_reaching(cells, near_only(draw_distance));
        (stats, batch)
    }

    fn select_reaching(
        cells: &[PropCell],
        reach: PropReach,
    ) -> (PropStats, MeshBatchBuilder, Vec<HandedOver>) {
        let (frustum, eye) = view();
        let kind = kind();
        let mut batch = MeshBatchBuilder::default();
        let mut handed = Vec::new();
        let stats = select_props(
            cells.iter().copied(),
            |k| (k == 0).then_some((&kind, reach)),
            &PropView {
                frustum: &frustum,
                eye,
                pixels_per_meter: pixels_per_meter(FRAC_PI_4),
            },
            false,
            &mut batch,
            &mut handed,
        );
        batch.finish();
        (stats, batch, handed)
    }

    #[test]
    fn a_copy_is_one_draw_per_submesh_at_its_level() {
        let kind = kind();
        assert_eq!(kind.part(2, 1), 5);
        let mut batch = MeshBatchBuilder::default();
        kind.push_copy(&mut batch, 1, Mat4::IDENTITY, Vec4::ZERO, 1.0);
        // past the coarsest level: the coarsest
        kind.push_copy(&mut batch, 9, Mat4::IDENTITY, Vec4::ZERO, 1.0);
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
        let props: Vec<Prop> = (0..50)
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

    /// `[check: far props selection tests]` (milestone 10, D10 (2)): one rule by distance in a
    /// cell drawn here: a prop of a kind with a far representation is drawn here within its
    /// near distance, handed over beyond it (up to its far distance), never both; a kind
    /// without one fades over the last 10% of its distance and ends there; a hand-over never
    /// fades.
    #[test]
    fn props_are_drawn_here_or_handed_over_by_their_distance_alone() {
        let props: Vec<Prop> = [10.0, 80.0, 95.0, 150.0, 400.0]
            .iter()
            .map(|&z| prop(0.0, -z))
            .collect();
        let cells = [cell(Vec2::ZERO, &props)];
        // reaching 100 m from the cell, 300 m from the far props
        let reach = PropReach {
            near: 100.0,
            far: Some(300.0),
            impostor: None,
        };
        let (stats, batch, handed) = select_reaching(&cells, reach);
        // the sphere's distance: its center 1 m below the eye's height, radius sqrt(3)
        assert_eq!(stats.drawn(), 3, "{stats:?}");
        assert_eq!(stats.handed_over, 1, "the prop 150 m away");
        assert_eq!(stats.culled, 1, "400 m: beyond the far distance too");
        assert_eq!(handed[0].instance.position, [0.0, 0.0, -150.0]);
        assert_eq!(handed[0].instance.corner, [0.0, 0.0]);
        assert!(batch.batch().placements.iter().all(|p| p.fade == 1.0));
        assert!(batch.batch().draws.iter().all(|draw| !draw.faded));
        // without a far representation: the last 10 m before 100 m fade
        let (stats, batch, handed) = select_reaching(&cells, near_only(100.0));
        assert!(handed.is_empty());
        assert_eq!((stats.drawn(), stats.culled), (3, 2));
        let fades: Vec<f32> = batch.batch().placements.iter().map(|p| p.fade).collect();
        assert!(fades.contains(&1.0), "{fades:?}");
        assert!(
            fades.iter().any(|&fade| fade > 0.0 && fade < 1.0),
            "the prop about 93 m away fades: {fades:?}"
        );
        assert!(batch.batch().draws.iter().any(|draw| draw.faded));
        assert_eq!(
            PropReach {
                near: 150.0,
                far: None,
                impostor: None,
            }
            .fade(),
            (135.0, 150.0)
        );
        assert_eq!(reach.fade(), (270.0, 300.0));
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
            |_| Some((&kind, near_only(1000.0))),
            &view,
            true,
            &mut batch,
            &mut Vec::new(),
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

    /// `[check: prop selection tests]` (milestone 11, D7 (a), (ii), (1)): a kind with an
    /// impostor from 100 m: nearer than the band (90 m) a prop is its mesh alone; in the band
    /// its mesh covers a share `f` of each pixel and its impostor record carries the same `f`
    /// (one number for both halves, a function of the distance only); beyond, its impostor
    /// alone (the record's share 0, no mesh); the far props' hand-over beyond the near distance
    /// is unchanged.
    #[test]
    fn a_prop_turns_into_its_impostor_through_a_cross_fade() {
        let mut kind = kind();
        kind.impostor = Some(ImpostorId::from_index(0));
        let props: Vec<Prop> = [50.0, 94.0, 120.0, 400.0]
            .iter()
            .map(|&z| prop(0.0, -z))
            .collect();
        let cells = [cell(Vec2::ZERO, &props)];
        let reach = PropReach {
            near: 300.0,
            far: Some(1000.0),
            impostor: Some(100.0),
        };
        let (frustum, eye) = view();
        let select = |kind: &PropKindDrawn| {
            let mut batch = MeshBatchBuilder::default();
            let mut handed = Vec::new();
            let stats = select_props(
                cells.iter().copied(),
                |_| Some((kind, reach)),
                &PropView {
                    frustum: &frustum,
                    eye,
                    pixels_per_meter: pixels_per_meter(FRAC_PI_4),
                },
                false,
                &mut batch,
                &mut handed,
            );
            batch.finish();
            (stats, batch, handed)
        };
        let (stats, batch, handed) = select(&kind);
        assert_eq!(reach.impostor_band(), Some((90.0, 100.0)));
        // two copies a prop (two submeshes): the one at 50 m whole, the one at 94 m fading
        let placements = batch.batch().placements;
        let fades: Vec<f32> = placements.iter().map(|p| p.fade).collect();
        assert_eq!(fades.len(), 4, "{fades:?}");
        assert_eq!(&fades[..2], &[1.0, 1.0]);
        let share = fades[2];
        assert!(share > 0.0 && share < 1.0, "{share}");
        // the band's prop and the one beyond as impostor records, the 400 m one handed over
        assert_eq!(stats.impostors, 2);
        assert_eq!(stats.handed_over, 1);
        assert_eq!(handed.len(), 3);
        let at = |z: f32| {
            handed
                .iter()
                .find(|h| h.instance.position[2] == z)
                .expect("handed")
        };
        assert_eq!(at(-94.0).instance.fade, share, "one number for both halves");
        assert_eq!(at(-120.0).instance.fade, 0.0, "the impostor alone");
        assert!(!at(-400.0).instance.has_fade(), "the far props' hand-over");
        // a pure function of the view
        let (again, batch_again, handed_again) = select(&kind);
        assert_eq!(again, stats);
        assert_eq!(batch_again.batch().placements, placements);
        assert_eq!(handed_again, handed);
        // a kind without an impostor ignores the distance
        kind.impostor = None;
        let (stats, _, handed) = select(&kind);
        assert_eq!((stats.impostors, stats.drawn()), (0, 3));
        assert!(handed.iter().all(|h| !h.instance.has_fade()));
    }

    /// `[check: shadow reach tests]` (milestone 12, the owner's addition to D1):
    /// `--impostor-distance` replaces the impostor distance of every kind that has one, and
    /// leaves the others; a distance beyond a kind's draw distance, or not positive, is refused
    /// naming the kind. The cross-fade's band follows it (`PropReach::impostor_band`).
    #[test]
    fn the_impostor_distance_can_be_replaced_within_the_draw_distance() {
        use rol_world::format::PropKind;
        let kind = |name: &str, impostor| PropKind {
            name: name.to_owned(),
            draw_distance: 600.0,
            far_distance: Some(3000.0),
            impostor_distance: impostor,
        };
        let kinds = [kind("tree", Some(200.0)), kind("rock", None)];
        let replaced = with_impostor_distance(&kinds, 150.0).expect("within the draw distance");
        assert_eq!(replaced[0].impostor_distance, Some(150.0));
        assert_eq!(replaced[1], kinds[1]);
        let reach = PropReach {
            near: replaced[0].draw_distance,
            far: replaced[0].far_distance,
            impostor: replaced[0].impostor_distance,
        };
        assert_eq!(reach.impostor_band(), Some((135.0, 150.0)));
        assert_eq!(
            with_impostor_distance(&kinds, 600.0).expect("at the draw distance")[0]
                .impostor_distance,
            Some(600.0)
        );
        for refused in [601.0, 0.0, -5.0] {
            let error = with_impostor_distance(&kinds, refused).expect_err("refused");
            assert!(
                error.contains("\"tree\"") && error.contains("600"),
                "{error}"
            );
        }
        // a kind without an impostor keeps none, whatever the distance
        assert_eq!(
            with_impostor_distance(&kinds[1..], 5000.0).expect("no impostor to replace"),
            kinds[1..]
        );
    }

    /// `[check: shadow caster tests]` (milestone 12, D5 (b) with (1), D1 (b)): in the same walk
    /// as the main view's selection, every prop within the shadows' reach whose mesh is drawn at
    /// its distance casts, off screen too, at the level the main view's rule gives it, fully
    /// (a fading copy and a cross-fade's mesh half alike), into each cascade whose box holds it;
    /// beyond the reach, handed over or impostor alone, it does not; a pure function of its
    /// inputs.
    #[test]
    fn props_cast_into_the_cascades_holding_them_at_the_main_views_level() {
        let mut kind = kind();
        kind.impostor = Some(ImpostorId::from_index(0));
        // behind the camera (off screen), in view, in the cross-fade's band, an impostor
        let props: Vec<Prop> = [-12.0, 30.0, 94.0, 104.0]
            .iter()
            .map(|&z| prop(0.0, -z))
            .collect();
        let cells = [cell(Vec2::ZERO, &props)];
        let (frustum, eye) = view();
        let view = PropView {
            frustum: &frustum,
            eye,
            pixels_per_meter: pixels_per_meter(FRAC_PI_4),
        };
        // two cascades: one holding everything, one the main view's frustum alone
        let cascades = [Frustum::everything(), frustum];
        let select = |kind: &PropKindDrawn, reach: PropReach, shadow_reach: f32| {
            let mut batch = MeshBatchBuilder::default();
            let mut casters = [MeshBatchBuilder::default(), MeshBatchBuilder::default()];
            let mut handed = Vec::new();
            let stats = select_props_and_shadow_casters(
                cells.iter().copied(),
                |_| Some((kind, reach)),
                &view,
                false,
                &mut batch,
                &mut handed,
                Some(ShadowCasting {
                    view: ShadowCasterView {
                        cascades: &cascades,
                        reach: shadow_reach,
                    },
                    batches: &mut casters,
                }),
            );
            batch.finish();
            for caster in &mut casters {
                caster.finish();
            }
            (stats, batch, casters)
        };
        let reach = PropReach {
            near: 300.0,
            far: Some(1000.0),
            impostor: Some(100.0),
        };
        let (stats, batch, casters) = select(&kind, reach, 110.0);
        // the distance as the selection measures it: from the eye to the sphere
        let distance = |z: f32| {
            let (center, radius) = kind.sphere();
            let model = placement_model(&prop(0.0, -z), Vec2::ZERO);
            (model.transform_point3(center).distance(eye) - radius).max(0.0)
        };
        let copies = |caster: &MeshBatchBuilder| {
            let mut found: Vec<(f32, u32, f32)> = caster
                .batch()
                .draws
                .iter()
                .flat_map(|draw| {
                    caster.batch().placements
                        [draw.instances.start as usize..draw.instances.end as usize]
                        .iter()
                        .map(|placement| (-placement.model.w_axis.z, draw.part, placement.fade))
                })
                .collect();
            found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            found
        };
        // the cascade holding everything: the prop behind the camera, the one in view, the
        // cross-fade's mesh half, each submesh at the main view's level, fully
        let all = copies(&casters[0]);
        let expected: Vec<(f32, u32, f32)> = [-12.0_f32, 30.0, 94.0]
            .iter()
            .flat_map(|&z| {
                let level = kind.level_at(distance(z), view.pixels_per_meter);
                [(z, kind.part(level, 0), 1.0), (z, kind.part(level, 1), 1.0)]
            })
            .collect();
        assert_eq!(all, expected);
        // the main view's cascade: not the prop behind the camera
        assert!(copies(&casters[1]).iter().all(|&(z, _, _)| z > 0.0));
        assert_eq!(copies(&casters[1]).len(), 4);
        // the main view draws the band's mesh half faded, and nothing behind the camera
        let drawn: Vec<f32> = batch.batch().placements.iter().map(|p| p.fade).collect();
        assert_eq!(drawn.len(), 4);
        assert!(drawn.iter().any(|&fade| fade < 1.0));
        assert_eq!(stats.impostors, 2, "the band's and the impostor's");
        // past the shadows' reach a drawn prop does not cast
        let (_, near, short) = select(&kind, reach, 50.0);
        assert_eq!(
            copies(&short[0]).len(),
            4,
            "behind the camera and in view only"
        );
        assert_eq!(near.batch().placements.len(), 4, "drawn all the same");
        // a fading copy where a kind ends for good casts fully too
        let ending = PropReach {
            near: 100.0,
            far: None,
            impostor: None,
        };
        kind.impostor = None;
        let (_, batch, casters) = select(&kind, ending, 110.0);
        let fading: Vec<f32> = copies(&casters[0])
            .iter()
            .map(|&(_, _, fade)| fade)
            .collect();
        assert_eq!(fading, [1.0; 6], "behind, in view and in the band: fully");
        assert!(batch.batch().placements.iter().any(|p| p.fade < 1.0));
        // a pure function of its inputs
        let (_, _, again) = select(&kind, ending, 110.0);
        assert_eq!(copies(&again[0]), copies(&casters[0]));
        // nothing casts without a caster output: the selection is milestone 9's
        let (plain, _, _) = select_reaching(&cells, ending);
        assert_eq!(plain.drawn(), 2, "in view and in the band");
    }
}
