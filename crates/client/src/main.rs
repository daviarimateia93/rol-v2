//! The game client. Its modules are layers, each using only the ones below it
//! (docs/CONVENTIONS.md, section 7.1; checked by `cargo xtask arch`):
//!
//! 4. `app`: the program, its modes and the frame loop;
//! 3. `scene`: what the world looks like (presentation, no GPU types);
//! 2. `debug`: developer tools built on the renderer;
//! 1. `render`: the GPU, which knows nothing about the game.

mod app;
mod debug;
mod net;
mod render;
mod scene;
mod ui;

#[cfg(test)]
mod acceptance_tests;
#[cfg(test)]
mod shader_tests;

use std::process::ExitCode;

fn main() -> ExitCode {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info,wgpu_core=warn,wgpu_hal=warn,naga=warn"),
    )
    .init();
    app::run(std::env::args_os().skip(1))
}
