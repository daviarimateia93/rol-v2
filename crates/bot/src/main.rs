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
}

fn parse(arguments: &[String]) -> Result<Options, String> {
    let mut options = Options {
        server: SocketAddr::from(([127, 0, 0, 1], 7777)),
        count: 1,
        seed: 1,
        name: "bot".into(),
        radius: 30.0,
        cooked: Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .expect("crates/bot is two levels below the workspace root")
            .join("target")
            .join("cooked"),
        latency: 0,
        jitter: 0,
        loss: 0.0,
    };
    let mut arguments = arguments.iter();
    while let Some(option) = arguments.next() {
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
                    let bot = match Bot::join_with(options.server, &name, data_hash, setup).await {
                        Ok(bot) => bot,
                        Err(reason) => {
                            warn!("{name} could not join: {reason}");
                            return;
                        }
                    };
                    let spawn = bot.observed().own_walk();
                    let center = spawn.map_or((9.0, 13.0), |walk| (walk.from.x, walk.from.z));
                    info!("{name} joined as player {}", bot.id());
                    let seed = options.seed.wrapping_mul(1000).wrapping_add(index);
                    bot.set_wanderer(Some(Wanderer::new(seed, center, options.radius)));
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
