//! The region's far props (milestone 10, D10 (a) with (2), D15 (b), D16 (b)): what is drawn
//! of the props beyond their kind's near distance, up to its far distance, so forests and
//! rocks reach toward the horizon instead of ending at the ring of loaded cells. Presentation
//! over plain data: `app` loads the region's far props and registers their records; this
//! module chooses, every frame, what of them to draw ([`FarSelection::select`]).
//!
//! - **Per cell, not per prop**: the records of a kind are uploaded once, cell by cell, so
//!   a cell's props of a kind are one contiguous slice. The selection works on slices: a
//!   cell's box (around its props' bounding spheres) against the view's frustum, and the
//!   distance from the eye to the box's nearest point against the kind's far distance.
//! - **The level, per cell** (D1 (b'), D10's expert advice): the coarsest whose error, seen
//!   from the box's nearest point, stays under a pixel (milestone 9's rule). That point is
//!   nearer than any of the cell's props, so the level is never coarser than the one the
//!   near path would give each prop: a hand-over moves a prop by at most a level switch.
//! - **One rule by distance** (D10 (2)): a cell drawn from its own props (loaded, its kinds
//!   ready) is skipped here: the near path measures each of its props and **hands over**
//!   those beyond the near distance (`super::props::HandedOver`), which this selection draws
//!   at the cell's level, the same level as when the cell is not loaded. Streaming changes
//!   which path measures a prop, never what is drawn beyond the near distance.
//! - **Grouped by (kind, level)**: every visible slice of a level of a kind is copied into
//!   one range of the frame's instances (neighboring slices in one copy), the handed-over
//!   props written after them, and the range drawn once per submesh.
//! - **The end fades** (D16 (b)): over the last [`super::props::FADE_SHARE`] of the far
//!   distance each prop covers a falling share of each pixel's samples (computed by the
//!   shader from its own distance); a cell entirely nearer than the fade draws without it.
//!
//! - **Impostors** (milestone 11, D7): a kind with an impostor is drawn as it wherever the
//!   cell's nearest point is beyond its impostor distance (every far cell, the impostor
//!   distance being under the near distance), and so are the props the near path hands over
//!   with their cross-fade's amount: one group per kind, every slice and record of it drawn as
//!   one instanced draw of quads ([`ImpostorDraw`]). The far fade at the end works on them too.
//!
//! No state between frames: the same view and data give the same draws.

use std::ops::Range;

use glam::{Vec2, Vec3, Vec4};

use super::props::{HandedOver, PropKindDrawn, PropReach, PropView};
use crate::render::terrain::LOD_TINT_AMOUNT;
use crate::render::{
    FarCopy, FarDraw, FarFrame, FarPropInstance, FarRecordsId, FarWrite, ImpostorDraw,
};

/// The far props' own color with `L` (linear RGB): a pink none of the levels' tints is.
pub const FAR_TINT: Vec3 = Vec3::new(1.0, 0.35, 0.7);
/// The impostors' own color with `L` (milestone 11): black, the one color none of the levels'
/// rainbow and white nor the far props' pink is near (with `L` impostors look darkened).
pub const IMPOSTOR_TINT: Vec3 = Vec3::ZERO;

/// The level key of a kind's impostor group: past every mesh level.
const IMPOSTOR: u32 = u32::MAX;

/// A copy of a kind drawn alone as its impostor (a capture's fixed prop, milestone 11): the
/// kind as registered alone, and the copy as a far record (its cross-fade's amount written).
#[derive(Debug, Clone, Copy)]
pub struct FixedImpostor<'a> {
    pub kind: &'a PropKindDrawn,
    pub instance: FarPropInstance,
}

/// A kind's far props as registered: its records (cell by cell) and each cell's slice.
#[derive(Debug, Clone, PartialEq)]
pub struct FarKind {
    pub kind: u16,
    pub records: FarRecordsId,
    /// By the region's index of the cell (row by row): every cell of the region.
    pub cells: Vec<FarKindCell>,
}

/// One cell's far props of a kind: its slice of the records, the box around their origins
/// (world space) and their largest scale.
#[derive(Debug, Clone, PartialEq)]
pub struct FarKindCell {
    pub range: Range<u32>,
    pub low: Vec3,
    pub high: Vec3,
    pub max_scale: f32,
}

impl FarKindCell {
    /// A cell's far props of a kind, from their records (`first` the index of the first).
    pub fn of(records: &[FarPropInstance], first: u32) -> Self {
        let (low, high) = records.iter().fold(
            (Vec3::INFINITY, Vec3::NEG_INFINITY),
            |(low, high), record| {
                let origin = Vec3::new(
                    record.corner[0] + record.position[0],
                    record.position[1],
                    record.corner[1] + record.position[2],
                );
                (low.min(origin), high.max(origin))
            },
        );
        Self {
            range: first..first + records.len() as u32,
            low,
            high,
            max_scale: records
                .iter()
                .map(|record| record.scale)
                .fold(0.0, f32::max),
        }
    }

    /// The box around its props' bounding spheres, for a kind whose sphere in object space is
    /// (`center`, `radius`): a prop's sphere center is its origin plus the turned, scaled
    /// center, so within `scale x (|center| + radius)` of the origin.
    pub fn bounds(&self, center: Vec3, radius: f32) -> (Vec3, Vec3) {
        let reach = Vec3::splat(self.max_scale * (center.length() + radius));
        (self.low - reach, self.high + reach)
    }
}

/// The distances from `eye` to the nearest and the farthest point of a box.
fn box_distances(eye: Vec3, (low, high): (Vec3, Vec3)) -> (f32, f32) {
    let nearest = eye.clamp(low, high).distance(eye);
    let farthest = (eye - low).abs().max((eye - high).abs()).length();
    (nearest, farthest)
}

/// What the far props' selection did this frame, for the overlay and the tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FarStats {
    /// Far props drawn (copied and handed over).
    pub drawn: u32,
    /// Cells whose slices were drawn.
    pub cells: u32,
    /// Far props of cells left out: outside the view or beyond their far distance.
    pub culled: u32,
    /// Of the far props drawn, those drawn as their impostor, with the impostor copies handed
    /// over by the near path (milestone 11).
    pub impostors: u32,
}

/// What a kind's group of a (level, fading) draws: a cell's slice, or a handed-over prop.
#[derive(Debug, Clone)]
enum Item {
    Slice(Range<u32>),
    Handed(FarPropInstance),
}

/// One item of a kind's selection, with its group's key and the order it came in: sorted
/// in place (no scratch memory), the push order keeping slices before handed-over props and
/// neighbors next to each other.
#[derive(Debug, Clone)]
struct Entry {
    key: (u32, bool),
    order: u32,
    item: Item,
}

/// The far props a frame draws, rebuilt every frame in the same memory.
#[derive(Debug, Default)]
pub struct FarSelection {
    /// A kind's items, grouped by sorting (reused from kind to kind and frame to frame).
    entries: Vec<Entry>,
    copies: Vec<FarCopy>,
    writes: Vec<FarWrite>,
    written: Vec<FarPropInstance>,
    draws: Vec<FarDraw>,
    impostors: Vec<ImpostorDraw>,
    instance_count: u32,
}

impl FarSelection {
    /// Selects the far props to draw (see the module's documentation). `drawn` gives a kind
    /// ready to draw and how far it reaches; `near_drawn` says whether the region's cell of
    /// an index is drawn from its own props (whose far part `handed_over` brings). `tint`
    /// colors them with [`FAR_TINT`] and the impostors with [`IMPOSTOR_TINT`] (`L`). `fixed`
    /// are copies drawn alone as their impostor (a capture's).
    #[allow(clippy::too_many_arguments)] // the selection's inputs, each a different source
    pub fn select<'a>(
        &mut self,
        kinds: &[FarKind],
        drawn: impl Fn(u16) -> Option<(&'a PropKindDrawn, PropReach)>,
        near_drawn: impl Fn(usize) -> bool,
        handed_over: &[HandedOver],
        fixed: &[FixedImpostor],
        view: &PropView,
        tint: bool,
    ) -> FarStats {
        self.copies.clear();
        self.writes.clear();
        self.written.clear();
        self.draws.clear();
        self.impostors.clear();
        self.instance_count = 0;
        let mut stats = FarStats::default();
        let (impostor_tint, tint) = if tint {
            (
                IMPOSTOR_TINT.extend(LOD_TINT_AMOUNT),
                FAR_TINT.extend(LOD_TINT_AMOUNT),
            )
        } else {
            (Vec4::ZERO, Vec4::ZERO)
        };
        for far_kind in kinds {
            let Some((kind, reach)) = drawn(far_kind.kind) else {
                continue;
            };
            let Some(far) = reach.far else {
                continue;
            };
            let (fade_start, _) = reach.fade();
            let (center, radius) = kind.sphere();
            // its impostor and from how far it is drawn as it
            let impostor = kind.impostor.zip(reach.impostor);
            // a cell's level (or the impostor) and whether it may fade; `None` if it shows
            // nothing
            let place = |cell: &FarKindCell| {
                let bounds = cell.bounds(center, radius);
                if !view.frustum.intersects(bounds.0, bounds.1) {
                    return None;
                }
                let (nearest, farthest) = box_distances(view.eye, bounds);
                (nearest <= far).then(|| match impostor {
                    // the impostor writes its own mask: one group whether it fades or not
                    Some((_, from)) if nearest >= from => (IMPOSTOR, false),
                    _ => (
                        kind.level_at(nearest, view.pixels_per_meter),
                        farthest > fade_start,
                    ),
                })
            };
            self.entries.clear();
            let mut order = 0;
            let mut push = |entries: &mut Vec<Entry>, key, item| {
                entries.push(Entry { key, order, item });
                order += 1;
            };
            for (index, cell) in far_kind.cells.iter().enumerate() {
                if cell.range.is_empty() || near_drawn(index) {
                    continue;
                }
                let count = cell.range.end - cell.range.start;
                match place(cell) {
                    Some(key) => {
                        stats.cells += 1;
                        stats.drawn += count;
                        push(&mut self.entries, key, Item::Slice(cell.range.clone()));
                    }
                    None => stats.culled += count,
                }
            }
            for handed in handed_over.iter().filter(|h| h.kind == far_kind.kind) {
                // an impostor copy of the near path (its cross-fade's amount written); else its
                // cell's level: the same as when the cell is not loaded
                let key = if handed.instance.has_fade() && impostor.is_some() {
                    (IMPOSTOR, false)
                } else {
                    far_kind
                        .cells
                        .get(handed.cell)
                        .and_then(&place)
                        .unwrap_or((kind.level_at(0.0, view.pixels_per_meter), true))
                };
                stats.drawn += 1;
                push(&mut self.entries, key, Item::Handed(handed.instance));
            }
            self.entries
                .sort_unstable_by_key(|entry| (entry.key, entry.order));
            let mut start = 0;
            while start < self.entries.len() {
                let (level, faded) = self.entries[start].key;
                let end = self.entries[start..]
                    .iter()
                    .position(|entry| entry.key != (level, faded))
                    .map_or(self.entries.len(), |count| start + count);
                let first = self.instance_count;
                let written_from = self.written.len() as u32;
                for entry in &self.entries[start..end] {
                    match &entry.item {
                        Item::Slice(slice) => {
                            let count = slice.end - slice.start;
                            match self.copies.last_mut() {
                                // the next slice of the records right after: one copy
                                Some(copy)
                                    if copy.records == far_kind.records
                                        && copy.source.end == slice.start
                                        && copy.destination
                                            + (copy.source.end - copy.source.start)
                                            == self.instance_count =>
                                {
                                    copy.source.end = slice.end;
                                }
                                _ => self.copies.push(FarCopy {
                                    records: far_kind.records,
                                    source: slice.clone(),
                                    destination: self.instance_count,
                                }),
                            }
                            self.instance_count += count;
                        }
                        Item::Handed(instance) => self.written.push(*instance),
                    }
                }
                let written = self.written.len() as u32 - written_from;
                if written > 0 {
                    self.writes.push(FarWrite {
                        destination: self.instance_count,
                        instances: written_from..written_from + written,
                    });
                    self.instance_count += written;
                }
                if let (IMPOSTOR, Some((id, _))) = (level, impostor) {
                    stats.impostors += self.instance_count - first;
                    self.impostors.push(ImpostorDraw {
                        impostor: id,
                        instances: first..self.instance_count,
                        sphere: center.extend(radius),
                        fade: Vec2::new(fade_start, far),
                        tint: impostor_tint,
                    });
                    start = end;
                    continue;
                }
                let level = level.min(kind.level_errors.len() as u32 - 1);
                for (submesh, &material) in kind.materials.iter().enumerate() {
                    self.draws.push(FarDraw {
                        mesh: kind.mesh,
                        part: kind.part(level, submesh as u32),
                        material,
                        instances: first..self.instance_count,
                        sphere: center.extend(radius),
                        fade: Vec2::new(fade_start, far),
                        tint,
                        faded,
                    });
                }
                start = end;
            }
        }
        self.select_fixed(fixed, impostor_tint);
        stats
    }

    /// Adds the copies drawn alone as their impostor, one draw each, after the rest.
    fn select_fixed(&mut self, fixed: &[FixedImpostor], tint: Vec4) {
        for copy in fixed {
            let Some(id) = copy.kind.impostor else {
                continue;
            };
            let (center, radius) = copy.kind.sphere();
            self.writes.push(FarWrite {
                destination: self.instance_count,
                instances: self.written.len() as u32..self.written.len() as u32 + 1,
            });
            self.written.push(copy.instance);
            self.impostors.push(ImpostorDraw {
                impostor: id,
                instances: self.instance_count..self.instance_count + 1,
                sphere: center.extend(radius),
                fade: Vec2::new(f32::INFINITY, f32::INFINITY),
                tint,
            });
            self.instance_count += 1;
        }
    }

    /// The frame's far props, as the renderer takes them.
    pub fn frame(&self) -> FarFrame<'_> {
        FarFrame {
            copies: &self.copies,
            writes: &self.writes,
            written: &self.written,
            instance_count: self.instance_count,
            draws: &self.draws,
            impostors: &self.impostors,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_4;

    use super::*;
    use crate::render::{MaterialId, MeshId, Viewpoint};
    use crate::scene::lod::Frustum;
    use crate::scene::props::pixels_per_meter;

    /// A kind of four levels (errors 0, 5 cm, 20 cm, 1 m), a 2 m cube, two submeshes.
    fn kind() -> PropKindDrawn {
        PropKindDrawn {
            mesh: MeshId::from_index(3),
            materials: vec![MaterialId::from_index(1), MaterialId::from_index(2)],
            level_errors: vec![0.0, 0.05, 0.2, 1.0],
            bounds: (Vec3::NEG_ONE, Vec3::ONE),
            impostor: None,
        }
    }

    const REACH: PropReach = PropReach {
        near: 600.0,
        far: Some(3000.0),
        impostor: None,
    };

    /// A row of cells of 256 m along -z from the origin, `per_cell` props in each, at its
    /// center.
    fn far_kind(cells: usize, per_cell: usize) -> (FarKind, Vec<FarPropInstance>) {
        let mut records = Vec::new();
        let mut far_cells = Vec::new();
        for index in 0..cells {
            let corner = Vec2::new(-128.0, -256.0 * (index as f32 + 1.0));
            let first = records.len() as u32;
            let these: Vec<FarPropInstance> = (0..per_cell)
                .map(|k| FarPropInstance::new(corner, [128.0 + k as f32, 0.0, 128.0], 0.5, 1.0))
                .collect();
            far_cells.push(FarKindCell::of(&these, first));
            records.extend(these);
        }
        let kind = FarKind {
            kind: 0,
            records: FarRecordsId::from_index(0),
            cells: far_cells,
        };
        (kind, records)
    }

    /// Looking down -z from 2 m above the origin.
    fn view(viewpoint: &Viewpoint) -> (Frustum, Vec3) {
        (Frustum::of_view(viewpoint, 16.0 / 9.0), viewpoint.eye)
    }

    fn eye() -> Viewpoint {
        Viewpoint {
            eye: Vec3::new(0.0, 2.0, 0.0),
            forward: Vec3::NEG_Z,
            vertical_fov: FRAC_PI_4,
        }
    }

    fn select(
        selection: &mut FarSelection,
        kinds: &[FarKind],
        near_drawn: impl Fn(usize) -> bool,
        handed: &[HandedOver],
        viewpoint: &Viewpoint,
    ) -> FarStats {
        let (frustum, eye) = view(viewpoint);
        let drawn = kind();
        selection.select(
            kinds,
            |k| (k == 0).then_some((&drawn, REACH)),
            near_drawn,
            handed,
            &[],
            &PropView {
                frustum: &frustum,
                eye,
                pixels_per_meter: pixels_per_meter(FRAC_PI_4),
            },
            false,
        )
    }

    /// `[check: far props selection tests]`: the cells in view within the far distance are
    /// drawn, grouped by (level, fading) into ranges of neighboring slices copied at once;
    /// a cell's level is never coarser than any of its props would get from the near path;
    /// the cells beyond the far distance and behind the eye are culled; the draws are one
    /// per (level, submesh), not one per cell.
    #[test]
    fn visible_cells_are_drawn_in_ranges_by_level_within_the_far_distance() {
        // 14 cells: out to 3.6 km, beyond the far distance
        let (far, records) = far_kind(14, 3);
        let mut selection = FarSelection::default();
        let stats = select(
            &mut selection,
            std::slice::from_ref(&far),
            |_| false,
            &[],
            &eye(),
        );
        let frame = selection.frame();
        // cells whose nearest point is within 3 km: the 12 nearest (the 12th starts at
        // 2 816 m), the rest culled
        assert_eq!(
            (stats.cells, stats.drawn, stats.culled),
            (12, 36, 6),
            "{stats:?}"
        );
        assert_eq!(frame.instance_count, 36);
        assert!(frame.writes.is_empty() && frame.written.is_empty());
        // one copy per run of neighboring slices of a group, the whole range covered
        let copied: u32 = frame
            .copies
            .iter()
            .map(|copy| copy.source.end - copy.source.start)
            .sum();
        assert_eq!(copied, 36);
        assert!(frame.copies.len() < 12, "{:?}", frame.copies);
        // two submeshes per group; every level's part is its own; never coarser than the
        // per-prop choice of the props it holds
        let kind = kind();
        let k = pixels_per_meter(FRAC_PI_4);
        assert_eq!(frame.draws.len() % 2, 0);
        for draw in frame.draws {
            let level = draw.part / 2;
            for instance in draw.instances.clone() {
                // the instance's record: where its copy came from
                let copy = frame
                    .copies
                    .iter()
                    .find(|copy| {
                        (copy.destination..copy.destination + copy.source.len() as u32)
                            .contains(&instance)
                    })
                    .expect("copied");
                let record = records[(copy.source.start + instance - copy.destination) as usize];
                let origin = Vec3::new(
                    record.corner[0] + record.position[0],
                    0.0,
                    record.corner[1] + record.position[2],
                );
                let distance = (origin.distance(eye().eye) - 3.0_f32.sqrt()).max(0.0);
                assert!(level <= kind.level_at(distance, k), "{draw:?} {distance}");
            }
        }
        // looking the other way: nothing
        let back = Viewpoint {
            forward: Vec3::Z,
            ..eye()
        };
        let stats = select(&mut selection, &[far], |_| false, &[], &back);
        assert_eq!((stats.drawn, stats.culled), (0, 42));
        assert!(selection.frame().draws.is_empty());
    }

    /// `[check: far props selection tests]` (D10 (2)): a cell drawn from its own props is not
    /// drawn here; its props beyond the near distance, handed over, are, at the cell's own
    /// level, so a prop gets the same level whether its cell is loaded or not: never drawn
    /// twice nor missing as its cell streams in or out.
    #[test]
    fn a_loaded_cells_props_beyond_the_near_distance_come_handed_over_at_its_level() {
        let (far, records) = far_kind(6, 2);
        let mut selection = FarSelection::default();
        // unloaded: the cell 3 (768 to 1 024 m away) drawn from its slice
        select(
            &mut selection,
            std::slice::from_ref(&far),
            |_| false,
            &[],
            &eye(),
        );
        let level_of = |selection: &FarSelection, instance: u32| {
            selection
                .frame()
                .draws
                .iter()
                .find(|draw| draw.instances.contains(&instance))
                .map(|draw| draw.part / 2)
        };
        let unloaded: Vec<Option<u32>> = (6..8).map(|i| level_of(&selection, i)).collect();
        let total = selection.frame().instance_count;
        // loaded (cells 0 to 3), the near path handing over cell 3's props
        let handed: Vec<HandedOver> = records[6..8]
            .iter()
            .map(|&instance| HandedOver {
                kind: 0,
                cell: 3,
                instance,
            })
            .collect();
        select(
            &mut selection,
            std::slice::from_ref(&far),
            |cell| cell <= 3,
            &handed,
            &eye(),
        );
        let frame = selection.frame();
        assert_eq!(
            frame.instance_count,
            total - 6,
            "cells 0 to 2's 6 props are drawn near"
        );
        assert_eq!(frame.written.to_vec(), records[6..8].to_vec());
        assert_eq!(frame.writes.len(), 1);
        let written_at = frame.writes[0].destination;
        let loaded: Vec<Option<u32>> = (written_at..written_at + 2)
            .map(|i| level_of(&selection, i))
            .collect();
        assert_eq!(loaded, unloaded, "the same level, loaded or not");
        // every instance drawn once
        let drawn: u32 = frame
            .draws
            .iter()
            .step_by(2)
            .map(|draw| draw.instances.end - draw.instances.start)
            .sum();
        assert_eq!(drawn, frame.instance_count);
    }

    /// `[check: far props selection tests]` (D16 (b)): a cell reaching into the last 10% of
    /// the far distance is drawn fading, a nearer one not; the draw carries the fade's start
    /// and end; the same view always gives the same draws (no state between frames).
    #[test]
    fn cells_reaching_the_fade_draw_faded_and_the_selection_is_stateless() {
        let (far, _) = far_kind(12, 1);
        let mut selection = FarSelection::default();
        select(
            &mut selection,
            std::slice::from_ref(&far),
            |_| false,
            &[],
            &eye(),
        );
        let first = selection.frame().draws.to_vec();
        assert!(first.iter().any(|draw| draw.faded) && first.iter().any(|draw| !draw.faded));
        assert!(
            first
                .iter()
                .all(|draw| draw.fade == Vec2::new(2700.0, 3000.0))
        );
        // the faded draws hold the farthest props
        let faded_start = first
            .iter()
            .filter(|draw| draw.faded)
            .map(|draw| draw.instances.start)
            .min()
            .expect("faded");
        assert!(
            first
                .iter()
                .filter(|draw| !draw.faded)
                .all(|draw| draw.instances.end <= faded_start)
        );
        // another frame in between, then the same view: the same draws
        let side = Viewpoint {
            forward: Vec3::X,
            ..eye()
        };
        select(
            &mut selection,
            std::slice::from_ref(&far),
            |_| false,
            &[],
            &side,
        );
        select(
            &mut selection,
            std::slice::from_ref(&far),
            |_| false,
            &[],
            &eye(),
        );
        assert_eq!(selection.frame().draws, first.as_slice());
    }

    /// `[check: tint and overlay text tests]`: with `L` the far props carry their own tint,
    /// none of the levels'; without it none. With no kinds (`--no-props`) nothing is drawn.
    #[test]
    fn the_far_props_tint_is_their_own_and_no_kinds_draw_nothing() {
        use crate::render::terrain::{LOD_TINTS, lod_tint};

        let (far, _) = far_kind(3, 1);
        let (frustum, eye) = view(&eye());
        let drawn = kind();
        let view = PropView {
            frustum: &frustum,
            eye,
            pixels_per_meter: pixels_per_meter(FRAC_PI_4),
        };
        let mut selection = FarSelection::default();
        let draw = |selection: &mut FarSelection, tint| {
            selection.select(
                std::slice::from_ref(&far),
                |k| (k == 0).then_some((&drawn, REACH)),
                |_| false,
                &[],
                &[],
                &view,
                tint,
            );
            selection.frame().draws.to_vec()
        };
        let tinted = draw(&mut selection, true);
        assert!(!tinted.is_empty());
        assert!(
            tinted
                .iter()
                .all(|draw| draw.tint == FAR_TINT.extend(LOD_TINT_AMOUNT))
        );
        assert!((0..LOD_TINTS.len()).all(|level| lod_tint(level as f32) != FAR_TINT));
        assert!(
            draw(&mut selection, false)
                .iter()
                .all(|draw| draw.tint == Vec4::ZERO)
        );
        let stats = selection.select(&[], |_| None, |_| false, &[], &[], &view, false);
        assert_eq!(stats, FarStats::default());
        assert!(selection.frame().draws.is_empty() && selection.frame().instance_count == 0);
    }

    /// The box of a cell's far props holds every prop's bounding sphere, whatever its turn.
    #[test]
    fn a_cells_box_holds_its_props_spheres() {
        let corner = Vec2::new(256.0, 512.0);
        let records: Vec<FarPropInstance> = [(10.0, 0.8, 0.0), (200.0, 1.2, 2.0)]
            .iter()
            .map(|&(x, scale, yaw)| FarPropInstance::new(corner, [x, 5.0, 30.0], yaw, scale))
            .collect();
        let cell = FarKindCell::of(&records, 4);
        assert_eq!(cell.range, 4..6);
        assert_eq!(cell.max_scale, 1.2);
        let (center, radius) = (Vec3::new(0.0, 2.5, 0.0), 3.0);
        let (low, high) = cell.bounds(center, radius);
        for record in &records {
            let origin = Vec3::new(corner.x + record.position[0], 5.0, corner.y + 30.0);
            let sphere = origin + glam::Quat::from_rotation_y(record.yaw) * (center * record.scale);
            let r = Vec3::splat(radius * record.scale);
            assert!((sphere - r).cmpge(low).all() && (sphere + r).cmple(high).all());
        }
    }

    /// `[check: prop selection tests]` (milestone 11, scope item 7): a kind with an impostor is
    /// drawn as it in every far cell beyond its impostor distance, from the same records, in
    /// one draw however many cells and levels; the near path's impostor copies join that draw;
    /// a kind without one keeps its mesh levels; with `L` the impostors carry their own tint,
    /// none of the levels' nor the far props'.
    #[test]
    fn far_cells_beyond_the_impostor_distance_draw_impostors() {
        use crate::render::ImpostorId;
        use crate::render::terrain::{LOD_TINTS, lod_tint};

        let (far, records) = far_kind(8, 2);
        let mut with_impostor = kind();
        with_impostor.impostor = Some(ImpostorId::from_index(3));
        let reach = PropReach {
            impostor: Some(200.0),
            ..REACH
        };
        let (frustum, eye) = view(&eye());
        let view = PropView {
            frustum: &frustum,
            eye,
            pixels_per_meter: pixels_per_meter(FRAC_PI_4),
        };
        let near_copy = HandedOver {
            kind: 0,
            cell: 0,
            instance: records[0].with_fade(0.25),
        };
        let mut selection = FarSelection::default();
        let stats = selection.select(
            std::slice::from_ref(&far),
            |k| (k == 0).then_some((&with_impostor, reach)),
            |cell| cell == 0,
            std::slice::from_ref(&near_copy),
            &[],
            &view,
            true,
        );
        let frame = selection.frame();
        // cell 0 is drawn near: the other 7 cells' 14 props, and the near path's copy
        assert!(frame.draws.is_empty(), "{:?}", frame.draws);
        assert_eq!(frame.impostors.len(), 1);
        let draw = &frame.impostors[0];
        assert_eq!(draw.impostor, ImpostorId::from_index(3));
        assert_eq!(draw.instances.end - draw.instances.start, 15);
        assert_eq!(stats.impostors, 15);
        assert_eq!(frame.written, &[near_copy.instance]);
        assert_eq!(draw.tint, IMPOSTOR_TINT.extend(LOD_TINT_AMOUNT));
        assert_ne!(IMPOSTOR_TINT, FAR_TINT);
        assert!((0..LOD_TINTS.len()).all(|level| lod_tint(level as f32) != IMPOSTOR_TINT));
        // without an impostor: the mesh levels, as in milestone 10
        let plain = kind();
        selection.select(
            std::slice::from_ref(&far),
            |k| (k == 0).then_some((&plain, REACH)),
            |_| false,
            &[],
            &[],
            &view,
            false,
        );
        assert!(selection.frame().impostors.is_empty());
        assert!(!selection.frame().draws.is_empty());
    }
}
