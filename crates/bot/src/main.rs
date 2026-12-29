//! The bot program (milestone 13, D12): `cargo run -p rol-bot -- --count 20` connects twenty bots
//! that wander around the spawn, for the owner to watch in a window. Since milestone 14 they
//! predict their own walks as the game client does, on the region's ground loaded once and
//! shared (D14 (a)), optionally behind a simulated bad connection (D9).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use std::time::Duration;

use log::{error, info, warn};
use rol_bot::{Bot, Setup, SharedGround, SystemClock, Wanderer, load_ground, read_data_hash};
use rol_protocol::Conditions;

const USAGE: &str = "\
usage: cargo run -p rol-bot -- [options]

options:
  --server <address:port>  the server (default 127.0.0.1:7777)
  --count <n>              how many bots (default 1)
  --seed <n>               the seed of their goals (default 1)
  --name <prefix>          their names: <prefix>-1, <prefix>-2... (default bot)
  --radius <meters>        how far from the spawn they wander (default 30)
  --cooked <dir>           the cooked root, for the data hash and the ground (default
                           target/cooked)
  --groups <n>             groups the bots wander in, one around the center and the others on
                           a circle around it (default 1)
  --spread <meters>        how far the groups are from the center (default 400: beyond the
                           area of interest, 150 m and 20 m of hysteresis)
  --center <x>,<z>         the first group's center (default the spawn, 9,13)
  --fight                  pursue monsters and pick up their drops
  --restless               a new goal every 0.5 to 1 s instead of once arrived (a crowd
                           clicking at a player's pace)
  --simulate-latency <ms>  a simulated round trip, half each way (default 0: none)
  --simulate-jitter <ms>   a simulated jitter each way (default 0)
  --simulate-loss <%>      a simulated share of lost segments each way (default 0)";

struct Options {
    server: SocketAddr,
    count: u32,
    seed: u32,
    name: String,
    radius: f32,
    cooked: PathBuf,
    latency: u64,
    jitter: u64,
    loss: f64,
    groups: u32,
    spread: f32,
    center: (f32, f32),
    restless: bool,
    fight: bool,
}

impl Options {
    /// The center of the group of bot `index` (from 1): the first group around the center, the
    /// others evenly on a circle of `spread` around it.
    fn group_center(&self, index: u32) -> (f32, f32) {
        let group = (index - 1) % self.groups.max(1);
        if group == 0 {
            return self.center;
        }
        let others = self.groups - 1;
        let angle = std::f32::consts::TAU * (group - 1) as f32 / others as f32;
        (
            self.center.0 + self.spread * angle.cos(),
            self.center.1 + self.spread * angle.sin(),
        )
    }
}

fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("crates/bot is two levels below the workspace root")
}

fn parse(arguments: &[String]) -> Result<Options, String> {
    let mut options = Options {
        server: SocketAddr::from(([127, 0, 0, 1], 7777)),
        count: 1,
        seed: 1,
        name: "bot".into(),
        radius: 30.0,
        cooked: workspace_root().join("target").join("cooked"),
        latency: 0,
        jitter: 0,
        loss: 0.0,
        groups: 1,
        spread: 400.0,
        center: (9.0, 13.0),
        restless: false,
        fight: false,
    };
    let mut arguments = arguments.iter();
    while let Some(option) = arguments.next() {
        if option == "--fight" {
            options.fight = true;
            continue;
        }
        if option == "--restless" {
            options.restless = true;
            continue;
        }
        let value = arguments
            .next()
            .ok_or_else(|| format!("{option} needs a value\n{USAGE}"))?;
        let bad = || format!("{option}: {value:?} is not a valid value");
        match option.as_str() {
            "--server" => options.server = value.parse().map_err(|_| bad())?,
            "--count" => options.count = value.parse().map_err(|_| bad())?,
            "--seed" => options.seed = value.parse().map_err(|_| bad())?,
            "--name" => options.name = value.clone(),
            "--radius" => options.radius = value.parse().map_err(|_| bad())?,
            "--cooked" => options.cooked = PathBuf::from(value),
            "--groups" => options.groups = value.parse().map_err(|_| bad())?,
            "--spread" => options.spread = value.parse().map_err(|_| bad())?,
            "--center" => {
                let (x, z) = value.split_once(',').ok_or_else(bad)?;
                options.center = (
                    x.trim().parse().map_err(|_| bad())?,
                    z.trim().parse().map_err(|_| bad())?,
                );
            }
            "--simulate-latency" => options.latency = value.parse().map_err(|_| bad())?,
            "--simulate-jitter" => options.jitter = value.parse().map_err(|_| bad())?,
            "--simulate-loss" => {
                let percent: f64 = value.parse().map_err(|_| bad())?;
                if !(0.0..=100.0).contains(&percent) {
                    return Err(bad());
                }
                options.loss = percent / 100.0;
            }
            other => return Err(format!("unknown option {other}\n{USAGE}")),
        }
    }
    Ok(options)
}

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let options = match parse(&arguments) {
        Ok(options) => options,
        Err(reason) => {
            error!("{reason}");
            return ExitCode::FAILURE;
        }
    };
    let data_hash = match read_data_hash(&options.cooked) {
        Ok(hash) => hash,
        Err(reason) => {
            error!("cannot read the data hash: {reason}");
            return ExitCode::FAILURE;
        }
    };
    let tables_root = workspace_root().join("assets").join("tables");
    let tables_hash = match rol_data::Tables::read_with(rol_sim::TICK, |file| {
        std::fs::read(tables_root.join(file))
    }) {
        Ok(tables) => tables.hash(),
        Err(reason) => {
            error!("cannot read the combat tables: {reason}");
            return ExitCode::FAILURE;
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_io()
        .enable_time()
        .build()
    {
        Ok(runtime) => runtime,
        Err(reason) => {
            error!("cannot start the runtime: {reason}");
            return ExitCode::FAILURE;
        }
    };
    info!(
        "loading the region's ground from {}",
        options.cooked.display()
    );
    let ground: SharedGround = match load_ground(&options.cooked) {
        Ok(cells) => Arc::new(cells),
        Err(reason) => {
            error!("cannot load the ground: {reason}");
            return ExitCode::FAILURE;
        }
    };
    let conditions = (options.latency > 0 || options.jitter > 0 || options.loss > 0.0).then(|| {
        Conditions::new(
            Duration::from_millis(options.latency),
            Duration::from_millis(options.jitter),
            options.loss,
            u64::from(options.seed),
        )
    });
    let clock = Arc::new(SystemClock::new());
    let options = Arc::new(options);
    runtime.block_on(async {
        let bots: Vec<_> = (1..=options.count)
            .map(|index| {
                let options = Arc::clone(&options);
                let setup = Setup {
                    conditions: conditions
                        .map(|conditions| conditions.with_seed(conditions.seed ^ u64::from(index))),
                    ground: Some(Arc::clone(&ground)),
                    clock: Arc::clone(&clock) as Arc<dyn rol_bot::Clock>,
                    ..Setup::direct()
                };
                tokio::spawn(async move {
                    let name = format!("{}-{index}", options.name);
                    let bot =
                        match Bot::join_with(options.server, &name, data_hash, tables_hash, setup)
                            .await
                        {
                            Ok(bot) => bot,
                            Err(reason) => {
                                warn!("{name} could not join: {reason}");
                                return;
                            }
                        };
                    if options.fight {
                        info!("{name} joined as player {}, looking for monsters", bot.id());
                        bot.fight();
                    } else {
                        let center = options.group_center(index);
                        info!(
                            "{name} joined as player {}, wandering around ({:.0}, {:.0})",
                            bot.id(),
                            center.0,
                            center.1
                        );
                        let seed = options.seed.wrapping_mul(1000).wrapping_add(index);
                        let wanderer = if options.restless {
                            Wanderer::restless(seed, center, options.radius, (10, 20))
                        } else {
                            Wanderer::new(seed, center, options.radius)
                        };
                        bot.set_wanderer(Some(wanderer));
                    }
                    bot.drive().await;
                    info!("{name}: the connection closed");
                })
            })
            .collect();
        for bot in bots {
            let _ = bot.await;
        }
    });
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    /// The program's options (milestone 14): groups, their spread and center, the restless pace
    /// and the simulated network; bad values named.
    #[test]
    fn the_options_are_read() {
        let options = parse(&arguments(
            "--count 8 --groups 3 --spread 200 --center 10,20 --restless --fight --simulate-latency 150 \
             --simulate-jitter 20 --simulate-loss 2",
        ))
        .expect("valid");
        assert_eq!((options.count, options.groups), (8, 3));
        assert_eq!((options.spread, options.center), (200.0, (10.0, 20.0)));
        assert!(options.restless);
        assert!(options.fight);
        assert_eq!(
            (options.latency, options.jitter, options.loss),
            (150, 20, 0.02)
        );
        assert!(parse(&arguments("--simulate-loss 150")).is_err());
        assert!(parse(&arguments("--center 10")).is_err());
        assert!(parse(&arguments("--groups")).is_err());
    }

    /// Bots go round the groups: the first around the center, the others evenly on a circle of
    /// the spread around it.
    #[test]
    fn bots_are_spread_over_their_groups() {
        let options = parse(&arguments("--groups 5 --spread 400 --center 9,13")).expect("valid");
        assert_eq!(options.group_center(1), (9.0, 13.0));
        assert_eq!(options.group_center(6), (9.0, 13.0), "round and round");
        let others: Vec<(f32, f32)> = (2..=5).map(|index| options.group_center(index)).collect();
        for &(x, z) in &others {
            let distance = ((x - 9.0).powi(2) + (z - 13.0).powi(2)).sqrt();
            assert!((distance - 400.0).abs() < 1e-3, "({x}, {z})");
        }
        // four groups a quarter turn apart
        assert!((others[0].0 - 409.0).abs() < 1e-3 && (others[0].1 - 13.0).abs() < 1e-3);
        assert!((others[2].0 + 391.0).abs() < 1e-3);
        let single = parse(&[]).expect("defaults");
        assert_eq!(single.group_center(7), single.center);
    }
}
