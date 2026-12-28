//! The verification mode: renders frames without a window, into an offscreen
//! image read back from the GPU, and writes the last one as BMP. The acceptance
//! tests use the same function. Time advances with a fixed step ([`FRAME_STEP`] per
//! frame, never the clock), so frame N always shows the same scene. A scripted walk
//! (`--walk-to`) tells the character where to go at frame 0, so an agent sees the result
//! of a walk without a mouse.

use std::process::ExitCode;
use std::time::{Duration, Instant};

use glam::{Mat4, Vec2};

use super::cli::{CaptureOptions, WorldOptions};
use super::session::Session;
use super::streaming::StreamingReport;
use crate::render::shadow::{ShadowSettings, ShadowUniform};
use crate::render::{DrawCounts, Fog, GpuContext, Image, OffscreenTarget, Sky};
use crate::scene::{ChaseCamera, OrbitCamera, Scene, ViewMode};

/// The time of a frame in the verification mode: 1/60 s, which is not a whole number of
/// nanoseconds, **rounded up**. Three frames are then one tick and 1 ns, so the
/// simulation's ticks fall exactly on frames 3, 6, 9...; rounded down, three frames would
/// be 2 ns short of a tick and every tick would move to frames 4, 7, 10.
pub const FRAME_STEP: Duration = Duration::from_nanos(16_666_667);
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
    /// The scene, the character included.
    pub scene: Scene,
    /// The active view's orbit.
    pub camera: OrbitCamera,
    /// The chase camera (its wanted distance and where the ground let it be).
    pub chase: ChaseCamera,
    /// The rectangle (top-left, bottom-right, pixels) covered by the debug text.
    pub text_bounds: Option<(glam::Vec2, glam::Vec2)>,
    pub text_scale: u32,
    /// The cells loaded and loading at the last frame.
    pub streaming: StreamingReport,
    /// What the last frame's shadow lookup read (milestone 12), from the render origin.
    pub shadows: ShadowUniform,
    /// What the last frame drew, by kind (milestone 12: the shadow passes' too).
    pub counts: DrawCounts,
}

/// What a capture shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Setup {
    pub view: ViewMode,
    /// `false` renders with the mipmaps debug toggle off.
    pub mipmaps: bool,
    /// Where the character is told to walk at frame 0 (x, z), if anywhere.
    pub walk_to: Option<Vec2>,
    /// `true` tints the terrain by level of detail (`L`, milestone 8).
    pub lod_tint: bool,
    /// The active view's camera pitch from frame 0, instead of its default: the acceptance
    /// test of the hill looks from lower down (the chase camera at 17°, since the test
    /// region has no hill steep enough to come between the character and a camera looking
    /// down at 30°), the sky's looks up (milestone 8).
    pub pitch: Option<f32>,
    /// A sky other than the scene's (milestone 8): the crack tests look for the sky showing
    /// through the terrain, which a dark, even sky makes unmistakable.
    pub sky: Option<Sky>,
    /// A fog other than the scene's (milestone 8): the fog's tests compare with no fog.
    pub fog: Option<Fog>,
    /// A prop drawn alone at a fixed place with its level forced (milestone 9, scope item
    /// 11): the levels' acceptance test compares two of them.
    pub prop: Option<FixedProp>,
    /// `false` leaves the region's props out (`--no-props`, milestone 9): the tests that
    /// check the bare terrain.
    pub props: bool,
    /// Where the character starts (x, z), if not at the spawn point (milestone 10: the far
    /// props' tests look from a summit, and stream a cell in and out).
    pub start: Option<Vec2>,
    /// The active view's camera from frame 0, instead of its default (milestone 10).
    pub camera: Option<OrbitCamera>,
    /// Every far kind's far distance instead of its own (milestone 10): the far props' fade
    /// test sees one fade near the camera.
    pub far_distance: Option<f32>,
    /// Where the leaf card stands instead of its place in the scene (milestone 11): the
    /// foliage tests look at it alone, near and far.
    pub leaf_card: Option<Mat4>,
    /// `false` turns the shadows off and records no shadow pass (`--no-shadows`, milestone 12).
    pub shadows: bool,
    /// `true` tints the receivers by cascade (`--cascade-tint`, `K`, milestone 12).
    pub cascade_tint: bool,
    /// The world's options (milestone 12: the sun's elevation, the shadows' reach).
    pub world: WorldOptions,
    /// The shadows' settings instead of the scene's (milestone 12): the tests put a transition
    /// between two cascades near the camera, or turn the stable fit off.
    pub shadow_settings: Option<ShadowSettings>,
}

/// A prop of kind `kind` drawn at `model`, at level `level`, covering `fade` of each pixel
/// (milestone 10: 1, or less to see it fade).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FixedProp {
    pub kind: &'static str,
    pub model: Mat4,
    pub level: u32,
    pub fade: f32,
    /// A cross-fade to the kind's impostor at this amount instead (milestone 11): the mesh
    /// covering that share of each pixel, the impostor the rest; 0 shows the impostor alone.
    pub impostor: Option<f32>,
}

/// Renders frames `0..frames` of `view` at `width` x `height` and returns the last.
/// `mipmaps: false` renders with the mipmaps debug toggle off.
#[cfg(test)]
pub fn render_frames(
    frames: u32,
    width: u32,
    height: u32,
    view: ViewMode,
    mipmaps: bool,
) -> Result<Capture, String> {
    render(
        frames,
        width,
        height,
        Setup {
            view,
            mipmaps,
            walk_to: None,
            lod_tint: false,
            pitch: None,
            sky: None,
            fog: None,
            prop: None,
            props: true,
            start: None,
            camera: None,
            far_distance: None,
            leaf_card: None,
            shadows: true,
            cascade_tint: false,
            world: WorldOptions::default(),
            shadow_settings: None,
        },
    )
}

/// Renders frames `0..frames` of what `setup` describes at `width` x `height` and returns
/// the last.
pub fn render(frames: u32, width: u32, height: u32, setup: Setup) -> Result<Capture, String> {
    // the tests' captures cook what they read first, once per process (milestone 10)
    #[cfg(test)]
    super::cooked::tests::cooked_everything();
    let context = GpuContext::headless()?;
    let target = OffscreenTarget::new(&context, width, height);
    let mut session = Session::new_at(
        &context,
        OffscreenTarget::FORMAT,
        width,
        height,
        CAPTURE_TEXT_SCALE,
        setup.start.unwrap_or(crate::scene::character::SPAWN),
        &setup.world,
    )?;
    session.cameras.view = setup.view;
    session.mipmaps = setup.mipmaps;
    session.show_lod = setup.lod_tint;
    session.show_props = setup.props;
    session.props.far_reach = setup.far_distance;
    session.show_shadows = setup.shadows;
    session.show_cascades = setup.cascade_tint;
    session.make_reproducible();
    if let Some(goal) = setup.walk_to {
        session.scene.character.walk_to(goal);
    }
    if let Some(pitch) = setup.pitch {
        let cameras = &mut session.cameras;
        let orbit = match setup.view {
            ViewMode::Character => &mut cameras.character.orbit,
            ViewMode::Main => &mut cameras.main,
            ViewMode::Overview => &mut cameras.overview,
            ViewMode::Far => &mut cameras.far,
        };
        orbit.pitch = pitch;
    }
    if let Some(camera) = setup.camera {
        let cameras = &mut session.cameras;
        match setup.view {
            ViewMode::Character => {
                cameras.character.orbit = camera;
                cameras.character.wanted_distance = camera.distance;
            }
            ViewMode::Main => cameras.main = camera,
            ViewMode::Overview => cameras.overview = camera,
            ViewMode::Far => cameras.far = camera,
        }
    }
    if let Some(sky) = setup.sky {
        session.scene.sky = sky;
    }
    if let Some(fog) = setup.fog {
        session.scene.fog = fog;
    }
    if let Some(settings) = setup.shadow_settings {
        session.scene.shadows = settings;
    }
    if let Some(model) = setup.leaf_card {
        session.scene.leaf_card.model = model;
    }
    if let Some(prop) = &setup.prop {
        session.show_prop(
            &context,
            prop.kind,
            prop.model,
            prop.level,
            prop.fade,
            prop.impostor,
        )?;
    }
    for frame in 0..frames {
        // frame 0 is the start: no time has passed yet
        let frame_time = if frame == 0 {
            Duration::ZERO
        } else {
            FRAME_STEP
        };
        session.record_frame_time(FRAME_STEP);
        session.update(frame_time);
        let cpu_start = Instant::now();
        let commands = session.render(&context, target.view());
        context.queue.submit(Some(commands));
        session.submitted(cpu_start.elapsed());
    }

    Ok(Capture {
        image: target.read(&context)?,
        scene: session.scene.clone(),
        camera: *session.cameras.active(),
        chase: session.cameras.character,
        text_bounds: session.text_bounds(),
        text_scale: CAPTURE_TEXT_SCALE,
        streaming: session.streaming(),
        shadows: session.shadow_uniform(),
        counts: session.draw_counts(),
    })
}

/// The verification mode: renders, writes the BMP, reports the result.
pub fn run_capture(options: &CaptureOptions) -> ExitCode {
    log::info!(
        "rendering {} frame(s) of the {:?} view offscreen at {CAPTURE_WIDTH}x{CAPTURE_HEIGHT}, \
         mipmaps {}, walking to {:?}, LOD tint {}",
        options.frames,
        options.view,
        if options.mipmaps { "on" } else { "off" },
        options.walk_to,
        if options.lod_tint { "on" } else { "off" }
    );
    let setup = Setup {
        view: options.view,
        mipmaps: options.mipmaps,
        walk_to: options.walk_to,
        lod_tint: options.lod_tint,
        pitch: None,
        sky: None,
        fog: None,
        prop: None,
        props: options.props,
        start: None,
        camera: None,
        far_distance: None,
        leaf_card: None,
        shadows: options.shadows,
        cascade_tint: options.cascade_tint,
        world: options.world,
        shadow_settings: None,
    };
    let capture = match render(options.frames, CAPTURE_WIDTH, CAPTURE_HEIGHT, setup) {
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
