mod app;
mod camera;
mod cli;
mod debug_lines;
mod debug_text;
mod frame_stats;
mod gpu;
mod gpu_timer;
mod image;
mod mesh;
mod offscreen;
#[cfg(feature = "profile-with-puffin")]
mod profiler;
mod renderer;
mod scene;
mod session;
mod stream_buffer;

#[cfg(test)]
mod acceptance_tests;
#[cfg(test)]
mod shader_tests;

use std::process::ExitCode;

use winit::event_loop::EventLoop;

fn main() -> ExitCode {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info,wgpu_core=warn,wgpu_hal=warn,naga=warn"),
    )
    .init();

    let mode = match cli::parse(std::env::args_os().skip(1)) {
        Ok(mode) => mode,
        Err(error) => {
            log::error!("{error}\n{}", cli::USAGE);
            return ExitCode::FAILURE;
        }
    };

    log::info!(
        "rol client starting, protocol v{}",
        rol_protocol::PROTOCOL_VERSION
    );

    // kept alive until the program ends
    #[cfg(feature = "profile-with-puffin")]
    let _profiler = profiler::start();

    match mode {
        cli::Mode::Window => {
            let event_loop = EventLoop::new().expect("failed to create the event loop");
            let mut app = app::App::default();
            event_loop.run_app(&mut app).expect("the event loop failed");
            ExitCode::SUCCESS
        }
        cli::Mode::Capture(options) => offscreen::run_capture(&options),
    }
}
