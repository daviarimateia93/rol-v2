---
name: finish-milestone
description: Finish a rol-v2 milestone or task branch: verify, review, update the plan and open the pull request with the project template. Use when the work on a task branch is complete and ready for the owner.
---

# Finish a milestone

Run on the task branch (`mNN-<slug>` or another task branch), never on `main`.

1. Merge the latest `main` into the branch (`git fetch` and `git merge origin/main`), then `cargo xtask check`
   must pass. Fix failures; never weaken a test, lint or rule.
2. **See it working**: run `cargo run -p rol-client` (or the end-to-end test) and check every acceptance
   criterion of the spec. Capture a screenshot when possible (`screencapture -x <file>` on macOS needs the
   terminal to have the Screen Recording permission); if not possible, describe exactly what was checked.
3. Run the `reviewer` agent on the branch and fix the findings that apply. Report the ones you disagree with
   to the owner instead of silently ignoring them.
4. Update `docs/PLAN.md` (milestone status, new decisions, new dependencies) and set the spec's status to
   `Done (<date>)`.
5. Commit on the task branch (English message: what changed and why), push the branch with `git push -u origin
   <branch>`, and open the pull request with `gh pr create`, filling every section of
   `.github/pull_request_template.md`. "New concepts" is written in Portuguese, for the owner.
6. There is no automatic CI: state in the pull request that `main` was merged in and `cargo xtask check` passed
   (it lints macOS, Windows and Linux).
7. Give the owner the pull request link and a short summary in Portuguese. **Do not merge**: the owner merges.
