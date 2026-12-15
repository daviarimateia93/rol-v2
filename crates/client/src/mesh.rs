//! Meshes: triangles described by a vertex list plus an index list.
//!
//! `MeshData` lives in CPU memory and is plain data (testable without a GPU).
//! `GpuMesh` is the same data copied into GPU buffers, ready to draw.

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use wgpu::util::DeviceExt;

/// One vertex as the GPU reads it. `repr(C)` fixes the field order and byte
/// layout so it matches `Vertex::LAYOUT`; `Pod` lets us view a `&[Vertex]` as
/// `&[u8]` without copying (bytemuck checks at compile time that this is safe).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    /// Unit vector perpendicular to the surface, pointing outwards. Lighting uses it.
    pub normal: [f32; 3],
}

impl Vertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 2] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];

    /// Tells the pipeline how to cut the vertex buffer into vertices: every
    /// `array_stride` bytes starts a new vertex; `@location(0)` is the position
    /// at byte 0 and `@location(1)` is the normal at byte 12.
    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<Vertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &Self::ATTRIBUTES,
    };
}

pub struct MeshData {
    pub vertices: Vec<Vertex>,
    /// Every 3 indices form one triangle. u16 is enough up to 65 536 vertices
    /// and halves the index memory compared to u32.
    pub indices: Vec<u16>,
}

impl MeshData {
    /// Cube from -1 to +1 on each axis (2 m wide), centered at the origin.
    ///
    /// It has 24 vertices, not 8: a corner is shared by 3 faces, but each face
    /// needs its own normal there, so every face gets its own 4 vertices.
    /// Triangles are wound counter-clockwise when seen from outside, which is
    /// what the pipeline treats as the front face (back faces get culled).
    pub fn cube() -> Self {
        // (outward normal, u, v) with u × v = normal, so going
        // (-u-v) → (+u-v) → (+u+v) → (-u+v) is counter-clockwise from outside.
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
        for (normal, u, v) in faces {
            let first = vertices.len() as u16;
            for corner in [-u - v, u - v, u + v, -u + v] {
                vertices.push(Vertex {
                    position: (normal + corner).to_array(),
                    normal: normal.to_array(),
                });
            }
            indices.extend_from_slice(&[first, first + 1, first + 2, first, first + 2, first + 3]);
        }

        Self { vertices, indices }
    }
}

pub struct GpuMesh {
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: wgpu::Buffer,
    pub index_count: u32,
}

impl GpuMesh {
    pub fn upload(device: &wgpu::Device, label: &str, data: &MeshData) -> Self {
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label} vertices")),
            contents: bytemuck::cast_slice(&data.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label} indices")),
            contents: bytemuck::cast_slice(&data.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            vertex_buffer,
            index_buffer,
            index_count: data.indices.len() as u32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertex_is_tightly_packed() {
        assert_eq!(size_of::<Vertex>(), 24);
        assert_eq!(Vertex::LAYOUT.array_stride, 24);
        assert_eq!(Vertex::ATTRIBUTES[1].offset, 12);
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
}
