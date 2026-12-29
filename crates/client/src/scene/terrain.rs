//! The terrain's presentation: what the test region is made of, as data the application
//! loads, and the debug outlines of the cells (`C`). Which pieces of terrain are drawn,
//! and how finely, is `super::lod`. The heights and their queries live in `rol_world`; the
//! renderer only receives node instances and textures.

use glam::{Vec2, Vec3};
use rol_world::{
    CellCoord, Ground, Heightmap, HorizonMap, RangePyramid, RegionGrid, RegionManifest,
};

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

/// The terrain as the region's manifest describes it (milestone 9, D17 (a)): the cooker owns
/// the region's description and writes it in the manifest; the application reads it before
/// the first frame instead of keeping constants of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct TerrainDescription {
    /// The region's grid.
    pub region: RegionGrid,
    /// Color textures of equal size (asset keys), in splat channel order.
    pub layers: [String; LAYER_COUNT],
    /// Meters per repeat of each layer's texture. The cell size is a multiple of each, so
    /// the tiling continues across cells.
    pub repeat_lengths: [f32; LAYER_COUNT],
}

impl TerrainDescription {
    /// The description a region's manifest holds, or why the client cannot draw it.
    pub fn from_manifest(manifest: &RegionManifest) -> Result<Self, String> {
        if manifest.layers.len() != LAYER_COUNT {
            return Err(format!(
                "the region's manifest lists {} terrain layers, the terrain has {LAYER_COUNT}",
                manifest.layers.len()
            ));
        }
        let region = manifest.grid();
        for layer in &manifest.layers {
            // a node's side (milestone 8) is the origin of its texture coordinates
            if region.cell_size % layer.repeat_length != 0.0
                || LEAF_SIZE % layer.repeat_length != 0.0
            {
                return Err(format!(
                    "terrain layer {} repeats every {} m, which does not divide a cell ({} m) and \
                     a node ({LEAF_SIZE} m): its tiling would break at their borders",
                    layer.key, layer.repeat_length, region.cell_size
                ));
            }
        }
        Ok(Self {
            region,
            layers: std::array::from_fn(|index| manifest.layers[index].key.clone()),
            repeat_lengths: std::array::from_fn(|index| manifest.layers[index].repeat_length),
        })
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
        normal_map: normal_map(side, side, &normals)?,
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
        normal_map: normal_map(samples_x, samples_z, &normals)?,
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

/// The color of the area of interest's circle (`I`).
pub const AREA_OF_INTEREST_COLOR: Vec3 = Vec3::new(0.2, 0.8, 1.0);
/// The pieces the circle is drawn in, each following the ground.
const CIRCLE_PIECES: usize = 180;

/// Draws the area of interest (`I`, milestone 14, D2): a circle of `radius` around `center` lying
/// on the ground (lifted a little, in pieces that follow the heights), the edge where the other
/// players come into view. Where there is no ground the pieces lie at `fallback_height`.
pub fn draw_area_of_interest(
    lines: &mut DebugLines,
    ground: &(impl Ground + ?Sized),
    center: Vec2,
    radius: f32,
    fallback_height: f32,
) {
    const LIFT: f32 = 0.3;
    let point = |k: usize| {
        let angle = std::f32::consts::TAU * k as f32 / CIRCLE_PIECES as f32;
        let at = center + Vec2::new(angle.cos(), angle.sin()) * radius;
        let height = ground.height(at.x, at.y).unwrap_or(fallback_height);
        Vec3::new(at.x, height + LIFT, at.y)
    };
    for k in 0..CIRCLE_PIECES {
        lines.line(point(k), point(k + 1), AREA_OF_INTEREST_COLOR);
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
    use rol_world::{CellRect, LoadedCells};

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

    /// Changed by design (milestone 9, D17 (a)): the description comes from the region's
    /// manifest, which the cooker writes; a manifest the terrain cannot draw is refused.
    #[test]
    fn the_terrain_description_is_read_from_the_manifest() {
        let manifest = rol_assets::region::RegionDescription::test_region().manifest();
        let description = TerrainDescription::from_manifest(&manifest).expect("drawable");
        assert_eq!(SAMPLES_PER_SIDE, 257);
        assert_eq!(description.region.cell_size, CELL_SIZE);
        assert_eq!(
            description.region.bounds(),
            (Vec2::splat(-4096.0), Vec2::splat(4096.0))
        );
        assert_eq!(description.layers[0], super::super::GROUND_TEXTURE);
        assert_eq!(description.repeat_lengths, [1.0, 2.0, 4.0, 2.0]);
        let mut three = manifest.clone();
        three.layers.pop();
        let error = TerrainDescription::from_manifest(&three).expect_err("3 layers");
        assert!(error.contains("3 terrain layers"), "{error}");
        let mut odd = manifest;
        odd.layers[1].repeat_length = 3.0;
        let error = TerrainDescription::from_manifest(&odd).expect_err("3 m");
        assert!(error.contains("repeats every 3 m"), "{error}");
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

    /// Rolling ground for the source tests, by world position.
    fn rolling(x: f32, z: f32) -> f32 {
        // whole multiples of 1/256 m, as the cells' heights are
        ((10.0 * (x * 0.21).sin() + 6.0 * (z * 0.13).cos()) * 256.0).round() / 256.0
    }

    /// A cell of 17 x 17 samples 1 m apart at `coord` (16 m cells), its heights from
    /// `rolling` with their one-sample border.
    fn small_cell(coord: CellCoord) -> (Vec<f32>, Heightmap) {
        let corner = Vec2::new(coord.x as f32 * 16.0, coord.z as f32 * 16.0);
        let bordered: Vec<f32> = (0..19 * 19)
            .map(|index| {
                let (i, j) = ((index % 19) as f32 - 1.0, (index / 19) as f32 - 1.0);
                rolling(corner.x + i, corner.y + j)
            })
            .collect();
        let map = Heightmap::with_border(17, 1.0, corner, bordered.clone()).expect("valid");
        (bordered, map)
    }

    /// `[check: terrain cell data and registry tests]` and `[check: terrain normal tests]`:
    /// a cell's drawn data holds its bordered heights bit for bit (D13 (b)), and its normal
    /// map's texels are `Heightmap::sample_normal` quantized (D7 (b)), the same on both sides
    /// of an edge, rebuilt by the shader's twin within the quantization's bound.
    #[test]
    fn a_cells_drawn_data_holds_its_heights_and_quantized_normals() {
        use crate::render::terrain::{decode_normal, encode_normal, snorm_value};
        let splat = || [255, 0, 0, 0].repeat(17 * 17);
        let (left_heights, left) = small_cell(CellCoord::new(0, 0));
        let (right_heights, right) = small_cell(CellCoord::new(1, 0));
        let left_data = cell_source(&left_heights, &left, splat(), [1.0; 4]).expect("valid");
        let right_data = cell_source(&right_heights, &right, splat(), [1.0; 4]).expect("valid");
        let texels: &[f32] = bytemuck::cast_slice(&left_data.heights.levels[0]);
        assert_eq!(
            texels.iter().map(|h| h.to_bits()).collect::<Vec<_>>(),
            left_heights.iter().map(|h| h.to_bits()).collect::<Vec<_>>()
        );
        assert_eq!(left_data.height_offset, 1);
        let texel = |data: &crate::render::terrain::TerrainSourceData, i: usize, j: usize| {
            let at = (j * 17 + i) * 2;
            [
                data.normal_map.levels[0][at],
                data.normal_map.levels[0][at + 1],
            ]
        };
        for j in 0..17 {
            for i in 0..17 {
                let exact = left.sample_normal(i as u32, j as u32);
                let [x, z] = texel(&left_data, i, j);
                assert_eq!([x, z], encode_normal(exact), "({i}, {j})");
                let rebuilt = decode_normal(snorm_value(x), snorm_value(z));
                assert!(
                    rebuilt.distance(exact) < 0.012,
                    "({i}, {j}): {rebuilt} vs {exact}"
                );
            }
            // the shared edge: the left cell's last column is the right cell's first
            assert_eq!(
                texel(&left_data, 16, j),
                texel(&right_data, 0, j),
                "row {j}"
            );
        }
        // mipmaps down to 1 x 1 for both maps: 17, 8, 4, 2, 1
        assert_eq!(left_data.normal_map.levels.len(), 5);
        assert_eq!(left_data.splat_map.levels.len(), 5);
    }

    /// `[check: terrain normal tests]`: the horizon map's normal texels are the central
    /// differences of its own samples (8 m apart in the test region, 4 m here).
    #[test]
    fn the_horizon_maps_normals_are_the_central_differences_of_its_samples() {
        use crate::render::terrain::encode_normal;
        use rol_world::{Cell, HeightStep, HorizonBuilder, HorizonLayout, RegionManifest};
        let step = HeightStep::new(-8).expect("valid");
        let manifest = RegionManifest {
            extent: CellRect::new(CellCoord::new(0, 0), 2, 2),
            samples_per_side: 17,
            spacing: 1.0,
            step,
            source: 1,
            layers: Vec::new(),
            horizon_stride: 4,
            prop_kinds: Vec::new(),
        };
        let layout = HorizonLayout::for_region(&manifest, 4).expect("4 divides 16");
        let mut builder = HorizonBuilder::new(layout, step, 1);
        for coord in manifest.extent.cells() {
            let (bordered, _) = small_cell(coord);
            let steps: Vec<i32> = bordered.iter().map(|h| (h * 256.0) as i32).collect();
            let splat = [255, 0, 0, 0].repeat(17 * 17);
            let cell = Cell::from_steps(coord, 17, step, 1, &steps, Some(splat)).expect("valid");
            builder
                .add(&layout.contribution(&cell).expect("valid"))
                .expect("agrees");
        }
        let horizon = builder.finish().expect("complete");
        let (data, pyramid) = horizon_source(&horizon, 1.0, [1.0; 4]).expect("valid");
        assert_eq!(pyramid.blocks(0), (2, 2));
        assert_eq!((data.height_offset, data.sample_spacing), (0, 4.0));
        let side = 9;
        let heights = horizon.heights();
        let h = |x: usize, z: usize| heights[z * side + x];
        for z in 1..side - 1 {
            for x in 1..side - 1 {
                let slope_x = (h(x + 1, z) - h(x - 1, z)) / 8.0;
                let slope_z = (h(x, z + 1) - h(x, z - 1)) / 8.0;
                let exact = Vec3::new(-slope_x, 1.0, -slope_z).normalize();
                let at = (z * side + x) * 2;
                let texel = [
                    data.normal_map.levels[0][at],
                    data.normal_map.levels[0][at + 1],
                ];
                assert_eq!(texel, encode_normal(exact), "({x}, {z})");
            }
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

    /// `I` draws the area of interest: a closed circle of its radius around the own character,
    /// lying on the ground.
    #[test]
    fn the_debug_key_draws_the_area_of_interest() {
        let ground = Heightmap::flat(129, 1.0, Vec2::ZERO, 2.0).expect("valid");
        let mut lines = DebugLines::default();
        draw_area_of_interest(&mut lines, &ground, Vec2::new(64.0, 64.0), 50.0, 0.0);
        let vertices = lines.vertices();
        assert_eq!(vertices.len(), 2 * 180);
        for vertex in vertices {
            let at = Vec3::from(vertex.position);
            let gap = Vec2::new(at.x, at.z).distance(Vec2::new(64.0, 64.0));
            assert!((gap - 50.0).abs() < 1e-3, "{at}");
            assert!((at.y - 2.3).abs() < 1e-5, "on the ground, lifted: {at}");
        }
        let first = Vec3::from(vertices[0].position);
        let last = Vec3::from(vertices[vertices.len() - 1].position);
        assert!(first.distance(last) < 1e-3, "closed");
    }
}
