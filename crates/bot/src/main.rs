//! The bot program (milestone 13, D12): `cargo run -p rol-bot -- --count 20` connects twenty bots
//! that wander around the spawn, for the owner to watch in a window.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use log::{error, info, warn};
use rol_bot::{Bot, Wanderer, read_data_hash};

const USAGE: &str = "\
usage: cargo run -p rol-bot -- [options]

options:
  --server <address:port>  the server (default 127.0.0.1:7777)
  --count <n>              how many bots (default 1)
  --seed <n>               the seed of their goals (default 1)
  --name <prefix>          their names: <prefix>-1, <prefix>-2... (default bot)
  --radius <meters>        how far from the spawn they wander (default 30)
  --cooked <dir>           the cooked root, for the data hash (default target/cooked)";

struct Options {
    server: SocketAddr,
    count: u32,
    seed: u32,
    name: String,
    radius: f32,
    cooked: PathBuf,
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
    let options = Arc::new(options);
    runtime.block_on(async {
        let bots: Vec<_> = (1..=options.count)
            .map(|index| {
                let options = Arc::clone(&options);
                tokio::spawn(async move {
                    let name = format!("{}-{index}", options.name);
                    let bot = match Bot::join(options.server, &name, data_hash).await {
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
                    bot.wander(&mut Wanderer::new(seed, center, options.radius))
                        .await;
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
