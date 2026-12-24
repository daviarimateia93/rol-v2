//! The terrain's presentation: what the test region is made of, as data the application
//! loads, how a cell's heightmap becomes vertices, where each loaded cell is drawn, and the
//! debug outlines of the cells (`C`). The heights and their queries live in `rol_world`;
//! the renderer only receives vertices, indices and textures.

use glam::{Vec2, Vec3};
use rol_world::{CellCoord, CellRect, Ground, Heightmap, RegionGrid};

use super::GROUND_TEXTURE;
use crate::debug::DebugLines;
use crate::render::terrain::{LAYER_COUNT, TerrainVertex};
use crate::render::{TerrainCellId, TerrainInstance};

/// A cell (milestone 5, D1): 256 m at 1 m spacing, 257 x 257 samples.
pub const CELL_SIZE: f32 = 256.0;
pub const SAMPLE_SPACING: f32 = 1.0;
/// One more than the squares per side: neighbor cells share their edge samples.
pub const SAMPLES_PER_SIDE: u32 = (CELL_SIZE / SAMPLE_SPACING) as u32 + 1;
/// The test region (milestone 7, D1 and D2; grown in milestone 8, D11 (a)): 32 x 32 cells,
/// indices -16 to 15, 8 x 8 km centered on the origin (PLAN 1's target), cell (0, 0)'s
/// corner at the origin.
pub const TEST_REGION: RegionGrid = RegionGrid {
    extent: CellRect::new(CellCoord::new(-16, -16), 32, 32),
    cell_size: CELL_SIZE,
};
/// The horizon map takes every 8th sample of the cells (milestone 8, D2 (a)): one every 8 m,
/// 1 025 x 1 025 samples for the test region.
pub const HORIZON_STRIDE: u32 = 8;

pub const DIRT_TEXTURE: &str = "textures/terrain-dirt.png";
pub const ROCK_TEXTURE: &str = "textures/terrain-rock.png";
pub const MOSS_TEXTURE: &str = "textures/terrain-moss.png";

// The layers, in splat map channel order.
/// Flat and gentle ground: milestone 4's ground texture, so the ground under the test
/// objects keeps the colors milestone 3's and 4's checks were tuned for.
pub const GRASS_LAYER: usize = 0;
/// Moderate slopes.
pub const DIRT_LAYER: usize = 1;
/// Steep slopes.
pub const ROCK_LAYER: usize = 2;
/// The lowest areas.
pub const MOSS_LAYER: usize = 3;

/// The debug marker on the ground under the mouse, linear RGB.
pub const MARKER_COLOR: Vec3 = Vec3::new(1.0, 0.25, 0.85);
/// The marker's size as a fraction of its distance from the eye: about the same size
/// on screen near and far.
const MARKER_SCALE: f32 = 0.015;
/// Pieces per arm of the marker's cross: short pieces follow the ground instead of
/// cutting through bumps.
const MARKER_PIECES: usize = 8;

/// Loaded cells' outlines (`C`), linear RGB.
pub const LOADED_CELL_COLOR: Vec3 = Vec3::new(0.2, 0.95, 0.35);
/// Outlines of cells still loading, linear RGB.
pub const LOADING_CELL_COLOR: Vec3 = Vec3::new(1.0, 0.6, 0.1);
/// How far inside its cell an outline runs, in meters: both cells of a border show their
/// own state.
pub const OUTLINE_INSET: f32 = 1.0;
/// Pieces per side of a cell's outline: short pieces follow the ground.
pub const OUTLINE_PIECES: usize = 32;
/// How far above the ground the outlines are lifted.
const OUTLINE_LIFT: f32 = 0.3;

/// The terrain as the scene describes it: the region its cells come from and its layers.
/// The application cooks or reads the region before the first frame and streams its cells.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerrainDescription {
    /// The region's grid.
    pub region: RegionGrid,
    /// Color textures of equal size, in splat channel order (also written in the region's
    /// manifest, which the application reads them from).
    pub layers: [&'static str; LAYER_COUNT],
    /// Meters per repeat of each layer's texture. The cell size must be a multiple of
    /// each, so the tiling continues across cells.
    pub repeat_lengths: [f32; LAYER_COUNT],
    /// The horizon map's stride: it takes every n-th sample of the cells.
    pub horizon_stride: u32,
}

impl TerrainDescription {
    /// The test region of milestones 7 and 8.
    pub const fn test_region() -> Self {
        let mut layers = [""; LAYER_COUNT];
        let mut repeat_lengths = [0.0; LAYER_COUNT];
        // the ground repeats every meter, as on milestone 4's slab
        (layers[GRASS_LAYER], repeat_lengths[GRASS_LAYER]) = (GROUND_TEXTURE, 1.0);
        (layers[DIRT_LAYER], repeat_lengths[DIRT_LAYER]) = (DIRT_TEXTURE, 2.0);
        (layers[ROCK_LAYER], repeat_lengths[ROCK_LAYER]) = (ROCK_TEXTURE, 4.0);
        (layers[MOSS_LAYER], repeat_lengths[MOSS_LAYER]) = (MOSS_TEXTURE, 2.0);
        Self {
            region: TEST_REGION,
            layers,
            repeat_lengths,
            horizon_stride: HORIZON_STRIDE,
        }
    }
}

/// A cell's heightmap as vertices (milestone 5, D5; per cell since milestone 7): one per
/// sample, positioned relative to the cell's corner with the sample's normal (central
/// differences, the border's on the edges). The triangles are [`grid_indices`], shared.
pub fn terrain_vertices(ground: &Heightmap) -> Vec<TerrainVertex> {
    let side = ground.side();
    let spacing = ground.spacing();
    (0..side * side)
        .map(|index| {
            let (i, j) = (index % side, index / side);
            TerrainVertex {
                position: [i as f32 * spacing, ground.sample(i, j), j as f32 * spacing],
                normal: ground.sample_normal(i, j).to_array(),
            }
        })
        .collect()
}

/// The triangles of every cell of `side` samples per side, split along the same diagonal
/// as the height query (`Heightmap::grid_triangles`): one index buffer for all the cells.
pub fn grid_indices(side: u32) -> Vec<u32> {
    Heightmap::grid_triangles(side).flatten().collect()
}

/// Where a loaded cell is drawn: its corner (heights are world heights, so y is 0).
pub fn cell_instance(grid: &RegionGrid, coord: CellCoord, cell: TerrainCellId) -> TerrainInstance {
    let corner = grid.corner(coord);
    TerrainInstance {
        cell,
        corner: Vec3::new(corner.x, 0.0, corner.y),
    }
}

/// The extract phase's terrain (milestone 7): one instance per loaded cell, each at its
/// corner, written into `out` (cleared first and reused between frames).
pub fn extract_cells(
    grid: &RegionGrid,
    cells: impl IntoIterator<Item = (CellCoord, TerrainCellId)>,
    out: &mut Vec<TerrainInstance>,
) {
    out.clear();
    out.extend(
        cells
            .into_iter()
            .map(|(coord, cell)| cell_instance(grid, coord, cell)),
    );
}

/// How a cell is outlined by `C`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellShown {
    Loaded,
    Loading,
}

/// Outlines the given cells on the ground (`C`): each cell's border, [`OUTLINE_INSET`]
/// inside it, in pieces that follow the ground (as the mouse marker's), lifted a little;
/// green for loaded cells, orange for cells still loading. Where there is no ground yet
/// (a cell still loading) the pieces lie at `fallback_height`.
pub fn draw_cell_outlines(
    lines: &mut DebugLines,
    ground: &(impl Ground + ?Sized),
    grid: &RegionGrid,
    cells: impl IntoIterator<Item = (CellCoord, CellShown)>,
    fallback_height: f32,
) {
    let on_ground = |point: Vec2| {
        let height = ground.height(point.x, point.y).unwrap_or(fallback_height);
        Vec3::new(point.x, height + OUTLINE_LIFT, point.y)
    };
    for (coord, shown) in cells {
        let color = match shown {
            CellShown::Loaded => LOADED_CELL_COLOR,
            CellShown::Loading => LOADING_CELL_COLOR,
        };
        let low = grid.corner(coord) + Vec2::splat(OUTLINE_INSET);
        let high = grid.corner(coord) + Vec2::splat(grid.cell_size - OUTLINE_INSET);
        let corners = [
            low,
            Vec2::new(high.x, low.y),
            high,
            Vec2::new(low.x, high.y),
        ];
        for side in 0..4 {
            let (from, to) = (corners[side], corners[(side + 1) % 4]);
            let piece = |k: usize| on_ground(from.lerp(to, k as f32 / OUTLINE_PIECES as f32));
            for k in 0..OUTLINE_PIECES {
                lines.line(piece(k), piece(k + 1), color);
            }
        }
    }
}

/// Draws the marker of the ground point under the mouse: a cross lying on the ground
/// (its arms follow the heights, lifted a little, since straight lines over uneven ground
/// would sink under the mesh between vertices) and a short vertical line. Sized by its
/// distance from `eye`, so it stays visible from far away.
pub fn draw_ground_marker(
    lines: &mut DebugLines,
    ground: &(impl Ground + ?Sized),
    point: Vec3,
    eye: Vec3,
    color: Vec3,
) {
    let size = (point.distance(eye) * MARKER_SCALE).max(0.1);
    let lift = (size * 0.05).max(0.03);
    let on_ground = |x: f32, z: f32| {
        let height = ground.height(x, z).unwrap_or(point.y);
        Vec3::new(x, height + lift, z)
    };
    for axis in [Vec3::X, Vec3::Z] {
        let piece = |k: usize| {
            let along = point + axis * size * (2.0 * k as f32 / MARKER_PIECES as f32 - 1.0);
            on_ground(along.x, along.z)
        };
        for k in 0..MARKER_PIECES {
            lines.line(piece(k), piece(k + 1), color);
        }
    }
    lines.line(point, point + Vec3::Y * size * 1.5, color);
}

#[cfg(test)]
mod tests {
    use rol_world::LoadedCells;

    use super::*;

    /// A small heightmap with hills, for the mesh tests.
    fn hills() -> Heightmap {
        let side = 9;
        let corner = Vec2::new(-4.0, 3.0);
        let heights = (0..side * side)
            .map(|index| {
                let (x, z) = ((index % side) as f32, (index / side) as f32);
                0.3 * x * x - 0.2 * z * x + 0.1 * z * z
            })
            .collect();
        Heightmap::new(side, side, 0.5, corner, heights).expect("valid")
    }

    #[test]
    fn mesh_has_one_vertex_per_sample_and_two_triangles_per_square() {
        let ground = hills();
        let n = ground.side() as usize - 1;
        assert_eq!(terrain_vertices(&ground).len(), (n + 1) * (n + 1));
        assert_eq!(grid_indices(ground.side()).len(), 3 * 2 * n * n);
        // 32-bit indices: a full cell has more vertices than 16 bits can name
        let full =
            Heightmap::flat(SAMPLES_PER_SIDE, SAMPLE_SPACING, Vec2::ZERO, 0.0).expect("valid");
        assert_eq!(terrain_vertices(&full).len(), 66_049);
        assert!(
            grid_indices(SAMPLES_PER_SIDE)
                .iter()
                .any(|&index| index > u32::from(u16::MAX))
        );
    }

    #[test]
    fn vertices_sit_at_the_query_height_with_the_query_normal() {
        let ground = hills();
        let corner = ground.corner();
        for vertex in terrain_vertices(&ground) {
            let [x, y, z] = vertex.position;
            let (world_x, world_z) = (corner.x + x, corner.y + z);
            assert_eq!(ground.height(world_x, world_z), Some(y), "({x}, {z})");
            let normal = ground.normal(world_x, world_z).expect("inside");
            assert!(Vec3::from(vertex.normal).distance(normal) < 1e-6);
        }
    }

    /// Counter-clockwise seen from above, and split along the query's diagonal: the
    /// center of every triangle has the query's height on the triangle's plane.
    #[test]
    fn triangles_are_counter_clockwise_and_follow_the_query_diagonal() {
        let ground = hills();
        let corner = ground.corner();
        let vertices = terrain_vertices(&ground);
        for triangle in grid_indices(ground.side()).as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|index| Vec3::from(vertices[index as usize].position));
            assert!((b - a).cross(c - a).y > 0.0, "{triangle:?} is clockwise");
            let center = (a + b + c) / 3.0;
            let height = ground
                .height(corner.x + center.x, corner.y + center.z)
                .expect("inside");
            assert!(
                (height - center.y).abs() < 1e-5,
                "{triangle:?}: the query gives {height} at its center, its plane {}",
                center.y
            );
        }
    }

    /// Changed by design (milestone 8, D11 (a)): the test region grew from 8 x 8 to 32 x 32
    /// cells of 256 m around the origin, 8 x 8 km.
    #[test]
    fn the_test_region_is_32_by_32_cells_of_256_m_around_the_origin() {
        let description = TerrainDescription::test_region();
        assert_eq!(SAMPLES_PER_SIDE, 257);
        assert_eq!(description.region.cell_size, CELL_SIZE);
        assert_eq!(
            description.region.bounds(),
            (Vec2::splat(-4096.0), Vec2::splat(4096.0))
        );
        // the horizon map's stride divides a cell's squares: 32 squares of 8 m per cell
        assert_eq!((SAMPLES_PER_SIDE - 1) % description.horizon_stride, 0);
        // every repeat length divides the cell size: the tiling continues across cells
        for length in description.repeat_lengths {
            assert_eq!(CELL_SIZE % length, 0.0, "{length}");
        }
    }

    /// Milestone 7: every loaded cell is drawn at its corner.
    #[test]
    fn a_cell_is_drawn_at_its_corner() {
        let instance = cell_instance(
            &TEST_REGION,
            CellCoord::new(-2, 3),
            TerrainCellId::from_raw(7),
        );
        assert_eq!(instance.corner, Vec3::new(-512.0, 0.0, 768.0));
        assert_eq!(instance.cell, TerrainCellId::from_raw(7));
    }

    /// Milestone 7: the extract draws every loaded cell once, at its corner, in the buffer
    /// it reuses.
    #[test]
    fn every_loaded_cell_is_extracted_once_at_its_corner() {
        let cells = [(-1, 0), (0, 0), (2, -3)]
            .map(|(x, z)| CellCoord::new(x, z))
            .into_iter()
            .zip((10..).map(TerrainCellId::from_raw));
        let mut out = vec![cell_instance(
            &TEST_REGION,
            CellCoord::new(3, 3),
            TerrainCellId::from_raw(1),
        )];
        extract_cells(&TEST_REGION, cells, &mut out);
        let corners: Vec<_> = out
            .iter()
            .map(|instance| (instance.cell, instance.corner))
            .collect();
        assert_eq!(
            corners,
            [
                (TerrainCellId::from_raw(10), Vec3::new(-256.0, 0.0, 0.0)),
                (TerrainCellId::from_raw(11), Vec3::ZERO),
                (TerrainCellId::from_raw(12), Vec3::new(512.0, 0.0, -768.0)),
            ]
        );
    }

    /// Milestone 7: `C` outlines exactly the borders of the cells given, inset in each cell,
    /// on the ground where there is ground, colored by their state.
    #[test]
    fn cell_outlines_cover_the_borders_of_the_cells_colored_by_state() {
        let grid = RegionGrid {
            extent: CellRect::new(CellCoord::new(0, 0), 2, 1),
            cell_size: 16.0,
        };
        let mut ground = LoadedCells::new(grid);
        let slope = |x: f32, z: f32| 0.25 * x + 0.5 * z;
        let heights = (0..17 * 17)
            .map(|index| slope((index % 17) as f32, (index / 17) as f32))
            .collect();
        let map = Heightmap::new(17, 17, 1.0, Vec2::ZERO, heights).expect("valid");
        ground.insert(CellCoord::new(0, 0), map).expect("its cell");
        let mut lines = DebugLines::default();
        draw_cell_outlines(
            &mut lines,
            &ground,
            &grid,
            [
                (CellCoord::new(0, 0), CellShown::Loaded),
                (CellCoord::new(1, 0), CellShown::Loading),
            ],
            -3.0,
        );
        let vertices = lines.vertices();
        assert_eq!(vertices.len(), 2 * 4 * OUTLINE_PIECES * 2);
        let (loaded, loading) = vertices.split_at(vertices.len() / 2);
        for vertex in loaded {
            assert_eq!(Vec3::from(vertex.color), LOADED_CELL_COLOR);
            let [x, y, z] = vertex.position;
            // on the cell's border, inset
            let on_border =
                |v: f32, low: f32, high: f32| (v - low).abs() < 1e-4 || (v - high).abs() < 1e-4;
            assert!(
                on_border(x, 1.0, 15.0) || on_border(z, 1.0, 15.0),
                "({x}, {z})"
            );
            assert!(
                (1.0..=15.0).contains(&x) && (1.0..=15.0).contains(&z),
                "({x}, {z})"
            );
            assert!(
                (y - slope(x, z) - OUTLINE_LIFT).abs() < 1e-4,
                "({x}, {y}, {z})"
            );
        }
        for vertex in loading {
            assert_eq!(Vec3::from(vertex.color), LOADING_CELL_COLOR);
            let [x, y, _] = vertex.position;
            assert!((17.0..=31.0).contains(&x), "{x}");
            // no ground there yet
            assert_eq!(y, -3.0 + OUTLINE_LIFT);
        }
    }

    #[test]
    fn marker_lies_on_the_ground_and_rises_from_the_point() {
        let ground = hills();
        let point = Vec3::new(-2.0, 0.0, 5.0);
        let point = Vec3::new(
            point.x,
            ground.height(point.x, point.z).expect("inside"),
            point.z,
        );
        let mut lines = DebugLines::default();
        draw_ground_marker(
            &mut lines,
            &ground,
            point,
            point + Vec3::new(0.0, 10.0, 10.0),
            MARKER_COLOR,
        );
        let vertices = lines.vertices();
        assert_eq!(vertices.len(), 2 * (2 * MARKER_PIECES + 1));
        // the cross's ends are just above the ground under them
        for vertex in &vertices[..vertices.len() - 2] {
            let [x, y, z] = vertex.position;
            let height = ground.height(x, z).expect("inside");
            assert!(
                y > height && y - height < 0.2,
                "({x}, {y}, {z}) over {height}"
            );
        }
        // the last line goes straight up from the point
        let up = &vertices[vertices.len() - 2..];
        assert_eq!(Vec3::from(up[0].position), point);
        assert!(Vec3::from(up[1].position).y > point.y);
    }
}
