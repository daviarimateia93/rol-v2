//! Uploading a [`TextureData`] to the GPU: the only texture code that uses wgpu.
//!
//! `queue.write_texture` copies bytes from the CPU into one mip level of a texture
//! (the reverse of `render::readback`, which copies an image out). The copy is
//! described in rows: how many bytes one row takes (`bytes_per_row`) and how many
//! rows there are, both counted in the format's blocks, and its **extent**, which for a
//! block-compressed format (BC7, milestone 10) is the level's **physical** size: rounded up
//! to whole 4 x 4 blocks. A 2 x 2 level of BC7 is one block, and wgpu 31 refuses a copy of
//! it named 2 x 2 (`UnalignedCopyWidth`): [`level_copy`] gives both sites that upload
//! textures (here and the terrain's layer array) the same answer.

use super::texture::{TextureData, TextureFormat};

/// The GPU format a texture is uploaded as. An `...Srgb` format makes the GPU
/// decode each texel to linear when the shader samples it.
pub fn wgpu_format(format: TextureFormat) -> wgpu::TextureFormat {
    match format {
        TextureFormat::Rgba8Srgb => wgpu::TextureFormat::Rgba8UnormSrgb,
        TextureFormat::Rgba8Linear => wgpu::TextureFormat::Rgba8Unorm,
        TextureFormat::R32Float => wgpu::TextureFormat::R32Float,
        TextureFormat::Rg8Snorm => wgpu::TextureFormat::Rg8Snorm,
        TextureFormat::Bc7Srgb => wgpu::TextureFormat::Bc7RgbaUnormSrgb,
        TextureFormat::Bc7Linear => wgpu::TextureFormat::Bc7RgbaUnorm,
    }
}

/// How one mip level of `width` x `height` texels is copied: the buffer's layout (bytes per
/// row and rows, in blocks) and the copy's extent, the level's physical size in whole
/// blocks.
pub fn level_copy(
    format: TextureFormat,
    width: u32,
    height: u32,
) -> (wgpu::TexelCopyBufferLayout, wgpu::Extent3d) {
    let (physical_width, physical_height) = format.physical_size(width, height);
    (
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(format.bytes_per_row(width)),
            rows_per_image: Some(format.rows(height)),
        },
        wgpu::Extent3d {
            width: physical_width,
            height: physical_height,
            depth_or_array_layers: 1,
        },
    )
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
        let (texture, view) = upload_texture(device, queue, label, data, data.levels.len() as u32);
        Self {
            _texture: texture,
            view,
        }
    }
}

/// Uploads every level of `data` and gives the texture and a view of its first `view_levels`
/// levels (milestone 11: an impostor's atlas is sampled down to its mip limit only).
pub fn upload_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    data: &TextureData,
    view_levels: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    {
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
            let (layout, extent) = level_copy(data.format, width, height);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                bytes,
                layout,
                extent,
            );
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            mip_level_count: Some(view_levels.clamp(1, data.levels.len() as u32)),
            ..Default::default()
        });
        (texture, view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Our format's block arithmetic agrees with wgpu's own description of the
    /// GPU format it maps to.
    #[test]
    fn formats_match_wgpu_blocks() {
        for format in TextureFormat::ALL {
            let gpu = wgpu_format(format);
            assert_eq!(
                gpu.block_dimensions(),
                (format.block_size(), format.block_size())
            );
            assert_eq!(gpu.block_copy_size(None), Some(format.bytes_per_block()));
            assert_eq!(gpu.has_srgb_suffix(), format.is_srgb());
            assert_eq!(gpu.is_compressed(), format.is_compressed());
        }
    }

    /// `[check: texture upload extent test]`: every level is copied with its physical extent,
    /// whole blocks: a 2 x 2 and a 1 x 1 BC7 level copy one 4 x 4 block of 16 bytes; a plain
    /// format copies its logical size.
    #[test]
    fn every_level_is_copied_in_whole_blocks() {
        let bc7 = TextureFormat::Bc7Srgb;
        for side in [1, 2, 4] {
            let (layout, extent) = level_copy(bc7, side, side);
            assert_eq!((extent.width, extent.height), (4, 4), "{side}");
            assert_eq!(layout.bytes_per_row, Some(16));
            assert_eq!(layout.rows_per_image, Some(1));
        }
        let (layout, extent) = level_copy(bc7, 256, 8);
        assert_eq!((extent.width, extent.height), (256, 8));
        assert_eq!(
            (layout.bytes_per_row, layout.rows_per_image),
            (Some(1024), Some(2))
        );
        let (layout, extent) = level_copy(TextureFormat::Rgba8Srgb, 2, 1);
        assert_eq!((extent.width, extent.height), (2, 1));
        assert_eq!(layout.bytes_per_row, Some(8));
        // what wgpu would check: the extent a multiple of the block, the bytes enough
        let gpu = wgpu_format(bc7);
        let (_, extent) = level_copy(bc7, 1, 1);
        assert_eq!(extent.width % gpu.block_dimensions().0, 0);
    }
}
