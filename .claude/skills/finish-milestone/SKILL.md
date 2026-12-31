---
name: finish-milestone
description: Verify a completed rol-v2 milestone or task, update its plan and spec, review the local branch and publish or hand over its single pull request.
---

# Finish a milestone

Run in the task worktree. Before publishing, fetch `origin`, merge `origin/main` and run the full
`cargo xtask check`. With `--offline` or after a Cargo network error, use `tools/offline-rust.sh` for
Cargo commands. Report unavailable checks.

1. **Verify the result.** Confirm the automated criteria and run `cargo xtask accept` when the spec
   has GPU criteria. See the feature working through the relevant game or end-to-end entry point.
   Run `cargo xtask stress` on the current machine for a milestone and record system, GPU, valid samples
   and results. Compare runs on matching hardware. Run `cargo xtask deny` as required by CONVENTIONS 3.
   Bring `[owner]` criteria and the evidence to the owner in this chat. Record who checked them and
   keep any pending criteria visible in the pull request template.
2. **Record completion.** Once acceptance is satisfied, update the roadmap status, decisions,
   dependencies and follow-up notes in `docs/PLAN.md` and set the spec to `Done (<date>)` together.
   Include `PR #<number>` when a pull request already exists. Keep the work local through acceptance and
   review by default. If the owner requests early publication while an owner check is pending, keep the
   spec `Approved` and use the same chat, branch and pull request through the checked `Done` update.
3. **Review the local branch.** Prepare the title and body from `.github/pull_request_template.md`,
   with the new concepts in Portuguese. After the full check, commit locally and ask the `reviewer`
   agent to review the complete branch, passing the absolute worktree path, spec path and prepared
   pull request text. Include the existing pull request number when available. Apply valid findings
   and rerun the checks affected by fixes before publishing. Report remaining findings to the owner.
4. **Publish once when ready.** Push the checked branch and create the task's pull request, or update
   its existing pull request. Mark an early draft pull request ready after acceptance and review pass.
   When the owner requests manual publication, provide the absolute
   `git -C` push command and the pull request title and body or existing link. The owner merges.
   Share the verification evidence and any pending owner checks in Portuguese.
5. **Hand off the completed milestone.** Keep the next milestone for a new chat in the main copy, started with
   `/start-milestone N+1` when the owner is ready. The next start prunes eligible merged worktrees.
