//! Rendering without a window: the verification mode and the acceptance tests.
//!
//! The frame is drawn into an ordinary texture instead of a window image, then
//! *read back*: copied into a buffer the CPU can map, waited for, and turned into
//! an [`Image`]. Time advances with a fixed step (1/60 s per frame, never the
//! clock), so frame N always shows the same scene.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use crate::camera::OrbitCamera;
use crate::cli::CaptureOptions;
use crate::gpu::GpuContext;
use crate::image::Image;
use crate::scene::{Scene, ViewMode};
use crate::session::Session;

/// Seconds per frame in the verification mode.
pub const FIXED_STEP: f32 = 1.0 / 60.0;
/// The size of a capture, in pixels: the window's default size at scale factor 1.
pub const CAPTURE_WIDTH: u32 = 1280;
pub const CAPTURE_HEIGHT: u32 = 720;
/// Debug text scale of a capture (the window's at scale factor 1).
pub const CAPTURE_TEXT_SCALE: u32 = 2;
/// sRGB like the window's surface, but in the RGBA order of [`Image`].
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// The last rendered frame and the state it was rendered from, so tests can
/// project known world points to pixels with the same camera.
// the verification mode only writes the image; the rest is read by the acceptance tests
#[cfg_attr(not(test), allow(dead_code))]
pub struct Capture {
    pub image: Image,
    pub scene: Scene,
    pub camera: OrbitCamera,
    /// The rectangle (top-left, bottom-right, pixels) covered by the debug text.
    pub text_bounds: Option<(glam::Vec2, glam::Vec2)>,
    pub text_scale: u32,
}

/// Renders frames `0..frames` of `view` at `width` x `height` and returns the last.
pub fn render_frames(
    frames: u32,
    width: u32,
    height: u32,
    view: ViewMode,
) -> Result<Capture, String> {
    let context = GpuContext::headless()?;
    let target = context.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen output"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        // the main pass resolves into it, then it is copied out
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());

    let mut session = Session::new(&context, FORMAT, width, height, CAPTURE_TEXT_SCALE);
    session.cameras.view = view;
    session.make_reproducible();
    for frame in 0..frames {
        let dt = if frame == 0 { 0.0 } else { FIXED_STEP };
        session.record_frame_time(Duration::from_secs_f32(FIXED_STEP));
        session.update(frame as f32 * FIXED_STEP, dt);
        let cpu_start = Instant::now();
        let commands = session.render(&context, &target_view);
        context.queue.submit(Some(commands));
        session.submitted(cpu_start.elapsed());
    }

    Ok(Capture {
        image: read_back(&context, &target, width, height)?,
        scene: session.scene.clone(),
        camera: *session.cameras.active(),
        text_bounds: session.text_bounds(),
        text_scale: CAPTURE_TEXT_SCALE,
    })
}

/// Copies `texture` into a mappable buffer, waits for the GPU and unpads the rows.
fn read_back(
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

/// The verification mode: renders, writes the BMP, reports the result.
pub fn run_capture(options: &CaptureOptions) -> ExitCode {
    log::info!(
        "rendering {} frame(s) of the {:?} view offscreen at {CAPTURE_WIDTH}x{CAPTURE_HEIGHT}",
        options.frames,
        options.view
    );
    let capture = match render_frames(options.frames, CAPTURE_WIDTH, CAPTURE_HEIGHT, options.view) {
        Ok(capture) => capture,
        Err(error) => {
            log::error!("{error}");
            return ExitCode::FAILURE;
        }
    };
    match std::fs::write(&options.path, capture.image.to_bmp()) {
        Ok(()) => {
            log::info!("wrote {}", options.path.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            log::error!("cannot write {}: {error}", options.path.display());
            ExitCode::FAILURE
        }
    }
}
