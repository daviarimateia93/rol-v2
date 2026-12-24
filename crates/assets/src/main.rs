//! The cooker's program: `cargo xtask cook [--force]` runs it (milestone 9, D2 (c)).
//! Cooks what is stale under `target/cooked/`; `--force` cooks everything again.

use std::process::ExitCode;

use rol_assets::region::RegionDescription;

const USAGE: &str = "usage: cargo xtask cook [--force]";

fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let mut force = false;
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            "--force" => force = true,
            other => {
                log::error!("unknown argument {other:?}; {USAGE}");
                return ExitCode::FAILURE;
            }
        }
    }
    let root = rol_assets::cooked_root();
    match rol_assets::cook::cook_region(
        &root,
        rol_cooked::keys::REGION,
        &RegionDescription::test_region(),
        force,
    ) {
        Ok(cooked) => {
            log::info!(
                "region up to date in {}: {} cell(s) cooked{}",
                root.display(),
                cooked.cells,
                if cooked.horizon {
                    ", horizon map cooked"
                } else {
                    ""
                }
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            log::error!("{error}");
            ExitCode::FAILURE
        }
    }
}
