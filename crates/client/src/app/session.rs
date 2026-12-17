//! One rendering session: the scene, its cameras, the debug overlays and the
//! renderer, driven frame by frame. The window and the offscreen renderer
//! (verification mode, acceptance tests) both use it, so they draw exactly the
//! same thing; they only differ in where the image goes and where time comes from.
//!
//! The phases of a frame (docs/CONVENTIONS.md, section 7.1, rule 3), in order:
//! 1. **input**: applied to the cameras by the caller (the window);
//! 2. **update**: [`Session::update`] advances the world to a time;
//! 3. **extract**: [`Session::render`] builds the frame's plain render data (a
//!    `RenderFrame`) from the scene, the cameras and the debug tools;
//! 4. **prepare**: the renderer uploads it to the GPU;
//! 5. **record**: the renderer records the main pass; the caller submits it
//!    and presents (or reads the image back).
//!
//! Before the first frame, [`Session::new`] loads the scene's textures from disk and
//! registers its materials with the renderer: the only time a frame thread may wait
//! for the disk (docs/CONVENTIONS.md, section 9).

use std::time::Duration;

use glam::{Vec2, Vec3};

use super::assets::{asset_root, load_texture, or_fallback, register_materials};
use crate::debug::stats::{FrameReport, FrameTimes, write_overlay};
use crate::debug::{DebugLines, DebugText};
use crate::render::text::GLYPH_SIZE;
use crate::render::{GpuContext, RenderFrame, Renderer, TextureFiltering};
use crate::scene::{Cameras, Scene};

/// Debug text color, linear RGB.
pub const TEXT_COLOR: Vec3 = Vec3::ONE;
/// Distance of the overlay from the top-left corner, in font pixels.
pub const TEXT_MARGIN: u32 = 4;
/// Texture filtering (milestone 4, D6): 16x anisotropic filtering, the usual choice
/// on desktop GPUs. The seed of a graphics quality setting.
pub const TEXTURE_FILTERING: TextureFiltering = TextureFiltering { anisotropy: 16 };

pub struct Session {
    renderer: Renderer,
    pub scene: Scene,
    pub cameras: Cameras,
    /// Debug setting (`M` in the window): `false` turns mipmaps off.
    pub mipmaps: bool,
    lines: DebugLines,
    text: DebugText,
    text_scale: u32,
    frame_times: FrameTimes,
    report: FrameReport,
    /// The overlay text, rebuilt every frame in the same memory.
    overlay: String,
}

impl Session {
    pub fn new(
        context: &GpuContext,
        color_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        text_scale: u32,
    ) -> Self {
        let (device, queue) = (&context.device, &context.queue);
        let mut renderer = Renderer::new(
            device,
            queue,
            color_format,
            width,
            height,
            TEXTURE_FILTERING,
        );
        let scene = Scene::default();
        let root = asset_root();
        register_materials(
            &scene.materials,
            |key| or_fallback(load_texture(&root, key)),
            &mut renderer.registrar(device, queue),
        );
        Self {
            renderer,
            scene,
            cameras: Cameras::default(),
            mipmaps: true,
            lines: DebugLines::default(),
            text: DebugText::default(),
            text_scale,
            frame_times: FrameTimes::default(),
            report: FrameReport::default(),
            overlay: String::with_capacity(512),
        }
    }

    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        self.renderer.resize(device, width, height);
    }

    /// For fixed-step captures: leave the measured CPU and GPU times out of the
    /// overlay, so the same frame always gives the same image.
    pub fn make_reproducible(&mut self) {
        self.report.reproducible = true;
    }

    pub fn set_text_scale(&mut self, text_scale: u32) {
        self.text_scale = text_scale.max(1);
    }

    /// The top-left corner of the overlay text, in pixels.
    fn text_origin(&self) -> Vec2 {
        Vec2::splat((TEXT_MARGIN * self.text_scale) as f32)
    }

    /// The rectangle (top-left, bottom-right, in pixels) covered by the last
    /// frame's text, or `None` if there was none.
    pub fn text_bounds(&self) -> Option<(Vec2, Vec2)> {
        let glyph = (GLYPH_SIZE * self.text_scale) as f32;
        self.text.instances().iter().fold(None, |bounds, instance| {
            let top_left = Vec2::from(instance.position);
            let bottom_right = top_left + glyph;
            Some(match bounds {
                None => (top_left, bottom_right),
                Some((min, max)) => (top_left.min(min), bottom_right.max(max)),
            })
        })
    }

    /// Advances the world to `seconds` after the start; `dt` is the time since the
    /// previous frame (it drives the far view's own orbit).
    pub fn update(&mut self, seconds: f32, dt: f32) {
        profiling::scope!("update");
        self.scene.set_time(seconds);
        self.cameras.advance(dt);
    }

    /// Time from the start of the previous frame to the start of this one.
    pub fn record_frame_time(&mut self, frame_time: Duration) {
        self.frame_times.record(frame_time);
    }

    /// Builds this frame's overlays, uploads everything and records the main pass
    /// into `output`. Submit the returned commands, then call [`Self::submitted`].
    pub fn render(
        &mut self,
        context: &GpuContext,
        output: &wgpu::TextureView,
    ) -> wgpu::CommandBuffer {
        profiling::scope!("render");
        let (device, queue) = (&context.device, &context.queue);

        // the statistics shown are the latest known: CPU and draw counts from the
        // previous frame, GPU time from a frame or two before (it arrives later)
        self.report.average = self.frame_times.average();
        self.report.worst = self.frame_times.worst();
        self.report.gpu = self.renderer.gpu_time(device);
        self.report.mipmaps = self.mipmaps;
        write_overlay(&mut self.overlay, &self.report, self.cameras.view.label());

        self.lines.clear();
        self.scene.draw_debug(&mut self.lines);
        self.text.clear();
        self.text.text(
            self.text_origin(),
            self.text_scale,
            TEXT_COLOR,
            &self.overlay,
        );

        // extract: plain data only, the renderer sees nothing else of the game
        self.renderer.prepare(
            device,
            queue,
            &RenderFrame {
                viewpoint: self.cameras.active().viewpoint(),
                lighting: &self.scene.lighting,
                meshes: &self.scene.objects,
                lines: self.lines.vertices(),
                glyphs: self.text.instances(),
                mipmaps: self.mipmaps,
            },
        );

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("frame"),
        });
        let counts = self.renderer.render(&mut encoder, output);
        self.report.draw_calls = counts.draw_calls;
        self.report.triangles = counts.triangles;
        encoder.finish()
    }

    /// Call after submitting the frame; `cpu_time` is how long the frame's CPU
    /// work took, shown on the next frame.
    pub fn submitted(&mut self, cpu_time: Duration) {
        self.report.cpu = cpu_time;
        self.renderer.submitted();
    }
}
