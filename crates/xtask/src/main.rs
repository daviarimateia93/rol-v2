//! Project automation, run through the `cargo xtask` alias (`.cargo/config.toml`).
//!
//! `cargo xtask check` is the single gate an agent or a human must pass before calling
//! work done: formatting, clippy with warnings as errors (for this machine and for the other
//! target platforms), tests and the architecture rules. It runs every step and reports all
//! failures at once, so one run shows everything to fix.

// this crate is a command-line tool: printing is its job
#![allow(clippy::print_stdout, clippy::print_stderr)]

mod architecture;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "\
usage: cargo xtask <command>

commands:
  check          format, clippy (warnings = errors) for every target platform, tests and
                 architecture rules
  check --quick  format, clippy for this machine only and architecture rules (no tests)
  arch           only the architecture rules";

/// The platforms the game ships on (docs/PLAN.md). Each must also be listed in
/// rust-toolchain.toml so rustup installs it. Clippy only checks, it never links, so this
/// works from any of the three machines without the other operating systems' SDKs.
const PLATFORM_TARGETS: [&str; 3] = [
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
    "x86_64-unknown-linux-gnu",
];

const CLIPPY: [&str; 7] = [
    "clippy",
    "--workspace",
    "--all-targets",
    "--quiet",
    "--",
    "-D",
    "warnings",
];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let quick = args.iter().any(|arg| arg == "--quick");
    match args.first().map(String::as_str) {
        Some("check") => check(quick),
        Some("arch") => finish(&[("architecture".to_string(), run_architecture())]),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::FAILURE
        }
    }
}

fn check(quick: bool) -> ExitCode {
    let mut results = vec![
        ("format".to_string(), cargo(&["fmt", "--all", "--check"])),
        ("clippy".to_string(), cargo(&CLIPPY)),
    ];
    if !quick {
        // code behind #[cfg(windows)] and friends is only checked when compiling for that platform
        let host = host_target();
        for target in PLATFORM_TARGETS
            .iter()
            .filter(|target| Some(**target) != host.as_deref())
        {
            let [subcommand, rest @ ..] = CLIPPY;
            let mut args = vec![subcommand, "--target", target];
            args.extend(rest);
            results.push((format!("clippy {target}"), cargo(&args)));
        }
        results.push((
            "tests".to_string(),
            cargo(&["test", "--workspace", "--quiet"]),
        ));
    }
    results.push(("architecture".to_string(), run_architecture()));
    finish(&results)
}

/// The target triple of this machine, from `rustc -vV` (the same rustc cargo uses).
fn host_target() -> Option<String> {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let output = Command::new(rustc)
        .arg("-vV")
        .current_dir(workspace_root())
        .output()
        .ok()?;
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .map(str::to_string)
}

fn run_architecture() -> bool {
    println!("==> architecture rules");
    let violations = architecture::check(&workspace_root());
    for violation in &violations {
        eprintln!("{violation}");
    }
    violations.is_empty()
}

fn finish(results: &[(String, bool)]) -> ExitCode {
    println!();
    for (name, passed) in results {
        println!("{} {name}", if *passed { "ok    " } else { "FAILED" });
    }
    if results.iter().all(|(_, passed)| *passed) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Runs `cargo <args>` from the workspace root, streaming its output. True on success.
fn cargo(args: &[&str]) -> bool {
    println!("==> cargo {}", args.join(" "));
    Command::new(cargo_program())
        .args(args)
        .current_dir(workspace_root())
        .status()
        .is_ok_and(|status| status.success())
}

/// The same cargo that launched us (cargo sets `CARGO`), so toolchain overrides keep working.
pub fn cargo_program() -> String {
    std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string())
}

pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("xtask lives in <root>/crates/xtask")
        .to_path_buf()
}
