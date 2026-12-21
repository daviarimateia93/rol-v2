//! The terrain's presentation: what the test cell is made of, as data the application
//! loads, and how its heightmap becomes a mesh. The heights and their queries live in
//! `rol_world`; the renderer only receives the mesh and the textures.

use glam::{Vec2, Vec3};
use rol_world::{HeightEncoding, Heightmap};

use super::GROUND_TEXTURE;
use crate::debug::DebugLines;
use crate::render::terrain::{LAYER_COUNT, TerrainMesh, TerrainVertex};

/// The test cell (milestone 5, D1): 256 m at 1 m spacing, 257 x 257 samples.
pub const CELL_SIZE: f32 = 256.0;
pub const SAMPLE_SPACING: f32 = 1.0;
/// One more than the squares per side: neighbor cells share their edge samples.
pub const SAMPLES_PER_SIDE: u32 = (CELL_SIZE / SAMPLE_SPACING) as u32 + 1;
/// The cell is centered on the origin, where the test objects stand.
pub const CELL_CORNER: Vec2 = Vec2::new(-128.0, -128.0);
/// 16-bit samples to meters (D2): a power-of-two step (about 4 mm) from a base that is a
/// multiple of it, so every height is an exact `f32` and sample 16 384 is exactly 0.
/// Covers -64 to 192 m.
pub const HEIGHT_ENCODING: HeightEncoding = HeightEncoding {
    base: -64.0,
    step: 1.0 / 256.0,
};

pub const HEIGHTMAP: &str = "terrain/heightmap.png";
pub const SPLAT_MAP: &str = "terrain/splat-map.png";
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

/// A terrain as the scene describes it: which files make it and where it is. The
/// application loads the files before the first frame and registers the result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerrainDescription {
    /// A 16-bit grayscale PNG, one sample per pixel (columns along +x, rows along +z).
    pub heightmap: &'static str,
    /// An RGBA PNG, one texel per height sample, one channel per layer.
    pub splat_map: &'static str,
    /// Color textures of equal size, in splat channel order.
    pub layers: [&'static str; LAYER_COUNT],
    /// Meters per repeat of each layer's texture. The cell size must be a multiple of
    /// each, so the tiling continues across cells.
    pub repeat_lengths: [f32; LAYER_COUNT],
    pub encoding: HeightEncoding,
    pub samples_per_side: u32,
    pub spacing: f32,
    /// World x and z of the cell's first sample.
    pub corner: Vec2,
}

impl TerrainDescription {
    /// The test cell of milestone 5.
    pub const fn test_cell() -> Self {
        let mut layers = [""; LAYER_COUNT];
        let mut repeat_lengths = [0.0; LAYER_COUNT];
        // the ground repeats every meter, as on milestone 4's slab
        (layers[GRASS_LAYER], repeat_lengths[GRASS_LAYER]) = (GROUND_TEXTURE, 1.0);
        (layers[DIRT_LAYER], repeat_lengths[DIRT_LAYER]) = (DIRT_TEXTURE, 2.0);
        (layers[ROCK_LAYER], repeat_lengths[ROCK_LAYER]) = (ROCK_TEXTURE, 4.0);
        (layers[MOSS_LAYER], repeat_lengths[MOSS_LAYER]) = (MOSS_TEXTURE, 2.0);
        Self {
            heightmap: HEIGHTMAP,
            splat_map: SPLAT_MAP,
            layers,
            repeat_lengths,
            encoding: HEIGHT_ENCODING,
            samples_per_side: SAMPLES_PER_SIDE,
            spacing: SAMPLE_SPACING,
            corner: CELL_CORNER,
        }
    }

    /// The world position of the cell's corner, where its mesh is placed (heights are
    /// world heights, so y is 0).
    pub fn corner_position(&self) -> Vec3 {
        Vec3::new(self.corner.x, 0.0, self.corner.y)
    }

    /// Flat ground at height 0 over the cell: before the heightmap is loaded, or when
    /// it cannot be.
    pub fn flat_ground(&self) -> Heightmap {
        Heightmap::flat(self.samples_per_side, self.spacing, self.corner, 0.0)
            .expect("the description's cell is a valid heightmap")
    }
}

/// The heightmap as a mesh (milestone 5, D5): one vertex per sample, positioned relative
/// to the cell's corner with the sample's normal, and two triangles per grid square, split
/// along the same diagonal as the height query (`Heightmap::triangles`).
pub fn terrain_mesh(ground: &Heightmap) -> TerrainMesh {
    let side = ground.side();
    let spacing = ground.spacing();
    let vertices = (0..side * side)
        .map(|index| {
            let (i, j) = (index % side, index / side);
            TerrainVertex {
                position: [i as f32 * spacing, ground.sample(i, j), j as f32 * spacing],
                normal: ground.sample_normal(i, j).to_array(),
            }
        })
        .collect();
    TerrainMesh {
        vertices,
        indices: ground.triangles().flatten().collect(),
    }
}

/// Draws the marker of the ground point under the mouse: a cross lying on the ground
/// (its arms follow the heights, lifted a little, since straight lines over uneven ground
/// would sink under the mesh between vertices) and a short vertical line. Sized by its
/// distance from `eye`, so it stays visible from far away.
pub fn draw_ground_marker(
    lines: &mut DebugLines,
    ground: &Heightmap,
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
        let mesh = terrain_mesh(&ground);
        let n = ground.side() as usize - 1;
        assert_eq!(mesh.vertices.len(), (n + 1) * (n + 1));
        assert_eq!(mesh.indices.len(), 3 * 2 * n * n);
        // 32-bit indices: a full cell has more vertices than 16 bits can name
        let full = TerrainDescription::test_cell().flat_ground();
        let full_mesh = terrain_mesh(&full);
        assert_eq!(full_mesh.vertices.len(), 66_049);
        assert!(full_mesh.vertices.len() > usize::from(u16::MAX) + 1);
        assert!(
            full_mesh
                .indices
                .iter()
                .any(|&index| index > u32::from(u16::MAX))
        );
    }

    #[test]
    fn vertices_sit_at_the_query_height_with_the_query_normal() {
        let ground = hills();
        let corner = ground.corner();
        for vertex in terrain_mesh(&ground).vertices {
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
        let mesh = terrain_mesh(&ground);
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] =
                triangle.map(|index| Vec3::from(mesh.vertices[index as usize].position));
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

    #[test]
    fn test_cell_is_256_m_centered_on_the_origin() {
        let description = TerrainDescription::test_cell();
        let ground = description.flat_ground();
        assert_eq!(ground.side(), 257);
        assert_eq!(ground.size(), CELL_SIZE);
        assert_eq!(
            description.corner_position(),
            Vec3::new(-128.0, 0.0, -128.0)
        );
        assert_eq!(ground.height(0.0, 0.0), Some(0.0));
        // every repeat length divides the cell size: the tiling continues across cells
        for length in description.repeat_lengths {
            assert_eq!(CELL_SIZE % length, 0.0, "{length}");
        }
        // the flat area's sample decodes to exactly 0
        assert_eq!(description.encoding.height(16_384), 0.0);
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
