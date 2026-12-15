---
name: finish-milestone
description: Finish a rol-v2 milestone or task branch: verify, update the plan, open the pull request with the project template, review it and hand it to the owner. Use when the work on a task branch is complete and ready for the owner.
---

# Finish a milestone

Run inside the task's worktree, on its branch (`mNN-<slug>` or another task branch), never on `main`.
**Before every push** (steps 4, 6 and 7): `git fetch origin`, `git merge origin/main`, then `cargo xtask check`
must pass. Fix failures; never weaken a test, lint or rule.

1. **See it working**, as far as an agent can:
   - run the client in its verification mode (when the milestone provides one), which renders a fixed number
     of frames, saves a capture of the last one and exits; look at the capture;
   - check every acceptance criterion of the spec that can be checked this way or by a test;
   - list the criteria that need a person (mouse interaction, an external viewer such as a profiler, judging
     motion) for the "Owner checks" section of the pull request. Never claim those as verified.
2. Update `docs/PLAN.md` (milestone status, new decisions, new dependencies) and set the spec's status to
   `Done (<date>)`; the pull request number is added in step 5.
3. Commit on the task branch (English message: what changed and why).
4. Push the branch (`git push -u origin <branch>`) and open the pull request with `gh pr create`, filling every
   section of `.github/pull_request_template.md`. "New concepts" is written in Portuguese, for the owner.
5. Add the number to the spec's status: `Done (<date>, PR #<number>)`. Commit.
6. Push, then run the `reviewer` agent, giving it the worktree's absolute path, the branch and the pull
   request number (its shell starts at the project root, not in your worktree).
7. Fix the findings that apply, commit and push again; report the ones you disagree with to the owner instead
   of silently ignoring them. If the pull request text changed, update it with `gh pr edit`.
8. Give the owner the pull request link, the owner checks and a short summary in Portuguese.
   **Do not merge**: the owner merges. The spec's `Done` status reaches `main` exactly with the merge.
   After the merge, the worktree can be removed with `git worktree remove .claude/worktrees/<branch>`.
