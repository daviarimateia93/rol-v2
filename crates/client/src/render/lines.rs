//! Draws line segments: every 2 vertices form one independent segment (the
//! *line-list* topology, instead of every 3 forming a triangle). All the lines of
//! a frame go in one draw call. They are depth-tested, so lines behind objects
//! are hidden. Who decides which lines to draw is not the renderer's business: the
//! debug tools collect them (`debug::DebugLines`).

use bytemuck::{Pod, Zeroable};
use glam::Vec3;

use super::renderer::{DEPTH_FORMAT, SAMPLE_COUNT};
use super::stream_buffer::StreamBuffer;

pub const LINE_SHADER: &str = concat!(
    include_str!("../../shaders/common.wgsl"),
    include_str!("../../shaders/line.wgsl")
);

/// Vertices reserved up front: enough for the debug scene without growing.
pub const INITIAL_VERTICES: usize = 4096;

/// One end of a line segment, in world space. Colors are linear RGB.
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

/// The line pipeline and its per-frame vertex buffer.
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
                "line vertices",
                wgpu::BufferUsages::VERTEX,
                (INITIAL_VERTICES * size_of::<LineVertex>()) as u64,
            ),
            relative: Vec::with_capacity(INITIAL_VERTICES),
            vertex_count: 0,
        }
    }

    /// Uploads the frame's lines, made relative to the render `origin` (the same rule as
    /// meshes: the GPU never sees world-sized numbers).
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        lines: &[LineVertex],
        origin: Vec3,
    ) {
        profiling::scope!("upload lines");
        self.relative.clear();
        self.relative.extend(lines.iter().map(|vertex| LineVertex {
            position: (Vec3::from(vertex.position) - origin).to_array(),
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
        crate::render::renderer::assert_vertex_inputs_match(
            "line.wgsl",
            LINE_SHADER,
            "vs_main",
            LineVertex::LAYOUT.attributes,
        );
    }
}
