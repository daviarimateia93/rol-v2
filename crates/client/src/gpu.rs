use std::sync::Arc;

use wgpu::CurrentSurfaceTexture;
use winit::{
    event_loop::{ActiveEventLoop, OwnedDisplayHandle},
    window::Window,
};

/// 32-bit float depth: the most precise format, supported everywhere, and the
/// one needed later for "reversed-Z" (better precision far away in a big world).
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Owns the window surface, the device and the per-window textures (depth).
/// Knows nothing about what is drawn: that is the renderer's job.
pub struct Gpu {
    instance: wgpu::Instance,
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    depth_view: wgpu::TextureView,
}

/// A window image acquired for drawing; give it back with [`Gpu::present`].
pub struct Frame {
    surface_texture: wgpu::SurfaceTexture,
    pub view: wgpu::TextureView,
}

impl Gpu {
    pub fn new(event_loop: &ActiveEventLoop, window: Arc<Window>) -> Self {
        let display_handle = event_loop.owned_display_handle();
        pollster::block_on(Self::init(display_handle, window))
    }

    async fn init(display_handle: OwnedDisplayHandle, window: Arc<Window>) -> Self {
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
        log::info!("GPU adapter: {:?}", adapter.get_info());

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("rol device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                default_queue: wgpu::QueueDescriptor { label: None },
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
            })
            .await
            .expect("failed to create the device");

        let config = surface
            .get_default_config(&adapter, width, height)
            .expect("the surface is not supported by the adapter");
        surface.configure(&device, &config);
        log::info!("surface format: {:?}", config.format);

        let depth_view = create_depth_view(&device, width, height);

        Self {
            instance,
            window,
            surface,
            device,
            queue,
            config,
            depth_view,
        }
    }

    pub fn color_format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    pub fn depth_view(&self) -> &wgpu::TextureView {
        &self.depth_view
    }

    pub fn aspect_ratio(&self) -> f32 {
        self.config.width as f32 / self.config.height as f32
    }

    pub fn request_redraw(&self) {
        self.window.request_redraw();
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.config.width = width.max(1);
        self.config.height = height.max(1);
        self.surface.configure(&self.device, &self.config);
        // the depth buffer must have exactly the size of the color image
        self.depth_view = create_depth_view(&self.device, self.config.width, self.config.height);
        // macOS does not redraw by itself after a resize
        self.window.request_redraw();
    }

    /// Gets the next window image to draw into, or `None` if this frame should
    /// be skipped (window hidden, surface being reconfigured...).
    pub fn acquire_frame(&mut self) -> Option<Frame> {
        let surface_texture = match self.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(frame) => frame,
            CurrentSurfaceTexture::Timeout => {
                self.window.request_redraw();
                return None;
            }
            // the loop restarts from the Occluded(false) window event
            CurrentSurfaceTexture::Occluded => return None,
            CurrentSurfaceTexture::Suboptimal(texture) => {
                drop(texture);
                self.surface.configure(&self.device, &self.config);
                self.window.request_redraw();
                return None;
            }
            CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                self.window.request_redraw();
                return None;
            }
            CurrentSurfaceTexture::Lost => {
                self.surface = self
                    .instance
                    .create_surface(self.window.clone())
                    .expect("failed to recreate the surface");
                self.surface.configure(&self.device, &self.config);
                self.window.request_redraw();
                return None;
            }
            CurrentSurfaceTexture::Validation => {
                unreachable!("no error scope registered, so validation errors panic")
            }
        };

        let view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        Some(Frame {
            surface_texture,
            view,
        })
    }

    /// Sends the recorded commands to the GPU and shows the image.
    pub fn present(&self, encoder: wgpu::CommandEncoder, frame: Frame) {
        self.queue.submit(Some(encoder.finish()));
        self.window.pre_present_notify();
        self.queue.present(frame.surface_texture);
    }
}

fn create_depth_view(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("depth"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        // TRANSIENT: depth is only needed while the pass runs, never read later.
        // On Apple GPUs it then lives only in on-chip tile memory: no RAM, no bandwidth.
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TRANSIENT_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}
