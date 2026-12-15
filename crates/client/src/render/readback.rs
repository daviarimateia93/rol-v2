//! Rendering into an ordinary texture instead of a window image, and *reading it
//! back*: copying it into a buffer the CPU can map, waiting for the GPU, and
//! turning it into an [`Image`]. Used by the verification mode and the acceptance
//! tests. Each copied row must start at a multiple of 256 bytes
//! (`COPY_BYTES_PER_ROW_ALIGNMENT`), so rows arrive padded and are unpadded here.

use super::context::GpuContext;
use super::image::Image;

/// An offscreen image the main pass can resolve into, then be read back.
pub struct OffscreenTarget {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    width: u32,
    height: u32,
}

impl OffscreenTarget {
    /// sRGB like the window's surface, but in the RGBA order of [`Image`].
    pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

    pub fn new(context: &GpuContext, width: u32, height: u32) -> Self {
        let texture = context.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen output"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Self::FORMAT,
            // the main pass resolves into it, then it is copied out
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            texture,
            view,
            width,
            height,
        }
    }

    /// Where the main pass draws.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// The image as it is now, after the GPU finished everything submitted. Blocks:
    /// fine offscreen, never in the window's frame loop.
    pub fn read(&self, context: &GpuContext) -> Result<Image, String> {
        read_texture(context, &self.texture, self.width, self.height)
    }
}

/// Copies `texture` into a mappable buffer, waits for the GPU and unpads the rows.
fn read_texture(
    context: &GpuContext,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
) -> Result<Image, String> {
    // each copied row must start at a multiple of 256 bytes
    let row_bytes = width * 4;
    let padded_row_bytes = row_bytes.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = context.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: u64::from(padded_row_bytes) * u64::from(height),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = context
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("readback"),
        });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row_bytes),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    context.queue.submit(Some(encoder.finish()));

    let (sender, receiver) = std::sync::mpsc::channel();
    buffer.map_async(wgpu::MapMode::Read, .., move |result| {
        // the receiver waits below; it cannot be gone
        let _ = sender.send(result);
    });
    // offscreen there is no frame to keep smooth: block until the GPU is done
    context
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|error| format!("waiting for the GPU failed: {error}"))?;
    receiver
        .recv()
        .map_err(|error| format!("the readback never finished: {error}"))?
        .map_err(|error| format!("mapping the readback buffer failed: {error}"))?;

    let mut rgba = Vec::with_capacity((row_bytes * height) as usize);
    {
        let mapped = buffer
            .get_mapped_range(..)
            .map_err(|error| format!("reading the readback buffer failed: {error}"))?;
        for row in mapped.chunks_exact(padded_row_bytes as usize) {
            rgba.extend_from_slice(&row[..row_bytes as usize]);
        }
    }
    buffer.unmap();
    Ok(Image {
        width,
        height,
        rgba,
    })
}
