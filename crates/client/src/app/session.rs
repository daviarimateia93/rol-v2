//! One rendering session: the scene, its cameras, the debug overlays and the
//! renderer, driven frame by frame. The window and the offscreen renderer
//! (verification mode, acceptance tests) both use it, so they draw exactly the
//! same thing; they only differ in where the image goes and where time comes from.
//!
//! The phases of a frame (docs/CONVENTIONS.md, section 7.1, rule 3), in order:
//! 1. **input**: applied to the cameras and the cursor by the caller (the window);
//! 2. **update**: [`Session::update`] advances the world by the frame's time: the
//!    simulation in fixed ticks (`super::fixed_step`), then the character is placed between
//!    its last two states, the chase camera follows it, and the ground under the cursor is
//!    found;
//! 3. **extract**: [`Session::render`] builds the frame's plain render data (a
//!    `RenderFrame`) from the scene, the cameras and the debug tools;
//! 4. **prepare**: the renderer uploads it to the GPU;
//! 5. **record**: the renderer records the main pass; the caller submits it
//!    and presents (or reads the image back).
//!
//! Before the first frame, [`Session::new`] loads the scene's textures and terrain from
//! disk and registers them with the renderer: the only time a frame thread may wait
//! for the disk (docs/CONVENTIONS.md, section 9).
//!
//! **Mouse picking**: every frame the ray from the eye through the cursor's pixel
//! (`Viewpoint::ray_through_pixel`, the inverse of the projection) is cast against the
//! ground (`rol_world`'s raycast); the hit is marked with debug lines and shown in the
//! overlay, and a click sends the character there ([`Session::walk_to`]).

use std::time::Duration;

use glam::{Vec2, Vec3};

use super::assets::{asset_root, load_terrain, load_texture, or_fallback, register_materials};
use super::fixed_step::FixedStep;
use crate::debug::stats::{FrameReport, FrameTimes, write_overlay};
use crate::debug::{DebugLines, DebugText};
use crate::render::{
    GpuContext, MeshId, MeshInstance, Registrar, RenderFrame, Renderer, TextureFiltering,
};
use crate::scene::terrain::{MARKER_COLOR, draw_ground_marker};
use crate::scene::{Cameras, Character, Scene, TERRAIN};

/// Debug text color, linear RGB.
pub const TEXT_COLOR: Vec3 = Vec3::ONE;
/// The dark rectangle behind the debug text, linear RGB: keeps it readable over the
/// terrain.
pub const TEXT_BACKDROP_COLOR: Vec3 = Vec3::new(0.008, 0.009, 0.012);
/// How far the backdrop reaches beyond the text, in font pixels.
const TEXT_BACKDROP_PADDING: u32 = 2;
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
    /// Debug setting (`G` in the window): outline the ground too steep to walk on near the
    /// character.
    pub show_unwalkable: bool,
    /// Real time not simulated yet (the fixed step of the simulation).
    fixed_step: FixedStep,
    /// Real time since the start, in whole nanoseconds.
    elapsed: Duration,
    /// The frame's mesh instances: the scene's objects and the character, rebuilt every
    /// frame in the same memory.
    instances: Vec<MeshInstance>,
    /// Where the mouse cursor is, in pixels from the image's top-left corner; `None`
    /// outside the window and in captures.
    pub cursor: Option<Vec2>,
    /// The ground point under the cursor, found by the last update.
    pointed: Option<Vec3>,
    image_size: Vec2,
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
        let mut scene = Scene::default();
        let root = asset_root();
        let mut registrar = renderer.registrar(device, queue);
        register_materials(
            &scene.materials,
            |key| or_fallback(load_texture(&root, key)),
            &mut registrar,
        );
        let terrain = load_terrain(&root, &scene.terrain);
        // the scene names its terrain by the id the first registration gets
        let id = registrar.add_terrain(&terrain.data);
        assert_eq!(
            id, TERRAIN,
            "the scene's terrain id must be its registration's"
        );
        scene.ground = terrain.ground;
        scene.character = Character::spawn(&scene.ground);
        // the scene names its meshes by table index before registering them
        for (index, mesh) in scene.meshes.iter().enumerate() {
            let id = registrar.add_mesh(mesh);
            assert_eq!(
                id,
                MeshId::from_index(index as u32),
                "mesh ids must equal the table's indices"
            );
        }
        Self {
            renderer,
            scene,
            cameras: Cameras::default(),
            mipmaps: true,
            show_unwalkable: false,
            fixed_step: FixedStep::default(),
            elapsed: Duration::ZERO,
            instances: Vec::new(),
            cursor: None,
            pointed: None,
            image_size: Vec2::new(width as f32, height as f32),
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
        self.image_size = Vec2::new(width.max(1) as f32, height.max(1) as f32);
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
    /// frame's characters (the backdrop reaches a little beyond), or `None` if there
    /// were none.
    pub fn text_bounds(&self) -> Option<(Vec2, Vec2)> {
        self.text.glyph_bounds()
    }

    /// Tells the character to walk to a point on the ground, from the next tick.
    pub fn walk_to(&mut self, goal: Vec3) {
        self.scene.character.walk_to(Vec2::new(goal.x, goal.z));
    }

    /// The ground point under the cursor, found by the last update: what a click walks to.
    pub fn pointed(&self) -> Option<Vec3> {
        self.pointed
    }

    /// Advances the world by `frame_time`, the time since the previous frame: the animated
    /// objects and the far view's own orbit, then the simulation in fixed ticks; places the
    /// character between its last two states and the chase camera behind it. Then finds the
    /// ground under the cursor, as seen from where the cameras now are.
    pub fn update(&mut self, frame_time: Duration) {
        profiling::scope!("update");
        self.elapsed += frame_time;
        let dt = frame_time.as_secs_f32();
        self.scene.set_time(self.elapsed.as_secs_f32());
        self.cameras.advance(dt);
        for _ in 0..self.fixed_step.advance(frame_time) {
            self.scene.character.tick(&self.scene.ground);
        }
        self.scene
            .character
            .place(self.fixed_step.alpha(), &self.scene.ground);
        self.cameras
            .character
            .follow(self.scene.character.aim_point(), &self.scene.ground, dt);
        self.pointed = self.cursor.and_then(|cursor| {
            let viewpoint = self.cameras.active().viewpoint();
            let direction = viewpoint.ray_through_pixel(cursor, self.image_size);
            self.scene
                .ground
                .raycast(viewpoint.eye, direction, 0.0, f32::INFINITY)
                .map(|hit| hit.position)
        });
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
        self.report.ground = self.pointed;
        let simulation = self.scene.character.simulation();
        self.report.character = Some((
            simulation.character().position(),
            simulation.tick().number(),
        ));
        self.report.unwalkable = self.show_unwalkable;
        write_overlay(&mut self.overlay, &self.report, self.cameras.view.label());

        let viewpoint = self.cameras.active().viewpoint();
        self.lines.clear();
        self.scene.draw_debug(&mut self.lines);
        if let Some(point) = self.pointed {
            draw_ground_marker(
                &mut self.lines,
                &self.scene.ground,
                point,
                viewpoint.eye,
                MARKER_COLOR,
            );
        }
        self.scene.character.draw_debug(
            &mut self.lines,
            &self.scene.ground,
            viewpoint.eye,
            self.show_unwalkable,
        );
        self.text.clear();
        self.text.text(
            self.text_origin(),
            self.text_scale,
            TEXT_COLOR,
            &self.overlay,
        );
        self.text.backdrop(
            (TEXT_BACKDROP_PADDING * self.text_scale) as f32,
            TEXT_BACKDROP_COLOR,
        );

        // extract: plain data only, the renderer sees nothing else of the game. The
        // character is not one of the scene's objects (cubes): it joins them here
        self.instances.clear();
        self.instances.extend_from_slice(&self.scene.objects);
        self.instances.push(self.scene.character.instance());
        self.renderer.prepare(
            device,
            queue,
            &RenderFrame {
                viewpoint,
                lighting: &self.scene.lighting,
                terrains: &self.scene.terrains,
                meshes: &self.instances,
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
