---
name: start-milestone
description: Start or resume a rol-v2 milestone. Draft and approve its spec with the owner, then implement it in the same chat, branch and worktree.
---

# Start a milestone

Use `/start-milestone N [--offline]`. Read the repository instructions, `docs/PLAN.md`,
`docs/CONVENTIONS.md`, and `docs/DESIGN.md` for game rules. Section 13a of CONVENTIONS governs approval.

**Offline Rust.** With `--offline`, or after a Cargo network error, run Cargo commands through
`tools/offline-rust.sh`. Verify the toolkit with `tools/offline-rust.sh --available`. Report a missing
toolkit or required network access to the owner.

1. **Resume or create the milestone worktree.** From the main copy, run `cargo xtask worktree --prune`
   before starting a new milestone. Fetch `origin` and inspect the milestone spec on `origin/main`,
   existing local worktrees and branches, and the remote branch or pull request when present. Reuse an
   existing milestone branch, including a legacy `docs-mNN-spec` branch with an in-progress draft or
   an open spec pull request. Merge new remote commits when resuming from an upstream branch. For new
   work, use `cargo xtask worktree mNN-<slug>`. Use the title in the roadmap to choose a slug if the spec
   is new. Enter the worktree in this chat, or pass it as the working directory for subsequent commands.
   A spec on `origin/main` can be used as a starting point. Report a completed milestone before doing
   further work.
2. **Check the base.** Run `cargo xtask check` in the worktree before implementation. Resolve environment
   failures using the same check. If the base itself fails, report the failure before starting feature work.
3. **Draft and discuss.** If the branch needs a draft, use `draft-spec` in the same worktree. Resume any
   existing draft. Ensure the `game-architect` and `planner` reviews are accounted for. For every open
   decision, add a synthesis alongside the drafter's and expert's views. Present the scope, exclusions
   and choices to the owner in Portuguese.
4. **Record and approve.** Record the owner's answers and reasons in the spec, replace `[open]` with
   `(answered <date>)`, and update the scope, criteria and tests to match. Present the revised text
   and ask for explicit approval. Keep `Draft` while waiting. Once the owner approves the text, set
   `Approved (<date>)`, run `cargo xtask check` and commit on the milestone branch. An existing approved
   spec with the same scope can be used directly. Keep the commits local through final acceptance and
   review by default. Reuse the milestone pull request if one already exists.
5. **Implement.** Use the same chat and worktree. Work through the approved scope in checked steps and
   explain each new concept in Portuguese as it appears. Submit a new design choice or material scope
   change to the owner before implementing it. When the scope is ready, use `finish-milestone` to verify,
   review and publish the single milestone pull request, or hand publication to the owner when requested.
