//! The server's configuration (milestone 13, D10 (α)): command-line options with defaults,
//! parsed by hand as the client's are. A file comes when the options grow (the database,
//! milestone 30; deployment, milestone 33).

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

/// The port the server listens on by default.
pub const DEFAULT_PORT: u16 = 7777;

/// The limits on what a client may do (D8, D18), each an option with a default.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    /// The most players in the space.
    pub capacity: usize,
    /// The most connections open at once, those still in their handshake included, so a flood
    /// of half-open connections cannot exhaust the server before the space is full.
    pub max_connections: usize,
    /// The longest message a client may send, in bytes (its messages are a few bytes).
    pub max_message_bytes: u32,
    /// Messages a client may send per second, on average.
    pub messages_per_second: u32,
    /// Messages a client may send at once, in a burst.
    pub message_burst: u32,
    /// The time a client has to send its preamble and its `Hello`.
    pub handshake_timeout: Duration,
    /// The longest a client may stay silent (it sends `KeepAlive` when it has nothing to say).
    pub idle_timeout: Duration,
    /// The most bytes waiting to be written to one client before it is disconnected.
    pub outgoing_queue_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            capacity: 500,
            max_connections: 532,
            max_message_bytes: 1024,
            messages_per_second: 30,
            message_burst: 30,
            handshake_timeout: Duration::from_secs(5),
            idle_timeout: Duration::from_secs(30),
            outgoing_queue_bytes: 64 * 1024,
        }
    }
}

/// Each client's area of interest (milestone 14, D2 (b) with (ii)): a player comes into a
/// client's view within `radius` of its player, and goes out of it beyond `radius` plus
/// `hysteresis`, so a player walking along the edge does not come and go every tick. Data,
/// provisional (docs/PLAN.md, section 1: ~150 m).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AreaOfInterest {
    pub radius: f32,
    pub hysteresis: f32,
}

impl Default for AreaOfInterest {
    fn default() -> Self {
        Self {
            radius: 150.0,
            hysteresis: 20.0,
        }
    }
}

/// Everything the server is started with.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Where it listens: only this machine by default (D18), since a game master is a name
    /// without a password until accounts exist (milestone 30).
    pub listen: SocketAddr,
    /// The cooked root (`target/cooked/` by default), where the region is read.
    pub cooked_root: PathBuf,
    /// The names allowed to send game master orders from the game (D9 (iii)); none by default.
    pub game_masters: Vec<String>,
    /// Local fixture overrides as NAME=PROFILE pairs. An empty list uses Strength for every join.
    pub test_profiles: Vec<String>,
    pub limits: Limits,
    /// Each client's area of interest.
    pub area_of_interest: AreaOfInterest,
    /// Seed for the domain's deterministic combat and monster rolls.
    pub seed: u64,
}

impl Config {
    /// The defaults, reading the region under `cooked_root`.
    pub fn new(cooked_root: PathBuf) -> Self {
        Self {
            listen: SocketAddr::from(([127, 0, 0, 1], DEFAULT_PORT)),
            cooked_root,
            game_masters: Vec::new(),
            test_profiles: Vec::new(),
            limits: Limits::default(),
            area_of_interest: AreaOfInterest::default(),
            seed: 1,
        }
    }

    /// The configuration from the command line's arguments (the program's name not included),
    /// over the defaults. `--capacity` alone also moves the connections' cap to the capacity
    /// plus 32, unless `--max-connections` is given.
    pub fn parse(arguments: &[String], cooked_root: PathBuf) -> Result<Self, String> {
        let mut config = Self::new(cooked_root);
        let mut max_connections = None;
        let mut arguments = arguments.iter();
        while let Some(option) = arguments.next() {
            let mut value = || {
                arguments
                    .next()
                    .ok_or_else(|| format!("{option} needs a value"))
            };
            let limits = &mut config.limits;
            match option.as_str() {
                "--listen" => config.listen = parsed(option, value()?)?,
                "--cooked" => config.cooked_root = PathBuf::from(value()?),
                "--seed" => config.seed = parsed(option, value()?)?,
                "--test-profile" => config.test_profiles.push(value()?.clone()),
                "--game-master" => {
                    let name = value()?;
                    if rol_server::PlayerName::new(name).is_err() {
                        return Err(format!(
                            "--game-master: {name:?} is not a player's name (1 to 24 ASCII \
                             letters, digits, _ or -)"
                        ));
                    }
                    config.game_masters.push(name.clone());
                }
                "--capacity" => limits.capacity = parsed(option, value()?)?,
                "--max-connections" => max_connections = Some(parsed(option, value()?)?),
                "--max-message-bytes" => limits.max_message_bytes = parsed(option, value()?)?,
                "--messages-per-second" => {
                    let rate = parsed(option, value()?)?;
                    limits.messages_per_second = rate;
                    limits.message_burst = rate;
                }
                "--handshake-timeout-ms" => {
                    limits.handshake_timeout = Duration::from_millis(parsed(option, value()?)?)
                }
                "--idle-timeout-ms" => {
                    limits.idle_timeout = Duration::from_millis(parsed(option, value()?)?)
                }
                "--outgoing-queue-bytes" => limits.outgoing_queue_bytes = parsed(option, value()?)?,
                other => return Err(format!("unknown option {other}\n{USAGE}")),
            }
        }
        config.limits.max_connections = max_connections.unwrap_or(config.limits.capacity + 32);
        Ok(config)
    }
}

fn parsed<T: std::str::FromStr>(option: &str, value: &str) -> Result<T, String> {
    value
        .parse()
        .map_err(|_| format!("{option}: {value:?} is not a valid value"))
}

pub const USAGE: &str = "\
usage: rol-infrastructure [options]   (or: cargo xtask server [options])

options:
  --listen <address:port>       where to listen (default 127.0.0.1:7777: this machine only)
  --cooked <dir>                the cooked root holding the region (default target/cooked)
  --seed <n>                    seed for deterministic monster and combat rolls (default 1)
  --game-master <name>          a name allowed to send game master orders from the game
                                (repeatable; none by default)
  --test-profile <name=profile> local-only Strength or Mobility override (repeatable)
  --capacity <n>                the most players (default 500)
  --max-connections <n>         the most open connections, handshakes included (default
                                capacity + 32)
  --max-message-bytes <n>       the longest message from a client (default 1024)
  --messages-per-second <n>     a client's message rate and burst (default 30)
  --handshake-timeout-ms <ms>   time for the preamble and Hello (default 5000)
  --idle-timeout-ms <ms>        the longest silence from a client (default 30000)
  --outgoing-queue-bytes <n>    bytes waiting for a client before it is dropped (default 65536)";

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn the_defaults_listen_on_this_machine_with_no_game_master() {
        let config = Config::parse(&[], PathBuf::from("cooked")).expect("valid");
        assert_eq!(config.listen, "127.0.0.1:7777".parse().expect("an address"));
        assert!(config.game_masters.is_empty());
        assert_eq!(config.limits, Limits::default());
        assert_eq!(config.limits.max_connections, 532);
    }

    #[test]
    fn options_override_the_defaults() {
        let config = Config::parse(
            &args(
                "--listen 0.0.0.0:9000 --cooked /tmp/c --game-master Owner --game-master gm2 \
                 --capacity 10 --max-message-bytes 512 --messages-per-second 5 \
                 --handshake-timeout-ms 200 --idle-timeout-ms 300 --outgoing-queue-bytes 4096",
            ),
            PathBuf::from("cooked"),
        )
        .expect("valid");
        assert_eq!(config.listen, "0.0.0.0:9000".parse().expect("an address"));
        assert_eq!(config.cooked_root, PathBuf::from("/tmp/c"));
        assert_eq!(config.game_masters, ["Owner", "gm2"]);
        let limits = &config.limits;
        assert_eq!((limits.capacity, limits.max_connections), (10, 42));
        assert_eq!(limits.max_message_bytes, 512);
        assert_eq!((limits.messages_per_second, limits.message_burst), (5, 5));
        assert_eq!(limits.handshake_timeout, Duration::from_millis(200));
        assert_eq!(limits.idle_timeout, Duration::from_millis(300));
        assert_eq!(limits.outgoing_queue_bytes, 4096);
    }

    #[test]
    fn bad_options_are_refused_with_a_reason() {
        for bad in [
            "--capacity",
            "--capacity many",
            "--listen nowhere",
            "--fast",
        ] {
            assert!(Config::parse(&args(bad), PathBuf::new()).is_err(), "{bad}");
        }
    }
}
