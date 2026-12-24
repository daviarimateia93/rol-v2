//! Uploading a [`TextureData`] to the GPU: the only texture code that uses wgpu.
//!
//! `queue.write_texture` copies bytes from the CPU into one mip level of a texture
//! (the reverse of `render::readback`, which copies an image out). The copy is
//! described in rows: how many bytes one row takes (`bytes_per_row`) and how many
//! rows there are. Both come from the format's blocks, so a GPU-compressed format
//! (4 x 4 texel blocks, milestone 9) uploads with the same code.

use super::texture::{TextureData, TextureFormat};

/// The GPU format a texture is uploaded as. An `...Srgb` format makes the GPU
/// decode each texel to linear when the shader samples it.
pub fn wgpu_format(format: TextureFormat) -> wgpu::TextureFormat {
    match format {
        TextureFormat::Rgba8Srgb => wgpu::TextureFormat::Rgba8UnormSrgb,
        TextureFormat::Rgba8Linear => wgpu::TextureFormat::Rgba8Unorm,
        TextureFormat::R32Float => wgpu::TextureFormat::R32Float,
        TextureFormat::Rg8Snorm => wgpu::TextureFormat::Rg8Snorm,
    }
}

/// A texture on the GPU and the view shaders sample it through.
pub struct GpuTexture {
    // kept alive by the view too; held here so the texture's lifetime is explicit
    _texture: wgpu::Texture,
    pub view: wgpu::TextureView,
}

impl GpuTexture {
    pub fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        label: &str,
        data: &TextureData,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: data.width,
                height: data.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: data.levels.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu_format(data.format),
            // sampled by shaders, written by `write_texture`
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        for (level, bytes) in data.levels.iter().enumerate() {
            let (width, height) = data.level_size(level);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(data.format.bytes_per_row(width)),
                    rows_per_image: Some(data.format.rows(height)),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            _texture: texture,
            view,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Our format's block arithmetic agrees with wgpu's own description of the
    /// GPU format it maps to.
    #[test]
    fn formats_match_wgpu_blocks() {
        for format in [
            TextureFormat::Rgba8Srgb,
            TextureFormat::Rgba8Linear,
            TextureFormat::R32Float,
            TextureFormat::Rg8Snorm,
        ] {
            let gpu = wgpu_format(format);
            assert_eq!(
                gpu.block_dimensions(),
                (format.block_size(), format.block_size())
            );
            assert_eq!(gpu.block_copy_size(None), Some(format.bytes_per_block()));
            assert_eq!(gpu.has_srgb_suffix(), format.is_srgb());
        }
    }
}
