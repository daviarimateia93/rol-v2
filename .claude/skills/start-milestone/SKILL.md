---
name: start-milestone
description: Start working on a rol-v2 milestone from its approved spec, in its own branch and worktree. Use when the owner says to start, begin or work on milestone N (for example "/start-milestone 3").
---

# Start a milestone

The argument is the milestone number (for example `3`). One agent works on one milestone: its scope items
touch the same files, so a milestone is not split across agents (docs/CONVENTIONS.md, section 13).

1. Read `CLAUDE.md`, `docs/PLAN.md`, `docs/CONVENTIONS.md` and the spec `docs/milestones/NN-*.md`
   (NN with two digits).
2. **Stop if the spec's status is not `Approved`** or it still lists open decisions: show the owner the open
   questions, with the options and the recommendation, and wait for the answers. Never start from a draft.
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
