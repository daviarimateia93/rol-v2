//! The shadow maps on the GPU (milestone 12): a depth texture array of one layer per cascade,
//! drawn every frame by one **depth-only pass** per cascade before the main pass, and read by
//! the main pass through a **comparison sampler**. The math is `super::shadow`.
//!
//! - **Depth-only**: a shadow pass has no color target; its pipelines write depth alone, the
//!   opaque casters with no fragment stage at all (the GPU only rasterizes), the masked ones
//!   (leaves) with a fragment stage that only `discard`s where the alpha is below the cutoff.
//! - **Stored, not transient**: the main pass's targets live only during that pass (on a
//!   tile-based GPU they never leave the chip); the shadow maps are written by one pass and
//!   read by the next, so they are kept in memory (`StoreOp::Store`).
//! - **Single-sampled**: no MSAA in the shadow passes, so a sample mask (the main pass's way of
//!   cutting leaves) has no meaning there: a plain `discard`.
//! - **A group 0 of their own**: a shadow pass binds the frame's globals with the cascade's
//!   matrix, never the shadow maps. A texture cannot be a pass's attachment and be sampled in
//!   the same pass (wgpu tracks every resource's use per pass and refuses the conflict).
//! - **Depth bias** is pipeline state in wgpu 31 (no `set_depth_bias` on a pass): one set of
//!   values for every cascade (D4), so one pipeline per kind of caster, rebuilt when the
//!   values change.

use super::renderer::{GlobalsUniform, uniform_buffer, uniform_entry};
use super::shadow::{DepthBias, MAX_CASCADES, ShadowSettings, ShadowUniform};

/// The shadow maps' format: 32-bit float depth (D2), as the main pass's.
pub const SHADOW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// What a shadow map is cleared to: the far end of every cascade's box (depth grows away from
/// the sun), so where nothing casts, everything is lit.
pub const SHADOW_CLEAR: f32 = 1.0;
/// A caster is kept where its depth is not behind the one already written (nearer the sun is
/// smaller), and a receiver is lit where its depth is not behind the map's.
pub const SHADOW_COMPARE: wgpu::CompareFunction = wgpu::CompareFunction::LessEqual;

/// The shadow maps: one texture array, its view for sampling, and one view per layer for the
/// passes to draw into.
pub struct ShadowMaps {
    // kept alive by the views; held so its lifetime is explicit
    _texture: wgpu::Texture,
    /// Every layer, as the main pass samples them (`texture_depth_2d_array`).
    pub view: wgpu::TextureView,
    /// One layer each, as a shadow pass's depth attachment.
    pub layers: Vec<wgpu::TextureView>,
    pub cascades: u32,
    pub resolution: u32,
}

impl ShadowMaps {
    pub fn new(device: &wgpu::Device, cascades: u32, resolution: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow maps"),
            size: wgpu::Extent3d {
                width: resolution,
                height: resolution,
                depth_or_array_layers: cascades,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SHADOW_FORMAT,
            // drawn by the shadow passes, then sampled by the main pass
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2Array),
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("shadow maps"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let layers = (0..cascades)
            .map(|layer| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    label: Some(&format!("shadow map {layer}")),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        Self {
            _texture: texture,
            view,
            layers,
            cascades,
            resolution,
        }
    }

    /// Their bytes on the GPU: 4 per texel, every layer.
    pub fn bytes(&self) -> u64 {
        u64::from(self.cascades) * u64::from(self.resolution).pow(2) * 4
    }
}

/// A shadow pass's group 0: the frame's globals with the cascade's matrix, and the texture
/// sampler (the masked casters read their alpha with it).
pub struct CascadeGlobals {
    pub buffer: wgpu::Buffer,
    pub bind_group: wgpu::BindGroup,
}

/// Group 0 of the shadow passes' pipelines: the globals (binding 0) and the texture sampler
/// (binding 1), without the shadow maps.
pub fn pass_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("shadow pass globals layout"),
        entries: &[
            uniform_entry::<GlobalsUniform>(0),
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

/// One group 0 per cascade, made once.
pub fn cascade_globals(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
) -> Vec<CascadeGlobals> {
    (0..MAX_CASCADES)
        .map(|cascade| {
            let label = format!("shadow pass globals {cascade}");
            let buffer = uniform_buffer::<GlobalsUniform>(device, &label);
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(&label),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            });
            CascadeGlobals { buffer, bind_group }
        })
        .collect()
}

/// The main pass's entries for the shadows in its group 0: the lookup's uniform (binding 2),
/// the shadow maps (3) and the comparison sampler (4).
pub fn main_layout_entries() -> [wgpu::BindGroupLayoutEntry; 3] {
    [
        wgpu::BindGroupLayoutEntry {
            visibility: wgpu::ShaderStages::FRAGMENT,
            ..uniform_entry::<ShadowUniform>(2)
        },
        wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                // depth, read only through a comparison
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 4,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
            count: None,
        },
    ]
}

/// The comparison sampler: compares a depth with the 2 x 2 texels around the point and blends
/// the four answers by how near the point is to each (hardware 2 x 2 PCF, WebGPU core).
/// Clamped to the edge: the lookup reads a cascade only inside its box, less a margin.
pub fn comparison_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("shadow comparison sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        compare: Some(SHADOW_COMPARE),
        ..Default::default()
    })
}

/// What the shadow passes' pipelines are built for: the bias, and whether the adapter can clamp
/// it. Pipelines are rebuilt when it changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowCasterState {
    pub bias: DepthBias,
    pub clamp_supported: bool,
}

impl ShadowCasterState {
    pub fn of(settings: &ShadowSettings, clamp_supported: bool) -> Self {
        Self {
            bias: settings.depth_bias,
            clamp_supported,
        }
    }

    /// The depth state of every caster's pipeline: tested and written, the bias applied (its
    /// clamp only where supported: wgpu refuses a non-zero clamp otherwise).
    pub fn depth_stencil(&self) -> wgpu::DepthStencilState {
        wgpu::DepthStencilState {
            format: SHADOW_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(SHADOW_COMPARE),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState {
                constant: self.bias.constant,
                slope_scale: self.bias.slope_scale,
                clamp: if self.clamp_supported {
                    self.bias.clamp
                } else {
                    0.0
                },
            },
        }
    }
}

/// The shadow passes' labels (no string built every frame).
const PASS_LABELS: [&str; MAX_CASCADES] = [
    "shadow pass 0",
    "shadow pass 1",
    "shadow pass 2",
    "shadow pass 3",
];

/// Starts the shadow pass drawing into `layer`, cleared.
pub fn begin_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    layer: &wgpu::TextureView,
    cascade: usize,
    timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(PASS_LABELS[cascade.min(MAX_CASCADES - 1)]),
        color_attachments: &[],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: layer,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(SHADOW_CLEAR),
                // the main pass reads it
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}
