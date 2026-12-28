//! The terrain LOD selection and the patch's vertices, without a GPU (milestone 8,
//! `[check: terrain LOD selection tests]` and `[check: terrain patch tests]`).

use std::collections::BTreeMap;

use glam::{Vec2, Vec3};
use rol_world::{CellCoord, CellRect, Heightmap, RangePyramid, RegionGrid};

use super::*;
use crate::render::terrain::{PATCH_QUADS, patch_grid, patch_indices, patch_vertex};
use crate::render::{TerrainCellId, TerrainHorizonId, Viewpoint};

const CELL: f32 = 256.0;
const SIDE: u32 = 257;

/// Rolling hills, by world position.
fn hills(x: f32, z: f32) -> f32 {
    12.0 * (x * 0.013).sin() + 9.0 * (z * 0.021).cos() + 4.0 * ((x + z) * 0.047).sin()
}

fn flat(_: f32, _: f32) -> f32 {
    0.0
}

/// A region and its data, as the selection reads it.
struct World {
    grid: RegionGrid,
    horizon: RangePyramid,
    /// Every cell's heightmap (with its border), by coordinate.
    maps: BTreeMap<CellCoord, Heightmap>,
    /// The loaded cells: id and pyramid.
    loaded: BTreeMap<CellCoord, (TerrainCellId, RangePyramid)>,
}

impl World {
    /// `width` x `depth` cells from `min`, heights from `height`, every cell loaded.
    fn new(min: CellCoord, width: u32, depth: u32, height: fn(f32, f32) -> f32) -> Self {
        let grid = RegionGrid {
            extent: CellRect::new(min, width, depth),
            cell_size: CELL,
        };
        let (low, _) = grid.bounds();
        let (samples_x, samples_z) = (width * 32 + 1, depth * 32 + 1);
        let horizon_heights: Vec<f32> = (0..samples_x * samples_z)
            .map(|index| {
                let (i, j) = ((index % samples_x) as f32, (index / samples_x) as f32);
                height(low.x + i * 8.0, low.y + j * 8.0)
            })
            .collect();
        let horizon = RangePyramid::new(samples_x, samples_z, &horizon_heights, 32);
        let mut maps = BTreeMap::new();
        let mut loaded = BTreeMap::new();
        for (number, cell) in grid.extent.cells().enumerate() {
            let corner = grid.corner(cell);
            let outer = SIDE + 2;
            let bordered = (0..outer * outer)
                .map(|index| {
                    let (i, j) = ((index % outer) as f32 - 1.0, (index / outer) as f32 - 1.0);
                    height(corner.x + i, corner.y + j)
                })
                .collect();
            let map = Heightmap::with_border(SIDE, 1.0, corner, bordered).expect("valid");
            let pyramid = RangePyramid::new(SIDE, SIDE, map.heights(), 32);
            loaded.insert(
                cell,
                (TerrainCellId::from_raw(number as u64 + 100), pyramid),
            );
            maps.insert(cell, map);
        }
        Self {
            grid,
            horizon,
            maps,
            loaded,
        }
    }

    /// The 8 x 8 cells around the origin (a 2 km region: 4 roots of 2 km... one root).
    fn square(height: fn(f32, f32) -> f32) -> Self {
        Self::new(CellCoord::new(-4, -4), 8, 8, height)
    }

    fn unload(&mut self, cell: CellCoord) {
        self.loaded.remove(&cell);
    }

    fn select(&self, frustum: &Frustum, center: Vec3) -> TerrainLod {
        let sources = LodSources {
            grid: self.grid,
            horizon: TerrainHorizonId::from_raw(0),
            horizon_pyramid: &self.horizon,
            cell: |cell: CellCoord| self.loaded.get(&cell).map(|(id, pyramid)| (*id, pyramid)),
        };
        let mut lod = TerrainLod::new(LodSettings::default());
        lod.select(&sources, frustum, center);
        lod
    }
}

/// The node's square in world (x, z).
fn square(node: &SelectedNode) -> (Vec2, Vec2) {
    let spacing = if node.level >= CELL_LEVEL { 8.0 } else { 1.0 };
    let low =
        node.source_corner + Vec2::new(node.origin[0] as f32, node.origin[1] as f32) * spacing;
    (low, low + Vec2::splat(node.size()))
}

/// Every 16 m square of the region is covered by exactly one node.
fn assert_covered_exactly_once(world: &World, lod: &TerrainLod) {
    let (low, high) = world.grid.bounds();
    let squares = ((high - low) / 16.0).as_uvec2();
    let mut counts = vec![0_u32; (squares.x * squares.y) as usize];
    for node in lod.selected() {
        let (a, b) = square(node);
        assert!(
            a.cmpge(low).all() && b.cmple(high).all(),
            "{node:?} reaches outside the region"
        );
        let (from, to) = (((a - low) / 16.0).as_uvec2(), ((b - low) / 16.0).as_uvec2());
        for z in from.y..to.y {
            for x in from.x..to.x {
                counts[(z * squares.x + x) as usize] += 1;
            }
        }
    }
    for (index, &count) in counts.iter().enumerate() {
        let (x, z) = (index as u32 % squares.x, index as u32 / squares.x);
        assert_eq!(count, 1, "square ({x}, {z}) is covered {count} times");
    }
}

#[test]
fn the_nodes_cover_the_region_exactly_once() {
    for height in [flat, hills] {
        let world = World::square(height);
        for center in [
            Vec3::new(9.0, 0.0, 13.0),
            // on a cell border, and at the region's edge
            Vec3::new(256.0, 20.0, 31.0),
            Vec3::new(-1020.0, 5.0, 1000.0),
        ] {
            assert_covered_exactly_once(&world, &world.select(&Frustum::everything(), center));
        }
    }
    // regions that are no power of two of roots: 3 x 5 cells, roots reaching past its edge;
    // and small ones, a standalone map's size, whose horizon pyramid stops below the roots'
    // level (review of PR #18: these panicked)
    for (min, width, depth) in [
        ((-1, -2), 3, 5),
        ((0, 0), 1, 1),
        ((-1, -1), 2, 2),
        ((-2, 0), 4, 4),
    ] {
        let world = World::new(CellCoord::new(min.0, min.1), width, depth, hills);
        for center in [Vec3::new(40.0, 0.0, 40.0), Vec3::new(700.0, 0.0, 700.0)] {
            assert_covered_exactly_once(&world, &world.select(&Frustum::everything(), center));
        }
    }
}

/// A node is drawn at level `k` because its box lies outside the range of level `k - 1`
/// (or its cell is not loaded, at level 3), and within reach of level `k`'s range: its
/// parent's box touched it.
#[test]
fn a_nodes_level_follows_its_distance_and_the_ranges() {
    let world = World::square(hills);
    let settings = LodSettings::default();
    assert_eq!(
        (settings.range(0), settings.range(1), settings.range(2)),
        (120.0, 240.0, 480.0)
    );
    let center = Vec3::new(9.0, 3.0, 13.0);
    let lod = world.select(&Frustum::everything(), center);
    let mut levels = [0; LEVELS];
    for node in lod.selected() {
        let level = node.level;
        levels[level as usize] += 1;
        let distance = node.bounds.distance(center);
        if level > 0 {
            assert!(
                distance > settings.range(level - 1),
                "{node:?} at {distance} m is within level {}'s range",
                level - 1
            );
        }
        if level < MAX_LEVEL {
            // its parent (twice its size, or itself for a quarter) touched level k's range
            // the node that was split: a whole node's parent, or the node a quarter is of
            let parent = node.size() * 2.0;
            let reach = settings.range(level) + parent * std::f32::consts::SQRT_2;
            assert!(
                distance <= reach,
                "{node:?} at {distance} m, beyond {reach}"
            );
        }
    }
    // every level up to the region's size shows: 0 to 4 in a 2 km region around the origin
    for (level, &count) in levels.iter().enumerate().take(5) {
        assert!(count > 0, "no node at level {level}: {levels:?}");
    }
    // level 0 reaches the chase camera's 30 m around the character
    let near = lod
        .selected()
        .iter()
        .filter(|node| node.bounds.distance(center) <= 30.0)
        .all(|node| node.level == 0);
    assert!(near, "a node within 30 m is not level 0");
}

/// Two nodes sharing an edge differ by at most one level, where every cell they need is
/// loaded.
#[test]
fn neighbors_differ_by_at_most_one_level_where_the_data_exists() {
    let world = World::square(hills);
    for center in [
        Vec3::new(9.0, 3.0, 13.0),
        Vec3::new(255.0, 10.0, -255.0),
        Vec3::new(-700.0, 0.0, 300.0),
    ] {
        let lod = world.select(&Frustum::everything(), center);
        let nodes = lod.selected();
        for a in nodes {
            for b in nodes {
                let ((a_low, a_high), (b_low, b_high)) = (square(a), square(b));
                let overlap = |low1: f32, high1: f32, low2: f32, high2: f32| {
                    high1.min(high2) - low1.max(low2) > 0.0
                };
                let touch_x = (a_high.x == b_low.x || b_high.x == a_low.x)
                    && overlap(a_low.y, a_high.y, b_low.y, b_high.y);
                let touch_z = (a_high.y == b_low.y || b_high.y == a_low.y)
                    && overlap(a_low.x, a_high.x, b_low.x, b_high.x);
                if touch_x || touch_z {
                    assert!(
                        a.level.abs_diff(b.level) <= 1,
                        "around {center}: {a:?} next to {b:?}"
                    );
                }
            }
        }
    }
}

/// A cell not loaded (beyond the ring, still loading, or failed to load: D15 (a)) is drawn
/// from the horizon map at level 3, never left out, even next to finer nodes (the
/// transient crack of scope item 3).
#[test]
fn a_cell_not_loaded_is_drawn_from_the_horizon_map_at_level_3() {
    let mut world = World::square(hills);
    let missing = CellCoord::new(0, 0);
    world.unload(missing);
    let center = Vec3::new(-20.0, 3.0, 100.0);
    let lod = world.select(&Frustum::everything(), center);
    assert_covered_exactly_once(&world, &lod);
    let corner = world.grid.corner(missing);
    let over: Vec<_> = lod
        .selected()
        .iter()
        .filter(|node| {
            let (low, high) = square(node);
            low.cmpge(corner).all() && high.cmple(corner + Vec2::splat(CELL)).all()
        })
        .collect();
    assert_eq!(over.len(), 1, "{over:?}");
    assert_eq!(over[0].level, CELL_LEVEL);
    assert!(matches!(over[0].source, TerrainSource::Horizon(_)));
    // right next to it, across the -x edge, level 0 nodes: the crack accepted while it loads
    assert!(lod.selected().iter().any(|node| {
        let (_, high) = square(node);
        node.level == 0 && high.x == corner.x
    }));
}

#[test]
fn the_morph_is_0_before_its_band_and_1_at_the_ranges_end() {
    let settings = LodSettings::default();
    let [start, end] = settings.morph(0);
    assert_eq!(start, 80.0);
    assert!(end < 120.0 && end > 119.8, "{end}");
    assert_eq!(settings.morph(2)[0], 320.0);
    let node = TerrainNodeInstance {
        origin: [0, 0],
        step: 1,
        level: 0,
        morph: [start, end],
    };
    let flat = |_: u32, _: u32| 0.0;
    // the vertex (1, 0) sits 1 m from the origin; the center along -x at each distance
    let morph_at = |distance: f32| {
        let center = Vec3::new(1.0 - distance, 0.0, 0.0);
        patch_vertex((1, 0), &node, 1.0, Vec3::ZERO, center, flat).1
    };
    assert_eq!(morph_at(50.0), 0.0);
    assert_eq!(morph_at(start), 0.0);
    assert!((morph_at(100.0) - 0.5).abs() < 0.01);
    assert_eq!(morph_at(120.0), 1.0);
    assert_eq!(morph_at(500.0), 1.0);
}

/// A view at the origin, looking along +x, its eye 10 m up and pitched 25° up.
fn looking_up() -> (Viewpoint, f32) {
    let pitch = 25_f32.to_radians();
    (
        Viewpoint {
            eye: Vec3::new(0.0, 10.0, 0.0),
            forward: Vec3::new(pitch.cos(), pitch.sin(), 0.0),
            vertical_fov: 45_f32.to_radians(),
        },
        16.0 / 9.0,
    )
}

/// Flat ground with a mountain 150 m tall around (600, 0).
fn mountain(x: f32, z: f32) -> f32 {
    let distance = Vec2::new(x - 600.0, z).length();
    (150.0 - distance).max(0.0)
}

#[test]
fn nodes_outside_the_frustum_are_not_selected() {
    let world = World::square(mountain);
    let (viewpoint, aspect) = looking_up();
    let frustum = Frustum::of_view(&viewpoint, aspect);
    let lod = world.select(&frustum, Vec3::new(9.0, 0.0, 13.0));
    let squares: Vec<_> = lod.selected().iter().map(square).collect();
    // nothing behind the camera
    assert!(squares.iter().all(|(_, high)| high.x > 0.0), "{squares:?}");
    // the flat ground ahead lies below the view's bottom edge (2.5° up): culled
    assert!(
        !squares
            .iter()
            .any(|(low, high)| low.x >= 96.0 && high.x <= 256.0 && low.y >= 0.0 && high.y <= 64.0),
        "flat ground under the view was selected"
    );
    // the mountain's top rises into the view, though its base is below it
    assert!(
        squares
            .iter()
            .any(|(low, high)| low.x <= 600.0 && high.x >= 600.0 && low.y <= 0.0 && high.y >= 0.0),
        "the mountain was culled"
    );
    // the frustum test itself: a box behind the eye, a box above the view, a box ahead
    assert!(!frustum.intersects(Vec3::new(-100.0, 0.0, -5.0), Vec3::new(-90.0, 5.0, 5.0)));
    assert!(frustum.intersects(Vec3::new(500.0, 0.0, -5.0), Vec3::new(510.0, 300.0, 5.0)));
    assert!(!frustum.intersects(Vec3::new(500.0, 0.0, -5.0), Vec3::new(510.0, 5.0, 5.0)));
}

#[test]
fn the_selection_is_deterministic_and_batched_by_source() {
    let world = World::square(hills);
    let center = Vec3::new(9.0, 3.0, 13.0);
    let first = world.select(&Frustum::everything(), center);
    let second = world.select(&Frustum::everything(), center);
    assert_eq!(first.selected(), second.selected());
    assert_eq!(first.nodes(), second.nodes());
    assert_eq!(first.batches(), second.batches());
    // a reused selection gives the same again
    let mut reused = world.select(&Frustum::everything(), Vec3::new(-800.0, 0.0, 0.0));
    let sources = LodSources {
        grid: world.grid,
        horizon: TerrainHorizonId::from_raw(0),
        horizon_pyramid: &world.horizon,
        cell: |cell: CellCoord| world.loaded.get(&cell).map(|(id, pyramid)| (*id, pyramid)),
    };
    reused.select(&sources, &Frustum::everything(), center);
    assert_eq!(reused.nodes(), first.nodes());
    // every node is in its source's batch, whole ones first, ranges back to back
    let mut next = 0;
    for batch in first.batches() {
        let (whole, quarters) = (batch.whole, batch.quarters);
        assert_eq!(whole.0, next);
        let end = if quarters.1 > 0 {
            assert_eq!(quarters.0, whole.0 + whole.1);
            quarters.0 + quarters.1
        } else {
            whole.0 + whole.1
        };
        for index in whole.0..end {
            let node = &first.selected()[index as usize];
            assert_eq!(node.source, batch.source);
            assert_eq!(node.quarter, index >= whole.0 + whole.1);
            assert_eq!(
                batch.corner,
                Vec3::new(node.source_corner.x, 0.0, node.source_corner.y)
            );
        }
        next = end;
    }
    assert_eq!(next as usize, first.nodes().len());
    // a node's instance: its source samples, its step and its level's morph
    for (node, instance) in first.selected().iter().zip(first.nodes()) {
        assert_eq!(instance.origin, node.origin);
        assert_eq!(instance.step, node.step());
        assert_eq!(instance.morph, LodSettings::default().morph(node.level));
    }
    let per_level: usize = first.nodes_per_level().iter().sum();
    assert_eq!(per_level, first.nodes().len());
}

// The patch: the CPU twin of the vertex shader.

fn cell_world() -> World {
    World::new(CellCoord::new(-1, -1), 2, 2, hills)
}

/// The heights of a cell's samples, as the texture holds them (the border's first).
fn cell_heights(map: &Heightmap) -> impl Fn(u32, u32) -> f32 + '_ {
    move |i, j| map.sample(i, j)
}

/// At level 0 and before the morph, every patch vertex is the cell's sample, its height
/// bit for bit `rol-world`'s, and every triangle lies on the ground query's surface (the
/// same diagonal).
#[test]
fn at_level_0_every_vertex_is_the_cells_sample_bit_for_bit() {
    let world = cell_world();
    let cell = CellCoord::new(0, -1);
    let map = &world.maps[&cell];
    let corner = world.grid.corner(cell);
    let corner3 = Vec3::new(corner.x, 0.0, corner.y);
    let node = TerrainNodeInstance {
        origin: [64, 160],
        step: 1,
        level: 0,
        morph: LodSettings::default().morph(0),
    };
    let center = corner3 + Vec3::new(80.0, 0.0, 176.0);
    let vertex = |index: u32| {
        let (position, morph) = patch_vertex(
            patch_grid(index),
            &node,
            1.0,
            corner3,
            center,
            cell_heights(map),
        );
        assert_eq!(morph, 0.0);
        corner3 + position
    };
    for index in 0..33 * 33 {
        let (i, j) = patch_grid(index);
        let position = vertex(index);
        let sample = map.sample_position(64 + i, 160 + j);
        assert_eq!(
            position.to_array().map(f32::to_bits),
            sample.to_array().map(f32::to_bits)
        );
    }
    for triangle in patch_indices().as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|index| vertex(u32::from(index)));
        let middle = (a + b + c) / 3.0;
        let ground = map.height(middle.x, middle.z).expect("inside");
        assert!(
            (ground - middle.y).abs() < 1e-4,
            "{triangle:?}: {ground} vs {}",
            middle.y
        );
    }
}

/// Fully morphed, a level 0 node's vertices sit exactly on the level 1 grid's samples,
/// heights included, and its triangles are the coarser grid's (with the same diagonal) or
/// collapse to nothing.
#[test]
fn a_fully_morphed_vertex_lies_on_the_coarser_grid_and_surface() {
    let world = cell_world();
    let cell = CellCoord::new(-1, 0);
    let map = &world.maps[&cell];
    let corner = world.grid.corner(cell);
    let corner3 = Vec3::new(corner.x, 0.0, corner.y);
    let node = TerrainNodeInstance {
        origin: [32, 96],
        step: 1,
        level: 0,
        morph: LodSettings::default().morph(0),
    };
    let far = corner3 + Vec3::new(5000.0, 0.0, 0.0);
    let vertex = |index: u32| {
        let (position, morph) = patch_vertex(
            patch_grid(index),
            &node,
            1.0,
            corner3,
            far,
            cell_heights(map),
        );
        assert_eq!(morph, 1.0);
        position
    };
    // the level 1 grid over the node: every second sample, 2 m apart
    let coarse_heights = (0..17 * 17)
        .map(|index| map.sample(32 + 2 * (index % 17), 96 + 2 * (index / 17)))
        .collect();
    let coarse_corner = corner + Vec2::new(32.0, 96.0);
    let coarse = Heightmap::new(17, 17, 2.0, coarse_corner, coarse_heights).expect("valid");
    for index in 0..33 * 33 {
        let position = vertex(index);
        let (x, z) = (position.x as u32, position.z as u32);
        assert_eq!((position.x, position.z), (x as f32, z as f32));
        assert!(
            x % 2 == 0 && z % 2 == 0,
            "({x}, {z}) is not on the coarser grid"
        );
        assert_eq!(position.y.to_bits(), map.sample(x, z).to_bits());
    }
    let mut whole = 0;
    for triangle in patch_indices().as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|index| corner3 + vertex(u32::from(index)));
        if (b - a).cross(c - a).length() == 0.0 {
            continue;
        }
        whole += 1;
        let middle = (a + b + c) / 3.0;
        let ground = coarse.height(middle.x, middle.z).expect("inside");
        assert!((ground - middle.y).abs() < 1e-4, "{triangle:?}");
    }
    // a quarter of the triangles remain: the coarser grid's 16 x 16 x 2
    assert_eq!(whole, (PATCH_QUADS / 2).pow(2) * 2);
}

/// The vertices on an edge shared by two nodes are identical, bit for bit: two level 0
/// nodes at any morph, and a level 0 node fully morphed next to a level 1 node.
#[test]
fn shared_edges_are_identical_between_nodes_of_the_same_and_neighboring_levels() {
    let world = cell_world();
    let cell = CellCoord::new(0, 0);
    let map = &world.maps[&cell];
    let corner3 = Vec3::new(0.0, 0.0, 0.0);
    let morph = LodSettings::default().morph(0);
    let left = TerrainNodeInstance {
        origin: [0, 32],
        step: 1,
        level: 0,
        morph,
    };
    let right = TerrainNodeInstance {
        origin: [32, 32],
        ..left
    };
    let vertex = |node: &TerrainNodeInstance, grid, center| {
        patch_vertex(grid, node, 1.0, corner3, center, cell_heights(map)).0
    };
    for distance in [10.0, 85.0, 100.0, 119.0, 300.0] {
        let center = Vec3::new(32.0 - distance, 0.0, 48.0);
        for j in 0..=32 {
            assert_eq!(
                vertex(&left, (32, j), center).to_array().map(f32::to_bits),
                vertex(&right, (0, j), center).to_array().map(f32::to_bits),
                "row {j} at {distance} m"
            );
        }
    }
    // a level 1 node to the right of a level 0 node, about 127 m from the center: the
    // level 0 node fully morphed there (beyond 120 m), the level 1 node not yet (below 160
    // m), as the selection puts them
    let coarse = TerrainNodeInstance {
        origin: [32, 32],
        step: 2,
        level: 1,
        morph: LodSettings::default().morph(1),
    };
    let center = Vec3::new(-95.0, 0.0, 48.0);
    for j in 0..=32 {
        let fine = vertex(&left, (32, j), center);
        // the fine edge's vertex lands on the coarse edge's vertex at row j / 2 (even)
        let coarse_vertex = vertex(&coarse, (0, j / 2), center);
        assert_eq!(
            fine.to_array().map(f32::to_bits),
            coarse_vertex.to_array().map(f32::to_bits),
            "row {j}"
        );
    }
}

/// Where level 2 (a cell) hands over to level 3 (the horizon map), a fully morphed cell
/// vertex and the horizon map's vertex at the same place are identical: the horizon map's
/// samples are the cells' every 8th (D2 (a)).
#[test]
fn level_2_and_level_3_meet_on_identical_vertices() {
    let world = cell_world();
    let cell = CellCoord::new(0, 0);
    let map = &world.maps[&cell];
    let (region_low, _) = world.grid.bounds();
    // the horizon map's samples: the cells' every 8th, region-wide
    let horizon = |x: u32, z: u32| {
        let world_x = region_low.x + x as f32 * 8.0;
        let world_z = region_low.y + z as f32 * 8.0;
        let owner = world.grid.cell_of(world_x, world_z).expect("inside");
        let owner_map = &world.maps[&owner];
        let corner = world.grid.corner(owner);
        owner_map.sample((world_x - corner.x) as u32, (world_z - corner.y) as u32)
    };
    let cell_corner = Vec3::ZERO;
    let region_corner = Vec3::new(region_low.x, 0.0, region_low.y);
    // a level 2 node at cell (0, 0)'s corner (x 0 to 128 m, z 0 to 128 m), and to its -x
    // side a quarter of a level 3 node drawn from the horizon map, over cell (-1, 0)'s
    // nearest 128 m (horizon samples 16 to 32 along x, 32 to 48 along z)
    let level_2 = TerrainNodeInstance {
        origin: [0, 0],
        step: 4,
        level: 2,
        morph: LodSettings::default().morph(2),
    };
    let level_3 = TerrainNodeInstance {
        origin: [16, 32],
        step: 1,
        level: 3,
        morph: LodSettings::default().morph(3),
    };
    // about 550 m away: level 2 fully morphed (beyond 480 m), level 3 not yet (below 640 m)
    let center = Vec3::new(550.0, 0.0, 64.0);
    for j in 0..=32 {
        let (fine, morph) = patch_vertex(
            (0, j),
            &level_2,
            1.0,
            cell_corner,
            center,
            cell_heights(map),
        );
        assert_eq!(morph, 1.0);
        let (coarse, coarse_morph) =
            patch_vertex((16, j / 2), &level_3, 8.0, region_corner, center, horizon);
        assert_eq!(coarse_morph, 0.0);
        assert_eq!(
            (cell_corner + fine).to_array().map(f32::to_bits),
            (region_corner + coarse).to_array().map(f32::to_bits),
            "row {j}"
        );
    }
}

// The shadow cascades (milestone 12).

/// The cascades of the hills' view from (9, 13), with a sun `elevation` degrees up.
fn cascades_of(viewpoint: Viewpoint, elevation: f32) -> Vec<crate::render::shadow::Cascade> {
    use crate::render::shadow::{
        DepthBias, ShadowSettings, ShadowView, fit_cascades, sun_at_elevation,
    };
    let settings = ShadowSettings {
        cascades: 3,
        resolution: 2048,
        split_lambda: 0.75,
        filter_size: 5,
        blend_share: 0.1,
        normal_offset: 0.6,
        depth_bias: DepthBias {
            constant: 0,
            slope_scale: 1.5,
            clamp: 0.002,
        },
        reach: None,
        fade_share: 0.1,
        stable: true,
    };
    let view = ShadowView {
        viewpoint,
        aspect_ratio: 16.0 / 9.0,
        direction_to_sun: sun_at_elevation(Vec3::new(0.5, 1.0, 0.35), elevation),
        reach: 200.0,
        highest_shadow_caster: 40.0,
    };
    let mut cascades = Vec::new();
    fit_cascades(&view, &settings, &mut cascades);
    cascades
}

fn hills_view() -> Viewpoint {
    Viewpoint {
        eye: Vec3::new(9.0, 20.0, 25.0),
        forward: Vec3::new(0.2, -0.45, -0.85).normalize(),
        vertical_fov: 45_f32.to_radians(),
    }
}

/// `[check: shadow caster tests]` (milestone 12, scope item 1): a cascade's orthographic
/// frustum holds a box inside its box, and refuses one wholly beyond each of its six faces;
/// one across a face is held.
#[test]
fn a_cascades_frustum_has_six_faces() {
    let cascade = cascades_of(hills_view(), 58.6)[1];
    let origin = Vec3::new(9.0, 20.0, 25.0);
    let frustum = Frustum::of_cascade(&cascade, origin);
    let basis = cascade.basis;
    let center = cascade.light_center;
    let (toward_sun, far) = cascade.light_depth;
    // a world point from light coordinates
    let world = |x: f64, y: f64, z: f64| (basis.x * x + basis.y * y + basis.z * z).as_vec3();
    let middle = (toward_sun + far) / 2.0;
    let small = Vec3::splat(0.5);
    let inside = world(center.x, center.y, middle);
    assert!(frustum.intersects(inside - small, inside + small));
    let half = cascade.half_size;
    for outside in [
        world(center.x + half + 2.0, center.y, middle),
        world(center.x - half - 2.0, center.y, middle),
        world(center.x, center.y + half + 2.0, middle),
        world(center.x, center.y - half - 2.0, middle),
        world(center.x, center.y, toward_sun + 2.0),
        world(center.x, center.y, far - 2.0),
    ] {
        assert!(
            !frustum.intersects(outside - small, outside + small),
            "{outside}"
        );
        // a box from inside to beyond the face crosses it
        assert!(frustum.intersects(inside.min(outside), inside.max(outside)));
    }
}

/// `[check: shadow caster tests]` (milestone 12, D8 (a2), scope item 3): each cascade's
/// terrain is selected with its box and the main view's LOD center, so a node both the main
/// view and a cascade select is the same node, at the same level with the same morph: the
/// terrain casts exactly what is drawn. A cascade selects nodes off the screen too (toward the
/// sun), and the selection is a pure function of its inputs.
#[test]
fn each_cascade_selects_the_main_views_nodes_where_they_meet() {
    let world = World::square(hills);
    let viewpoint = hills_view();
    let center = Vec3::new(9.0, 3.0, 13.0);
    let main = world.select(&Frustum::of_view(&viewpoint, 16.0 / 9.0), center);
    let key = |node: &SelectedNode| (node.source, node.origin, node.quarter);
    let drawn: BTreeMap<_, _> = main
        .selected()
        .iter()
        .zip(main.nodes())
        .map(|(node, instance)| (key(node), (node.level, *instance)))
        .collect();
    let origin = viewpoint.render_origin();
    for elevation in [58.6, 20.0] {
        let mut shared = 0;
        for cascade in cascades_of(viewpoint, elevation) {
            let frustum = Frustum::of_cascade(&cascade, origin);
            let casting = world.select(&frustum, center);
            assert_eq!(
                casting.selected(),
                world.select(&frustum, center).selected()
            );
            let mut off_screen = 0;
            for (node, instance) in casting.selected().iter().zip(casting.nodes()) {
                match drawn.get(&key(node)) {
                    Some((level, drawn_instance)) => {
                        shared += 1;
                        assert_eq!((node.level, instance), (*level, drawn_instance), "{node:?}");
                    }
                    None => off_screen += 1,
                }
            }
            assert!(
                off_screen > 0,
                "the cascade selects nodes off the screen too"
            );
        }
        assert!(shared > 10, "only {shared} nodes in common");
    }
}
