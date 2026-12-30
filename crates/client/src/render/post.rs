//! Linear scene resolve, highlight filtering and display composition.

use bytemuck::{Pod, Zeroable};

pub(super) const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const SHADER: &str = include_str!("../../shaders/post.wgsl");

/// Per-frame display settings. Exposure is a multiplier of linear scene light.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct PostSettings {
    pub exposure: f32,
    pub threshold: f32,
    pub knee: f32,
    pub bloom_strength: f32,
}

impl Default for PostSettings {
    fn default() -> Self {
        Self {
            exposure: 1.0,
            threshold: 1.25,
            knee: 0.25,
            bloom_strength: 0.15,
        }
    }
}

pub(super) fn check_format(features: wgpu::TextureFormatFeatures) -> Result<(), String> {
    use wgpu::{TextureFormatFeatureFlags as Flags, TextureUsages as Usage};

    let usages = Usage::RENDER_ATTACHMENT | Usage::TEXTURE_BINDING;
    let flags =
        Flags::FILTERABLE | Flags::BLENDABLE | Flags::MULTISAMPLE_X4 | Flags::MULTISAMPLE_RESOLVE;
    if features.allowed_usages.contains(usages) && features.flags.contains(flags) {
        Ok(())
    } else {
        Err(format!(
            "Rgba16Float HDR requires renderable, filterable, blendable color with 4x MSAA resolve \
             (missing usages {:?}, flags {:?})",
            usages - features.allowed_usages,
            flags - features.flags,
        ))
    }
}

struct BloomTargets {
    half: wgpu::TextureView,
    quarter: wgpu::TextureView,
    extract: wgpu::BindGroup,
    downsample: wgpu::BindGroup,
    compose: wgpu::BindGroup,
    bytes: u64,
}

struct PostTargets {
    resolved: wgpu::TextureView,
    bloom: BloomTargets,
}

pub(super) struct PostProcessor {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform: wgpu::Buffer,
    highlights: wgpu::RenderPipeline,
    downsample: wgpu::RenderPipeline,
    compose: wgpu::RenderPipeline,
    targets: PostTargets,
    bloom_enabled: bool,
}

impl PostProcessor {
    pub fn new(
        device: &wgpu::Device,
        output: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let binding = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let texture = |index| {
            binding(
                index,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            )
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("HDR inputs"),
            entries: &[
                texture(0),
                texture(1),
                texture(2),
                binding(
                    3,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                binding(
                    4,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(size_of::<PostSettings>() as u64),
                    },
                ),
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bloom sampler"),
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("post-processing settings"),
            size: size_of::<PostSettings>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post-processing"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("HDR pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |label, entry, format| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_fullscreen"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let targets = PostTargets::new(device, &layout, &sampler, &uniform, width, height);
        Self {
            layout,
            sampler,
            uniform,
            highlights: pipeline("bloom highlights", "fs_highlights", HDR_FORMAT),
            downsample: pipeline("bloom downsample", "fs_downsample", HDR_FORMAT),
            compose: pipeline("display composition", "fs_compose", output),
            targets,
            bloom_enabled: false,
        }
    }

    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        self.targets = PostTargets::new(
            device,
            &self.layout,
            &self.sampler,
            &self.uniform,
            width,
            height,
        );
    }

    pub fn prepare(&mut self, queue: &wgpu::Queue, settings: PostSettings) {
        self.bloom_enabled = settings.bloom_strength > 0.0;
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&settings));
    }

    pub fn resolved(&self) -> &wgpu::TextureView {
        &self.targets.resolved
    }

    pub fn bloom_enabled(&self) -> bool {
        self.bloom_enabled
    }

    pub fn bloom_bytes(&self) -> u64 {
        self.targets.bloom.bytes
    }

    pub fn draw_bloom(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        timer: Option<&super::gpu_timer::GpuTimer>,
    ) {
        let targets = &self.targets.bloom;
        for (label, target, pipeline, group, first) in [
            (
                "bloom highlights",
                &targets.half,
                &self.highlights,
                &targets.extract,
                true,
            ),
            (
                "bloom downsample",
                &targets.quarter,
                &self.downsample,
                &targets.downsample,
                false,
            ),
        ] {
            let timing = timer.and_then(|timer| timer.bloom_timestamps(first));
            let mut pass = color_pass(encoder, target, label, timing);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    pub fn compose(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.compose);
        pass.set_bind_group(0, &self.targets.bloom.compose, &[]);
        pass.draw(0..3, 0..1);
    }
}

impl PostTargets {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        uniform: &wgpu::Buffer,
        width: u32,
        height: u32,
    ) -> Self {
        let texture = |label, width, height| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: HDR_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let width = width.max(1);
        let height = height.max(1);
        let resolved = texture("resolved HDR color", width, height);
        let half = texture("half-size bloom", width.div_ceil(2), height.div_ceil(2));
        let quarter = texture("quarter-size bloom", width.div_ceil(4), height.div_ceil(4));
        let group = |label, source, near, wide| {
            let texture = |binding, view| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout,
                entries: &[
                    texture(0, source),
                    texture(1, near),
                    texture(2, wide),
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: uniform.as_entire_binding(),
                    },
                ],
            })
        };
        let bloom = BloomTargets {
            extract: group("highlight inputs", &resolved, &resolved, &resolved),
            downsample: group("downsample inputs", &half, &half, &half),
            compose: group("display inputs", &resolved, &half, &quarter),
            half,
            quarter,
            bytes: 8
                * (u64::from(width.div_ceil(2)) * u64::from(height.div_ceil(2))
                    + u64::from(width.div_ceil(4)) * u64::from(height.div_ceil(4))),
        };
        Self { resolved, bloom }
    }
}

pub(super) fn color_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    label: &str,
    timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

/// CPU reference for the neutral display curve at fixed exposure.
#[cfg(test)]
pub fn tone_map(color: glam::Vec3, exposure: f32) -> glam::Vec3 {
    let positive = (color * exposure).max(glam::Vec3::ZERO);
    let peak = positive.max_element();
    let excess = (peak - 0.75).max(0.0);
    let mapped = peak.min(0.75) + 0.25 * excess / (0.25 + excess);
    positive * (mapped / peak.max(1e-6))
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use super::super::renderer::assert_layout_matches;
    use super::*;

    #[test]
    fn post_settings_match_the_shader_layout() {
        assert_layout_matches(
            "post.wgsl",
            SHADER,
            "PostUniform",
            size_of::<PostSettings>(),
            &[
                ("exposure", offset_of!(PostSettings, exposure)),
                ("threshold", offset_of!(PostSettings, threshold)),
                ("knee", offset_of!(PostSettings, knee)),
                ("bloom_strength", offset_of!(PostSettings, bloom_strength)),
            ],
        );
    }

    #[test]
    fn hdr_requires_a_filterable_and_resolvable_color_target() {
        let supported = HDR_FORMAT.guaranteed_format_features(wgpu::Features::empty());
        assert_eq!(check_format(supported), Ok(()));
        let mut unsupported = supported;
        unsupported
            .flags
            .remove(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE);
        let error = check_format(unsupported).expect_err("no HDR resolve");
        assert!(error.contains("Rgba16Float"));
        assert!(error.contains("MULTISAMPLE_RESOLVE"));
    }
}
