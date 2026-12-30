//! Meshes: triangles described by a vertex list plus an index list.
//!
//! `MeshData` lives in CPU memory and is plain data (testable without a GPU).
//! `GpuMesh` is the same data copied into GPU buffers, ready to draw. Meshes are
//! registered with the renderer, and a [`MeshId`] names one, as `MaterialId` names a
//! material (milestone 6, D6): the step from one hard-coded cube to the many meshes the
//! cooker brings (milestone 9).
//!
//! A mesh has **parts** (milestone 9): ranges of its index list, each drawn with one
//! material. The cube and the capsule have one part, their whole list; a cooked prop has
//! one per (level of detail, submesh), its trunk and its crown at each level, all sharing
//! one vertex buffer (D18 (a)).
//!
//! **Instancing** (milestone 9, D12 (a)): a draw names a mesh's part, a material and a range
//! of instances ([`MeshInstanceGpu`], a vertex buffer the shader steps through once per
//! instance): one draw places the part as many times as there are instances.

use std::f32::consts::{FRAC_PI_2, TAU};
use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;

/// A mesh registered with the renderer. Ids are given in registration order, starting
/// at 0, so whoever registers a table of meshes in order can name them before
/// registering them (the scene does: the cube is mesh 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MeshId(u32);

impl MeshId {
    /// The id the `index`-th registered mesh gets.
    pub const fn from_index(index: u32) -> Self {
        Self(index)
    }

    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// An axis-aligned bounding box: its (min, max) corners.
pub type Bounds = (Vec3, Vec3);

/// The bounding box of points (`(+inf, -inf)` for none).
pub fn bounds_of(points: impl IntoIterator<Item = Vec3>) -> Bounds {
    points.into_iter().fold(
        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
        |(min, max), point| (min.min(point), max.max(point)),
    )
}

/// The world-space bounding box of a box in object space moved by `model`: the box of
/// its 8 transformed corners (larger than the object when it is rotated).
pub fn transformed_bounds(model: glam::Mat4, (min, max): Bounds) -> Bounds {
    bounds_of((0..8).map(|corner| {
        let pick = |bit: u32, low: f32, high: f32| if corner & bit == 0 { low } else { high };
        model.transform_point3(Vec3::new(
            pick(1, min.x, max.x),
            pick(2, min.y, max.y),
            pick(4, min.z, max.z),
        ))
    }))
}

/// One vertex as the GPU reads it. `repr(C)` fixes the field order and byte
/// layout so it matches `Vertex::LAYOUT`; `Pod` lets us view a `&[Vertex]` as
/// `&[u8]` without copying (bytemuck checks at compile time that this is safe).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    /// Unit vector perpendicular to the surface, pointing outwards. Lighting uses it.
    pub normal: [f32; 3],
    /// Texture coordinates (UV): where on the texture this vertex is, from (0, 0) at
    /// the image's top-left corner to (1, 1) at its bottom-right, `u` to the right and
    /// `v` downwards (glTF's convention, also wgpu's: images load without flipping).
    /// Values outside 0..1 repeat the texture.
    pub uv: [f32; 2],
}

impl Vertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 3] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2];

    /// Tells the pipeline how to cut the vertex buffer into vertices: every
    /// `array_stride` bytes starts a new vertex; `@location(0)` is the position
    /// at byte 0, `@location(1)` the normal at byte 12 and `@location(2)` the UV at
    /// byte 24.
    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<Vertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &Self::ATTRIBUTES,
    };
}

#[derive(Debug, Clone, PartialEq)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    /// Every 3 indices form one triangle. Uploaded as `u16` when every index fits (up to
    /// 65 536 vertices), which halves the index memory, and as `u32` otherwise
    /// (milestone 9, D19 (a)).
    pub indices: Vec<u32>,
    /// Ranges of `indices`, each a whole number of triangles drawn with one material.
    pub parts: Vec<Range<u32>>,
}

/// One instance as the GPU reads it (milestone 9, D12 (a)): where a copy of a mesh's part
/// is, relative to the render origin, and a debug tint. `repr(C)` and `Pod`, like
/// [`Vertex`], so a `&[MeshInstanceGpu]` is uploaded as bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct MeshInstanceGpu {
    /// The rows of the affine model matrix (object space to space relative to the render
    /// origin): `model_x.xyz` is the first row of its 3 x 3 part and `model_x.w` the x of
    /// its translation. Three rows are the whole matrix: its fourth is always (0, 0, 0, 1).
    pub model_x: [f32; 4],
    pub model_y: [f32; 4],
    pub model_z: [f32; 4],
    /// A color mixed into the surface's (linear RGB), by `w` (0: none): the level-of-detail
    /// tint (`L`).
    pub tint: [f32; 4],
    /// How much of each pixel the copy covers (1 when not fading).
    pub fade: f32,
    /// The first matrix of this copy's pose in the frame's joint buffer.
    pub palette: u32,
    padding: [u32; 2],
}

impl MeshInstanceGpu {
    const ATTRIBUTES: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
        3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Float32, 8 => Uint32
    ];

    /// The instance buffer's layout: a new instance every 80 bytes, for each copy drawn
    /// (`Instance`), not for each vertex. Locations 3 to 8, after the vertex's 0 to 2.
    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<MeshInstanceGpu>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &Self::ATTRIBUTES,
    };

    /// The direction `normal` (object space) takes under this instance, as the mesh shader
    /// computes it (its CPU twin, for tests): the inverse transpose of the model's 3 x 3
    /// part, from the cross products of its rows, times the sign of its determinant; not
    /// normalized.
    #[cfg(test)]
    pub fn normal(&self, normal: Vec3) -> Vec3 {
        let row = |r: [f32; 4]| Vec3::new(r[0], r[1], r[2]);
        let (a, b, c) = (row(self.model_x), row(self.model_y), row(self.model_z));
        let transformed = Vec3::new(
            normal.dot(b.cross(c)),
            normal.dot(c.cross(a)),
            normal.dot(a.cross(b)),
        );
        transformed * a.dot(b.cross(c)).signum()
    }

    /// The instance of `model` (already relative to the render origin) with `tint`, covering
    /// `fade` of each pixel.
    pub fn new(model: Mat4, tint: Vec4, fade: f32) -> Self {
        let row = |i: usize| model.row(i).to_array();
        Self {
            model_x: row(0),
            model_y: row(1),
            model_z: row(2),
            tint: tint.to_array(),
            fade,
            palette: 0,
            padding: [0; 2],
        }
    }

    pub fn with_palette(mut self, palette: u32) -> Self {
        self.palette = palette;
        self
    }
}

/// Points around the capsule's axis.
const CAPSULE_SEGMENTS: u32 = 24;
/// Rows of points from a pole of the capsule to its equator (each half-sphere).
const CAPSULE_RINGS: u32 = 8;

impl MeshData {
    /// A mesh of one part: its whole index list.
    pub fn whole(vertices: Vec<Vertex>, indices: Vec<u32>) -> Self {
        let parts = std::iter::once(0..indices.len() as u32).collect();
        Self {
            vertices,
            indices,
            parts,
        }
    }

    /// Whether every index fits in 16 bits, so the index list uploads as `u16`.
    pub fn fits_u16(&self) -> bool {
        self.vertices.len() <= 1 << 16
    }

    /// The bytes its vertices and indices take on the GPU.
    pub fn gpu_bytes(&self) -> u64 {
        let index_size = if self.fits_u16() { 2 } else { 4 };
        (std::mem::size_of_val(self.vertices.as_slice()) + self.indices.len() * index_size) as u64
    }

    /// Why the mesh cannot be drawn, if it cannot: an index past its vertices, a part outside
    /// its index list or not a whole number of triangles.
    pub fn check(&self) -> Result<(), String> {
        if let Some(index) = self
            .indices
            .iter()
            .find(|&&i| i as usize >= self.vertices.len())
        {
            return Err(format!(
                "index {index} is past the mesh's {} vertices",
                self.vertices.len()
            ));
        }
        for part in &self.parts {
            if part.start > part.end
                || part.end as usize > self.indices.len()
                || (part.end - part.start) % 3 != 0
            {
                return Err(format!(
                    "part {part:?} is not whole triangles of the mesh's {} indices",
                    self.indices.len()
                ));
            }
        }
        Ok(())
    }

    /// The bounding box of its vertices, in object space: what tests and, later, culling
    /// (milestones 9 and 10) know of its extent.
    pub fn bounds(&self) -> Bounds {
        bounds_of(
            self.vertices
                .iter()
                .map(|vertex| Vec3::from(vertex.position)),
        )
    }

    /// A capsule standing on the origin: a cylinder capped by two half-spheres of
    /// `radius`, `height` tall from its base at y = 0 to its top, its axis along +y. The
    /// origin is the center of its base, at the feet, as a skinned glTF character's is
    /// (milestone 16), so an instance's translation is the point on the ground.
    ///
    /// Rows of points circle the axis, from the bottom pole up to the top one: the bottom
    /// half-sphere's rows up to its equator at y = radius, then the top half-sphere's from
    /// its equator at y = height - radius; the band between the two equators is the
    /// cylinder. Each pole is one vertex with a fan of triangles, and no vertex is
    /// repeated, so the mesh is closed. Normals point out from the axis (from the nearest
    /// half-sphere's center), so the lighting is smooth all over. Every triangle is
    /// counter-clockwise from outside. It is drawn with a flat material, so its UVs
    /// (around the axis, and down its height) are only for completeness.
    ///
    /// # Panics
    ///
    /// If `height` is less than twice `radius`, or either is not positive.
    pub fn capsule(height: f32, radius: f32) -> Self {
        assert!(
            radius > 0.0 && height >= 2.0 * radius,
            "a capsule {height} m tall cannot have a radius of {radius} m"
        );
        let (segments, rings) = (CAPSULE_SEGMENTS, CAPSULE_RINGS);
        let vertex = |center_y: f32, normal: Vec3| {
            let position = Vec3::new(0.0, center_y, 0.0) + normal * radius;
            Vertex {
                position: position.to_array(),
                normal: normal.to_array(),
                uv: [0.0, 1.0 - position.y / height],
            }
        };
        let mut vertices = vec![vertex(radius, Vec3::NEG_Y)];
        // (center height, latitude) of each row: the bottom half-sphere from just above
        // its pole to its equator, then the top one from its equator to just below its pole
        let rows = (1..=rings)
            .map(|ring| (radius, -FRAC_PI_2 + ring as f32 * FRAC_PI_2 / rings as f32))
            .chain(
                (0..rings).map(|ring| (height - radius, ring as f32 * FRAC_PI_2 / rings as f32)),
            );
        for (center_y, latitude) in rows {
            let (sin_latitude, cos_latitude) = latitude.sin_cos();
            for segment in 0..segments {
                // around the axis from +z towards +x: seen from outside, to the right
                let (sin_around, cos_around) = (segment as f32 * TAU / segments as f32).sin_cos();
                let normal = Vec3::new(
                    cos_latitude * sin_around,
                    sin_latitude,
                    cos_latitude * cos_around,
                );
                let mut v = vertex(center_y, normal);
                v.uv[0] = segment as f32 / segments as f32;
                vertices.push(v);
            }
        }
        let top = vertices.len() as u32;
        vertices.push(vertex(height - radius, Vec3::Y));

        let row_count = 2 * rings;
        let at = |row: u32, segment: u32| 1 + row * segments + segment % segments;
        let mut indices = Vec::new();
        for segment in 0..segments {
            // seen from outside, a quad's lower-left, lower-right, upper-right, upper-left
            // corners go counter-clockwise; at a pole the lower (or upper) edge is a point
            indices.extend_from_slice(&[0, at(0, segment + 1), at(0, segment)]);
            for row in 0..row_count - 1 {
                let (low_left, low_right) = (at(row, segment), at(row, segment + 1));
                let (high_left, high_right) = (at(row + 1, segment), at(row + 1, segment + 1));
                indices.extend_from_slice(&[low_left, low_right, high_right]);
                indices.extend_from_slice(&[low_left, high_right, high_left]);
            }
            let last = row_count - 1;
            indices.extend_from_slice(&[at(last, segment), at(last, segment + 1), top]);
        }
        Self::whole(vertices, indices)
    }

    /// Cube from -1 to +1 on each axis (2 m wide), centered at the origin.
    ///
    /// It has 24 vertices, not 8: a corner is shared by 3 faces, but each face
    /// needs its own normal there, so every face gets its own 4 vertices.
    /// Triangles are wound counter-clockwise when seen from outside, which is
    /// what the pipeline treats as the front face (back faces get culled).
    ///
    /// Every face shows the whole texture once, as seen from outside: upright on
    /// the side faces (the texture's top towards +Y) and not mirrored.
    pub fn cube() -> Self {
        // (outward normal, right, up) as seen from outside the face, with
        // right × up = normal, so going (-right-up) → (+right-up) → (+right+up) →
        // (-right+up) is counter-clockwise from outside.
        let faces = [
            (Vec3::X, Vec3::NEG_Z, Vec3::Y),
            (Vec3::NEG_X, Vec3::Z, Vec3::Y),
            (Vec3::Y, Vec3::X, Vec3::NEG_Z),
            (Vec3::NEG_Y, Vec3::X, Vec3::Z),
            (Vec3::Z, Vec3::X, Vec3::Y),
            (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y),
        ];

        let mut vertices = Vec::with_capacity(24);
        let mut indices = Vec::with_capacity(36);
        for (normal, right, up) in faces {
            let first = vertices.len() as u32;
            // texture u grows to the right, v grows downwards (from the top edge)
            let corners = [
                (-right - up, [0.0, 1.0]),
                (right - up, [1.0, 1.0]),
                (right + up, [1.0, 0.0]),
                (-right + up, [0.0, 0.0]),
            ];
            for (corner, uv) in corners {
                vertices.push(Vertex {
                    position: (normal + corner).to_array(),
                    normal: normal.to_array(),
                    uv,
                });
            }
            indices.extend_from_slice(&[first, first + 1, first + 2, first, first + 2, first + 3]);
        }

        Self::whole(vertices, indices)
    }

    /// A **card** (milestone 11): one flat quad `width` x `height` meters, standing on its
    /// bottom edge at the origin, facing +z, showing the whole texture once upright (its top
    /// row at the top). What a leaf card is: a picture of leaves cut out by its alpha.
    pub fn card(width: f32, height: f32) -> Self {
        let half = width / 2.0;
        let corner = |x: f32, y: f32, uv: [f32; 2]| Vertex {
            position: [x, y, 0.0],
            normal: [0.0, 0.0, 1.0],
            uv,
        };
        let vertices = vec![
            corner(-half, 0.0, [0.0, 1.0]),
            corner(half, 0.0, [1.0, 1.0]),
            corner(half, height, [1.0, 0.0]),
            corner(-half, height, [0.0, 0.0]),
        ];
        // counter-clockwise seen from +z
        Self::whole(vertices, vec![0, 1, 2, 0, 2, 3])
    }
}

pub struct GpuMesh {
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: wgpu::Buffer,
    pub index_format: wgpu::IndexFormat,
    pub parts: Vec<Range<u32>>,
    pub skin: Option<super::skin::SkinVertices>,
}

impl GpuMesh {
    pub fn upload(device: &wgpu::Device, label: &str, data: &MeshData) -> Self {
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label} vertices")),
            contents: bytemuck::cast_slice(&data.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let (contents, index_format) = if data.fits_u16() {
            let narrow: Vec<u16> = data.indices.iter().map(|&i| i as u16).collect();
            (
                bytemuck::cast_slice(&narrow).to_vec(),
                wgpu::IndexFormat::Uint16,
            )
        } else {
            (
                bytemuck::cast_slice(&data.indices).to_vec(),
                wgpu::IndexFormat::Uint32,
            )
        };
        // a buffer copied from the CPU is a multiple of 4 bytes: an odd count of u16 pads
        let mut contents = contents;
        contents.resize(contents.len().next_multiple_of(4), 0);
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label} indices")),
            contents: &contents,
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            vertex_buffer,
            index_buffer,
            index_format,
            parts: data.parts.clone(),
            skin: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_keeps_its_stride_with_fade_and_palette() {
        assert_eq!(size_of::<MeshInstanceGpu>(), 80);
        assert_eq!(MeshInstanceGpu::LAYOUT.array_stride, 80);
        let locations: Vec<u32> = MeshInstanceGpu::ATTRIBUTES
            .iter()
            .map(|attribute| attribute.shader_location)
            .collect();
        assert_eq!(locations, [3, 4, 5, 6, 7, 8]);
        assert_eq!(std::mem::offset_of!(MeshInstanceGpu, fade), 64);
        assert_eq!(std::mem::offset_of!(MeshInstanceGpu, palette), 68);
        // the rows of the matrix: a point moved by the rows is the point moved by the matrix
        let model = Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0))
            * Mat4::from_rotation_y(0.5)
            * Mat4::from_scale(Vec3::new(2.0, 1.0, 0.5));
        let instance = MeshInstanceGpu::new(model, Vec4::ZERO, 1.0);
        let point = Vec3::new(0.3, -1.0, 2.0).extend(1.0);
        let moved = Vec3::new(
            Vec4::from(instance.model_x).dot(point),
            Vec4::from(instance.model_y).dot(point),
            Vec4::from(instance.model_z).dot(point),
        );
        assert!(moved.distance(model.transform_point3(point.truncate())) < 1e-5);
    }

    /// Stretching an object (non-uniform scale) must not tilt its normals: the top of a
    /// flattened box still has to face straight up. Moved from the per-object normal matrix
    /// to the instance (milestone 9): the shader computes it from the model's rows. A
    /// mirroring matrix keeps normals pointing out.
    #[test]
    fn instance_normals_stay_perpendicular_under_non_uniform_scale_and_mirroring() {
        let model = Mat4::from_scale(Vec3::new(4.0, 0.25, 1.0)) * Mat4::from_rotation_z(0.3);
        let instance = MeshInstanceGpu::new(model, Vec4::ZERO, 1.0);
        // a surface along `tangent` with normal `normal` (perpendicular in object space)
        let tangent = Vec3::new(1.0, 1.0, 0.0).normalize();
        let normal = Vec3::new(-1.0, 1.0, 0.0).normalize();
        let world_tangent = model.transform_vector3(tangent);
        let world_normal = instance.normal(normal).normalize();
        assert!(world_tangent.dot(world_normal).abs() < 1e-5);
        // and it is the inverse transpose's direction, not the opposite
        let expected = model
            .inverse()
            .transpose()
            .transform_vector3(normal)
            .normalize();
        assert!(world_normal.dot(expected) > 0.9999);
        // the naive way (using `model` for normals) gets this wrong
        assert!(world_tangent.dot(model.transform_vector3(normal)).abs() > 0.1);
        // mirrored in x: the face pointing +x now points -x, outwards still
        let mirror =
            MeshInstanceGpu::new(Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0)), Vec4::ZERO, 1.0);
        assert!(mirror.normal(Vec3::X).normalize().distance(Vec3::NEG_X) < 1e-6);
    }

    #[test]
    fn the_cube_and_the_capsule_are_one_valid_part_each() {
        for mesh in [MeshData::cube(), MeshData::capsule(1.8, 0.35)] {
            assert_eq!(mesh.parts.len(), 1);
            assert_eq!(mesh.parts[0], 0..mesh.indices.len() as u32);
            assert_eq!(mesh.check(), Ok(()));
            assert!(mesh.fits_u16());
        }
        let mut bad = MeshData::cube();
        bad.parts.push(0..4);
        assert!(
            bad.check()
                .expect_err("4 indices")
                .contains("whole triangles")
        );
        let mut past = MeshData::cube();
        past.indices[0] = 24;
        assert!(past.check().expect_err("index 24").contains("index 24"));
        // 65 536 vertices still fit 16-bit indices (0 to 65 535), one more does not
        let mut large = MeshData::cube();
        large.vertices = vec![large.vertices[0]; 1 << 16];
        assert!(large.fits_u16());
        large.vertices.push(large.vertices[0]);
        assert!(!large.fits_u16());
        assert_eq!(
            large.gpu_bytes(),
            ((1 << 16) + 1) as u64 * 32 + large.indices.len() as u64 * 4
        );
    }

    #[test]
    fn vertex_is_tightly_packed() {
        assert_eq!(size_of::<Vertex>(), 32);
        assert_eq!(Vertex::LAYOUT.array_stride, 32);
        assert_eq!(Vertex::ATTRIBUTES[1].offset, 12);
        assert_eq!(Vertex::ATTRIBUTES[2].offset, 24);
    }

    /// Each face's 4 vertices, with the face's outward normal.
    fn faces(cube: &MeshData) -> impl Iterator<Item = (Vec3, &[Vertex])> {
        cube.vertices
            .as_chunks::<4>()
            .0
            .iter()
            .map(|face| (Vec3::from(face[0].normal), face.as_slice()))
    }

    /// Where `u` and `v` grow on a face, in world space: the change of position per
    /// unit of u (holding v) and per unit of v (holding u).
    fn uv_directions(face: &[Vertex]) -> (Vec3, Vec3) {
        let at = |u: f32, v: f32| {
            let vertex = face
                .iter()
                .find(|vertex| vertex.uv == [u, v])
                .unwrap_or_else(|| panic!("no corner with uv ({u}, {v})"));
            Vec3::from(vertex.position)
        };
        (at(1.0, 0.0) - at(0.0, 0.0), at(0.0, 1.0) - at(0.0, 0.0))
    }

    #[test]
    fn every_face_covers_the_whole_texture() {
        let cube = MeshData::cube();
        for (normal, face) in faces(&cube) {
            let mut corners: Vec<[f32; 2]> = face.iter().map(|vertex| vertex.uv).collect();
            corners.sort_by(|a, b| a.partial_cmp(b).expect("no NaN"));
            assert_eq!(
                corners,
                [[0.0, 0.0], [0.0, 1.0], [1.0, 0.0], [1.0, 1.0]],
                "face {normal}"
            );
        }
    }

    /// Seen from outside, `u` grows to the right and `v` downwards: the texture is
    /// not mirrored, and on the side faces its top is up.
    #[test]
    fn texture_is_upright_and_not_mirrored_from_outside() {
        let cube = MeshData::cube();
        for (normal, face) in faces(&cube) {
            let (right, down) = uv_directions(face);
            // right × up points out of the face, towards the viewer: not mirrored
            let up = -down;
            assert!(
                right.cross(up).normalize().dot(normal) > 0.999,
                "face {normal} is mirrored"
            );
            if normal.y == 0.0 {
                assert!(down.normalize().dot(Vec3::NEG_Y) > 0.999, "face {normal}");
            }
        }
    }

    #[test]
    fn cube_has_24_vertices_and_12_triangles() {
        let cube = MeshData::cube();
        assert_eq!(cube.vertices.len(), 24);
        assert_eq!(cube.indices.len(), 36);
        assert!(
            cube.indices
                .iter()
                .all(|&i| (i as usize) < cube.vertices.len())
        );
    }

    #[test]
    fn cube_spans_minus_one_to_one() {
        let cube = MeshData::cube();
        for vertex in &cube.vertices {
            for coordinate in vertex.position {
                assert!(coordinate == 1.0 || coordinate == -1.0, "{vertex:?}");
            }
        }
    }

    #[test]
    fn normals_are_unit_and_point_outwards() {
        let cube = MeshData::cube();
        for vertex in &cube.vertices {
            let normal = Vec3::from(vertex.normal);
            assert!((normal.length() - 1.0).abs() < 1e-6);
            // the vertex sits on the face the normal points to
            assert_eq!(Vec3::from(vertex.position).dot(normal), 1.0);
        }
    }

    const HEIGHT: f32 = 1.8;
    const RADIUS: f32 = 0.35;

    /// The point of the capsule's axis nearest to `point`: "outside" is away from it.
    fn axis_point(point: Vec3) -> Vec3 {
        Vec3::new(0.0, point.y.clamp(RADIUS, HEIGHT - RADIUS), 0.0)
    }

    /// Every triangle's normal from its winding points away from the axis:
    /// counter-clockwise from outside, so back-face culling keeps the outside.
    #[test]
    fn capsule_triangles_are_counter_clockwise_from_outside() {
        let capsule = MeshData::capsule(HEIGHT, RADIUS);
        let (triangles, rest) = capsule.indices.as_chunks::<3>();
        assert!(rest.is_empty());
        for triangle in triangles {
            let [a, b, c] =
                triangle.map(|index| Vec3::from(capsule.vertices[index as usize].position));
            let winding = (b - a).cross(c - a);
            assert!(
                winding.length() > 0.0,
                "triangle {triangle:?} is degenerate"
            );
            let center = (a + b + c) / 3.0;
            assert!(
                winding.dot(center - axis_point(center)) > 0.0,
                "triangle {triangle:?} is clockwise from outside"
            );
        }
    }

    /// Closed: every edge is shared by exactly two triangles, so there is no hole and no
    /// seam of repeated vertices.
    #[test]
    fn capsule_is_closed() {
        let capsule = MeshData::capsule(HEIGHT, RADIUS);
        let mut edges = std::collections::BTreeMap::new();
        for triangle in capsule.indices.as_chunks::<3>().0 {
            for k in 0..3 {
                let (a, b) = (triangle[k], triangle[(k + 1) % 3]);
                *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        for (edge, count) in &edges {
            assert_eq!(*count, 2, "edge {edge:?} is in {count} triangles");
        }
        assert!(
            capsule
                .indices
                .iter()
                .all(|&i| (i as usize) < capsule.vertices.len())
        );
    }

    /// Its height and radius are the ones asked for, standing on the origin; its vertex
    /// normals are unit and point out.
    #[test]
    fn capsule_has_its_size_and_normals_point_out() {
        let capsule = MeshData::capsule(HEIGHT, RADIUS);
        let (min, max) = capsule.bounds();
        assert!(
            min.distance(Vec3::new(-RADIUS, 0.0, -RADIUS)) < 1e-6,
            "{min}"
        );
        assert!(
            max.distance(Vec3::new(RADIUS, HEIGHT, RADIUS)) < 1e-6,
            "{max}"
        );
        for vertex in &capsule.vertices {
            let (position, normal) = (Vec3::from(vertex.position), Vec3::from(vertex.normal));
            assert!((normal.length() - 1.0).abs() < 1e-6, "{vertex:?}");
            let outwards = position - axis_point(position);
            assert!((outwards.length() - RADIUS).abs() < 1e-5, "{vertex:?}");
            assert!(normal.dot(outwards.normalize()) > 0.999, "{vertex:?}");
        }
    }

    #[test]
    fn bounds_of_the_cube_and_of_a_moved_box() {
        assert_eq!(MeshData::cube().bounds(), (Vec3::NEG_ONE, Vec3::ONE));
        let model = glam::Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0))
            * glam::Mat4::from_rotation_y(0.7);
        let (min, max) = transformed_bounds(model, (Vec3::NEG_ONE, Vec3::ONE));
        for corner in [Vec3::NEG_ONE, Vec3::ONE, Vec3::new(1.0, -1.0, 1.0)] {
            let point = model.transform_point3(corner);
            assert!(point.cmpge(min - 1e-5).all() && point.cmple(max + 1e-5).all());
        }
        // a rotated box's bounds are wider than the box
        assert!(max.x - min.x > 2.0);
        assert_eq!(MeshId::from_index(3).index(), 3);
    }

    /// If this fails, back-face culling would hide the outside of the cube.
    #[test]
    fn triangles_are_counter_clockwise_from_outside() {
        let cube = MeshData::cube();
        let (triangles, rest) = cube.indices.as_chunks::<3>();
        assert!(rest.is_empty(), "index count is not a multiple of 3");
        for triangle in triangles {
            let [a, b, c] = triangle.map(|index| cube.vertices[index as usize]);
            let (pa, pb, pc) = (
                Vec3::from(a.position),
                Vec3::from(b.position),
                Vec3::from(c.position),
            );
            let face_normal = (pb - pa).cross(pc - pa);
            assert!(
                face_normal.dot(Vec3::from(a.normal)) > 0.0,
                "triangle {triangle:?} is clockwise"
            );
        }
    }

    /// The leaf card's quad (milestone 11): two counter-clockwise triangles facing +z,
    /// standing on the origin, the texture upright across it once.
    #[test]
    fn a_card_is_one_upright_quad_facing_z() {
        let card = MeshData::card(2.0, 3.0);
        assert_eq!(card.check(), Ok(()));
        assert_eq!(card.indices.len(), 6);
        assert_eq!(
            card.bounds(),
            (Vec3::new(-1.0, 0.0, 0.0), Vec3::new(1.0, 3.0, 0.0))
        );
        for triangle in card.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|i| Vec3::from(card.vertices[i as usize].position));
            assert!((b - a).cross(c - a).z > 0.0, "counter-clockwise from +z");
        }
        for vertex in &card.vertices {
            assert_eq!(vertex.normal, [0.0, 0.0, 1.0]);
            // the texture's top row (v = 0) at the top
            assert_eq!(
                vertex.uv[1],
                if vertex.position[1] > 0.0 { 0.0 } else { 1.0 }
            );
        }
    }
}
