//! Project automation, run through the `cargo xtask` alias (`.cargo/config.toml`).
//!
//! `cargo xtask check` is the single gate an agent or a human must pass before calling
//! work done: formatting, clippy with warnings as errors (for this machine and for the other
//! target platforms), tests, the architecture rules and the milestone spec rules. It runs every step and reports all
//! failures at once, so one run shows everything to fix.
//!
//! `cargo xtask accept` runs the GPU acceptance tests of the milestones (`acceptance_...`, ignored by
//! the normal test run because they need a GPU).
//!
//! `cargo xtask cook` runs the cooker (`rol-assets`), which writes what is stale under
//! `target/cooked/`, and `cargo xtask run` cooks, then starts the client (milestone 9,
//! D2 (c)): the daily command, since the client only reads cooked data.
//!
//! `cargo xtask server` cooks, then starts the server (milestone 13), as `cargo xtask run` does
//! for the client.
//!
//! `cargo xtask stress` cooks, then runs the world stress scene (milestone 10, D11): the client
//! built in the release profile renders fixed views without a window and writes a report of
//! what a frame costs under `target/stress/`.
//!
//! `cargo xtask deny` runs `cargo-deny`'s advisories (the RustSec database, over the network); its
//! licenses, bans and sources run offline in `cargo xtask check` (milestone 13, D13 (c)).
//!
//! `cargo xtask worktree <branch>` prepares a working copy for one more agent, and
//! `cargo xtask worktree --prune` removes the copies of merged pull requests (docs/CONVENTIONS.md,
//! section 13).

// this crate is a command-line tool: printing is its job
#![allow(clippy::print_stdout, clippy::print_stderr)]

mod architecture;
mod module_layers;
mod prune;
mod specs;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "\
usage: cargo xtask <command>

commands:
  check          format, clippy (warnings = errors) for every target platform, tests,
                 cargo-deny's licenses, bans and sources (offline), architecture rules and
                 milestone spec rules
  check --quick  format, clippy for this machine only, cargo-deny (offline), architecture and
                 spec rules (no tests)
  deny           cargo-deny's advisories (the RustSec database, needs the network) and its
                 offline checks again: at the end of every milestone and when adding a dependency
  accept         the GPU acceptance tests (acceptance_..., need a GPU): render offscreen and
                 check pixels
  specs          only the milestone spec rules (docs/milestones)
  arch           only the architecture rules (between crates, and between the layers of a
                 crate's modules)
  cook [--force] the cooker: cooks what is stale under target/cooked (the region's cells,
                 its manifest and horizon map); --force cooks everything again
  run [args]     cooks, then runs the client with its arguments (cargo run -p rol-client)
  server [args]  cooks, then runs the server with its arguments (cargo run -p
                 rol-infrastructure); it listens on 127.0.0.1:7777 by default
  stress         cooks, then runs the world stress scene in the release profile: fixed views
                 without a window, measured; the report goes to target/stress/<commit>.md
  worktree <branch>
                 git worktree in .claude/worktrees/<branch> of the main copy: resumes the
                 branch if it already exists (locally or on origin), otherwise creates it from
                 origin/main; clones the build cache where the filesystem can do it instantly
                 (macOS APFS; Linux btrfs or xfs)
  worktree --prune
                 removes the worktrees in .claude/worktrees, and the local branches, of merged
                 pull requests (asked with gh): only a clean branch at exactly the merged commit,
                 never the worktree it runs in; anything else is kept and listed with the reason";

/// Where agents' worktrees live, as path components, inside the main copy (never inside another
/// worktree). Ignored by git.
const WORKTREES_DIR: [&str; 2] = [".claude", "worktrees"];

/// The main working copy: the parent of git's common directory, the same for every worktree.
fn main_copy_root() -> PathBuf {
    Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(workspace_root())
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| {
            let common_dir = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
            common_dir.parent().map(Path::to_path_buf)
        })
        .unwrap_or_else(workspace_root)
}

/// The platforms the game ships on (docs/PLAN.md). Each must also be listed in
/// rust-toolchain.toml so rustup installs it. Clippy only checks, it never links, so this
/// works from any of the three machines without the other operating systems' SDKs.
const PLATFORM_TARGETS: [&str; 3] = [
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
    "x86_64-unknown-linux-gnu",
];

/// Optional Cargo features linted on this machine only, so their code never rots while off by
/// default: (package, feature).
const FEATURES_TO_LINT: [(&str, &str); 1] = [("rol-client", "profile-with-puffin")];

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
        Some("accept") => accept(),
        Some("specs") => finish(&[("specs".to_string(), run_specs())]),
        Some("deny") => finish(&[("deny".to_string(), run_deny(&DENY_ALL))]),
        Some("cook") => exit_with(run_cargo(&cook_args(&args[1..]))),
        Some("run") => exit_with(run_cargo(&cook_args(&[])) && run_cargo(&client_args(&args[1..]))),
        Some("server") => {
            exit_with(run_cargo(&cook_args(&[])) && run_cargo(&server_args(&args[1..])))
        }
        Some("stress") => {
            exit_with(run_cargo(&cook_args(&[])) && run_cargo(&stress_args(&commit())))
        }
        Some("worktree") => match args.get(1).map(String::as_str) {
            Some("--prune") => prune::prune(),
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
        for (package, feature) in FEATURES_TO_LINT {
            let [subcommand, rest @ ..] = CLIPPY;
            let mut args = vec![subcommand, "--package", package, "--features", feature];
            args.extend(rest.iter().filter(|&&arg| arg != "--workspace"));
            results.push((
                format!("clippy {package} --features {feature}"),
                cargo(&args),
            ));
        }
        results.push((
            "tests".to_string(),
            cargo(&["test", "--workspace", "--quiet"]),
        ));
    }
    results.push(("deny".to_string(), run_deny(&DENY_OFFLINE)));
    results.push(("architecture".to_string(), run_architecture()));
    results.push(("specs".to_string(), run_specs()));
    finish(&results)
}

/// `cargo-deny`'s checks that need no network (milestone 13, D13 (c)): what a commit can break,
/// so the gate runs them every time. Only errors are printed: the duplicate versions the lock
/// already holds are warnings (`deny.toml`), shown by `cargo xtask deny`.
const DENY_OFFLINE: [&str; 8] = [
    "deny",
    "--offline",
    "--log-level",
    "error",
    "check",
    "licenses",
    "bans",
    "sources",
];

/// Every `cargo-deny` check, the advisories included (fetched from the RustSec database): what
/// the world can break overnight, run when a milestone ends and when a dependency is added.
const DENY_ALL: [&str; 3] = ["deny", "check", "all"];

/// The command that installs the `cargo-deny` this project's `deny.toml` is written for.
const DENY_INSTALL: &str = "cargo install cargo-deny --version 0.22.3 --locked";

/// Runs `cargo <deny args>`, after checking that `cargo-deny` is installed: when it is not, the
/// step fails naming the command that installs it (an external tool, not a "when installed" step).
fn run_deny(args: &[&str]) -> bool {
    let installed = Command::new(cargo_program())
        .args(["deny", "--version"])
        .current_dir(workspace_root())
        .output()
        .is_ok_and(|output| output.status.success());
    deny_step(installed, args)
}

/// The step itself: without `cargo-deny`, a failure naming the command that installs it.
fn deny_step(installed: bool, args: &[&str]) -> bool {
    if !installed {
        eprintln!("{}", deny_missing());
        return false;
    }
    cargo(args)
}

fn deny_missing() -> String {
    format!("cargo-deny is not installed; install it with: {DENY_INSTALL}")
}

/// `cargo xtask accept`: the GPU acceptance tests. They are `#[ignore]`d (the normal check may run
/// without a GPU), named `acceptance_...`, and live in the packages listed here.
fn accept() -> ExitCode {
    let results: Vec<(String, bool)> = ACCEPTANCE_PACKAGES
        .iter()
        .map(|package| {
            let filter = [
                "test",
                "--package",
                package,
                ACCEPTANCE_PREFIX,
                "--",
                "--ignored",
            ];
            // a renamed test would silently stop running: zero tests is a failure
            let found = count_tests(&filter);
            if found == Some(0) {
                eprintln!("no {ACCEPTANCE_PREFIX}... test found in {package}");
            }
            let passed = found.is_some_and(|count| count > 0) && cargo(&filter);
            (format!("acceptance {package}"), passed)
        })
        .collect();
    finish(&results)
}

const ACCEPTANCE_PREFIX: &str = "acceptance_";

/// How many tests `cargo <args> --list` names (`None` if it cannot even list them).
fn count_tests(args: &[&str]) -> Option<usize> {
    let output = Command::new(cargo_program())
        .args(args)
        .args(["--list", "--format", "terse"])
        .current_dir(workspace_root())
        .stderr(std::process::Stdio::inherit())
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    Some(count_listed_tests(&String::from_utf8_lossy(&output.stdout)))
}

/// Counts the `name: test` lines of a `cargo test -- --list --format terse` listing.
fn count_listed_tests(listing: &str) -> usize {
    listing
        .lines()
        .filter(|line| line.ends_with(": test"))
        .count()
}

/// The packages with GPU acceptance tests.
const ACCEPTANCE_PACKAGES: [&str; 1] = ["rol-client"];

/// `cargo xtask worktree <branch>`: a working copy for one more agent, inside the main copy.
fn create_worktree(branch: &str) -> ExitCode {
    let main_copy = main_copy_root();
    let path = WORKTREES_DIR
        .iter()
        .fold(main_copy.clone(), |path, part| path.join(part))
        .join(branch);
    if path.exists() {
        eprintln!("{} already exists", path.display());
        return ExitCode::FAILURE;
    }
    let git = |args: &[&str]| {
        println!("==> git {}", args.join(" "));
        Command::new("git")
            .args(args)
            .current_dir(&main_copy)
            .status()
            .is_ok_and(|status| status.success())
    };
    let exists = |reference: &str| {
        Command::new("git")
            .args(["rev-parse", "--verify", "--quiet", reference])
            .current_dir(&main_copy)
            .output()
            .is_ok_and(|output| output.status.success())
    };
    if !git(&["fetch", "--quiet", "origin"]) {
        return ExitCode::FAILURE;
    }
    let path_text = path.to_string_lossy().to_string();
    let remote_branch = format!("origin/{branch}");
    let added = if exists(&format!("refs/heads/{branch}")) {
        // resume a local branch (for example after the worktree was removed)
        git(&["worktree", "add", &path_text, branch])
    } else if exists(&format!("refs/remotes/{remote_branch}")) {
        // resume a branch that was already pushed: start from it and track it
        git(&[
            "worktree",
            "add",
            "--track",
            "-b",
            branch,
            &path_text,
            &remote_branch,
        ])
    } else {
        // a new task: from origin/main, without tracking it (or `git pull` and a bare `git push`
        // would talk to main)
        git(&[
            "worktree",
            "add",
            "--no-track",
            "-b",
            branch,
            &path_text,
            "origin/main",
        ])
    };
    if !added {
        return ExitCode::FAILURE;
    }
    clone_build_cache(&main_copy.join("target"), &path.join("target"));
    worktree_ready(&path)
}

/// Clones the build cache so a new worktree does not rebuild every dependency from scratch (minutes
/// and ~2 GB). Only where the filesystem clones instantly and shares disk blocks until a file changes:
/// APFS on macOS (`cp -c`), btrfs or xfs on Linux (`cp --reflink=always`). File times are kept (cargo
/// compares them with the sources' times; macOS `cp -c` keeps them, GNU cp needs `--preserve`).
/// Note: on a macOS volume that is not APFS, `cp -c` silently falls back to a full copy.
/// Anywhere else (ext4, NTFS) the first build starts cold.
fn clone_build_cache(cache: &Path, target: &Path) {
    let clone_args: Option<&[&str]> = if cfg!(target_os = "macos") {
        Some(&["-c", "-R"])
    } else if cfg!(target_os = "linux") {
        Some(&["-R", "--reflink=always", "--preserve=timestamps"])
    } else {
        None
    };
    let Some(args) = clone_args else {
        println!("==> build cache cloning is not available here: the first build starts cold");
        return;
    };
    if !cache.exists() {
        println!("==> no build cache to clone yet: the first build starts cold");
        return;
    }
    let cloned = Command::new("cp")
        .args(args)
        .arg(cache)
        .arg(target)
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if cloned {
        println!("==> build cache cloned");
    } else {
        // a failed clone may leave a partial cache behind: cargo would trust it
        let _ = std::fs::remove_dir_all(target);
        println!("==> this filesystem cannot clone the build cache: the first build starts cold");
    }
}

fn worktree_ready(path: &Path) -> ExitCode {
    println!();
    println!("ready: {}", path.display());
    println!(
        "start a Claude Code session there (cd into it, then `claude`), or pass this path to an"
    );
    println!(
        "agent that prefixes its commands with `cd <path> &&`; remove it after the merge with:"
    );
    println!("  git worktree remove {}", path.display());
    println!("(or let `cargo xtask worktree --prune` do it once the pull request is merged)");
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
    let root = workspace_root();
    let mut violations = architecture::check(&root);
    // inside crates: the layers between a crate's modules
    violations.extend(module_layers::check(&root));
    for violation in &violations {
        eprintln!("{violation}");
    }
    violations.is_empty()
}

fn run_specs() -> bool {
    println!("==> milestone spec rules");
    let problems = specs::check(&workspace_root());
    for problem in &problems {
        eprintln!("{problem}");
    }
    problems.is_empty()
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

/// `cargo` arguments that run the cooker's program with `arguments`, in the dev profile
/// (milestone 9, D2: `[profile.dev.package."*"]` already optimizes the dependencies, and the
/// cooker, the client and the tests then share their build artifacts).
fn cook_args(arguments: &[String]) -> Vec<String> {
    let mut args = ["run", "--quiet", "--package", "rol-assets", "--"]
        .map(String::from)
        .to_vec();
    args.extend_from_slice(arguments);
    args
}

/// `cargo` arguments that run the client with `arguments` (a leading `--`, as in
/// `cargo xtask run -- --frames 3`, is dropped: the client's arguments follow it).
fn client_args(arguments: &[String]) -> Vec<String> {
    let mut args = ["run", "--package", "rol-client", "--"]
        .map(String::from)
        .to_vec();
    let arguments = match arguments.split_first() {
        Some((first, rest)) if first == "--" => rest,
        _ => arguments,
    };
    args.extend_from_slice(arguments);
    args
}

/// `cargo` arguments that run the server with `arguments` (milestone 13), as [`client_args`]
/// runs the client.
fn server_args(arguments: &[String]) -> Vec<String> {
    let mut args = ["run", "--package", "rol-infrastructure", "--"]
        .map(String::from)
        .to_vec();
    let arguments = match arguments.split_first() {
        Some((first, rest)) if first == "--" => rest,
        _ => arguments,
    };
    args.extend_from_slice(arguments);
    args
}

/// `cargo` arguments that run the world stress scene (milestone 10, D11 (i)): the client in the
/// **release** profile (what a player runs: the dev profile builds our own code at
/// `opt-level = 1`, which overstates its CPU cost), writing its report to
/// `target/stress/<commit>.md` (relative to the workspace root, where cargo runs it).
fn stress_args(commit: &str) -> Vec<String> {
    let report = Path::new("target")
        .join("stress")
        .join(format!("{commit}.md"));
    [
        "run",
        "--release",
        "--package",
        "rol-client",
        "--",
        "--stress",
        &report.to_string_lossy(),
        "--commit",
        commit,
    ]
    .map(String::from)
    .to_vec()
}

/// The commit measured: git's short hash of `HEAD`, with `-dirty` when the working copy has
/// changes, or `unknown` without git.
fn commit() -> String {
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(workspace_root())
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    match git(&["rev-parse", "--short", "HEAD"]) {
        Some(hash) => match git(&["status", "--porcelain"]) {
            Some(changes) if changes.is_empty() => hash,
            _ => format!("{hash}-dirty"),
        },
        None => "unknown".to_owned(),
    }
}

/// Runs `cargo <args>` (owned) from the workspace root.
fn run_cargo(args: &[String]) -> bool {
    cargo(&args.iter().map(String::as_str).collect::<Vec<_>>())
}

fn exit_with(passed: bool) -> ExitCode {
    if passed {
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

/// The workspace this run belongs to. Read at run time (`cargo run` sets `CARGO_MANIFEST_DIR` to
/// the xtask crate being run): a path fixed at compile time would point to another copy when a
/// worktree reuses a cloned build cache.
pub fn workspace_root() -> PathBuf {
    let manifest_dir = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    manifest_dir
        .ancestors()
        .nth(2)
        .expect("xtask lives in <root>/crates/xtask")
        .to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_root_is_the_workspace_being_run() {
        let root = workspace_root();
        let manifest =
            std::fs::read_to_string(root.join("Cargo.toml")).expect("workspace Cargo.toml");
        assert!(manifest.contains("[workspace]"));
        let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
        assert_eq!(here, root.join("crates").join("xtask"));
    }

    /// `[check: xtask cook and run tests]`: `cook` runs the cooker's program with its
    /// arguments, in the dev profile (no `--release`); `run` cooks, then runs the client with
    /// its arguments passed through.
    #[test]
    fn cook_and_run_start_the_cooker_and_the_client() {
        let strings = |args: &[&str]| args.iter().map(|&arg| arg.to_owned()).collect::<Vec<_>>();
        assert_eq!(
            cook_args(&strings(&["--force"])),
            strings(&["run", "--quiet", "--package", "rol-assets", "--", "--force"])
        );
        assert!(!cook_args(&[]).iter().any(|arg| arg == "--release"));
        assert_eq!(
            client_args(&strings(&["--frames", "3", "--capture", "a.bmp"])),
            strings(&[
                "run",
                "--package",
                "rol-client",
                "--",
                "--frames",
                "3",
                "--capture",
                "a.bmp"
            ])
        );
        assert_eq!(
            client_args(&strings(&["--", "--far"])),
            strings(&["run", "--package", "rol-client", "--", "--far"])
        );
    }

    /// Milestone 13 (D13): without `cargo-deny` the step fails, naming the command that installs
    /// the version `deny.toml` is written for; the gate's step runs the offline checks only.
    #[test]
    fn a_missing_cargo_deny_fails_naming_its_install_command() {
        assert!(!deny_step(false, &DENY_OFFLINE));
        assert!(deny_missing().contains("cargo install cargo-deny --version 0.22.3 --locked"));
        assert!(DENY_OFFLINE.contains(&"--offline"));
        assert!(!DENY_OFFLINE.contains(&"advisories"));
        assert_eq!(DENY_ALL, ["deny", "check", "all"]);
    }

    /// Milestone 13: `server` runs the server's program with its arguments passed through.
    #[test]
    fn server_starts_the_server_with_its_arguments() {
        let strings = |args: &[&str]| args.iter().map(|&arg| arg.to_owned()).collect::<Vec<_>>();
        assert_eq!(
            server_args(&strings(&["--", "--game-master", "Owner"])),
            strings(&[
                "run",
                "--package",
                "rol-infrastructure",
                "--",
                "--game-master",
                "Owner"
            ])
        );
        assert_eq!(
            server_args(&[]),
            strings(&["run", "--package", "rol-infrastructure", "--"])
        );
    }

    /// `[check: stress scene tests]`: `stress` runs the client in the release profile with
    /// `--stress`, its report under `target/stress/` named by the commit.
    #[test]
    fn stress_runs_the_client_in_release_with_its_report_path() {
        let args = stress_args("abc1234-dirty");
        let report = Path::new("target")
            .join("stress")
            .join("abc1234-dirty.md")
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            args,
            [
                "run",
                "--release",
                "--package",
                "rol-client",
                "--",
                "--stress",
                &report,
                "--commit",
                "abc1234-dirty"
            ]
        );
        assert!(!commit().is_empty());
    }

    #[test]
    fn listed_tests_are_counted() {
        let listing =
            "acceptance_tests::acceptance_a: test\nacceptance_tests::acceptance_b: test\n";
        assert_eq!(count_listed_tests(listing), 2);
        assert_eq!(count_listed_tests(""), 0);
        // benchmarks are not tests
        assert_eq!(count_listed_tests("bench_x: bench\n"), 0);
    }

    #[test]
    fn main_copy_root_contains_the_git_directory() {
        assert!(main_copy_root().join(".git").exists());
    }
}
