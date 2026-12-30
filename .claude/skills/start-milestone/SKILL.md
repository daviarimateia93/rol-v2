---
name: start-milestone
description: Start working on a rol-v2 milestone from its approved spec, in its own branch and worktree. Use when the owner says to start, begin or work on milestone N (for example "/start-milestone 3").
---

# Start a milestone

The argument is the milestone number (for example `3`), optionally followed by `--offline`. One agent works on one
milestone: its scope items touch the same files, so a milestone is not split across agents (docs/CONVENTIONS.md,
section 13).

**Offline Rust** (docs/CONVENTIONS.md, section 3a). With `--offline`, or as soon as a `cargo` command fails
with a network error (`Could not resolve host`, `failed to download`), run every `cargo` command of this skill
through `tools/offline-rust.sh` (for example `tools/offline-rust.sh cargo xtask check`), in the main copy and in
the worktrees alike, and tell the owner you did. If `tools/offline-rust.sh --available` fails, say so and stop:
another route to crates.io is the owner's to give.

0. From the main copy, run `cargo xtask worktree --prune`: it removes the worktrees and local branches of merged
   pull requests (usually the previous milestone's and its spec's) and lists what it keeps, with the reason.
   It never removes anything that could hold work; if it fails or cannot ask GitHub, go on. It also matters for
   step 2: `cargo xtask worktree docs-mNN-spec` resumes a local branch if one is left, so a merged draft's
   leftover branch would start the spec from its old commit instead of `origin/main`.
1. Read `CLAUDE.md`, `docs/PLAN.md` and `docs/CONVENTIONS.md`, then `git fetch origin` and find the spec
   `docs/milestones/NN-*.md` (NN with two digits):
   - on `origin/main`;
   - or as a draft on the branch `docs-mNN-spec`: an open pull request (`gh pr list --head docs-mNN-spec`;
     read the file from `origin/docs-mNN-spec`), or a draft still being written (the worktree
     `.claude/worktrees/docs-mNN-spec` or the local branch exists, nothing pushed yet). Then wait for the
     drafter to open its pull request; never start a second draft;
   - with no spec and no draft in progress, use the `draft-spec` skill first.
2. **Never start from a draft, and never approve for the owner.** Unless an `Approved` spec is on `origin/main`,
   work on the spec's branch: in `.claude/worktrees/docs-mNN-spec` if it exists (`git pull` first); otherwise
   `cargo xtask worktree docs-mNN-spec`, which resumes the pushed branch, or starts a new one from `origin/main`
   if the draft was already merged. Then, in order:
   1. **Expert view**: if a decision still has `Expert view: pending`, run the `game-architect` agent and add its
      views as the `draft-spec` skill's step 6 says (if you cannot launch agents, tell the owner).
   2. **Synthesis**: under each `[open]` decision, before the owner's choice, add your own recommendation as a
      `- **Synthesis**:` item. Weigh the drafter's recommendation and the expert view with what you know from
      working with the owner: their stated preferences, the size of the milestone, work in progress elsewhere.
      Say which view you follow and where you depart from both, and why. Never edit the other two views.
   3. **Ask**: show the owner the scope (what the milestone delivers and leaves out) and every decision with
      its three views, and wait. The owner may follow any of them or answer otherwise. Never assume an answer.
   4. **Record**: each `[open]` becomes `(answered <date>)` and each `Owner's choice: pending.` the owner's
      answer and its reason; then rewrite the scope, criteria and tests for every answer that differs from the
      recommendation they were written for. The status stays `Draft`. `git fetch origin`,
      `git merge origin/main`, `cargo xtask check`, commit and push (a new pull request if the branch had none),
      and update the pull request's description with the answers and **the list of scope changes**.
   5. **Approve**: show the owner that list and ask whether they approve the spec as it now reads. Only after
      they say so: `Status: Approved (<date>)`, check, commit, push.
   6. Ask the owner to merge the spec's pull request, and continue only once the approved spec is on
      `origin/main`. The decisions and the "Notes for the plan" reach `docs/PLAN.md` with the milestone's own
      pull request (`finish-milestone`, step 2).
3. Create your working copy, never touching the main copy's checkout (another agent may be using it):
   `cargo xtask worktree mNN-<slug>`, where `<slug>` is the spec's file name without the number
   (spec `03-groundwork-tools.md` → branch `m03-groundwork-tools`). It branches from `origin/main` into
   `.claude/worktrees/mNN-<slug>` and clones the build cache (an existing branch is resumed). Then work only
   there: in a main session, `cd` into it (or the owner starts a new Claude Code session inside it); as a
   subagent, whose shell returns to the project root after every command, prefix every command with
   `cd <worktree> &&` and use absolute paths for files.
4. Run `cargo xtask check` to record the starting state. If it fails on a fresh branch, stop and tell the owner:
   do not build on a broken base.
5. Turn the spec's "Scope" into a task list and work through it in small steps, each ending with
   `cargo xtask check` passing. Follow the spec exactly; anything beyond it becomes a follow-up note.
   A test whose expectation changes by design (the spec says so) is updated with the reason in the commit
   message; any other failing test is a bug to fix, never a test to weaken.
6. Explain each new concept to the owner, in Portuguese, as it appears. If you must stop mid-task to ask the
   owner something while the code is incomplete, say so plainly: the Stop hook blocks once on a failing check
   and lets you stop the second time.

When the scope is done, use the `finish-milestone` skill.
