//! Draws lit meshes with a camera and a depth buffer.
//!
//! How the data reaches the shader:
//! - a *uniform buffer* is a small block of GPU memory with values that are the
//!   same for every vertex/pixel of a draw (matrices, light, color);
//! - a *bind group* says "binding 0 of group N is this buffer";
//! - a *bind group layout* is the type of a bind group (what kinds of resources,
//!   which shader stages see them). The pipeline is built against layouts, so any
//!   bind group with the same layout can be swapped in between draws.

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

use crate::gpu::DEPTH_FORMAT;
use crate::mesh::{GpuMesh, MeshData, Vertex};

pub const MESH_SHADER: &str = include_str!("../shaders/mesh.wgsl");

/// Background (linear RGB, like every color the GPU works with: the sRGB surface
/// converts to screen colors when the pixel is written).
const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.04,
    g: 0.05,
    b: 0.08,
    a: 1.0,
};

/// Rust twin of `Globals` in mesh.wgsl. vec3 values travel as `[f32; 4]`
/// because in a WGSL uniform a vec3 takes 16 bytes anyway (alignment rule).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct GlobalsUniform {
    pub view_proj: [[f32; 4]; 4],
    pub direction_to_sun: [f32; 4],
    pub sun_color: [f32; 4],
    pub ambient_sky: [f32; 4],
    pub ambient_ground: [f32; 4],
}

/// Rust twin of `Object` in mesh.wgsl.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct ObjectUniform {
    pub model: [[f32; 4]; 4],
    pub normal_matrix: [[f32; 4]; 4],
    pub color: [f32; 4],
}

impl ObjectUniform {
    pub fn new(model: Mat4, color: Vec3) -> Self {
        Self {
            model: model.to_cols_array_2d(),
            normal_matrix: model.inverse().transpose().to_cols_array_2d(),
            color: color.extend(1.0).to_array(),
        }
    }
}

/// Scene lighting: one sun plus ambient light. Colors are linear RGB.
#[derive(Debug, Clone, Copy)]
pub struct Lighting {
    pub direction_to_sun: Vec3,
    pub sun_color: Vec3,
    pub ambient_sky: Vec3,
    pub ambient_ground: Vec3,
}

impl Default for Lighting {
    fn default() -> Self {
        Self {
            direction_to_sun: Vec3::new(0.5, 1.0, 0.35).normalize(),
            sun_color: Vec3::new(1.0, 0.95, 0.85),
            ambient_sky: Vec3::new(0.22, 0.26, 0.34),
            ambient_ground: Vec3::new(0.10, 0.08, 0.06),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectId(usize);

/// One drawable thing: its own uniform buffer and the bind group pointing at it.
struct DrawObject {
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    color: Vec3,
}

pub struct Renderer {
    pipeline: wgpu::RenderPipeline,
    globals_buffer: wgpu::Buffer,
    globals_bind_group: wgpu::BindGroup,
    object_layout: wgpu::BindGroupLayout,
    cube: GpuMesh,
    objects: Vec<DrawObject>,
}

impl Renderer {
    pub fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat) -> Self {
        let globals_layout = uniform_layout::<GlobalsUniform>(device, "globals layout");
        let object_layout = uniform_layout::<ObjectUniform>(device, "object layout");

        let globals_buffer = uniform_buffer::<GlobalsUniform>(device, "globals");
        let globals_bind_group =
            uniform_bind_group(device, "globals", &globals_layout, &globals_buffer);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mesh shader"),
            source: wgpu::ShaderSource::Wgsl(MESH_SHADER.into()),
        });

        // index in this list = the `@group(N)` number in the shader
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mesh pipeline layout"),
            bind_group_layouts: &[Some(&globals_layout), Some(&object_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mesh pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(Vertex::LAYOUT)],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(color_format.into())],
            }),
            primitive: wgpu::PrimitiveState {
                front_face: wgpu::FrontFace::Ccw,
                // skip triangles facing away from the camera: on a closed mesh
                // they are always hidden, so this halves the pixel work for free
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            // Depth test: each pixel remembers the depth of the closest thing drawn
            // so far; a new fragment is kept only if it is closer (`Less`).
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let cube = GpuMesh::upload(device, "cube", &MeshData::cube());

        Self {
            pipeline,
            globals_buffer,
            globals_bind_group,
            object_layout,
            cube,
            objects: Vec::new(),
        }
    }

    /// Adds a cube drawn with `model` (scale, rotation and position) and a color.
    pub fn add_cube(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        model: Mat4,
        color: Vec3,
    ) -> ObjectId {
        let index = self.objects.len();
        let label = format!("object {index}");
        let uniform_buffer = uniform_buffer::<ObjectUniform>(device, &label);
        let bind_group = uniform_bind_group(device, &label, &self.object_layout, &uniform_buffer);
        queue.write_buffer(
            &uniform_buffer,
            0,
            bytemuck::bytes_of(&ObjectUniform::new(model, color)),
        );
        self.objects.push(DrawObject {
            uniform_buffer,
            bind_group,
            color,
        });
        ObjectId(index)
    }

    pub fn set_transform(&self, queue: &wgpu::Queue, id: ObjectId, model: Mat4) {
        let object = &self.objects[id.0];
        let uniform = ObjectUniform::new(model, object.color);
        // the copy is queued and happens before the next submitted commands run
        queue.write_buffer(&object.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
    }

    pub fn set_frame(&self, queue: &wgpu::Queue, view_proj: Mat4, lighting: &Lighting) {
        let globals = GlobalsUniform {
            view_proj: view_proj.to_cols_array_2d(),
            direction_to_sun: lighting.direction_to_sun.normalize().extend(0.0).to_array(),
            sun_color: lighting.sun_color.extend(1.0).to_array(),
            ambient_sky: lighting.ambient_sky.extend(1.0).to_array(),
            ambient_ground: lighting.ambient_ground.extend(1.0).to_array(),
        };
        queue.write_buffer(&self.globals_buffer, 0, bytemuck::bytes_of(&globals));
    }

    /// Records the commands that draw every object into `color_view`.
    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("main pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(CLEAR_COLOR),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(wgpu::Operations {
                    // 1.0 = the far plane: at the start, everything is closer than "nothing"
                    load: wgpu::LoadOp::Clear(1.0),
                    // nobody reads depth after this pass (required by TRANSIENT_ATTACHMENT)
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.globals_bind_group, &[]);
        pass.set_vertex_buffer(0, self.cube.vertex_buffer.slice(..));
        pass.set_index_buffer(self.cube.index_buffer.slice(..), wgpu::IndexFormat::Uint16);
        for object in &self.objects {
            pass.set_bind_group(1, &object.bind_group, &[]);
            pass.draw_indexed(0..self.cube.index_count, 0, 0..1);
        }
    }
}

fn uniform_layout<T>(device: &wgpu::Device, label: &str) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                // lets wgpu check the buffer size once here instead of at every draw
                min_binding_size: wgpu::BufferSize::new(size_of::<T>() as u64),
            },
            count: None,
        }],
    })
}

fn uniform_buffer<T>(device: &wgpu::Device, label: &str) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size_of::<T>() as u64,
        // COPY_DST: we update it from the CPU with `queue.write_buffer`
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn uniform_bind_group(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }],
    })
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use super::*;

    /// Checks that a WGSL struct and its Rust twin have the same size and the
    /// same byte offset for every field. A mismatch would not crash: the shader
    /// would silently read garbage (for example a light color as a matrix row).
    fn assert_layout_matches(wgsl_struct: &str, rust_size: usize, rust_offsets: &[(&str, usize)]) {
        let module = naga::front::wgsl::parse_str(MESH_SHADER).expect("mesh.wgsl does not parse");
        let (members, span) = module
            .types
            .iter()
            .find_map(|(_, ty)| match (&ty.name, &ty.inner) {
                (Some(name), naga::TypeInner::Struct { members, span }) if name == wgsl_struct => {
                    Some((members, *span))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("struct {wgsl_struct} not found in mesh.wgsl"));

        assert_eq!(
            span as usize, rust_size,
            "{wgsl_struct}: size differs between WGSL and Rust"
        );
        assert_eq!(
            members.len(),
            rust_offsets.len(),
            "{wgsl_struct}: field count differs"
        );
        for (member, &(rust_name, rust_offset)) in members.iter().zip(rust_offsets) {
            assert_eq!(
                member.name.as_deref(),
                Some(rust_name),
                "{wgsl_struct}: field order differs"
            );
            assert_eq!(
                member.offset as usize, rust_offset,
                "{wgsl_struct}.{rust_name}: offset differs"
            );
        }
    }

    #[test]
    fn globals_layout_matches_wgsl() {
        assert_layout_matches(
            "Globals",
            size_of::<GlobalsUniform>(),
            &[
                ("view_proj", offset_of!(GlobalsUniform, view_proj)),
                (
                    "direction_to_sun",
                    offset_of!(GlobalsUniform, direction_to_sun),
                ),
                ("sun_color", offset_of!(GlobalsUniform, sun_color)),
                ("ambient_sky", offset_of!(GlobalsUniform, ambient_sky)),
                ("ambient_ground", offset_of!(GlobalsUniform, ambient_ground)),
            ],
        );
    }

    #[test]
    fn object_layout_matches_wgsl() {
        assert_layout_matches(
            "Object",
            size_of::<ObjectUniform>(),
            &[
                ("model", offset_of!(ObjectUniform, model)),
                ("normal_matrix", offset_of!(ObjectUniform, normal_matrix)),
                ("color", offset_of!(ObjectUniform, color)),
            ],
        );
    }

    /// Stretching an object (non-uniform scale) must not tilt its normals: the top
    /// of a flattened box still has to face straight up.
    #[test]
    fn normal_matrix_keeps_normals_perpendicular_under_non_uniform_scale() {
        let model = Mat4::from_scale(Vec3::new(4.0, 0.25, 1.0)) * Mat4::from_rotation_z(0.3);
        let uniform = ObjectUniform::new(model, Vec3::ONE);
        let normal_matrix = Mat4::from_cols_array_2d(&uniform.normal_matrix);

        // a surface along `tangent` with normal `normal` (perpendicular in object space)
        let tangent = Vec3::new(1.0, 1.0, 0.0).normalize();
        let normal = Vec3::new(-1.0, 1.0, 0.0).normalize();
        let world_tangent = model.transform_vector3(tangent);
        let world_normal = normal_matrix.transform_vector3(normal);
        assert!(world_tangent.dot(world_normal).abs() < 1e-5);

        // the naive way (using `model` for normals) gets this wrong
        let naive_normal = model.transform_vector3(normal);
        assert!(world_tangent.dot(naive_normal).abs() > 0.1);
    }
}
