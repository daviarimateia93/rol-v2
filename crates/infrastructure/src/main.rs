//! The server's program: `cargo xtask server` (which cooks what is stale first) or
//! `cargo run -p rol-infrastructure -- [options]`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use log::error;
use rol_infrastructure::console::CONSOLE_HELP;
use rol_infrastructure::server::ConsoleSender;
use rol_infrastructure::{Config, Server, SystemClock, load_region, load_tables};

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

/// The game master's console (D9 (iii)): every line typed on the standard input is a command,
/// carried out by the tick loop; its answer is logged there. On a thread of its own.
fn read_console(console: ConsoleSender) {
    log::info!("{CONSOLE_HELP}");
    let reader = std::thread::Builder::new()
        .name("rol-console".into())
        .spawn(move || {
            for line in std::io::stdin().lines() {
                let Ok(line) = line else { break };
                match rol_infrastructure::console::parse(&line) {
                    None => {}
                    Some(Err(reason)) => log::warn!("{reason}"),
                    Some(Ok(command)) => {
                        if console.send(command).is_none() {
                            break;
                        }
                    }
                }
            }
        });
    if let Err(error) = reader {
        log::warn!("no console: {error}");
    }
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
    let tables = match load_tables() {
        Ok(tables) => tables,
        Err(reason) => {
            error!("cannot read the combat tables: {reason}");
            return ExitCode::FAILURE;
        }
    };
    match Server::start(&config, region, &tables, SystemClock::new()) {
        Ok(server) => {
            read_console(server.console_sender());
            server.wait();
            ExitCode::SUCCESS
        }
        Err(reason) => {
            error!("{reason}");
            ExitCode::FAILURE
        }
    }
}
