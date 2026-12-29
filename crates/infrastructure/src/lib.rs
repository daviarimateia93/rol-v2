//! The server (milestone 13): the network, the translation between messages and the domain,
//! the tick loop, logs, metrics and configuration, around the domain of `rol-server`
//! (docs/CONVENTIONS.md, section 4). An executable (`main.rs`) and this library, which its
//! tests and the end-to-end test start in their own process.

pub mod clock;
pub mod config;
pub mod connection;
pub mod console;
pub mod metrics;
pub mod outbox;
pub mod rate;
pub mod region;
pub mod scheduler;
pub mod server;
pub mod test_region;
pub mod tick_loop;

pub use clock::{Clock, ManualClock, SystemClock};
pub use config::Config;
pub use region::{LoadedRegion, load_region};
pub use server::{Server, StartError};

/// Reads the authored combat tables before the server starts.
pub fn load_tables() -> Result<rol_data::Tables, rol_data::TableError> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/infrastructure is two levels below the workspace root")
        .join("assets")
        .join("tables");
    rol_data::Tables::read_with(rol_sim::TICK, |file| std::fs::read(root.join(file)))
}
