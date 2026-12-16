---
name: start-milestone
description: Start working on a rol-v2 milestone from its approved spec, in its own branch and worktree. Use when the owner says to start, begin or work on milestone N (for example "/start-milestone 3").
---

# Start a milestone

The argument is the milestone number (for example `3`). One agent works on one milestone: its scope items
touch the same files, so a milestone is not split across agents (docs/CONVENTIONS.md, section 13).

1. Read `CLAUDE.md`, `docs/PLAN.md` and `docs/CONVENTIONS.md`, then `git fetch origin` and find the spec
   `docs/milestones/NN-*.md` (NN with two digits):
   - on `origin/main`;
   - or as a draft on the branch `docs-mNN-spec`: an open pull request (`gh pr list --head docs-mNN-spec`;
     read the file from `origin/docs-mNN-spec`), or a draft still being written (the worktree
     `.claude/worktrees/docs-mNN-spec` or the local branch exists, nothing pushed yet). Then wait for the
     drafter to open its pull request; never start a second draft;
   - with no spec and no draft in progress, use the `draft-spec` skill first.
2. **Never start from a draft, and never approve for the owner.** Unless an `Approved` spec is on `origin/main`:
   - show the owner the scope (what the milestone delivers and leaves out) and every `[open]` decision, with
     its options, the recommendation and the expert view, and wait. The owner may choose either, or answer
     otherwise. Never assume an answer;
   - only after the owner answers every decision **and says the spec is approved**, record it on the spec's
     branch: work in `.claude/worktrees/docs-mNN-spec` if it exists (`git pull` first); otherwise
     `cargo xtask worktree docs-mNN-spec`, which resumes the pushed branch, or starts a new one from
     `origin/main` if the draft was already merged. Each `[open]` becomes `(answered <date>)`, each
     `Owner's choice: pending.` becomes the owner's answer and its reason, the scope, criteria and tests follow
     any answer that differs from the recommendation they were written for, and the status becomes
     `Approved (<date>)`. Then `git fetch origin`, `git merge origin/main`,
     `cargo xtask check`, commit and push (a new pull request if the branch had none);
   - ask the owner to merge the spec's pull request, and continue only once the approved spec is on
     `origin/main`. The decisions reach `docs/PLAN.md` with the milestone's own pull request
     (`finish-milestone`, step 2).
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
