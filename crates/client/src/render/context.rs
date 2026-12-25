//! Connection to the GPU.
//!
//! - [`GpuContext`]: the device (creates resources) and the queue (runs commands).
//!   Needed for any rendering, with or without a window.
//! - [`WindowSurface`]: the window's swapchain, the images that end up on screen.
//!   Only the interactive mode has one; the verification mode and the acceptance
//!   tests render into an offscreen texture instead.

use std::sync::Arc;

use wgpu::CurrentSurfaceTexture;
use winit::{
    event_loop::{ActiveEventLoop, OwnedDisplayHandle},
    window::Window,
};

pub struct GpuContext {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    /// Which GPU and backend: the stress scene's report names it (milestone 10).
    pub adapter: wgpu::AdapterInfo,
}

impl GpuContext {
    async fn from_adapter(adapter: &wgpu::Adapter) -> Result<Self, String> {
        let info = adapter.get_info();
        log::info!("GPU adapter: {info:?}");
        // Optional features are only requested where the adapter has them
        // (docs/CONVENTIONS.md, section 7). Timestamps time the GPU work.
        let optional_features = adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
        if !optional_features.contains(wgpu::Features::TIMESTAMP_QUERY) {
            log::info!("no TIMESTAMP_QUERY: the GPU time will show n/a");
        }
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("rol device"),
                required_features: optional_features,
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                default_queue: wgpu::QueueDescriptor { label: None },
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
            })
            .await
            .map_err(|error| format!("failed to create the device: {error}"))?;
        Ok(Self {
            device,
            queue,
            adapter: info,
        })
    }

    /// A GPU connection without any window, for offscreen rendering.
    pub fn headless() -> Result<Self, String> {
        pollster::block_on(async {
            let instance = wgpu::Instance::new(
                wgpu::InstanceDescriptor::new_without_display_handle_from_env(),
            );
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: None,
                    ..Default::default()
                })
                .await
                .map_err(|error| format!("no suitable GPU adapter found: {error}"))?;
            Self::from_adapter(&adapter).await
        })
    }
}

/// Owns the window surface. Knows nothing about what is drawn.
pub struct WindowSurface {
    instance: wgpu::Instance,
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
}

impl WindowSurface {
    pub fn new(event_loop: &ActiveEventLoop, window: Arc<Window>) -> (Self, GpuContext) {
        let display_handle = event_loop.owned_display_handle();
        pollster::block_on(Self::init(display_handle, window))
    }

    async fn init(display_handle: OwnedDisplayHandle, window: Arc<Window>) -> (Self, GpuContext) {
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);

        let instance = wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(display_handle)),
        );
        let surface = instance
            .create_surface(window.clone())
            .expect("failed to create the surface");

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .expect("no suitable GPU adapter found");
        let context = GpuContext::from_adapter(&adapter)
            .await
            .unwrap_or_else(|error| panic!("{error}"));

        let config = surface
            .get_default_config(&adapter, width, height)
            .expect("the surface is not supported by the adapter");
        surface.configure(&context.device, &config);
        log::info!("surface format: {:?}", config.format);

        (
            Self {
                instance,
                window,
                surface,
                config,
            },
            context,
        )
    }

    pub fn color_format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Physical pixels per logical pixel (2 on a Retina display).
    pub fn scale_factor(&self) -> f64 {
        self.window.scale_factor()
    }

    pub fn request_redraw(&self) {
        self.window.request_redraw();
    }

    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        self.config.width = width.max(1);
        self.config.height = height.max(1);
        self.surface.configure(device, &self.config);
        // macOS does not redraw by itself after a resize
        self.window.request_redraw();
    }

    /// Gets the next window image to draw into, or `None` if this frame should
    /// be skipped (window hidden, surface being reconfigured...).
    pub fn acquire(&mut self, device: &wgpu::Device) -> Option<wgpu::SurfaceTexture> {
        match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(frame) => Some(frame),
            CurrentSurfaceTexture::Timeout => {
                self.window.request_redraw();
                None
            }
            // the loop restarts from the Occluded(false) window event
            CurrentSurfaceTexture::Occluded => None,
            CurrentSurfaceTexture::Suboptimal(texture) => {
                drop(texture);
                self.surface.configure(device, &self.config);
                self.window.request_redraw();
                None
            }
            CurrentSurfaceTexture::Outdated => {
                self.surface.configure(device, &self.config);
                self.window.request_redraw();
                None
            }
            CurrentSurfaceTexture::Lost => {
                self.surface = self
                    .instance
                    .create_surface(self.window.clone())
                    .expect("failed to recreate the surface");
                self.surface.configure(device, &self.config);
                self.window.request_redraw();
                None
            }
            CurrentSurfaceTexture::Validation => {
                unreachable!("no error scope registered, so validation errors panic")
            }
        }
    }

    /// Shows the image (its commands must already be submitted).
    pub fn present(&self, queue: &wgpu::Queue, frame: wgpu::SurfaceTexture) {
        self.window.pre_present_notify();
        queue.present(frame);
    }
}
