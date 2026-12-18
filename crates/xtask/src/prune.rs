//! `cargo xtask worktree --prune`: removes the agents' worktrees, and the local branches, of pull
//! requests that are already merged (docs/CONVENTIONS.md, section 13).
//!
//! Run at the start of `start-milestone` and `draft-spec`, so the copies of finished tasks do not
//! pile up. It only removes what is certainly finished, and keeps anything that could hold work:
//! - the branch has a **merged** pull request on GitHub (asked with `gh`); a branch with no pull
//!   request, or an open one, is kept (a draft still being written has none yet);
//! - the local branch is at **exactly the commit** that was merged, so no commit made after the
//!   merge is lost (with squash merges git cannot tell a branch is merged, so this is the check);
//! - the worktree is **clean**, untracked files included whatever git's configuration says;
//! - it is not the worktree this command runs in, nor the current directory.
//!
//! Its state is read right before acting on it, and the branch is deleted only if it still points
//! at the commit that was checked (`git update-ref -d <ref> <commit>`): a commit another session
//! makes meanwhile keeps its branch. Files ignored by git (the build cache, editor settings, a
//! session's local permissions) go with the worktree, and a session still open in a merged, clean
//! worktree loses its directory. When GitHub cannot be asked (no `gh`, offline), nothing is removed.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use super::{WORKTREES_DIR, main_copy_root, workspace_root};

/// One entry of `git worktree list --porcelain -z`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    /// `None` for a detached HEAD.
    pub branch: Option<String>,
}

/// Parses `git worktree list --porcelain -z`: fields ended by NUL, each entry starting with
/// `worktree <path>` and ended by an empty field; the branch is `branch refs/heads/<name>`.
/// NUL separators keep paths with any character intact.
pub fn parse_worktrees(porcelain: &str) -> Vec<Worktree> {
    let mut worktrees = Vec::new();
    let mut current: Option<Worktree> = None;
    for field in porcelain.split('\0').chain(std::iter::once("")) {
        if let Some(path) = field.strip_prefix("worktree ") {
            worktrees.extend(current.take());
            current = Some(Worktree {
                path: PathBuf::from(path),
                branch: None,
            });
        } else if let Some(worktree) = current.as_mut() {
            if let Some(branch) = field.strip_prefix("branch refs/heads/") {
                worktree.branch = Some(branch.to_string());
            } else if field.is_empty() {
                worktrees.extend(current.take());
            }
        }
    }
    worktrees
}

/// A worktree's state from `git status --porcelain=v2 --branch`: the commit it is at, and whether
/// anything is modified or untracked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub commit: Option<String>,
    pub clean: bool,
}

/// Parses `git status --porcelain=v2 --branch`: `# branch.oid <commit>` among the `#` headers;
/// any other line is a change (`1`, `2`, `u`) or an untracked file (`?`).
pub fn parse_status(porcelain: &str) -> Status {
    let mut commit = None;
    let mut clean = true;
    for line in porcelain.lines().filter(|line| !line.is_empty()) {
        if let Some(oid) = line.strip_prefix("# branch.oid ") {
            commit = (oid != "(initial)").then(|| oid.to_string());
        } else if !line.starts_with('#') {
            clean = false;
        }
    }
    Status { commit, clean }
}

/// A merged pull request of a branch: its number and the commit that was merged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedPullRequest {
    pub number: u32,
    pub head: String,
}

/// Parses the `<number> <head commit>` lines this module asks `gh` for.
pub fn parse_merged(output: &str) -> Vec<MergedPullRequest> {
    output
        .lines()
        .filter_map(|line| {
            let (number, head) = line.trim().split_once(' ')?;
            Some(MergedPullRequest {
                number: number.parse().ok()?,
                head: head.trim().to_string(),
            })
        })
        .collect()
}

/// What to do with a branch (and its worktree, if it has one).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Merged by this pull request, at the merged commit, clean: remove it.
    Remove(u32),
    Keep(String),
}

/// The decision, from facts gathered elsewhere. `merged` is `None` when GitHub could not be asked.
pub fn decide(
    tip: &str,
    merged: Option<&[MergedPullRequest]>,
    clean: bool,
    in_use: bool,
) -> Verdict {
    if in_use {
        return Verdict::Keep("in use by this command or the current directory".to_string());
    }
    let Some(merged) = merged else {
        return Verdict::Keep("cannot ask GitHub whether it was merged".to_string());
    };
    if merged.is_empty() {
        return Verdict::Keep("no merged pull request".to_string());
    }
    let Some(pull_request) = merged.iter().find(|pr| pr.head == tip) else {
        let numbers: Vec<String> = merged.iter().map(|pr| format!("#{}", pr.number)).collect();
        return Verdict::Keep(format!(
            "not at the commit {} merged (ahead or behind it)",
            numbers.join(", ")
        ));
    };
    if !clean {
        return Verdict::Keep(format!(
            "merged in #{}, but has modified or untracked files",
            pull_request.number
        ));
    }
    Verdict::Remove(pull_request.number)
}

fn output(program: &str, args: &[&str], directory: &Path) -> Option<String> {
    Command::new(program)
        .args(args)
        .current_dir(directory)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn run(program: &str, args: &[&str], directory: &Path) -> bool {
    println!("==> {program} {}", args.join(" "));
    Command::new(program)
        .args(args)
        .current_dir(directory)
        .status()
        .is_ok_and(|status| status.success())
}

/// Git commands that must see untracked files whatever the configuration says
/// (`status.showUntrackedFiles=no` would hide them, and `git worktree remove` would delete them).
const SHOW_UNTRACKED: [&str; 2] = ["-c", "status.showUntrackedFiles=all"];

/// The worktree's state right now, or `None` if git cannot read it.
fn status(worktree: &Path) -> Option<Status> {
    let mut args = SHOW_UNTRACKED.to_vec();
    args.extend([
        "status",
        "--porcelain=v2",
        "--branch",
        "--untracked-files=all",
        "--ignore-submodules=none",
    ]);
    output("git", &args, worktree).map(|porcelain| parse_status(&porcelain))
}

/// The merged pull requests whose head is `branch`, or `None` if `gh` cannot be asked.
fn merged_pull_requests(branch: &str, directory: &Path) -> Option<Vec<MergedPullRequest>> {
    let listing = output(
        "gh",
        &[
            "pr",
            "list",
            "--head",
            branch,
            "--state",
            "merged",
            "--json",
            "number,headRefOid",
            "--jq",
            r#".[] | "\(.number) \(.headRefOid)""#,
        ],
        directory,
    )?;
    Some(parse_merged(&listing))
}

/// Whether `place` is `worktree` or inside it. When either path cannot be resolved, assume it is:
/// keeping a worktree is the safe mistake.
fn inside(worktree: &Path, place: &Path) -> bool {
    match (worktree.canonicalize(), place.canonicalize()) {
        (Ok(worktree), Ok(place)) => place.starts_with(&worktree),
        _ => true,
    }
}

/// Deletes `branch` only if it still points at `commit`.
fn delete_branch(branch: &str, commit: &str, main_copy: &Path) -> bool {
    let reference = format!("refs/heads/{branch}");
    run("git", &["update-ref", "-d", &reference, commit], main_copy)
}

/// `cargo xtask worktree --prune`.
pub fn prune() -> ExitCode {
    let main_copy = main_copy_root();
    let worktrees_dir = WORKTREES_DIR
        .iter()
        .fold(main_copy.clone(), |path, part| path.join(part));
    let here = std::env::current_dir().unwrap_or_else(|_| workspace_root());
    let running_in = workspace_root();
    let mut removed = 0;
    let mut failures = 0;

    // forget the records of worktrees whose directory was deleted by hand (only those), so their
    // branches can be pruned below like any other
    if !run("git", &["worktree", "prune"], &main_copy) {
        eprintln!("cannot clean the records of missing worktrees");
        failures += 1;
    }
    let list = || {
        output(
            "git",
            &["worktree", "list", "--porcelain", "-z"],
            &main_copy,
        )
    };
    let Some(listing) = list() else {
        eprintln!("cannot list the worktrees: nothing removed");
        return ExitCode::FAILURE;
    };

    // the agents' worktrees, with their branches
    for worktree in parse_worktrees(&listing)
        .iter()
        .filter(|w| w.path.starts_with(&worktrees_dir))
    {
        let name = worktree.path.display();
        let Some(branch) = &worktree.branch else {
            println!("kept    {name}: detached HEAD");
            continue;
        };
        if inside(&worktree.path, &here) || inside(&worktree.path, &running_in) {
            println!("kept    {name}: in use by this command or the current directory");
            continue;
        }
        let Some(merged) = merged_pull_requests(branch, &main_copy) else {
            println!("kept    {name}: cannot ask GitHub whether it was merged");
            continue;
        };
        // read right before deciding: another session may have committed meanwhile
        let Some(state) = status(&worktree.path) else {
            println!("kept    {name}: git cannot read its status");
            continue;
        };
        let Some(commit) = state.commit else {
            println!("kept    {name}: no commit");
            continue;
        };
        match decide(&commit, Some(&merged), state.clean, false) {
            Verdict::Keep(reason) => println!("kept    {name}: {reason}"),
            Verdict::Remove(number) => {
                let path = worktree.path.to_string_lossy();
                let mut args = SHOW_UNTRACKED.to_vec();
                args.extend(["worktree", "remove", &path]);
                if !run("git", &args, &main_copy) {
                    eprintln!("could not remove {name}: kept, with its branch {branch}");
                    failures += 1;
                } else if !delete_branch(branch, &commit, &main_copy) {
                    eprintln!(
                        "removed {name}, but kept its branch {branch}: it moved after the check"
                    );
                    failures += 1;
                } else {
                    println!("removed {name} and its branch {branch} (merged in #{number})");
                    removed += 1;
                }
            }
        }
    }

    // local branches without a worktree (left behind by worktrees removed earlier)
    let checked_out: Vec<String> = parse_worktrees(&list().unwrap_or_default())
        .into_iter()
        .filter_map(|worktree| worktree.branch)
        .collect();
    let branches = output(
        "git",
        &[
            "for-each-ref",
            "--format=%(refname:lstrip=2) %(objectname)",
            "refs/heads",
        ],
        &main_copy,
    )
    .unwrap_or_default();
    for line in branches.lines() {
        let Some((branch, tip)) = line.split_once(' ') else {
            continue;
        };
        if branch == "main" || checked_out.iter().any(|name| name == branch) {
            continue;
        }
        let merged = merged_pull_requests(branch, &main_copy);
        match decide(tip, merged.as_deref(), true, false) {
            Verdict::Keep(reason) => println!("kept    branch {branch}: {reason}"),
            Verdict::Remove(number) => {
                if delete_branch(branch, tip, &main_copy) {
                    println!("removed branch {branch} (merged in #{number})");
                    removed += 1;
                } else {
                    eprintln!("kept    branch {branch}: it moved after the check");
                    failures += 1;
                }
            }
        }
    }

    println!();
    println!("{removed} removed, {failures} failed");
    if failures == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merged(number: u32, head: &str) -> MergedPullRequest {
        MergedPullRequest {
            number,
            head: head.to_string(),
        }
    }

    #[test]
    fn worktree_list_is_parsed() {
        let porcelain = "worktree /repo\0HEAD aaa\0branch refs/heads/main\0\0\
                         worktree /repo/.claude/worktrees/m05-terrain\0HEAD bbb\0\
                         branch refs/heads/m05-terrain\0\0\
                         worktree /repo/.claude/worktrees/odd\nname\0HEAD ccc\0detached\0\0\
                         worktree /repo/.claude/worktrees/gone\0HEAD ddd\0\
                         branch refs/heads/feature/x\0prunable gitdir file points to non-existent \
                         location\0\0";
        let worktrees = parse_worktrees(porcelain);
        assert_eq!(worktrees.len(), 4);
        assert_eq!(worktrees[0].branch.as_deref(), Some("main"));
        assert_eq!(
            worktrees[1],
            Worktree {
                path: PathBuf::from("/repo/.claude/worktrees/m05-terrain"),
                branch: Some("m05-terrain".into()),
            }
        );
        // NUL separators keep a path with a newline whole
        assert_eq!(
            worktrees[2].path,
            PathBuf::from("/repo/.claude/worktrees/odd\nname")
        );
        assert_eq!(worktrees[2].branch, None);
        // slashes in branch names
        assert_eq!(worktrees[3].branch.as_deref(), Some("feature/x"));
    }

    #[test]
    fn status_gives_the_commit_and_whether_anything_changed() {
        let clean = "# branch.oid abc\n# branch.head m05\n";
        assert_eq!(
            parse_status(clean),
            Status {
                commit: Some("abc".into()),
                clean: true
            }
        );
        for change in [
            "1 .M N... 100644 100644 100644 a b src/lib.rs",
            "2 R. N... 100644 100644 100644 a b R100 new\told",
            "u UU N... 100644 100644 100644 100644 a b c conflict.rs",
            "? notes.txt",
        ] {
            let status = parse_status(&format!("# branch.oid abc\n{change}\n"));
            assert!(!status.clean, "{change}");
            assert_eq!(status.commit.as_deref(), Some("abc"));
        }
        assert_eq!(parse_status("# branch.oid (initial)\n").commit, None);
    }

    #[test]
    fn merged_pull_requests_are_parsed() {
        assert_eq!(
            parse_merged("8 abc\n12 def\n\nnot a line\n"),
            [merged(8, "abc"), merged(12, "def")]
        );
        assert!(parse_merged("").is_empty());
    }

    #[test]
    fn a_clean_branch_at_its_merged_commit_is_removed() {
        let prs = [merged(8, "abc")];
        assert_eq!(decide("abc", Some(&prs), true, false), Verdict::Remove(8));
        // a branch reused by a later pull request: any merged one at its tip counts
        let prs = [merged(3, "old"), merged(9, "abc")];
        assert_eq!(decide("abc", Some(&prs), true, false), Verdict::Remove(9));
    }

    #[test]
    fn anything_that_could_hold_work_is_kept() {
        let prs = [merged(8, "abc")];
        let kept = |verdict: Verdict| matches!(verdict, Verdict::Keep(_));
        // no pull request, or not merged (a draft not pushed yet, an open pull request)
        assert!(kept(decide("abc", Some(&[]), true, false)));
        // commits after the merge, or behind it ("Update branch" on GitHub before merging)
        assert!(kept(decide("other", Some(&prs), true, false)));
        // modified or untracked files
        assert!(kept(decide("abc", Some(&prs), false, false)));
        // this command's own worktree, or the current directory
        assert!(kept(decide("abc", Some(&prs), true, true)));
        // GitHub could not be asked
        assert!(kept(decide("abc", None, true, false)));
    }

    #[test]
    fn reasons_say_why_a_branch_is_kept() {
        let prs = [merged(8, "abc")];
        let Verdict::Keep(reason) = decide("other", Some(&prs), true, false) else {
            panic!("kept");
        };
        assert!(
            reason.contains("#8") && reason.contains("ahead or behind"),
            "{reason}"
        );
        let Verdict::Keep(reason) = decide("abc", Some(&prs), false, false) else {
            panic!("kept");
        };
        assert!(reason.contains("untracked"), "{reason}");
    }

    #[test]
    fn an_unresolvable_path_counts_as_in_use() {
        let missing = Path::new("/no/such/worktree/here");
        assert!(inside(missing, Path::new(".")));
        let root = workspace_root();
        assert!(inside(&root, &root.join("crates")));
        assert!(!inside(&root.join("crates"), &root));
    }
}
