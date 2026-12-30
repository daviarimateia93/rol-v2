//! Layer 4, application: the program itself (docs/CONVENTIONS.md, section 7.1).
//!
//! The command line, the two modes (the interactive window and the verification
//! mode that captures frames offscreen; the stress scene, milestone 10), the frame loop that runs the phases of a
//! frame in order (with the fixed step of the simulation), input handling (telling a
//! click from a drag), the optional profiler, and IO and threads: reading asset files and
//! the cooked region, and streaming its cells on loader threads (milestone 7). The region
//! is cooked by the cooker, `rol-assets` (milestone 9). It wires the layers
//! below together and is the only layer above `render` that may use wgpu and
//! winit types.

pub mod assets;
pub mod capture;
mod character_assets;
#[cfg(test)]
mod chase_tests;
pub mod cli;
mod click;
pub mod cooked;
pub mod far_props;
mod fixed_step;
pub mod online;
#[cfg(feature = "profile-with-puffin")]
mod profiler;
pub mod props;
pub mod session;
pub mod streaming;
pub mod stress;
#[cfg(test)]
mod terrain_tests;
mod window;

use std::ffi::OsString;
use std::process::ExitCode;

use winit::event_loop::EventLoop;

/// Runs the client with the command-line arguments that follow the program name.
pub fn run(args: impl IntoIterator<Item = OsString>) -> ExitCode {
    let mode = match cli::parse(args) {
        Ok(mode) => mode,
        Err(error) => {
            log::error!("{error}\n{}", cli::USAGE);
            return ExitCode::FAILURE;
        }
    };

    log::info!(
        "rol client starting, protocol {}",
        rol_protocol::PROTOCOL_VERSION
    );

    // kept alive until the program ends
    #[cfg(feature = "profile-with-puffin")]
    let _profiler = profiler::start();

    match mode {
        cli::Mode::Window(world, online, language) => {
            let mut app = match window::App::new(world, online, language) {
                Ok(app) => app,
                Err(error) => {
                    log::error!("cannot load the interface text: {error}");
                    return ExitCode::FAILURE;
                }
            };
            let event_loop = EventLoop::new().expect("failed to create the event loop");
            event_loop.run_app(&mut app).expect("the event loop failed");
            ExitCode::SUCCESS
        }
        cli::Mode::Capture(options) => capture::run_capture(&options),
        cli::Mode::Stress(options) => stress::run_stress(&options),
    }
}
