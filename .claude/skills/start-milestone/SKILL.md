---
name: start-milestone
description: Start working on a rol-v2 milestone from its approved spec, on its own branch and worktree. Use when the owner says to start, begin or work on milestone N (for example "/start-milestone 3").
---

# Start a milestone

The argument is the milestone number (for example `3`).

1. Read `CLAUDE.md`, `docs/PLAN.md`, `docs/CONVENTIONS.md` and the spec `docs/milestones/NN-*.md`
   (NN with two digits).
2. **Stop if the spec is not `Approved`** or still lists open decisions: show the owner the open questions,
   with the options and the recommendation, and wait for the answers. Never start from a draft.
3. Make sure `main` is up to date (`git fetch` and `git switch main` + `git pull` in the main working copy).
4. Create the task branch `mNN-<slug>` (the slug from the spec's file name). If other agents may be working
   in parallel, use a separate worktree: `git worktree add ../rol-v2-mNN-<slug> -b mNN-<slug>` and work there.
5. Run `cargo xtask check` to record the starting state. If it already fails on `main`, stop and tell the
   owner: do not build on a broken base.
6. Turn the spec's "Scope" into a task list and work through it in small steps, each ending with
   `cargo xtask check` passing. Follow the spec exactly; anything beyond it becomes a follow-up note.
7. Explain each new concept to the owner, in Portuguese, as it appears.

When the scope is done, use the `finish-milestone` skill.
