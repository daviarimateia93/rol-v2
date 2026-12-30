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
    /// What the adapter can do beyond WebGPU's baseline (milestone 12: whether the shadow
    /// casters' depth bias may be clamped, `DEPTH_BIAS_CLAMP`).
    pub downlevel: wgpu::DownlevelFlags,
}

impl GpuContext {
    async fn from_adapter(adapter: &wgpu::Adapter) -> Result<Self, String> {
        let info = adapter.get_info();
        log::info!("GPU adapter: {info:?}");
        let features = device_features(adapter.features())?;
        super::post::check_format(adapter.get_texture_format_features(super::post::HDR_FORMAT))
            .map_err(|error| format!("{}: {error}", info.name))?;
        if !features.contains(wgpu::Features::TIMESTAMP_QUERY) {
            log::info!("no TIMESTAMP_QUERY: the GPU time will show n/a");
        }
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("rol device"),
                required_features: features,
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
            downlevel: adapter.get_downlevel_capabilities().flags,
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

/// The features the client requires of every GPU: **block-compressed textures** (milestone
/// 10, D3: every cooked color texture is BC7; reported by Metal on every Apple Silicon Mac,
/// always by DX12, and by Vulkan wherever `textureCompressionBC` is, which every desktop GPU
/// has, so there is no uncompressed path).
pub const REQUIRED_FEATURES: wgpu::Features = wgpu::Features::TEXTURE_COMPRESSION_BC;
/// The features used when the adapter has them (docs/CONVENTIONS.md, section 7): timestamps
/// time the GPU's work.
pub const OPTIONAL_FEATURES: wgpu::Features = wgpu::Features::TIMESTAMP_QUERY;

/// The features to request of an adapter that has `available`: the required ones, or an
/// error naming those it lacks, and the optional ones it has.
pub fn device_features(available: wgpu::Features) -> Result<wgpu::Features, String> {
    let missing = REQUIRED_FEATURES - available;
    if !missing.is_empty() {
        return Err(format!(
            "this GPU lacks the feature(s) {missing:?} the game requires: its textures are \
             block-compressed (BC7), which every desktop GPU reads"
        ));
    }
    Ok(REQUIRED_FEATURES | (available & OPTIONAL_FEATURES))
}

/// Prefer an advertised sRGB format. Some surfaces expose only its linear
/// counterpart and allow an sRGB view of the swapchain image.
fn surface_formats(
    formats: &[wgpu::TextureFormat],
    downlevel: wgpu::DownlevelFlags,
) -> Option<(wgpu::TextureFormat, wgpu::TextureFormat)> {
    if let Some(format) = formats
        .iter()
        .copied()
        .find(wgpu::TextureFormat::has_srgb_suffix)
    {
        return Some((format, format));
    }
    if downlevel.contains(wgpu::DownlevelFlags::SURFACE_VIEW_FORMATS) {
        return formats.iter().copied().find_map(|format| {
            let view = format.add_srgb_suffix();
            (format != view).then_some((format, view))
        });
    }
    None
}

/// Owns the window surface. Knows nothing about what is drawn.
pub struct WindowSurface {
    instance: wgpu::Instance,
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    output_format: wgpu::TextureFormat,
}

impl WindowSurface {
    pub fn new(
        event_loop: &ActiveEventLoop,
        window: Arc<Window>,
    ) -> Result<(Self, GpuContext), String> {
        let display_handle = event_loop.owned_display_handle();
        pollster::block_on(Self::init(display_handle, window))
    }

    async fn init(
        display_handle: OwnedDisplayHandle,
        window: Arc<Window>,
    ) -> Result<(Self, GpuContext), String> {
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);

        let instance = wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(display_handle)),
        );
        let surface = instance
            .create_surface(window.clone())
            .map_err(|error| format!("failed to create the surface: {error}"))?;

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .map_err(|error| format!("no suitable GPU adapter found: {error}"))?;
        let context = GpuContext::from_adapter(&adapter).await?;

        let mut config = surface
            .get_default_config(&adapter, width, height)
            .ok_or("the surface is not supported by the adapter")?;
        let supported = surface.get_capabilities(&adapter).formats;
        let (format, output_format) = surface_formats(&supported, context.downlevel)
            .ok_or_else(|| format!("{}: the window surface needs an sRGB output format or view; advertised {supported:?}", context.adapter.name))?;
        config.format = format;
        if output_format != format {
            config.view_formats.push(output_format);
        }
        surface.configure(&context.device, &config);
        log::info!("surface format: {format:?}, output format: {output_format:?}");

        Ok((
            Self {
                instance,
                window,
                surface,
                config,
                output_format,
            },
            context,
        ))
    }

    pub fn color_format(&self) -> wgpu::TextureFormat {
        self.output_format
    }

    pub fn output_view(&self, frame: &wgpu::SurfaceTexture) -> wgpu::TextureView {
        frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.output_format),
            ..Default::default()
        })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_uses_native_srgb_or_a_supported_srgb_view() {
        use wgpu::{DownlevelFlags as Flags, TextureFormat as Format};
        let linear = Format::Bgra8Unorm;
        let srgb = Format::Bgra8UnormSrgb;
        assert_eq!(
            surface_formats(&[linear, srgb], Flags::empty()),
            Some((srgb, srgb))
        );
        assert_eq!(
            surface_formats(&[linear], Flags::SURFACE_VIEW_FORMATS),
            Some((linear, srgb))
        );
        assert_eq!(surface_formats(&[linear], Flags::empty()), None);
        assert_eq!(
            surface_formats(&[Format::Rgba16Float], Flags::SURFACE_VIEW_FORMATS),
            None
        );
    }

    /// `[check: device feature test]`: an adapter without `TEXTURE_COMPRESSION_BC` is refused
    /// with an error naming the feature; one with it gets it, and timestamps where it has
    /// them.
    #[test]
    fn an_adapter_without_bc_textures_is_refused_naming_the_feature() {
        let error = device_features(wgpu::Features::TIMESTAMP_QUERY).expect_err("no BC");
        assert!(error.contains("TEXTURE_COMPRESSION_BC"), "{error}");
        assert_eq!(
            device_features(wgpu::Features::TEXTURE_COMPRESSION_BC),
            Ok(wgpu::Features::TEXTURE_COMPRESSION_BC)
        );
        let everything = wgpu::Features::TEXTURE_COMPRESSION_BC
            | wgpu::Features::TIMESTAMP_QUERY
            | wgpu::Features::POLYGON_MODE_LINE;
        assert_eq!(
            device_features(everything),
            Ok(wgpu::Features::TEXTURE_COMPRESSION_BC | wgpu::Features::TIMESTAMP_QUERY)
        );
    }
}
