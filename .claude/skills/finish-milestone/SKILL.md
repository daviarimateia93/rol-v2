---
name: finish-milestone
description: Finish a rol-v2 milestone or task branch: verify, update the plan, open the pull request with the project template, review it and hand it to the owner. Use when the work on a task branch is complete and ready for the owner.
---

# Finish a milestone

Run inside the task's worktree, on its branch (`mNN-<slug>` or another task branch), never on `main`.
**Before every push** (steps 4, 6 and 7): `git fetch origin`, `git merge origin/main`, then `cargo xtask check`
must pass. Fix failures; never weaken a test, lint or rule. The argument may be `--offline`.

**Offline Rust** (docs/CONVENTIONS.md, section 3a). With `--offline`, or as soon as a `cargo` command fails
with a network error (`Could not resolve host`, `failed to download`), run every `cargo` command of this skill
through `tools/offline-rust.sh` (for example `tools/offline-rust.sh cargo xtask check`), in the main copy and in
the worktrees alike, and tell the owner you did. If `tools/offline-rust.sh --available` fails, say so and stop:
another route to crates.io is the owner's to give. Pass `--offline` on to the agent of step 8.

1. **See it working**, criterion by criterion of the spec:
   - `[check: ...]` criteria: covered by `cargo xtask check` above; confirm the named tests and steps exist;
   - `[accept: ...]` criteria: run `cargo xtask accept` (needs a GPU); every named `acceptance_...` test must
     exist and pass;
   - also run the client in its verification mode (when the milestone provides one) and look at the capture;
   - `[owner]` criteria go to the "Owner checks" section of the pull request. Never claim those as verified.
   - **run the world stress scene** (`cargo xtask stress`, milestone 10, D11 (1)) on the finished branch using
     the computer currently in use. Its report (`target/stress/<commit>.md`) goes into the pull request and
     its numbers into the milestone's roadmap entry in `docs/PLAN.md`. Identify the system and GPU, and use
     runs on matching hardware to judge regressions.
2. Update `docs/PLAN.md` (milestone status, the decisions answered in the spec and any new ones, new
   dependencies, the roadmap entry pointing at the spec). Move the spec's "Notes for the plan" there: open
   questions into section 5 with their target milestone, notes for a later milestone into that milestone's
   roadmap entry in section 4 (its spec does not exist yet; the drafter reads them there) and set the spec's status to
   `Done (<date>)`; the pull request number is added in step 5.
3. Commit on the task branch (English message: what changed and why).
4. Push the branch (`git push -u origin <branch>`) and open the pull request with `gh pr create`, filling every
   section of `.github/pull_request_template.md`. "New concepts" is written in Portuguese, for the owner.
5. Add the number to the spec's status: `Done (<date>, PR #<number>)`. Commit.
6. Push, then run the `reviewer` agent, giving it the worktree's absolute path, the branch and the pull
   request number (its shell starts at the project root, not in your worktree).
7. Fix the findings that apply, commit and push again; report the ones you disagree with to the owner instead
   of silently ignoring them. If the pull request text changed, update it with `gh pr edit`.
8. **Start the next spec** (milestone branches `mNN-*` only), so the owner never waits for one: unless
   milestone N+1 already has a spec or a draft in progress (the `draft-spec` skill's step 1 says where to look),
   launch an agent in the background that follows the `draft-spec` skill for N+1. It works in its own worktree
   and only touches the spec, so it does not conflict with this pull request. When it reports back: if it could
   not run the expert review (`Expert view: pending` in the spec), run the `game-architect` agent yourself and
   add its views in `.claude/worktrees/docs-mNN-spec` as the `draft-spec` skill's step 6 says, then check,
   commit, push and update the pull request (`gh pr edit`). Then pass the pull request link and the open
   decisions, with both views, on to the owner. If you cannot launch agents (for example, as a
   subagent), tell the owner to run `/draft-spec <N+1>`.
9. Give the owner the pull request link, the owner checks and a short summary in Portuguese, and, on a
   milestone branch, say that the next spec is being drafted.
   **Do not merge**: the owner merges. The spec's `Done` status reaches `main` exactly with the merge.
   After the merge, the next `start-milestone` or `draft-spec` removes the worktree and its local branch
   (`cargo xtask worktree --prune`).
10. **End the session here** (milestone branches; CONVENTIONS 13, one session per milestone). Once the draft of
    N+1 has its pull request (step 8) and you passed it on, tell the owner, in Portuguese, that this session's
    work is done: they close this session and open a new one in the main copy (or `/clear` this one and `cd`
    back to the main copy, since this session's shell is still in the finished worktree) and run
    `/start-milestone N+1` there, which adds the synthesis, asks the decisions and builds N+1. Do not start N+1's
    decisions in this session. Until the draft reports back, keep this session open: closing it may stop the
    background agent.
