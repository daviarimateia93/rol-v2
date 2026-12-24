//! Validates every `.wgsl` file in `crates/client/shaders` with naga, the same
//! shader compiler wgpu uses at runtime. A shader error then shows up in
//! `cargo test` (with file, line and column) instead of as a crash when the
//! game creates the pipeline. No GPU or window needed.
//!
//! A shader that says `needs common.wgsl` is validated with `common.wgsl` prepended, as
//! the renderer builds it (milestone 8: WGSL has no #include); `common.wgsl` alone too.

use std::path::Path;

/// The marker of a shader built after `common.wgsl`.
const NEEDS_COMMON: &str = "needs common.wgsl";

fn validate(path: &Path) -> Result<(), String> {
    let mut source =
        std::fs::read_to_string(path).map_err(|error| format!("cannot read: {error}"))?;
    let path_text = path.display().to_string();
    if source.contains(NEEDS_COMMON) {
        let common = path.with_file_name("common.wgsl");
        let common = std::fs::read_to_string(&common)
            .map_err(|error| format!("cannot read {}: {error}", common.display()))?;
        source = common + &source;
    }

    let module = naga::front::wgsl::parse_str(&source)
        .map_err(|error| error.emit_to_string_with_path(&source, &path_text))?;

    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    )
    .validate(&module)
    .map_err(|error| error.emit_to_string_with_path(&source, &path_text))?;
    Ok(())
}

#[test]
fn every_shader_is_valid_wgsl() {
    let shader_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
    let mut checked = 0;
    let mut failures = Vec::new();

    for entry in std::fs::read_dir(&shader_dir).expect("shaders directory is missing") {
        let path = entry.expect("cannot list shaders").path();
        if path
            .extension()
            .is_some_and(|extension| extension == "wgsl")
        {
            checked += 1;
            if let Err(report) = validate(&path) {
                failures.push(report);
            }
        }
    }

    assert!(
        checked > 0,
        "no .wgsl files found in {}",
        shader_dir.display()
    );
    assert!(
        failures.is_empty(),
        "invalid shaders:\n{}",
        failures.join("\n")
    );
}
