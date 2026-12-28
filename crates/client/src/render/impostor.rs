//! Impostors on the GPU (milestone 11, scope item 5, D5 (a) with (ii), D7 (1)): a prop kind's
//! baked pictures (`rol_cooked::impostor`), drawn as **one quad per copy** facing the camera.
//!
//! An impostor is registered once with its kind: its two atlases (color with coverage, and
//! normals in the prop's own space) and its layout, in one bind group ([`ImpostorData`],
//! `impostor_bind_group`). Its copies are **far records** (`super::far_props`, the same 32
//! bytes the far props use: where the copy is, and the cross-fade's amount written by the CPU
//! or a sentinel for "computed on the GPU"), drawn by `vs_impostor` and `fs_impostor` in
//! mesh.wgsl from the frame's instances, one instanced draw per kind ([`ImpostorDraw`]).
//!
//! **Choosing the frames once per copy** (expert review): the vertex shader turns the view
//! direction into the prop's own space (its yaw undone), finds the three nearest frames and
//! their weights, and hands them to the fragment shader as flat values, the same for every
//! pixel of the copy. Choosing them per pixel would switch frames inside the quad, breaking
//! the texture coordinates' screen derivatives there, and the GPU would pick the wrong mip level
//! along the seams. Each vertex also gets its texture coordinates in each of the three frames:
//! the quad's corner projected onto the frame's own axes, so the three pictures line up.
//!
//! The atlases are sampled with a clamp-to-edge sampler (repeat addressing would wrap the edge
//! frames onto the far side), down to the impostor's mip limit only (the texture views hold
//! the levels from 0 to it): past it, a frame would mix with its neighbors in a BC7 block.

use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3, Vec4};

use super::texture::TextureData;

/// A kind's impostor as plain data, ready to register: its atlases (every level, cooked) and
/// their layout, and the bounding sphere its frames span (object space).
#[derive(Debug, Clone, PartialEq)]
pub struct ImpostorData {
    pub color: TextureData,
    pub normal: TextureData,
    /// Frames per side of the atlases.
    pub frames: u32,
    /// Texels per side of a frame, its margin included.
    pub frame_size: u32,
    pub margin: u32,
    /// The deepest mip level sampled.
    pub mip_limit: u32,
    pub center: Vec3,
    pub radius: f32,
}

impl ImpostorData {
    /// The GPU bytes of its atlases, every level (the levels past the mip limit are uploaded
    /// too, never sampled).
    pub fn gpu_bytes(&self) -> u64 {
        self.color.bytes() + self.normal.bytes()
    }

    /// The levels its texture views hold: 0 to the mip limit.
    pub fn sampled_levels(&self) -> u32 {
        (self.mip_limit + 1).min(self.color.levels.len() as u32)
    }
}

/// An impostor registered with the renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImpostorId(pub(super) u32);

impl ImpostorId {
    pub fn index(self) -> usize {
        self.0 as usize
    }

    #[cfg(test)]
    pub fn from_index(index: u32) -> Self {
        Self(index)
    }
}

/// What every copy of an impostor shares (Rust twin of `Impostor` in mesh.wgsl).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct ImpostorUniform {
    /// The sphere the frames span, object space: center (xyz), radius (w).
    pub sphere: [f32; 4],
    /// Frames per side, texels per frame, the margin, texels per side of the atlas.
    pub grid: [f32; 4],
}

impl ImpostorUniform {
    pub fn new(impostor: &ImpostorData) -> Self {
        Self {
            sphere: impostor.center.extend(impostor.radius).to_array(),
            grid: [
                impostor.frames as f32,
                impostor.frame_size as f32,
                impostor.margin as f32,
                (impostor.frames * impostor.frame_size) as f32,
            ],
        }
    }
}

/// One instanced draw of an impostor: its copies are `instances` of the frame's far
/// instances; the kind's bounding sphere (for the distance), where the far fade begins and ends
/// (for the copies whose fade the GPU computes), and the debug tint.
#[derive(Debug, Clone, PartialEq)]
pub struct ImpostorDraw {
    pub impostor: ImpostorId,
    pub instances: Range<u32>,
    pub sphere: Vec4,
    pub fade: Vec2,
    pub tint: Vec4,
}

/// An impostor on the GPU: its bind group (the atlases' views, limited to the mip limit, the
/// sampler and its uniform), kept alive with what it binds.
pub(super) struct GpuImpostor {
    _color: wgpu::Texture,
    _normal: wgpu::Texture,
    _uniform: wgpu::Buffer,
    pub bind_group: wgpu::BindGroup,
}

/// The layout of an impostor's bind group, group 1 of the impostor pipeline: the color and
/// normal atlases, their sampler and the uniform, at bindings 4 to 7 (the mesh material's 0
/// and 1 live in the same shader file).
pub(super) fn impostor_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let texture = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("impostor layout"),
        entries: &[
            texture(4),
            texture(5),
            wgpu::BindGroupLayoutEntry {
                binding: 6,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 7,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(size_of::<ImpostorUniform>() as u64),
                },
                count: None,
            },
        ],
    })
}

/// The atlases' sampler: trilinear, clamped to the edge.
pub(super) fn impostor_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("impostor sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..Default::default()
    })
}

impl GpuImpostor {
    pub fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        label: &str,
        impostor: &ImpostorData,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
    ) -> Self {
        use wgpu::util::DeviceExt;
        let levels = impostor.sampled_levels();
        let (color, color_view) =
            super::gpu_texture::upload_texture(device, queue, label, &impostor.color, levels);
        let (normal, normal_view) =
            super::gpu_texture::upload_texture(device, queue, label, &impostor.normal, levels);
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::bytes_of(&ImpostorUniform::new(impostor)),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&normal_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: uniform.as_entire_binding(),
                },
            ],
        });
        Self {
            _color: color,
            _normal: normal,
            _uniform: uniform,
            bind_group,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use super::*;
    use crate::render::renderer::{MESH_SHADER, assert_layout_matches};

    /// `[check: shader and layout tests]`: the impostor's uniform matches its WGSL twin.
    #[test]
    fn the_impostor_uniform_matches_the_shader() {
        assert_layout_matches(
            "mesh.wgsl",
            MESH_SHADER,
            "Impostor",
            size_of::<ImpostorUniform>(),
            &[
                ("sphere", offset_of!(ImpostorUniform, sphere)),
                ("grid", offset_of!(ImpostorUniform, grid)),
            ],
        );
    }
}
