//! The interactive mode: a window, mouse and keyboard, time from the clock.
//! Input is applied here, before the frame's update (docs/CONVENTIONS.md, section 7.1).

use std::sync::Arc;
use std::time::Instant;

use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition},
    event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::ActiveEventLoop,
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

use super::session::Session;
use crate::render::{GpuContext, WindowSurface};

/// Trackpads report scroll in pixels, mouse wheels in lines; this many pixels = 1 line.
const PIXELS_PER_SCROLL_LINE: f32 = 40.0;
/// Debug text pixels per font pixel, per unit of the window's scale factor
/// (so 3 on a Retina display: 8 px glyphs become 24 physical pixels, 12 points).
const TEXT_SCALE_PER_SCALE_FACTOR: f64 = 1.5;

#[derive(Default)]
pub struct App {
    state: Option<Running>,
}

/// Everything that exists once the window is open.
struct Running {
    surface: WindowSurface,
    context: GpuContext,
    session: Session,
    started: Instant,
    last_frame: Instant,
    dragging: bool,
    last_cursor: Option<PhysicalPosition<f64>>,
}

fn text_scale(scale_factor: f64) -> u32 {
    (scale_factor * TEXT_SCALE_PER_SCALE_FACTOR)
        .round()
        .max(1.0) as u32
}

impl Running {
    fn new(surface: WindowSurface, context: GpuContext) -> Self {
        let (width, height) = surface.size();
        let session = Session::new(
            &context,
            surface.color_format(),
            width,
            height,
            text_scale(surface.scale_factor()),
        );
        let now = Instant::now();
        Self {
            surface,
            context,
            session,
            started: now,
            last_frame: now,
            dragging: false,
            last_cursor: None,
        }
    }

    fn render(&mut self) {
        let frame_start = Instant::now();
        let frame_time = frame_start - self.last_frame;
        self.last_frame = frame_start;
        self.session.record_frame_time(frame_time);
        self.session.update(
            (frame_start - self.started).as_secs_f32(),
            frame_time.as_secs_f32(),
        );

        // may wait for the display (vsync): not counted as CPU work
        let Some(frame) = self.surface.acquire(&self.context.device) else {
            return;
        };
        let cpu_start = Instant::now();
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let commands = self.session.render(&self.context, &view);
        {
            profiling::scope!("submit");
            self.context.queue.submit(Some(commands));
        }
        self.session.submitted(cpu_start.elapsed());
        self.surface.present(&self.context.queue, frame);
        profiling::finish_frame!();
    }

    fn resized(&mut self, width: u32, height: u32) {
        self.surface.resize(&self.context.device, width, height);
        let (width, height) = self.surface.size();
        self.session.resize(&self.context.device, width, height);
    }

    fn key_pressed(&mut self, key: KeyCode) {
        match key {
            KeyCode::KeyF => {
                self.session.cameras.cycle();
                log::info!("view: {:?}", self.session.cameras.view);
            }
            // debug: shows the shimmering (aliasing) mipmaps prevent
            KeyCode::KeyM => {
                self.session.mipmaps = !self.session.mipmaps;
                log::info!("mipmaps: {}", self.session.mipmaps);
            }
            _ => {}
        }
    }

    fn cursor_moved(&mut self, position: PhysicalPosition<f64>) {
        if self.dragging
            && let Some(last) = self.last_cursor
        {
            self.session
                .cameras
                .active_mut()
                .orbit((position.x - last.x) as f32, (position.y - last.y) as f32);
        }
        self.last_cursor = Some(position);
        // the surface is sized in physical pixels, like the cursor's position
        self.session.cursor = Some(glam::Vec2::new(position.x as f32, position.y as f32));
    }

    fn cursor_left(&mut self) {
        self.last_cursor = None;
        self.session.cursor = None;
    }

    fn scrolled(&mut self, delta: MouseScrollDelta) {
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, y) => y,
            MouseScrollDelta::PixelDelta(position) => position.y as f32 / PIXELS_PER_SCROLL_LINE,
        };
        self.session.cameras.active_mut().zoom(lines);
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

        let (surface, context) = WindowSurface::new(event_loop, window);
        surface.request_redraw();
        self.state = Some(Running::new(surface, context));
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
            WindowEvent::Resized(size) => state.resized(size.width, size.height),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                state.session.set_text_scale(text_scale(scale_factor));
            }
            WindowEvent::RedrawRequested => {
                state.render();
                // continuous redraw: pacing comes from the surface present mode (vsync)
                state.surface.request_redraw();
            }
            WindowEvent::Occluded(false) => state.surface.request_redraw(),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(key),
                        state: ElementState::Pressed,
                        repeat: false,
                        ..
                    },
                ..
            } => state.key_pressed(key),
            WindowEvent::MouseInput {
                state: button_state,
                button: MouseButton::Left,
                ..
            } => state.dragging = button_state == ElementState::Pressed,
            WindowEvent::CursorMoved { position, .. } => state.cursor_moved(position),
            WindowEvent::CursorLeft { .. } => state.cursor_left(),
            WindowEvent::MouseWheel { delta, .. } => state.scrolled(delta),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_scale_follows_the_display_and_is_at_least_one() {
        assert_eq!(text_scale(1.0), 2);
        assert_eq!(text_scale(2.0), 3);
        assert_eq!(text_scale(0.1), 1);
    }
}
