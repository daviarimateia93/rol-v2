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
