---
name: finish-milestone
description: Finish a rol-v2 milestone or task branch: verify, open the pull request with the project template, review it and mark the spec done. Use when the work on a task branch is complete and ready for the owner.
---

# Finish a milestone

Run inside the task's worktree, on its branch (`mNN-<slug>` or another task branch), never on `main`.

1. **Bring `main` in**: `git fetch origin` and `git merge origin/main`, then `cargo xtask check` must pass.
   Fix failures; never weaken a test, lint or rule.
2. **See it working**, as far as an agent can:
   - run the client in its verification mode (when the milestone provides one), which renders a fixed number
     of frames, saves a capture of the last one and exits; look at the capture;
   - check every acceptance criterion of the spec that can be checked this way or by a test;
   - list the criteria that need a person (mouse interaction, an external viewer such as a profiler, judging
     motion) for the "Owner checks" section of the pull request. Never claim those as verified.
3. Commit on the task branch (English message: what changed and why) and push it: `git push -u origin <branch>`.
4. Open the pull request with `gh pr create`, filling every section of `.github/pull_request_template.md`.
   "New concepts" is written in Portuguese, for the owner.
5. Run the `reviewer` agent on the branch and the pull request. Fix the findings that apply and push again;
   report the ones you disagree with to the owner instead of silently ignoring them.
6. Update `docs/PLAN.md` (milestone status, new decisions, new dependencies) and set the spec's status to
   `Done (<date>, PR #<number>)`. Commit and push: it reaches `main` exactly when the owner merges.
7. Give the owner the pull request link, the owner checks and a short summary in Portuguese.
   **Do not merge**: the owner merges. After the merge, the worktree can be removed with
   `git worktree remove .claude/worktrees/<branch>`.
