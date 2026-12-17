//! The verification mode: renders frames without a window, into an offscreen
//! image read back from the GPU, and writes the last one as BMP. The acceptance
//! tests use the same function. Time advances with a fixed step (1/60 s per
//! frame, never the clock), so frame N always shows the same scene.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use super::cli::CaptureOptions;
use super::session::Session;
use crate::render::{GpuContext, Image, OffscreenTarget};
use crate::scene::{OrbitCamera, Scene, ViewMode};

/// Seconds per frame in the verification mode.
pub const FIXED_STEP: f32 = 1.0 / 60.0;
/// The size of a capture, in pixels: the window's default size at scale factor 1.
pub const CAPTURE_WIDTH: u32 = 1280;
pub const CAPTURE_HEIGHT: u32 = 720;
/// Debug text scale of a capture (the window's at scale factor 1).
pub const CAPTURE_TEXT_SCALE: u32 = 2;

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
/// `mipmaps: false` renders with the mipmaps debug toggle off.
pub fn render_frames(
    frames: u32,
    width: u32,
    height: u32,
    view: ViewMode,
    mipmaps: bool,
) -> Result<Capture, String> {
    let context = GpuContext::headless()?;
    let target = OffscreenTarget::new(&context, width, height);
    let mut session = Session::new(
        &context,
        OffscreenTarget::FORMAT,
        width,
        height,
        CAPTURE_TEXT_SCALE,
    );
    session.cameras.view = view;
    session.mipmaps = mipmaps;
    session.make_reproducible();
    for frame in 0..frames {
        let dt = if frame == 0 { 0.0 } else { FIXED_STEP };
        session.record_frame_time(Duration::from_secs_f32(FIXED_STEP));
        session.update(frame as f32 * FIXED_STEP, dt);
        let cpu_start = Instant::now();
        let commands = session.render(&context, target.view());
        context.queue.submit(Some(commands));
        session.submitted(cpu_start.elapsed());
    }

    Ok(Capture {
        image: target.read(&context)?,
        scene: session.scene.clone(),
        camera: *session.cameras.active(),
        text_bounds: session.text_bounds(),
        text_scale: CAPTURE_TEXT_SCALE,
    })
}

/// The verification mode: renders, writes the BMP, reports the result.
pub fn run_capture(options: &CaptureOptions) -> ExitCode {
    log::info!(
        "rendering {} frame(s) of the {:?} view offscreen at {CAPTURE_WIDTH}x{CAPTURE_HEIGHT}, \
         mipmaps {}",
        options.frames,
        options.view,
        if options.mipmaps { "on" } else { "off" }
    );
    let capture = match render_frames(
        options.frames,
        CAPTURE_WIDTH,
        CAPTURE_HEIGHT,
        options.view,
        options.mipmaps,
    ) {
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
