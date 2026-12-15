//! Project automation, run through the `cargo xtask` alias (`.cargo/config.toml`).
//!
//! `cargo xtask check` is the single gate an agent or a human must pass before calling
//! work done: formatting, clippy with warnings as errors (for this machine and for the other
//! target platforms), tests and the architecture rules. It runs every step and reports all
//! failures at once, so one run shows everything to fix.
//!
//! `cargo xtask worktree <branch>` prepares a working copy for one more agent (docs/CONVENTIONS.md,
//! section 13).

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
  arch           only the architecture rules
  worktree <branch>
                 new git worktree in .claude/worktrees/<branch>, on a new branch from
                 origin/main, with the build cache cloned where the filesystem can do it
                 instantly (macOS APFS; Linux btrfs or xfs)";

/// Where agents' worktrees live, as path components: inside the project, so the agent's shell can `cd`
/// into it and its file tools need no extra permission. Ignored by git.
const WORKTREES_DIR: [&str; 2] = [".claude", "worktrees"];

fn worktrees_dir() -> PathBuf {
    WORKTREES_DIR
        .iter()
        .fold(workspace_root(), |path, part| path.join(part))
}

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
        Some("worktree") => match args.get(1) {
            Some(branch) => create_worktree(branch),
            None => {
                eprintln!("{USAGE}");
                ExitCode::FAILURE
            }
        },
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
        if let Some(passed) = run_guard_tests() {
            results.push(("agent git guard".to_string(), passed));
        }
    }
    results.push(("architecture".to_string(), run_architecture()));
    finish(&results)
}

/// Runs the git guard's test cases (.claude/hooks), which need bash and jq. Returns `None` where they
/// are missing (typically Windows without Git Bash): the guard cannot run there either.
fn run_guard_tests() -> Option<bool> {
    let script = workspace_root()
        .join(".claude")
        .join("hooks")
        .join("test-guard-git.sh");
    if cfg!(windows) {
        // Command would find the WSL `bash` in System32 before Git Bash; the guard itself runs in Git Bash
        println!(
            "==> agent git guard: skipped on Windows (run .claude/hooks/test-guard-git.sh in Git Bash)"
        );
        return None;
    }
    let available = |program: &str| {
        Command::new(program)
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
    };
    if !script.exists() || !available("bash") || !available("jq") {
        println!("==> agent git guard: skipped (needs bash and jq)");
        return None;
    }
    println!("==> agent git guard tests");
    let output = match Command::new("bash")
        .arg(&script)
        .current_dir(workspace_root())
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            println!("==> agent git guard: skipped (could not run bash: {error})");
            return None;
        }
    };
    let report = String::from_utf8_lossy(&output.stdout);
    // print only the wrong cases and the total, not every passing line
    for line in report
        .lines()
        .filter(|line| line.starts_with("WRONG") || line.starts_with("wrong:"))
    {
        println!("    {line}");
    }
    if !output.status.success() {
        eprintln!("{}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Some(output.status.success())
}

/// `cargo xtask worktree <branch>`: a working copy for one more agent, inside the project.
fn create_worktree(branch: &str) -> ExitCode {
    let root = workspace_root();
    let path = worktrees_dir().join(branch);
    if path.exists() {
        eprintln!("{} already exists", path.display());
        return ExitCode::FAILURE;
    }
    let git = |args: &[&str]| {
        println!("==> git {}", args.join(" "));
        Command::new("git")
            .args(args)
            .current_dir(&root)
            .status()
            .is_ok_and(|status| status.success())
    };
    let path_text = path.to_string_lossy().to_string();
    if !git(&["fetch", "--quiet", "origin"])
        // --no-track: the task branch must not track origin/main, or `git pull` and a bare `git push`
        // would talk to main
        || !git(&[
            "worktree",
            "add",
            "--no-track",
            "-b",
            branch,
            &path_text,
            "origin/main",
        ])
    {
        return ExitCode::FAILURE;
    }

    // Clone the build cache so the new copy does not rebuild every dependency from scratch (minutes
    // and ~2 GB). Only where the filesystem clones instantly and shares disk blocks until a file
    // changes: APFS on macOS (`cp -c`), btrfs or xfs on Linux (`cp --reflink=always`). Anywhere else
    // (ext4, NTFS) a real copy would be as slow as building, so the first build starts cold.
    let cache = root.join("target");
    let clone_args: Option<&[&str]> = if cfg!(target_os = "macos") {
        Some(&["-c", "-R"])
    } else if cfg!(target_os = "linux") {
        Some(&["-R", "--reflink=always"])
    } else {
        None
    };
    match clone_args {
        Some(args) if cache.exists() => {
            let target = path.join("target");
            let cloned = Command::new("cp")
                .args(args)
                .arg(&cache)
                .arg(&target)
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|status| status.success());
            if cloned {
                println!("==> build cache cloned");
            } else {
                // a failed clone may leave a partial cache behind: cargo would trust it
                let _ = std::fs::remove_dir_all(&target);
                println!(
                    "==> this filesystem cannot clone the build cache: the first build starts cold"
                );
            }
        }
        Some(_) => println!("==> no build cache to clone yet: the first build starts cold"),
        None => {
            println!("==> build cache cloning is not available here: the first build starts cold")
        }
    }
    worktree_ready(&path)
}

fn worktree_ready(path: &Path) -> ExitCode {
    println!();
    println!("ready: {}", path.display());
    println!("work there (cd into it), and remove it after the merge with:");
    println!("  git worktree remove {}", path.display());
    ExitCode::SUCCESS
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
