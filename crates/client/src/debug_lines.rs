//! Immediate-mode debug drawing: during a frame, any code calls `line`, `aabb`,
//! `axes` or `sphere` on a [`DebugLines`] collector; at the end of the frame all of
//! it is drawn in **one draw call**, then the collector is cleared for the next
//! frame. Nothing is kept between frames ("immediate mode"): to keep a shape on
//! screen, draw it again every frame. This makes debug drawing trivial to use from
//! anywhere, at the cost of rebuilding the list each frame (cheap for debug use).
//!
//! The GPU draws them with the *line-list* topology: every 2 vertices form one
//! independent line segment (instead of every 3 forming a triangle). Lines are
//! depth-tested, so lines behind objects are hidden.

use std::f32::consts::TAU;

use bytemuck::{Pod, Zeroable};
use glam::Vec3;

use crate::renderer::{DEPTH_FORMAT, SAMPLE_COUNT};
use crate::stream_buffer::StreamBuffer;

pub const LINE_SHADER: &str = include_str!("../shaders/line.wgsl");

/// Segments per circle of a wireframe sphere.
pub const SPHERE_SEGMENTS: usize = 32;
/// Vertices reserved up front: enough for the debug scene without growing.
const INITIAL_VERTICES: usize = 4096;

pub const AXIS_X_COLOR: Vec3 = Vec3::new(1.0, 0.0, 0.0);
pub const AXIS_Y_COLOR: Vec3 = Vec3::new(0.0, 1.0, 0.0);
pub const AXIS_Z_COLOR: Vec3 = Vec3::new(0.0, 0.0, 1.0);

/// One end of a line segment. Colors are linear RGB.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct LineVertex {
    pub position: [f32; 3],
    pub color: [f32; 3],
}

impl LineVertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 2] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];

    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<LineVertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &Self::ATTRIBUTES,
    };
}

/// Collects the debug lines of one frame, in world space.
pub struct DebugLines {
    vertices: Vec<LineVertex>,
}

impl Default for DebugLines {
    fn default() -> Self {
        Self {
            vertices: Vec::with_capacity(INITIAL_VERTICES),
        }
    }
}

impl DebugLines {
    pub fn line(&mut self, from: Vec3, to: Vec3, color: Vec3) {
        let color = color.to_array();
        self.vertices.push(LineVertex {
            position: from.to_array(),
            color,
        });
        self.vertices.push(LineVertex {
            position: to.to_array(),
            color,
        });
    }

    /// The 12 edges of an axis-aligned box.
    pub fn aabb(&mut self, min: Vec3, max: Vec3, color: Vec3) {
        let corner = |i: usize| {
            Vec3::new(
                if i & 1 == 0 { min.x } else { max.x },
                if i & 2 == 0 { min.y } else { max.y },
                if i & 4 == 0 { min.z } else { max.z },
            )
        };
        // corners whose index differs in exactly one bit share an edge
        for i in 0..8 {
            for bit in [1, 2, 4] {
                if i & bit == 0 {
                    self.line(corner(i), corner(i | bit), color);
                }
            }
        }
    }

    /// X, Y and Z from `origin`, in red, green and blue.
    pub fn axes(&mut self, origin: Vec3, length: f32) {
        self.line(origin, origin + Vec3::X * length, AXIS_X_COLOR);
        self.line(origin, origin + Vec3::Y * length, AXIS_Y_COLOR);
        self.line(origin, origin + Vec3::Z * length, AXIS_Z_COLOR);
    }

    /// A wireframe sphere: three circles, one around each axis.
    pub fn sphere(&mut self, center: Vec3, radius: f32, color: Vec3) {
        let circles: [fn(f32, f32) -> Vec3; 3] = [
            |cos, sin| Vec3::new(cos, sin, 0.0),
            |cos, sin| Vec3::new(0.0, cos, sin),
            |cos, sin| Vec3::new(sin, 0.0, cos),
        ];
        for circle in circles {
            let point = |segment: usize| {
                let (sin, cos) = (segment as f32 * TAU / SPHERE_SEGMENTS as f32).sin_cos();
                center + circle(cos, sin) * radius
            };
            for segment in 0..SPHERE_SEGMENTS {
                self.line(point(segment), point(segment + 1), color);
            }
        }
    }

    /// Forgets this frame's lines but keeps the memory for the next frame.
    pub fn clear(&mut self) {
        self.vertices.clear();
    }

    pub fn vertices(&self) -> &[LineVertex] {
        &self.vertices
    }
}

/// Draws a [`DebugLines`] collector on the GPU.
pub struct LineRenderer {
    pipeline: wgpu::RenderPipeline,
    vertex_buffer: StreamBuffer,
    /// The frame's vertices made camera-relative; reused between frames.
    relative: Vec<LineVertex>,
    vertex_count: u32,
}

impl LineRenderer {
    pub fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        globals_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("line shader"),
            source: wgpu::ShaderSource::Wgsl(LINE_SHADER.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("line pipeline layout"),
            bind_group_layouts: &[Some(globals_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("line pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(LineVertex::LAYOUT)],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(color_format.into())],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                ..Default::default()
            },
            // depth-tested but not written: lines hide behind objects, and do not
            // hide each other or anything drawn after them. The shader pulls them a
            // tiny bit towards the camera so a line lying on a surface still shows.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLE_COUNT,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });

        Self {
            pipeline,
            vertex_buffer: StreamBuffer::new(
                device,
                "debug line vertices",
                wgpu::BufferUsages::VERTEX,
                (INITIAL_VERTICES * size_of::<LineVertex>()) as u64,
            ),
            relative: Vec::with_capacity(INITIAL_VERTICES),
            vertex_count: 0,
        }
    }

    /// Uploads the frame's lines, made relative to the camera at `eye` (the same
    /// camera-relative rule as meshes: the GPU never sees world-sized numbers).
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        lines: &DebugLines,
        eye: Vec3,
    ) {
        profiling::scope!("upload debug lines");
        self.relative.clear();
        self.relative
            .extend(lines.vertices().iter().map(|vertex| LineVertex {
                position: (Vec3::from(vertex.position) - eye).to_array(),
                color: vertex.color,
            }));
        self.vertex_buffer
            .write(device, queue, bytemuck::cast_slice(&self.relative));
        self.vertex_count = self.relative.len() as u32;
    }

    /// Records the draw; expects the globals bind group at group 0. Returns the
    /// number of draw calls made.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) -> u32 {
        if self.vertex_count == 0 {
            return 0;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.vertex_buffer.buffer().slice(..));
        pass.draw(0..self.vertex_count, 0..1);
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_vertex_is_tightly_packed() {
        assert_eq!(size_of::<LineVertex>(), 24);
        assert_eq!(LineVertex::LAYOUT.array_stride, 24);
        assert_eq!(LineVertex::ATTRIBUTES[1].offset, 12);
    }

    #[test]
    fn line_vertex_matches_the_shader_inputs() {
        crate::renderer::assert_vertex_inputs_match(
            "line.wgsl",
            LINE_SHADER,
            "vs_main",
            LineVertex::LAYOUT.attributes,
        );
    }

    #[test]
    fn aabb_produces_12_edges() {
        let mut lines = DebugLines::default();
        let (min, max) = (Vec3::new(-1.0, 0.0, 2.0), Vec3::new(3.0, 1.0, 5.0));
        lines.aabb(min, max, Vec3::ONE);
        let vertices = lines.vertices();
        assert_eq!(vertices.len(), 24);
        for edge in vertices.chunks(2) {
            let delta = Vec3::from(edge[1].position) - Vec3::from(edge[0].position);
            // every edge runs along exactly one axis, the full length of the box
            let moved = delta.to_array().iter().filter(|&&d| d != 0.0).count();
            assert_eq!(moved, 1, "edge {edge:?} is not axis-aligned");
            assert!(
                delta == Vec3::X * 4.0 || delta == Vec3::Y || delta == Vec3::Z * 3.0,
                "edge {edge:?}"
            );
        }
        // every corner is used by 3 edges
        for vertex in vertices {
            let shared = vertices
                .iter()
                .filter(|other| other.position == vertex.position);
            assert_eq!(shared.count(), 3);
        }
    }

    #[test]
    fn axes_produce_3_lines_in_red_green_and_blue() {
        let mut lines = DebugLines::default();
        lines.axes(Vec3::ZERO, 2.0);
        let vertices = lines.vertices();
        assert_eq!(vertices.len(), 6);
        let expected = [
            (Vec3::X, AXIS_X_COLOR),
            (Vec3::Y, AXIS_Y_COLOR),
            (Vec3::Z, AXIS_Z_COLOR),
        ];
        for (edge, (direction, color)) in vertices.chunks(2).zip(expected) {
            assert_eq!(Vec3::from(edge[0].position), Vec3::ZERO);
            assert_eq!(Vec3::from(edge[1].position), direction * 2.0);
            assert_eq!(edge[0].color, color.to_array());
            assert_eq!(edge[1].color, color.to_array());
        }
    }

    #[test]
    fn sphere_points_lie_on_the_sphere() {
        let mut lines = DebugLines::default();
        let center = Vec3::new(1.0, 2.0, 3.0);
        lines.sphere(center, 0.5, Vec3::ONE);
        assert_eq!(lines.vertices().len(), 3 * SPHERE_SEGMENTS * 2);
        for vertex in lines.vertices() {
            let distance = Vec3::from(vertex.position).distance(center);
            assert!((distance - 0.5).abs() < 1e-5);
        }
    }

    #[test]
    fn clearing_keeps_the_capacity() {
        let mut lines = DebugLines::default();
        for _ in 0..1000 {
            lines.aabb(Vec3::ZERO, Vec3::ONE, Vec3::ONE);
        }
        let capacity = lines.vertices.capacity();
        let buffer = lines.vertices.as_ptr();
        lines.clear();
        assert!(lines.vertices().is_empty());
        assert_eq!(lines.vertices.capacity(), capacity);

        // the next frame reuses the same memory: no reallocation
        lines.aabb(Vec3::ZERO, Vec3::ONE, Vec3::ONE);
        assert_eq!(lines.vertices.as_ptr(), buffer);
    }
}
