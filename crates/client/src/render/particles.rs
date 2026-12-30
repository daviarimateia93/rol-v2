//! One analytic, additive particle batch. Only emitter records change on the CPU.

use bytemuck::{Pod, Zeroable};
use glam::Vec3;

use super::post::HDR_FORMAT;
use super::renderer::{DEPTH_FORMAT, SAMPLE_COUNT};

pub const MAX_EMITTERS: usize = 64;
pub const MAX_PARTICLES: u32 = 4_096;
pub const MAX_SPRITE_PIXELS: f32 = 96.0;

const SHADER: &str = concat!(
    include_str!("../../shaders/common.wgsl"),
    include_str!("../../shaders/particles.wgsl")
);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EmitterInstance {
    pub position: Vec3,
    pub age: f32,
    pub color: Vec3,
    pub intensity: f32,
    pub lifetime: f32,
    pub diameter: f32,
    pub speed: f32,
    pub gravity: f32,
    pub seed: u32,
    pub count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ParticleEmitter {
    position_age: [f32; 4],
    color_intensity: [f32; 4],
    lifetime_diameter_speed_gravity: [f32; 4],
    span: [u32; 4],
}

pub(super) struct ParticleRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    buffer: wgpu::Buffer,
    emitters: Vec<ParticleEmitter>,
    count: u32,
}

impl ParticleRenderer {
    pub fn new(device: &wgpu::Device, globals: &wgpu::BindGroupLayout) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("particle emitters"),
            size: (MAX_EMITTERS * size_of::<ParticleEmitter>()) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("particle emitters"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(
                        (MAX_EMITTERS * size_of::<ParticleEmitter>()) as u64,
                    ),
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("particle emitters"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("particles"),
            bind_group_layouts: &[Some(globals), Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("particles"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("additive sparks"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_particle"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_particle"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::One,
                            dst_factor: wgpu::BlendFactor::One,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent::REPLACE,
                    }),
                    write_mask: wgpu::ColorWrites::RED
                        | wgpu::ColorWrites::GREEN
                        | wgpu::ColorWrites::BLUE,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Greater),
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
            bind_group,
            buffer,
            emitters: Vec::with_capacity(MAX_EMITTERS),
            count: 0,
        }
    }

    pub fn prepare(&mut self, queue: &wgpu::Queue, origin: Vec3, inputs: &[EmitterInstance]) {
        self.emitters.clear();
        self.count = 0;
        assert!(
            inputs.len() <= MAX_EMITTERS,
            "frame exceeded the emitter budget"
        );
        for input in inputs {
            let first = self.count;
            self.count += input.count;
            self.emitters.push(ParticleEmitter {
                position_age: (input.position - origin).extend(input.age).to_array(),
                color_intensity: input.color.extend(input.intensity).to_array(),
                lifetime_diameter_speed_gravity: [
                    input.lifetime,
                    input.diameter,
                    input.speed,
                    input.gravity,
                ],
                span: [input.seed, first, self.count, 0],
            });
        }
        assert!(
            self.count <= MAX_PARTICLES,
            "frame exceeded the particle budget"
        );
        if !self.emitters.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&self.emitters));
        }
    }

    pub fn bytes(&self) -> u64 {
        self.buffer.size()
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, globals: &wgpu::BindGroup) -> u32 {
        if self.count > 0 {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, globals, &[]);
            pass.set_bind_group(1, &self.bind_group, &[]);
            pass.draw(0..6, 0..self.count);
        }
        self.count
    }
}

#[cfg(test)]
#[test]
fn particle_emitter_layout_matches_wgsl() {
    use std::mem::offset_of;
    super::renderer::assert_layout_matches(
        "particles.wgsl",
        SHADER,
        "ParticleEmitter",
        size_of::<ParticleEmitter>(),
        &[
            ("position_age", offset_of!(ParticleEmitter, position_age)),
            (
                "color_intensity",
                offset_of!(ParticleEmitter, color_intensity),
            ),
            (
                "lifetime_diameter_speed_gravity",
                offset_of!(ParticleEmitter, lifetime_diameter_speed_gravity),
            ),
            ("span", offset_of!(ParticleEmitter, span)),
        ],
    );
}
