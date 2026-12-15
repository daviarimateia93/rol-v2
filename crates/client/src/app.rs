use std::sync::Arc;
use std::time::Instant;

use glam::{Mat4, Vec3};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition},
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::ActiveEventLoop,
    window::{Window, WindowId},
};

use crate::camera::OrbitCamera;
use crate::gpu::Gpu;
use crate::renderer::{Lighting, ObjectId, Renderer};

/// Trackpads report scroll in pixels, mouse wheels in lines; this many pixels = 1 line.
const PIXELS_PER_SCROLL_LINE: f32 = 40.0;

#[derive(Default)]
pub struct App {
    state: Option<Running>,
}

/// Everything that exists once the window is open.
struct Running {
    gpu: Gpu,
    renderer: Renderer,
    camera: OrbitCamera,
    lighting: Lighting,
    spinning_cube: ObjectId,
    started: Instant,
    dragging: bool,
    last_cursor: Option<PhysicalPosition<f64>>,
}

impl Running {
    fn new(gpu: Gpu) -> Self {
        let mut renderer = Renderer::new(&gpu.device, gpu.color_format());
        let (device, queue) = (&gpu.device, &gpu.queue);

        // Every object is the same 2 m cube, reshaped by its model matrix.
        // `translation * rotation * scale` reads right to left: scale first, then
        // rotate, then move into place.

        // ground: 20 x 0.2 x 20 m slab whose top face is at y = 0
        renderer.add_cube(
            device,
            queue,
            Mat4::from_translation(Vec3::new(0.0, -0.1, 0.0))
                * Mat4::from_scale(Vec3::new(10.0, 0.1, 10.0)),
            Vec3::new(0.30, 0.45, 0.25),
        );
        // half sunk into the ground: the depth buffer cuts it exactly at y = 0
        renderer.add_cube(
            device,
            queue,
            Mat4::from_translation(Vec3::new(3.5, 0.4, -1.5)) * Mat4::from_rotation_y(0.5),
            Vec3::new(0.80, 0.55, 0.30),
        );
        // tall pillar: non-uniform scale, tests the normal matrix
        renderer.add_cube(
            device,
            queue,
            Mat4::from_translation(Vec3::new(-3.0, 2.0, 1.0))
                * Mat4::from_scale(Vec3::new(0.5, 2.0, 0.5)),
            Vec3::new(0.55, 0.55, 0.65),
        );
        // the spinning cube; its real transform is set every frame
        let spinning_cube =
            renderer.add_cube(device, queue, Mat4::IDENTITY, Vec3::new(0.85, 0.25, 0.20));

        Self {
            gpu,
            renderer,
            camera: OrbitCamera::default(),
            lighting: Lighting::default(),
            spinning_cube,
            started: Instant::now(),
            dragging: false,
            last_cursor: None,
        }
    }

    fn render(&mut self) {
        let seconds = self.started.elapsed().as_secs_f32();
        let spin = Mat4::from_translation(Vec3::new(0.0, 2.2, 0.0))
            * Mat4::from_rotation_y(seconds * 0.8)
            * Mat4::from_rotation_x(seconds * 0.5)
            * Mat4::from_scale(Vec3::splat(0.8));
        self.renderer
            .set_transform(&self.gpu.queue, self.spinning_cube, spin);
        self.renderer.set_frame(
            &self.gpu.queue,
            self.camera.view_proj(self.gpu.aspect_ratio()),
            &self.lighting,
        );

        let Some(frame) = self.gpu.acquire_frame() else {
            return;
        };
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        self.renderer
            .render(&mut encoder, &frame.view, self.gpu.depth_view());
        self.gpu.present(encoder, frame);
    }

    fn cursor_moved(&mut self, position: PhysicalPosition<f64>) {
        if self.dragging
            && let Some(last) = self.last_cursor
        {
            self.camera
                .orbit((position.x - last.x) as f32, (position.y - last.y) as f32);
        }
        self.last_cursor = Some(position);
    }

    fn scrolled(&mut self, delta: MouseScrollDelta) {
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, y) => y,
            MouseScrollDelta::PixelDelta(position) => position.y as f32 / PIXELS_PER_SCROLL_LINE,
        };
        self.camera.zoom(lines);
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }

        let attributes = Window::default_attributes()
            .with_title("rol-v2")
            .with_inner_size(LogicalSize::new(1280.0, 720.0));
        let window = Arc::new(
            event_loop
                .create_window(attributes)
                .expect("failed to create the window"),
        );

        let gpu = Gpu::new(event_loop, window);
        gpu.request_redraw();
        self.state = Some(Running::new(gpu));
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(state) = self.state.as_mut() else {
            return;
        };

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => state.gpu.resize(size.width, size.height),
            WindowEvent::RedrawRequested => {
                state.render();
                // continuous redraw: pacing comes from the surface present mode (vsync)
                state.gpu.request_redraw();
            }
            WindowEvent::Occluded(false) => state.gpu.request_redraw(),
            WindowEvent::MouseInput {
                state: button_state,
                button: MouseButton::Left,
                ..
            } => state.dragging = button_state == ElementState::Pressed,
            WindowEvent::CursorMoved { position, .. } => state.cursor_moved(position),
            WindowEvent::CursorLeft { .. } => state.last_cursor = None,
            WindowEvent::MouseWheel { delta, .. } => state.scrolled(delta),
            _ => {}
        }
    }
}
