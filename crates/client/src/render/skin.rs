//! GPU vertex weights and the frame's joint palette, shared by color and depth passes.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use super::stream_buffer::StreamBuffer;

/// One column-major joint matrix in the shader's storage array.
pub type JointMatrix = [[f32; 4]; 4];

/// One vertex's palette indices and weights in the skinning vertex slot.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct VertexSkin {
    pub joints: [u32; 4],
    pub weights: [f32; 4],
}

impl VertexSkin {
    const ATTRIBUTES: [wgpu::VertexAttribute; 2] =
        wgpu::vertex_attr_array![9 => Uint32x4, 10 => Float32x4];
    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<Self>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &Self::ATTRIBUTES,
    };
}

pub struct SkinVertices {
    pub buffer: wgpu::Buffer,
    pub joints: usize,
}

impl SkinVertices {
    pub fn upload(device: &wgpu::Device, weights: &[VertexSkin], joints: usize) -> Self {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("skinned mesh vertex weights"),
            contents: bytemuck::cast_slice(weights),
            usage: wgpu::BufferUsages::VERTEX,
        });
        Self { buffer, joints }
    }
}

pub struct PaletteBuffer {
    pub layout: wgpu::BindGroupLayout,
    pub group: wgpu::BindGroup,
    stream: StreamBuffer,
    max_bytes: u64,
    len: usize,
}

impl PaletteBuffer {
    pub fn new(device: &wgpu::Device, downlevel: wgpu::DownlevelFlags) -> Option<Self> {
        let limits = device.limits();
        let maximum = limits
            .max_buffer_size
            .min(limits.max_storage_buffer_binding_size);
        let matrix_bytes = size_of::<JointMatrix>() as u64;
        if !downlevel.contains(wgpu::DownlevelFlags::VERTEX_STORAGE)
            || limits.max_storage_buffers_per_shader_stage == 0
            || limits.max_vertex_buffers < 3
            || limits.max_vertex_attributes < 11
            || maximum < matrix_bytes
        {
            return None;
        }
        // StreamBuffer grows to powers of two. Keep its entire binding within the limits.
        let max_bytes = 1 << (u64::BITS - 1 - maximum.leading_zeros());
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("joint palette layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(matrix_bytes),
                },
                count: None,
            }],
        });
        let stream = StreamBuffer::new(
            device,
            "joint palettes",
            wgpu::BufferUsages::STORAGE,
            matrix_bytes,
        );
        let group = Self::bind(device, &layout, &stream);
        Some(Self {
            layout,
            group,
            stream,
            max_bytes,
            len: 0,
        })
    }

    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, matrices: &[JointMatrix]) {
        let bytes = bytemuck::cast_slice(matrices);
        if bytes.len() as u64 > self.max_bytes {
            log::error!(
                "joint palettes need {} bytes but the adapter can bind {}",
                bytes.len(),
                self.max_bytes
            );
            self.len = 0;
            return;
        }
        let previous_size = self.stream.buffer().size();
        self.stream.write(device, queue, bytes);
        if self.stream.buffer().size() != previous_size {
            self.group = Self::bind(device, &self.layout, &self.stream);
        }
        self.len = matrices.len();
    }

    pub fn uploaded_bytes(&self) -> u64 {
        (self.len * size_of::<JointMatrix>()) as u64
    }

    pub fn buffer_bytes(&self) -> u64 {
        self.stream.buffer().size()
    }

    pub fn contains(&self, first: u32, count: usize) -> bool {
        let first = first as usize;
        first <= self.len && count <= self.len - first
    }

    fn bind(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        stream: &StreamBuffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("joint palettes"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 1,
                resource: stream.buffer().as_entire_binding(),
            }],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::mesh::{MeshInstanceGpu, Vertex};
    use crate::render::renderer::{MESH_SHADER, assert_vertex_inputs_match};

    #[test]
    fn skin_inputs_and_joint_matrix_match_wgsl() {
        let attributes = [Vertex::LAYOUT, MeshInstanceGpu::LAYOUT, VertexSkin::LAYOUT]
            .into_iter()
            .flat_map(|layout| layout.attributes.iter().copied())
            .collect::<Vec<_>>();
        assert_vertex_inputs_match("mesh.wgsl", MESH_SHADER, "vs_skin", &attributes);
        let module = naga::front::wgsl::parse_str(MESH_SHADER).unwrap();
        let (_, palette) = module
            .global_variables
            .iter()
            .find(|(_, global)| global.name.as_deref() == Some("joint_palette"))
            .unwrap();
        let naga::TypeInner::Array { stride, .. } = module.types[palette.ty].inner else {
            panic!("the shader expects an array of joint matrices");
        };
        assert_eq!(stride as usize, size_of::<JointMatrix>());
        assert_eq!(std::mem::offset_of!(VertexSkin, joints), 0);
        assert_eq!(std::mem::offset_of!(VertexSkin, weights), 16);
    }
}
