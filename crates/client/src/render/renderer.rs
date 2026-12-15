//! Draws the frame: lit meshes, then lines, then text, all in one render pass
//! ("the main pass").
//!
//! The renderer draws a [`RenderFrame`]: plain data built fresh every frame by the
//! layers above (a viewpoint, mesh instances, line vertices, glyphs). It never
//! reads game state and the game never touches wgpu (docs/CONVENTIONS.md,
//! section 7).
//!
//! How the data reaches the shader:
//! - a *uniform buffer* is a small block of GPU memory with values that are the
//!   same for every vertex/pixel of a draw (matrices, light, color);
//! - a *bind group* says "binding 0 of group N is this buffer";
//! - a *bind group layout* is the type of a bind group (what kinds of resources,
//!   which shader stages see them). The pipeline is built against layouts, so any
//!   bind group with the same layout can be swapped in between draws.
//!
//! Anti-aliasing (MSAA): the pass draws into a color texture with [`SAMPLE_COUNT`]
//! samples per pixel. Coverage and depth are tested at every sample, but the
//! fragment shader still runs once per pixel. At the end of the pass the samples
//! are averaged ("resolved") into the output image, so a pixel half covered by a
//! cube gets a color halfway between the cube and the background: smooth edges.
//! The multisampled textures only live during the pass (`TRANSIENT_ATTACHMENT`,
//! `StoreOp::Discard`): on Apple GPUs they never leave on-chip tile memory.

use std::time::Duration;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

use super::gpu_timer::GpuTimer;
use super::lines::{LineRenderer, LineVertex};
use super::mesh::{GpuMesh, MeshData, Vertex};
use super::text::{GlyphInstance, TextRenderer};
use super::viewpoint::{Viewpoint, relative_to_eye};

pub const MESH_SHADER: &str = include_str!("../../shaders/mesh.wgsl");

/// MSAA samples per pixel. 4 is supported for our formats on every backend
/// (WebGPU guarantees it), and is the usual balance between quality and cost.
pub const SAMPLE_COUNT: u32 = 4;

/// 32-bit float depth: the most precise format, supported everywhere. With
/// reversed-Z it keeps precision even kilometers away.
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Background (linear RGB, like every color the GPU works with: an sRGB target
/// converts to screen colors when the pixel is written).
pub const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.04,
    g: 0.05,
    b: 0.08,
    a: 1.0,
};

/// Reversed-Z: 0 is infinitely far away, so at the start everything is closer.
const DEPTH_CLEAR: f32 = 0.0;

/// Rust twin of `Globals` in mesh.wgsl and line.wgsl. vec3 values travel as
/// `[f32; 4]` because in a WGSL uniform a vec3 takes 16 bytes anyway (alignment rule).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct GlobalsUniform {
    /// Camera-relative position to clip space.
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

/// One mesh to draw: the 2 m cube (the only mesh until the asset milestones)
/// reshaped by its model matrix, in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshInstance {
    pub model: Mat4,
    /// Linear RGB.
    pub color: Vec3,
}

/// Everything one frame draws, extracted from the game's state by the layers
/// above. Plain data: the renderer needs nothing else.
pub struct RenderFrame<'a> {
    pub viewpoint: Viewpoint,
    pub lighting: &'a Lighting,
    pub meshes: &'a [MeshInstance],
    /// In world space; made camera-relative on upload.
    pub lines: &'a [LineVertex],
    /// In pixels from the top-left corner of the image.
    pub glyphs: &'a [GlyphInstance],
}

/// How much work a frame sent to the GPU.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrawCounts {
    pub draw_calls: u32,
    pub triangles: u32,
}

/// One drawable thing: its own uniform buffer and the bind group pointing at it.
struct DrawObject {
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

/// The multisampled color and depth textures of the main pass, sized like the
/// output image.
struct RenderTargets {
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    width: u32,
    height: u32,
}

impl RenderTargets {
    fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let target = |label, format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: SAMPLE_COUNT,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    // TRANSIENT: only needed while the pass runs, never read later
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TRANSIENT_ATTACHMENT,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        Self {
            color: target("msaa color", color_format),
            depth: target("msaa depth", DEPTH_FORMAT),
            width,
            height,
        }
    }
}

pub struct Renderer {
    color_format: wgpu::TextureFormat,
    targets: RenderTargets,
    mesh_pipeline: wgpu::RenderPipeline,
    globals_buffer: wgpu::Buffer,
    globals_bind_group: wgpu::BindGroup,
    object_layout: wgpu::BindGroupLayout,
    cube: GpuMesh,
    objects: Vec<DrawObject>,
    object_count: usize,
    lines: LineRenderer,
    text: TextRenderer,
    timer: Option<GpuTimer>,
}

impl Renderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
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

        let mesh_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
            // Depth test: each sample remembers the depth of the closest thing drawn
            // so far; a new fragment is kept only if it is closer. Reversed-Z: closer
            // means a *bigger* depth, hence `Greater`.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            // every pipeline used in a pass must match its sample count
            multisample: wgpu::MultisampleState {
                count: SAMPLE_COUNT,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });

        Self {
            color_format,
            targets: RenderTargets::new(device, color_format, width, height),
            mesh_pipeline,
            globals_buffer,
            globals_bind_group,
            cube: GpuMesh::upload(device, "cube", &MeshData::cube()),
            objects: Vec::new(),
            object_count: 0,
            lines: LineRenderer::new(device, color_format, &globals_layout),
            text: TextRenderer::new(device, color_format),
            timer: GpuTimer::new(device, queue),
            object_layout,
        }
    }

    /// The multisampled targets must have exactly the size of the output image.
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        self.targets = RenderTargets::new(device, self.color_format, width, height);
    }

    /// Uploads everything the frame needs: matrices made relative to the camera,
    /// lighting, lines and text.
    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &RenderFrame) {
        profiling::scope!("prepare frame");
        let eye = frame.viewpoint.eye;
        let aspect_ratio = self.targets.width as f32 / self.targets.height as f32;
        let lighting = frame.lighting;
        let globals = GlobalsUniform {
            view_proj: frame
                .viewpoint
                .view_proj_relative(aspect_ratio)
                .to_cols_array_2d(),
            direction_to_sun: lighting.direction_to_sun.normalize().extend(0.0).to_array(),
            sun_color: lighting.sun_color.extend(1.0).to_array(),
            ambient_sky: lighting.ambient_sky.extend(1.0).to_array(),
            ambient_ground: lighting.ambient_ground.extend(1.0).to_array(),
        };
        queue.write_buffer(&self.globals_buffer, 0, bytemuck::bytes_of(&globals));

        // one uniform buffer per object, created the first time it is needed
        while self.objects.len() < frame.meshes.len() {
            let label = format!("object {}", self.objects.len());
            let uniform_buffer = uniform_buffer::<ObjectUniform>(device, &label);
            let bind_group =
                uniform_bind_group(device, &label, &self.object_layout, &uniform_buffer);
            self.objects.push(DrawObject {
                uniform_buffer,
                bind_group,
            });
        }
        // the camera moves every frame, so every camera-relative matrix changes too
        for (mesh, gpu) in frame.meshes.iter().zip(&self.objects) {
            let uniform = ObjectUniform::new(relative_to_eye(mesh.model, eye), mesh.color);
            // the copy is queued and happens before the next submitted commands run
            queue.write_buffer(&gpu.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
        }
        self.object_count = frame.meshes.len();

        self.lines.prepare(device, queue, frame.lines, eye);
        self.text.prepare(
            device,
            queue,
            frame.glyphs,
            self.targets.width,
            self.targets.height,
        );
    }

    /// Records the main pass, resolving into `output` (the window image or an
    /// offscreen texture of the same size and format).
    pub fn render(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        output: &wgpu::TextureView,
    ) -> DrawCounts {
        profiling::scope!("record main pass");
        let timestamp_writes = self.timer.as_mut().and_then(GpuTimer::pass_timestamps);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("main pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.targets.color,
                depth_slice: None,
                // the samples are averaged into the output at the end of the pass
                resolve_target: Some(output),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(CLEAR_COLOR),
                    // the samples themselves are not needed after the resolve
                    store: wgpu::StoreOp::Discard,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.targets.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(DEPTH_CLEAR),
                    // nobody reads depth after this pass (required by TRANSIENT_ATTACHMENT)
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        let mut counts = DrawCounts::default();

        pass.set_pipeline(&self.mesh_pipeline);
        pass.set_bind_group(0, &self.globals_bind_group, &[]);
        pass.set_vertex_buffer(0, self.cube.vertex_buffer.slice(..));
        pass.set_index_buffer(self.cube.index_buffer.slice(..), wgpu::IndexFormat::Uint16);
        for object in &self.objects[..self.object_count] {
            pass.set_bind_group(1, &object.bind_group, &[]);
            pass.draw_indexed(0..self.cube.index_count, 0, 0..1);
            counts.draw_calls += 1;
            counts.triangles += self.cube.index_count / 3;
        }

        // lines read the same globals (group 0), still bound
        counts.draw_calls += self.lines.draw(&mut pass);

        // last and not depth-tested: always on top
        let (text_draws, text_triangles) = self.text.draw(&mut pass);
        counts.draw_calls += text_draws;
        counts.triangles += text_triangles;

        drop(pass);
        if let Some(timer) = &self.timer {
            timer.resolve(encoder);
        }
        counts
    }

    /// Call right after the frame's commands were submitted.
    pub fn submitted(&mut self) {
        if let Some(timer) = &mut self.timer {
            timer.submitted();
        }
    }

    /// The latest measured GPU time of the main pass. Never waits for the GPU.
    pub fn gpu_time(&mut self, device: &wgpu::Device) -> Option<Duration> {
        let timer = self.timer.as_mut()?;
        // runs the callbacks of finished mappings, without blocking
        if let Err(error) = device.poll(wgpu::PollType::Poll) {
            log::warn!("polling the device failed: {error}");
        }
        timer.collect()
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

/// Checks that a WGSL struct and its Rust twin have the same size and the same
/// byte offset for every field. A mismatch would not crash: the shader would
/// silently read garbage (for example a light color as a matrix row).
#[cfg(test)]
pub fn assert_layout_matches(
    shader_name: &str,
    shader_source: &str,
    wgsl_struct: &str,
    rust_size: usize,
    rust_offsets: &[(&str, usize)],
) {
    let module = naga::front::wgsl::parse_str(shader_source)
        .unwrap_or_else(|error| panic!("{shader_name} does not parse: {error}"));
    let (members, span) = module
        .types
        .iter()
        .find_map(|(_, ty)| match (&ty.name, &ty.inner) {
            (Some(name), naga::TypeInner::Struct { members, span }) if name == wgsl_struct => {
                Some((members, *span))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("struct {wgsl_struct} not found in {shader_name}"));

    assert_eq!(
        span as usize, rust_size,
        "{shader_name} {wgsl_struct}: size differs between WGSL and Rust"
    );
    assert_eq!(
        members.len(),
        rust_offsets.len(),
        "{shader_name} {wgsl_struct}: field count differs"
    );
    for (member, &(rust_name, rust_offset)) in members.iter().zip(rust_offsets) {
        assert_eq!(
            member.name.as_deref(),
            Some(rust_name),
            "{shader_name} {wgsl_struct}: field order differs"
        );
        assert_eq!(
            member.offset as usize, rust_offset,
            "{shader_name} {wgsl_struct}.{rust_name}: offset differs"
        );
    }
}

/// Checks that the vertex buffer attributes declared in Rust (location and format)
/// match the `@location` inputs of the shader's vertex entry point. A mismatch
/// (for example `Uint32` sent where the shader reads a `vec3<f32>`) would only be
/// caught when the pipeline is created, on a GPU.
#[cfg(test)]
pub fn assert_vertex_inputs_match(
    shader_name: &str,
    shader_source: &str,
    entry_point: &str,
    attributes: &[wgpu::VertexAttribute],
) {
    let module = naga::front::wgsl::parse_str(shader_source)
        .unwrap_or_else(|error| panic!("{shader_name} does not parse: {error}"));
    let function = &module
        .entry_points
        .iter()
        .find(|entry| entry.name == entry_point)
        .unwrap_or_else(|| panic!("entry point {entry_point} not found in {shader_name}"))
        .function;

    // every (location, type) input, whether a plain argument or a struct member
    let mut inputs = Vec::new();
    for argument in &function.arguments {
        match (&argument.binding, &module.types[argument.ty].inner) {
            (Some(naga::Binding::Location { location, .. }), _) => {
                inputs.push((*location, argument.ty));
            }
            (None, naga::TypeInner::Struct { members, .. }) => {
                for member in members {
                    if let Some(naga::Binding::Location { location, .. }) = member.binding {
                        inputs.push((location, member.ty));
                    }
                }
            }
            _ => {} // a builtin such as the vertex index
        }
    }
    inputs.sort_by_key(|&(location, _)| location);

    let mut declared: Vec<_> = attributes
        .iter()
        .map(|attribute| (attribute.shader_location, attribute.format))
        .collect();
    declared.sort_by_key(|&(location, _)| location);

    let found: Vec<_> = inputs
        .iter()
        .map(|&(location, ty)| (location, wgsl_vertex_format(&module.types[ty].inner)))
        .collect();
    let expected: Vec<_> = declared
        .iter()
        .map(|&(location, format)| (location, Some(format)))
        .collect();
    assert_eq!(
        found, expected,
        "{shader_name} {entry_point}: shader inputs differ from the Rust vertex attributes"
    );
}

/// The vertex format that feeds a WGSL input type (only the ones we use).
#[cfg(test)]
fn wgsl_vertex_format(inner: &naga::TypeInner) -> Option<wgpu::VertexFormat> {
    use naga::{Scalar, TypeInner, VectorSize};
    match *inner {
        TypeInner::Scalar(Scalar::F32) => Some(wgpu::VertexFormat::Float32),
        TypeInner::Scalar(Scalar::U32) => Some(wgpu::VertexFormat::Uint32),
        TypeInner::Vector {
            size,
            scalar: Scalar::F32,
        } => Some(match size {
            VectorSize::Bi => wgpu::VertexFormat::Float32x2,
            VectorSize::Tri => wgpu::VertexFormat::Float32x3,
            VectorSize::Quad => wgpu::VertexFormat::Float32x4,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use super::*;
    use crate::render::lines::LINE_SHADER;
    use crate::render::text::{ScreenUniform, TEXT_SHADER};

    fn globals_offsets() -> [(&'static str, usize); 5] {
        [
            ("view_proj", offset_of!(GlobalsUniform, view_proj)),
            (
                "direction_to_sun",
                offset_of!(GlobalsUniform, direction_to_sun),
            ),
            ("sun_color", offset_of!(GlobalsUniform, sun_color)),
            ("ambient_sky", offset_of!(GlobalsUniform, ambient_sky)),
            ("ambient_ground", offset_of!(GlobalsUniform, ambient_ground)),
        ]
    }

    #[test]
    fn globals_layout_matches_wgsl() {
        assert_layout_matches(
            "mesh.wgsl",
            MESH_SHADER,
            "Globals",
            size_of::<GlobalsUniform>(),
            &globals_offsets(),
        );
    }

    /// The line pipeline binds the very same globals buffer.
    #[test]
    fn line_globals_layout_matches_wgsl() {
        assert_layout_matches(
            "line.wgsl",
            LINE_SHADER,
            "Globals",
            size_of::<GlobalsUniform>(),
            &globals_offsets(),
        );
    }

    #[test]
    fn object_layout_matches_wgsl() {
        assert_layout_matches(
            "mesh.wgsl",
            MESH_SHADER,
            "Object",
            size_of::<ObjectUniform>(),
            &[
                ("model", offset_of!(ObjectUniform, model)),
                ("normal_matrix", offset_of!(ObjectUniform, normal_matrix)),
                ("color", offset_of!(ObjectUniform, color)),
            ],
        );
    }

    #[test]
    fn text_screen_layout_matches_wgsl() {
        assert_layout_matches(
            "text.wgsl",
            TEXT_SHADER,
            "Screen",
            size_of::<ScreenUniform>(),
            &[
                ("size", offset_of!(ScreenUniform, size)),
                ("unused", offset_of!(ScreenUniform, unused)),
            ],
        );
    }

    #[test]
    fn mesh_vertex_matches_the_shader_inputs() {
        assert_vertex_inputs_match(
            "mesh.wgsl",
            MESH_SHADER,
            "vs_main",
            Vertex::LAYOUT.attributes,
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
