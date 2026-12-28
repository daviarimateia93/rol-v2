//! The interactive mode: a window, mouse and keyboard, time from the clock.
//! Input is applied here, before the frame's update (docs/CONVENTIONS.md, section 7.1).
//!
//! The left button clicks on the ground to walk and drags to turn the camera, told apart
//! by [`ClickOrDrag`]; the wheel zooms; `F` cycles the views (the character's first), `M`
//! turns mipmaps off and on, `G` outlines the ground too steep to walk on, `C` outlines
//! the cells near the character (loaded or still loading).

use std::sync::Arc;
use std::time::Instant;

use glam::Vec2;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition},
    event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::ActiveEventLoop,
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

use super::cli::WorldOptions;
use super::click::ClickOrDrag;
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
    /// The world's options from the command line (milestone 12).
    world: WorldOptions,
}

impl App {
    pub fn new(world: WorldOptions) -> Self {
        Self { state: None, world }
    }
}

/// Everything that exists once the window is open.
struct Running {
    surface: WindowSurface,
    context: GpuContext,
    session: Session,
    last_frame: Instant,
    /// The left button: a click (walk) or a drag (turn the camera).
    click: ClickOrDrag,
    scale_factor: f64,
}

fn text_scale(scale_factor: f64) -> u32 {
    (scale_factor * TEXT_SCALE_PER_SCALE_FACTOR)
        .round()
        .max(1.0) as u32
}

impl Running {
    fn new(
        surface: WindowSurface,
        context: GpuContext,
        world: &WorldOptions,
    ) -> Result<Self, String> {
        let (width, height) = surface.size();
        let mut session = Session::new(
            &context,
            surface.color_format(),
            width,
            height,
            text_scale(surface.scale_factor()),
        )?;
        session.apply_world_options(world);
        let scale_factor = surface.scale_factor();
        Ok(Self {
            surface,
            context,
            session,
            last_frame: Instant::now(),
            click: ClickOrDrag::default(),
            scale_factor,
        })
    }

    fn render(&mut self) {
        let frame_start = Instant::now();
        let frame_time = frame_start - self.last_frame;
        self.last_frame = frame_start;
        self.session.record_frame_time(frame_time);
        self.session.update(frame_time);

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
            // debug: the ground the character cannot walk on
            KeyCode::KeyG => {
                self.session.show_unwalkable = !self.session.show_unwalkable;
                log::info!("steep ground shown: {}", self.session.show_unwalkable);
            }
            // debug: the terrain tinted by level of detail (milestone 8)
            KeyCode::KeyL => {
                self.session.show_lod = !self.session.show_lod;
                log::info!(
                    "terrain tinted by level of detail: {}",
                    self.session.show_lod
                );
            }
            // debug: the cells around the character and their state
            KeyCode::KeyC => {
                self.session.show_cells = !self.session.show_cells;
                log::info!("cells outlined: {}", self.session.show_cells);
            }
            // debug: the receivers tinted by the shadow cascade they read (milestone 12)
            KeyCode::KeyK => {
                self.session.show_cascades = !self.session.show_cascades;
                log::info!(
                    "receivers tinted by shadow cascade: {}",
                    self.session.show_cascades
                );
            }
            _ => {}
        }
    }

    fn left_button(&mut self, state: ElementState) {
        match state {
            ElementState::Pressed => {
                if let Some(cursor) = self.session.cursor {
                    self.click.press(cursor, self.session.pointed());
                }
            }
            ElementState::Released => {
                if let Some(goal) = self.click.release() {
                    log::debug!("walk to {goal}");
                    self.session.walk_to(goal);
                }
            }
        }
    }

    fn cursor_moved(&mut self, position: PhysicalPosition<f64>) {
        // the surface is sized in physical pixels, like the cursor's position
        let cursor = Vec2::new(position.x as f32, position.y as f32);
        if let Some(turn) = self.click.moved(cursor, self.scale_factor as f32) {
            self.session.cameras.orbit(turn.x, turn.y);
        }
        self.session.cursor = Some(cursor);
    }

    /// The cursor left the window: a press there is not a click, and nothing is pointed at.
    fn cursor_left(&mut self) {
        self.click.cancel();
        self.session.cursor = None;
    }

    /// The window lost focus: a press there is not a click. The cursor stays where it was,
    /// so a click right after the window comes back by keyboard still works.
    fn focus_lost(&mut self) {
        self.click.cancel();
    }

    fn scrolled(&mut self, delta: MouseScrollDelta) {
        let lines = match delta {
            MouseScrollDelta::LineDelta(_, y) => y,
            MouseScrollDelta::PixelDelta(position) => position.y as f32 / PIXELS_PER_SCROLL_LINE,
        };
        self.session.cameras.zoom(lines);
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
        match Running::new(surface, context, &self.world) {
            Ok(running) => self.state = Some(running),
            Err(error) => {
                log::error!("{error}");
                event_loop.exit();
            }
        }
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
                state.scale_factor = scale_factor;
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
            } => state.left_button(button_state),
            WindowEvent::CursorMoved { position, .. } => state.cursor_moved(position),
            WindowEvent::CursorLeft { .. } => state.cursor_left(),
            WindowEvent::Focused(false) => state.focus_lost(),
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
