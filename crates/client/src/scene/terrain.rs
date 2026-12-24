//! The terrain's presentation: what the test region is made of, as data the application
//! loads, and the debug outlines of the cells (`C`). Which pieces of terrain are drawn,
//! and how finely, is `super::lod`. The heights and their queries live in `rol_world`; the
//! renderer only receives node instances and textures.

use glam::{Vec2, Vec3};
use rol_world::{CellCoord, CellRect, Ground, Heightmap, HorizonMap, RangePyramid, RegionGrid};

use super::GROUND_TEXTURE;
use super::lod::LEAF_SIZE;
use crate::debug::DebugLines;
use crate::render::TextureData;
use crate::render::terrain::{LAYER_COUNT, TerrainSourceData, heights_texture, normal_map};
use crate::render::texture::TextureError;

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

/// A loaded cell's drawn data (milestone 8, scope item 4), built on a loader thread: its
/// bordered heights as an `R32Float` texture (`bordered`, `(side + 2)^2` heights, the very
/// values its ground holds: D13 (b)), its splat map with mipmaps (D3 (a)) and its normal
/// map with mipmaps (D7 (b): each texel the central differences of `ground`'s sample, the
/// border's on an edge, so an edge texel is the same in both cells).
pub fn cell_source(
    bordered: &[f32],
    ground: &Heightmap,
    splat: Vec<u8>,
    repeat_lengths: [f32; LAYER_COUNT],
) -> Result<TerrainSourceData, TextureError> {
    let side = ground.side();
    let normals: Vec<Vec3> = (0..side * side)
        .map(|index| ground.sample_normal(index % side, index / side))
        .collect();
    Ok(TerrainSourceData {
        heights: heights_texture(side + 2, side + 2, bordered)?,
        height_offset: 1,
        splat_map: TextureData::linear_with_mipmaps(side, side, splat)?,
        normal_map: normal_map(side, &normals)?,
        repeat_lengths,
        sample_spacing: ground.spacing(),
    })
}

/// A loaded cell's min/max pyramid (85 ranges, 32 m leaves): the boxes of its nodes.
pub fn cell_pyramid(ground: &Heightmap) -> RangePyramid {
    let leaf = (LEAF_SIZE / ground.spacing()) as u32;
    RangePyramid::new(ground.side(), ground.side(), ground.heights(), leaf)
}

/// The horizon map's drawn data (milestone 8, D2 (a)), built before the first frame: its
/// heights as `R32Float` meters, its averaged splat map with mipmaps, and its normal map
/// with mipmaps from its own 8 m samples (D7 (b)). Its pyramid comes with it.
pub fn horizon_source(
    horizon: &HorizonMap,
    cell_spacing: f32,
    repeat_lengths: [f32; LAYER_COUNT],
) -> Result<(TerrainSourceData, RangePyramid), TextureError> {
    let layout = horizon.layout();
    let (samples_x, samples_z) = (layout.samples_x(), layout.samples_z());
    assert_eq!(samples_x, samples_z, "a square region's horizon map");
    let ground = horizon.ground(cell_spacing);
    let squares = layout.squares_per_cell;
    let extent = layout.extent;
    // a sample on a cell's edge has the same normal in both cells: take the cell whose
    // half-open square holds it (the last one on the region's far edges)
    let normals: Vec<Vec3> = (0..samples_x * samples_z)
        .map(|index| {
            let (x, z) = (index % samples_x, index / samples_x);
            let (cx, cz) = (
                (x / squares).min(extent.width() - 1),
                (z / squares).min(extent.depth() - 1),
            );
            let cell = CellCoord::new(extent.min.x + cx as i32, extent.min.z + cz as i32);
            ground
                .get(cell)
                .expect("the horizon map's ground has every cell")
                .sample_normal(x - cx * squares, z - cz * squares)
        })
        .collect();
    let data = TerrainSourceData {
        heights: heights_texture(samples_x, samples_z, &horizon.heights())?,
        height_offset: 0,
        splat_map: TextureData::linear_with_mipmaps(
            samples_x,
            samples_z,
            horizon.splat().to_vec(),
        )?,
        normal_map: normal_map(samples_x, &normals)?,
        repeat_lengths,
        sample_spacing: layout.spacing(cell_spacing),
    };
    Ok((data, horizon.pyramid()))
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
