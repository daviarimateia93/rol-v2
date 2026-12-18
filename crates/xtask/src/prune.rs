//! `cargo xtask worktree --prune`: removes the agents' worktrees, and the local branches, of pull
//! requests that are already merged (docs/CONVENTIONS.md, section 13).
//!
//! Run at the start of `start-milestone` and `draft-spec`, so the copies of finished tasks do not
//! pile up. It only removes what is certainly finished, and keeps anything that could hold work:
//! - the branch has a **merged** pull request on GitHub (asked with `gh`); a branch with no pull
//!   request, or an open one, is kept (a draft still being written has none yet);
//! - the local branch is at **exactly the commit** that was merged, so no commit made after the
//!   merge is lost (with squash merges git cannot tell a branch is merged, so this is the check);
//! - the worktree is **clean**: nothing modified or untracked (`git worktree remove`, without
//!   `--force`, refuses otherwise too); ignored files such as the build cache go with it;
//! - it is not the worktree this command runs in, nor the current directory.
//!
//! When GitHub cannot be asked (no `gh`, offline), nothing is removed.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use super::{WORKTREES_DIR, main_copy_root, workspace_root};

/// One entry of `git worktree list --porcelain`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub head: String,
    /// `None` for a detached HEAD.
    pub branch: Option<String>,
}

/// Parses `git worktree list --porcelain`: blocks separated by blank lines, each with
/// `worktree <path>`, `HEAD <sha>` and `branch refs/heads/<name>` (or `detached`).
pub fn parse_worktrees(porcelain: &str) -> Vec<Worktree> {
    let mut worktrees = Vec::new();
    let mut current: Option<Worktree> = None;
    for line in porcelain.lines().chain(std::iter::once("")) {
        if let Some(path) = line.strip_prefix("worktree ") {
            current = Some(Worktree {
                path: PathBuf::from(path),
                head: String::new(),
                branch: None,
            });
        } else if let Some(worktree) = current.as_mut() {
            if let Some(head) = line.strip_prefix("HEAD ") {
                worktree.head = head.to_string();
            } else if let Some(branch) = line.strip_prefix("branch refs/heads/") {
                worktree.branch = Some(branch.to_string());
            } else if line.is_empty() {
                worktrees.extend(current.take());
            }
        }
    }
    worktrees
}

/// A merged pull request of a branch: its number and the commit that was merged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedPullRequest {
    pub number: u32,
    pub head: String,
}

/// Parses the `<number> <head sha>` lines this module asks `gh` for.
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
            "has commits that {} did not merge",
            numbers.join(", ")
        ));
    };
    if !clean {
        return Verdict::Keep(format!(
            "merged in #{}, but has uncommitted or untracked files",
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

fn same_place(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b || b.starts_with(&a),
        _ => false,
    }
}

/// `cargo xtask worktree --prune`.
pub fn prune() -> ExitCode {
    let main_copy = main_copy_root();
    let worktrees_dir = WORKTREES_DIR
        .iter()
        .fold(main_copy.clone(), |path, part| path.join(part));
    let here = std::env::current_dir().unwrap_or_else(|_| workspace_root());
    let running_in = workspace_root();

    if !run("git", &["fetch", "--quiet", "origin"], &main_copy) {
        eprintln!("cannot fetch origin: nothing removed");
        return ExitCode::FAILURE;
    }
    let Some(listing) = output("git", &["worktree", "list", "--porcelain"], &main_copy) else {
        eprintln!("cannot list the worktrees: nothing removed");
        return ExitCode::FAILURE;
    };
    let worktrees = parse_worktrees(&listing);
    let mut removed = 0;

    // the agents' worktrees, with their branches
    for worktree in worktrees
        .iter()
        .filter(|w| w.path.starts_with(&worktrees_dir))
    {
        let name = worktree.path.display();
        let Some(branch) = &worktree.branch else {
            println!("kept   {name}: detached HEAD");
            continue;
        };
        let in_use = same_place(&worktree.path, &here) || same_place(&worktree.path, &running_in);
        let clean = output("git", &["status", "--porcelain"], &worktree.path)
            .is_some_and(|status| status.trim().is_empty());
        let merged = if in_use {
            None
        } else {
            merged_pull_requests(branch, &main_copy)
        };
        match decide(&worktree.head, merged.as_deref(), clean, in_use) {
            Verdict::Keep(reason) => println!("kept   {name}: {reason}"),
            Verdict::Remove(number) => {
                let path = worktree.path.to_string_lossy();
                if run("git", &["worktree", "remove", &path], &main_copy)
                    && run("git", &["branch", "-D", branch], &main_copy)
                {
                    println!("removed {name} and its branch {branch} (merged in #{number})");
                    removed += 1;
                } else {
                    eprintln!("could not remove {name}");
                }
            }
        }
    }

    // local branches left behind by worktrees removed earlier by hand
    let checked_out: Vec<String> = parse_worktrees(
        &output("git", &["worktree", "list", "--porcelain"], &main_copy).unwrap_or_default(),
    )
    .into_iter()
    .filter_map(|worktree| worktree.branch)
    .collect();
    let branches = output(
        "git",
        &[
            "for-each-ref",
            "--format=%(refname:short) %(objectname)",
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
            Verdict::Keep(reason) => println!("kept   branch {branch}: {reason}"),
            Verdict::Remove(number) => {
                if run("git", &["branch", "-D", branch], &main_copy) {
                    println!("removed branch {branch} (merged in #{number})");
                    removed += 1;
                }
            }
        }
    }

    println!();
    println!("{removed} removed");
    ExitCode::SUCCESS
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
        let porcelain = "worktree /repo\nHEAD aaa\nbranch refs/heads/main\n\n\
                         worktree /repo/.claude/worktrees/m05-terrain\nHEAD bbb\n\
                         branch refs/heads/m05-terrain\n\n\
                         worktree /repo/.claude/worktrees/loose\nHEAD ccc\ndetached\n";
        let worktrees = parse_worktrees(porcelain);
        assert_eq!(worktrees.len(), 3);
        assert_eq!(worktrees[0].branch.as_deref(), Some("main"));
        assert_eq!(
            worktrees[1],
            Worktree {
                path: PathBuf::from("/repo/.claude/worktrees/m05-terrain"),
                head: "bbb".into(),
                branch: Some("m05-terrain".into()),
            }
        );
        assert_eq!(worktrees[2].branch, None);
        assert_eq!(worktrees[2].head, "ccc");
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
        // commits after the merge
        assert!(kept(decide("later", Some(&prs), true, false)));
        // uncommitted or untracked files
        assert!(kept(decide("abc", Some(&prs), false, false)));
        // this command's own worktree, or the current directory
        assert!(kept(decide("abc", Some(&prs), true, true)));
        // GitHub could not be asked
        assert!(kept(decide("abc", None, true, false)));
    }

    #[test]
    fn reasons_say_why_a_branch_is_kept() {
        let prs = [merged(8, "abc")];
        let Verdict::Keep(reason) = decide("later", Some(&prs), true, false) else {
            panic!("kept");
        };
        assert!(reason.contains("#8"), "{reason}");
        let Verdict::Keep(reason) = decide("abc", Some(&prs), false, false) else {
            panic!("kept");
        };
        assert!(reason.contains("uncommitted"), "{reason}");
    }
}
