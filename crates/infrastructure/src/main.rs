//! The server's program: `cargo xtask server` (which cooks what is stale first) or
//! `cargo run -p rol-infrastructure -- [options]`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use log::error;
use rol_infrastructure::{Config, Server, SystemClock, load_region};

/// `target/cooked/` at the workspace root, found from where this crate was built (as the
/// client finds it).
fn default_cooked_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/infrastructure is two levels below the workspace root")
        .join("target")
        .join("cooked")
}

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let config = match Config::parse(&arguments, default_cooked_root()) {
        Ok(config) => config,
        Err(reason) => {
            error!("{reason}");
            return ExitCode::FAILURE;
        }
    };
    let region = match load_region(&config.cooked_root) {
        Ok(region) => region,
        Err(reason) => {
            error!("cannot read the region: {reason}");
            return ExitCode::FAILURE;
        }
    };
    log::info!(
        "region loaded: {} cells, data hash {:#x}",
        region.cells.len(),
        region.data_hash()
    );
    match Server::start(&config, region, SystemClock::new()) {
        Ok(server) => {
            server.wait();
            ExitCode::SUCCESS
        }
        Err(reason) => {
            error!("{reason}");
            ExitCode::FAILURE
        }
    }
}
