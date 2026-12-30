//! The cooker's program: `cargo xtask cook [--force]` runs it (milestone 9, D2 (c)).
//! Cooks what is stale under `target/cooked/` (the props, the textures for their use, the
//! impostors, then the region);
//! `--force` cooks everything again.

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
    // the props first: their cooked materials say how their textures are used (D2)
    let kinds = match rol_assets::prop_cook::cook_props(&rol_assets::asset_root(), &root, force) {
        Ok((kinds, cooked)) => {
            log::info!(
                "props up to date in {}: {} kind(s), {cooked} cooked",
                root.display(),
                kinds.len()
            );
            kinds
        }
        Err(error) => {
            log::error!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let character_materials = match rol_assets::character_cook::cook_characters(
        &rol_assets::asset_root(),
        &root,
        force,
    ) {
        Ok(materials) => materials,
        Err(error) => {
            log::error!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let uses = match rol_assets::texture_cook::plan_uses_for_materials(
        &root,
        &kinds,
        &character_materials,
    ) {
        Ok(uses) => uses,
        Err(error) => {
            log::error!("{error}");
            return ExitCode::FAILURE;
        }
    };
    match rol_assets::texture_cook::cook_textures(&rol_assets::asset_root(), &root, &uses, force) {
        Ok((textures, cooked)) => log::info!(
            "textures up to date in {}: {} texture(s), {cooked} cooked",
            root.display(),
            textures.len()
        ),
        Err(error) => {
            log::error!("{error}");
            return ExitCode::FAILURE;
        }
    }
    match rol_assets::impostor::cook_impostors(
        &root,
        &rol_assets::impostor::IMPOSTOR_SETTINGS,
        force,
    ) {
        Ok((kinds, baked)) => log::info!(
            "impostors up to date in {}: {} kind(s), {baked} baked",
            root.display(),
            kinds.len()
        ),
        Err(error) => {
            log::error!("{error}");
            return ExitCode::FAILURE;
        }
    }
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
                match (cooked.horizon, cooked.far_props) {
                    (true, true) => ", horizon map and far props cooked",
                    (true, false) => ", horizon map cooked",
                    (false, true) => ", far props cooked",
                    (false, false) => "",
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
