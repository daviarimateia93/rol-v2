//! The terrain's **level of detail** (milestone 8, D1 (a): CDLOD, Strugar 2009): which
//! pieces of terrain are drawn, and how finely, every frame, on the CPU. Plain math over
//! plain data, no GPU: it hands the renderer one instance per piece (`TerrainNodeInstance`)
//! grouped by where its heights come from (`TerrainBatch`).
//!
//! - **A quadtree over the region**: a node at level `k` is a square of `32 x 2^k` m drawn
//!   with the same patch of 32 x 32 squares, so its vertices are `2^k` m apart. Level 0
//!   (32 m nodes, 1 m between vertices) is the cells' own samples; a level 3 node is
//!   exactly a cell; the **roots** are a grid of level [`MAX_LEVEL`] nodes (2 km) laid from
//!   the region's corner, any number of them (a region need not be a power of two: a root
//!   or node reaching past the region's edge is always split, down to cells, which fit).
//! - **Ranges** (D4 (a)): level `k` is drawn up to `R0 x 2^k` m from the **LOD center**
//!   (D5 (b): the character, the streaming's center), the distance measured in 3D to each
//!   node's box. A node is split into its four children when its box reaches into the
//!   range of the level below; a child whose own box does not is drawn as a quarter of its
//!   parent, at the parent's level (Strugar's "part of a node").
//! - **Where the data is**: levels 0 to 2 read a loaded cell; levels 3 and up the horizon
//!   map. A level 3 node whose cell is not loaded (beyond the ring, still loading, or
//!   failed: D15 (a)) is not split: it is drawn from the horizon map, never left out.
//!   Next to finer nodes it leaves a crack (a T-junction) until the cell arrives, accepted
//!   (scope item 3).
//! - **Boxes** from min/max pyramids (`rol_world::RangePyramid`): a loaded cell's own (85
//!   ranges, from its 1 m samples), and the horizon map's for the nodes it draws. A node of
//!   level 4 or more gets the horizon map's box even where its descendants draw a loaded
//!   cell, whose 1 m samples may rise a few meters above the 8 m ones: such a node right at
//!   the frustum's edge may be culled while a peak would poke into view (within about 1 km,
//!   at the screen's edge). Accepted (review of PR #18); a margin on those boxes would fix
//!   it.
//! - **Frustum culling**: a node whose box lies entirely outside the view is not drawn, and
//!   not split. The view's frustum and the LOD center are separate inputs, so a shadow pass
//!   (milestone 12) selects with its cascade's box ([`Frustum::of_cascade`]: an orthographic
//!   frustum, six planes) and the same center: a node both select is the same node with the
//!   same morph, so the terrain casts exactly what is drawn.
//! - **Morphing**: within the last third of each level's range the vertices slide to the
//!   next coarser grid (`render::terrain::patch_vertex`). Where a level `k` node meets a
//!   level `k + 1` node, the shared edge lies outside the range of level `k` (that is why
//!   the coarser node was not split), so the finer node is fully morphed there: no crack.
//!   This holds if each range grows by more than a node's diagonal: R0 above about 91 m.
//!
//! The selection allocates nothing per frame: its output buffers are kept and reused
//! (docs/CONVENTIONS.md, section 9), and the recursion is at most [`MAX_LEVEL`] deep.

use glam::{Vec2, Vec3, Vec4};
use rol_world::{CellCoord, RangePyramid, RegionGrid};

use crate::render::shadow::Cascade;
use crate::render::{
    TerrainBatch, TerrainCellId, TerrainHorizonId, TerrainNodeInstance, TerrainSource, Viewpoint,
};

/// A level 0 node's side, in meters: one patch of 32 squares of 1 m.
pub const LEAF_SIZE: f32 = 32.0;
/// The level whose nodes are cells: the finest the horizon map draws.
pub const CELL_LEVEL: u32 = 3;
/// The roots' level: nodes of 2 048 m.
pub const MAX_LEVEL: u32 = 6;
/// Levels of detail, 0 to [`MAX_LEVEL`].
pub const LEVELS: usize = MAX_LEVEL as usize + 1;
/// Where the morph starts, as a fraction of the level's range: its last third.
pub const MORPH_START: f32 = 2.0 / 3.0;
/// Where the morph is complete, as a fraction of the range: a hair before its end, so a
/// vertex the CPU found outside the range is fully morphed on the GPU too, whatever the
/// rounding of its distance there.
pub const MORPH_END: f32 = 1.0 - 1.0 / 1024.0;
/// Triangles of a node drawn whole, and of a quarter node.
#[cfg(test)]
pub const WHOLE_TRIANGLES: u32 = 2048;
#[cfg(test)]
pub const QUARTER_TRIANGLES: u32 = 512;

/// The level of detail's settings: data, the seed of a graphics option (expert review).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LodSettings {
    /// Level 0's range, in meters (D4 (a): 120 m): level `k` reaches `r0 x 2^k`.
    pub r0: f32,
}

impl Default for LodSettings {
    fn default() -> Self {
        Self { r0: 120.0 }
    }
}

impl LodSettings {
    /// How far from the LOD center level `level` is drawn, in meters.
    pub fn range(&self, level: u32) -> f32 {
        self.r0 * (1_u32 << level) as f32
    }

    /// The distances where level `level`'s morph starts and is complete.
    pub fn morph(&self, level: u32) -> [f32; 2] {
        let range = self.range(level);
        [range * MORPH_START, range * MORPH_END]
    }
}

/// A view's frustum, as planes the selection tests node boxes against: the four sides and the
/// near plane of a perspective view (reversed-Z with no far plane), or the six faces of a
/// cascade's box (milestone 12). Planes are relative to a point near the view (the eye, the
/// render origin), as the renderer's; boxes are made relative to it first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frustum {
    eye: Vec3,
    /// `(normal, distance)`: a point `p` is inside when `normal . p + distance >= 0`. A
    /// perspective view's sixth plane holds everything (no far plane).
    planes: [Vec4; 6],
    /// No planes at all: everything is inside (for tests and a view-less selection).
    everything: bool,
}

impl Frustum {
    /// The frustum of a view with this aspect ratio (width over height).
    pub fn of_view(viewpoint: &Viewpoint, aspect_ratio: f32) -> Self {
        let m = viewpoint.view_proj_relative(aspect_ratio);
        let (x, y, z, w) = (m.row(0), m.row(1), m.row(2), m.row(3));
        // clip space: -w <= x <= w, -w <= y <= w, 0 <= z <= w (z <= w is the near plane in
        // reversed-Z; z >= 0, the far plane, is at infinity)
        Self {
            eye: viewpoint.eye,
            planes: [w + x, w - x, w + y, w - y, w - z, Vec4::W],
            everything: false,
        }
    }

    /// The box of a shadow cascade (milestone 12): an orthographic frustum, from its matrix
    /// relative to `origin` (the render origin), six planes (clip space: -1 <= x, y <= 1, 0 <= z
    /// <= 1, with w = 1).
    pub fn of_cascade(cascade: &Cascade, origin: Vec3) -> Self {
        let m = cascade.view_proj_from(origin);
        let (x, y, z, w) = (m.row(0), m.row(1), m.row(2), m.row(3));
        Self {
            eye: origin,
            planes: [w + x, w - x, w + y, w - y, z, w - z],
            everything: false,
        }
    }

    /// A frustum containing everything.
    #[cfg(test)]
    pub fn everything() -> Self {
        Self {
            eye: Vec3::ZERO,
            planes: [Vec4::ZERO; 6],
            everything: true,
        }
    }

    /// Whether any part of the box `low..high` (world space) may be inside.
    pub fn intersects(&self, low: Vec3, high: Vec3) -> bool {
        if self.everything {
            return true;
        }
        let (low, high) = (low - self.eye, high - self.eye);
        self.planes.iter().all(|plane| {
            // the box's corner farthest along the plane's normal
            let normal = plane.truncate();
            let corner = Vec3::select(normal.cmpge(Vec3::ZERO), high, low);
            normal.dot(corner) + plane.w >= 0.0
        })
    }
}

/// A node's box: its square, and the lowest and highest heights it may draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeBox {
    pub low: Vec3,
    pub high: Vec3,
}

impl NodeBox {
    /// The 3D distance from `point` to the box's nearest point (0 inside).
    pub fn distance(&self, point: Vec3) -> f32 {
        point.clamp(self.low, self.high).distance(point)
    }
}

/// What the selection reads: the region, the horizon map and the loaded cells.
pub struct LodSources<'a, Cells>
where
    Cells: Fn(CellCoord) -> Option<(TerrainCellId, &'a RangePyramid)>,
{
    pub grid: RegionGrid,
    /// The horizon map, registered, and its pyramid (a cell per leaf).
    pub horizon: TerrainHorizonId,
    pub horizon_pyramid: &'a RangePyramid,
    /// A loaded cell's registered data and pyramid (32 m leaves), or `None`.
    pub cell: Cells,
}

/// One node the selection chose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelectedNode {
    pub source: TerrainSource,
    /// World (x, z) of the source's sample (0, 0).
    pub source_corner: Vec2,
    pub level: u32,
    /// The node's corner, in its source's samples.
    pub origin: [u32; 2],
    /// Drawn over a quarter of a level `level` node's area (a child of a split node drawn
    /// at its parent's level).
    pub quarter: bool,
    /// Its box, for tests and debug drawing.
    pub bounds: NodeBox,
}

impl SelectedNode {
    /// The node's side, in meters.
    #[cfg(test)]
    pub fn size(&self) -> f32 {
        let size = LEAF_SIZE * (1_u32 << self.level) as f32;
        if self.quarter { size / 2.0 } else { size }
    }

    /// Samples of its source between two vertices of the patch.
    pub fn step(&self) -> u32 {
        if self.level >= CELL_LEVEL {
            1 << (self.level - CELL_LEVEL)
        } else {
            1 << self.level
        }
    }
}

/// The terrain's level of detail: the frame's selection and its render data, in buffers
/// kept between frames.
#[derive(Debug, Clone, Default)]
pub struct TerrainLod {
    pub settings: LodSettings,
    selected: Vec<SelectedNode>,
    nodes: Vec<TerrainNodeInstance>,
    batches: Vec<TerrainBatch>,
}

/// The selection's inputs for one frame, passed down the recursion.
struct Pass<'s, 'a, Cells>
where
    Cells: Fn(CellCoord) -> Option<(TerrainCellId, &'a RangePyramid)>,
{
    settings: LodSettings,
    sources: &'s LodSources<'a, Cells>,
    frustum: &'s Frustum,
    center: Vec3,
    out: &'s mut Vec<SelectedNode>,
}

impl<'a, Cells> Pass<'_, 'a, Cells>
where
    Cells: Fn(CellCoord) -> Option<(TerrainCellId, &'a RangePyramid)>,
{
    fn node_size(level: u32) -> f32 {
        LEAF_SIZE * (1_u32 << level) as f32
    }

    /// The region's cell under a node of level `level` at index `(x, z)` (from the
    /// region's corner, in nodes of that level): its first cell for larger nodes.
    fn first_cell(&self, level: u32, x: u32, z: u32) -> CellCoord {
        let min = self.sources.grid.extent.min;
        let (cx, cz) = if level >= CELL_LEVEL {
            let span = 1 << (level - CELL_LEVEL);
            (x * span, z * span)
        } else {
            let shift = CELL_LEVEL - level;
            (x >> shift, z >> shift)
        };
        CellCoord::new(min.x + cx as i32, min.z + cz as i32)
    }

    /// `(inside the region at all, wholly inside)`.
    fn placement(&self, level: u32, x: u32, z: u32) -> (bool, bool) {
        if level < CELL_LEVEL {
            return (true, true);
        }
        let extent = self.sources.grid.extent;
        let span = 1 << (level - CELL_LEVEL);
        let (cx, cz) = (x * span, z * span);
        let (width, depth) = (extent.width(), extent.depth());
        (
            cx < width && cz < depth,
            cx + span <= width && cz + span <= depth,
        )
    }

    /// The node's box: its square clipped to the region, and the heights its source holds
    /// there.
    fn bounds(&self, level: u32, x: u32, z: u32) -> NodeBox {
        let grid = &self.sources.grid;
        let (region_low, region_high) = grid.bounds();
        let size = Self::node_size(level);
        let low = region_low + Vec2::new(x as f32, z as f32) * size;
        let high = (low + Vec2::splat(size)).min(region_high);
        let cell = self.first_cell(level, x, z);
        let loaded = (self.sources.cell)(cell);
        let (min, max) = match (level.cmp(&CELL_LEVEL), loaded) {
            // a cell's own nodes: its pyramid, the block under the node
            (std::cmp::Ordering::Less, Some((_, pyramid))) => {
                let mask = (1 << (CELL_LEVEL - level)) - 1;
                pyramid
                    .range(level as usize, x & mask, z & mask)
                    .expect("a block of its cell")
            }
            // a loaded cell's whole range covers every sample its children may draw
            (std::cmp::Ordering::Equal, Some((_, pyramid))) => pyramid.whole(),
            _ => {
                // the pyramid stops where one block covers the whole region (a small
                // region, a standalone map): a node at least that large covers it all
                let pyramid = self.sources.horizon_pyramid;
                let level = (level.max(CELL_LEVEL) - CELL_LEVEL) as usize;
                if level < pyramid.level_count() {
                    pyramid.range(level, x, z).expect("a block of the region")
                } else {
                    pyramid.whole()
                }
            }
        };
        NodeBox {
            low: Vec3::new(low.x, min, low.y),
            high: Vec3::new(high.x, max, high.y),
        }
    }

    /// Adds the node at level `level` and index `(x, z)` (or the quarter of a level
    /// `level` node at the child index `(x, z)` of level `level - 1`).
    fn add(&mut self, level: u32, x: u32, z: u32, quarter: bool, bounds: NodeBox) {
        let grid = &self.sources.grid;
        // the node's corner in meters from the region's corner, and in nodes of its level
        let node_level = if quarter { level - 1 } else { level };
        let offset = (Vec2::new(x as f32, z as f32) * Self::node_size(node_level)).as_uvec2();
        let (source, source_corner, origin) = if level >= CELL_LEVEL {
            // the horizon map: one sample every 2^CELL_LEVEL leaf meters
            let spacing = 1 << CELL_LEVEL;
            (
                TerrainSource::Horizon(self.sources.horizon),
                grid.bounds().0,
                [offset.x / spacing, offset.y / spacing],
            )
        } else {
            let cell = self.first_cell(node_level, x, z);
            let (id, _) = (self.sources.cell)(cell).expect("a cell's nodes are loaded");
            let corner = grid.corner(cell);
            let cell_offset = offset.as_vec2() - (corner - grid.bounds().0);
            (
                TerrainSource::Cell(id),
                corner,
                [cell_offset.x as u32, cell_offset.y as u32],
            )
        };
        self.out.push(SelectedNode {
            source,
            source_corner,
            level,
            origin,
            quarter,
            bounds,
        });
    }

    fn select(&mut self, level: u32, x: u32, z: u32) {
        let (inside, wholly) = self.placement(level, x, z);
        if !inside {
            return;
        }
        let bounds = self.bounds(level, x, z);
        if !self.frustum.intersects(bounds.low, bounds.high) {
            return;
        }
        let loaded =
            level != CELL_LEVEL || (self.sources.cell)(self.first_cell(level, x, z)).is_some();
        let finer =
            level > 0 && loaded && bounds.distance(self.center) <= self.settings.range(level - 1);
        if wholly && !finer {
            self.add(level, x, z, false, bounds);
            return;
        }
        for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let (child_x, child_z) = (2 * x + dx, 2 * z + dz);
            if !self.placement(level - 1, child_x, child_z).0 {
                continue;
            }
            let child = self.bounds(level - 1, child_x, child_z);
            let (_, child_wholly) = self.placement(level - 1, child_x, child_z);
            if !child_wholly
                || (finer && child.distance(self.center) <= self.settings.range(level - 1))
            {
                self.select(level - 1, child_x, child_z);
            } else if self.frustum.intersects(child.low, child.high) {
                self.add(level, child_x, child_z, true, child);
            }
        }
    }
}

impl TerrainLod {
    pub fn new(settings: LodSettings) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }

    /// Selects the frame's nodes around `center` (the LOD center) within `frustum`, then
    /// builds their render data: instances grouped by source, whole nodes before quarters,
    /// in a deterministic order (by source, kind, level and origin).
    pub fn select<'a, Cells>(
        &mut self,
        sources: &LodSources<'a, Cells>,
        frustum: &Frustum,
        center: Vec3,
    ) where
        Cells: Fn(CellCoord) -> Option<(TerrainCellId, &'a RangePyramid)>,
    {
        self.selected.clear();
        let extent = sources.grid.extent;
        let span = 1 << (MAX_LEVEL - CELL_LEVEL);
        let (roots_x, roots_z) = (extent.width().div_ceil(span), extent.depth().div_ceil(span));
        let mut pass = Pass {
            settings: self.settings,
            sources,
            frustum,
            center,
            out: &mut self.selected,
        };
        for z in 0..roots_z {
            for x in 0..roots_x {
                pass.select(MAX_LEVEL, x, z);
            }
        }
        self.selected
            .sort_unstable_by_key(|node| (node.source, node.quarter, node.level, node.origin));

        self.nodes.clear();
        self.batches.clear();
        for node in &self.selected {
            let index = self.nodes.len() as u32;
            let starts_batch = self
                .batches
                .last()
                .is_none_or(|batch| batch.source != node.source);
            if starts_batch {
                self.batches.push(TerrainBatch {
                    source: node.source,
                    corner: Vec3::new(node.source_corner.x, 0.0, node.source_corner.y),
                    whole: (index, 0),
                    quarters: (index, 0),
                });
            }
            let batch = self.batches.last_mut().expect("just pushed");
            if node.quarter {
                if batch.quarters.1 == 0 {
                    batch.quarters.0 = index;
                }
                batch.quarters.1 += 1;
            } else {
                batch.whole.1 += 1;
            }
            self.nodes.push(TerrainNodeInstance {
                origin: node.origin,
                step: node.step(),
                level: node.level,
                morph: self.settings.morph(node.level),
            });
        }
    }

    /// The nodes chosen by the last selection.
    #[cfg(test)]
    pub fn selected(&self) -> &[SelectedNode] {
        &self.selected
    }

    /// The last selection's instances, every batch's.
    pub fn nodes(&self) -> &[TerrainNodeInstance] {
        &self.nodes
    }

    /// The last selection's batches, one per source.
    pub fn batches(&self) -> &[TerrainBatch] {
        &self.batches
    }

    /// Instances by level (a quarter node counts as one), for the overlay.
    pub fn nodes_per_level(&self) -> [usize; LEVELS] {
        let mut counts = [0; LEVELS];
        for node in &self.selected {
            counts[node.level as usize] += 1;
        }
        counts
    }

    /// The triangles the last selection draws.
    #[cfg(test)]
    pub fn triangles(&self) -> u32 {
        self.selected
            .iter()
            .map(|node| {
                if node.quarter {
                    QUARTER_TRIANGLES
                } else {
                    WHOLE_TRIANGLES
                }
            })
            .sum()
    }
}

#[cfg(test)]
mod tests;
