//! The optional CPU profiler (feature `profile-with-puffin`, docs/PLAN.md).
//!
//! The frame code is marked with `profiling::scope!("name")`: a *scope* records
//! when it starts and ends. Without a backend feature the macro expands to
//! nothing, so normal builds pay nothing. With `profile-with-puffin`, our scopes
//! **and wgpu's** (it uses the same `profiling` crate) are recorded by puffin, and
//! a small server streams them to `puffin_viewer`, which shows a timeline per frame.
//!
//! Run: `cargo run -p rol-client --features profile-with-puffin`, then
//! `puffin_viewer` (it connects to 127.0.0.1:8585 by default).

/// Turns scope recording on and starts the server. Keep the returned server
/// alive for as long as the program runs; `None` if the port could not be opened
/// (the game still runs, just without the profiler).
pub fn start() -> Option<puffin_http::Server> {
    profiling::puffin::set_scopes_on(true);
    // the local machine only: never reachable from the network
    let address = format!("127.0.0.1:{}", puffin_http::DEFAULT_PORT);
    match puffin_http::Server::new(&address) {
        Ok(server) => {
            log::info!("profiler: puffin server on {address}, connect with puffin_viewer");
            Some(server)
        }
        Err(error) => {
            log::error!("profiler: cannot start the puffin server on {address}: {error}");
            None
        }
    }
}
