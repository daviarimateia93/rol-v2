//! Project automation, run through the `cargo xtask` alias (`.cargo/config.toml`).
//!
//! `cargo xtask check` is the single gate an agent or a human must pass before calling
//! work done: formatting, clippy with warnings as errors, tests and the architecture rules.
//! It runs every step and reports all failures at once, so one run shows everything to fix.

// this crate is a command-line tool: printing is its job
#![allow(clippy::print_stdout, clippy::print_stderr)]

mod architecture;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "\
usage: cargo xtask <command>

commands:
  check          format, clippy (warnings = errors), tests and architecture rules
  check --quick  the same without tests
  arch           only the architecture rules";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let quick = args.iter().any(|arg| arg == "--quick");
    match args.first().map(String::as_str) {
        Some("check") => check(quick),
        Some("arch") => finish(&[("architecture", run_architecture())]),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::FAILURE
        }
    }
}

fn check(quick: bool) -> ExitCode {
    let mut results = vec![
        ("format", cargo(&["fmt", "--all", "--check"])),
        (
            "clippy",
            cargo(&[
                "clippy",
                "--workspace",
                "--all-targets",
                "--quiet",
                "--",
                "-D",
                "warnings",
            ]),
        ),
    ];
    if !quick {
        results.push(("tests", cargo(&["test", "--workspace", "--quiet"])));
    }
    results.push(("architecture", run_architecture()));
    finish(&results)
}

fn run_architecture() -> bool {
    println!("==> architecture rules");
    let violations = architecture::check(&workspace_root());
    for violation in &violations {
        eprintln!("{violation}");
    }
    violations.is_empty()
}

fn finish(results: &[(&str, bool)]) -> ExitCode {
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
