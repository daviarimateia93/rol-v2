mod app;
mod camera;
mod gpu;
mod mesh;
mod renderer;
#[cfg(test)]
mod shader_tests;

use winit::event_loop::EventLoop;

fn main() {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info,wgpu_core=warn,wgpu_hal=warn,naga=warn"),
    )
    .init();

    log::info!(
        "rol client starting, protocol v{}",
        rol_protocol::PROTOCOL_VERSION
    );

    let event_loop = EventLoop::new().expect("failed to create the event loop");
    let mut app = app::App::default();
    event_loop.run_app(&mut app).expect("the event loop failed");
}
