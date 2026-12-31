---
name: draft-spec
description: Draft and review a rol-v2 milestone spec in the worktree that will hold its implementation. Use when the owner asks for a milestone spec or start-milestone needs one.
---

# Draft a milestone spec

Use `/draft-spec N [--offline]`, or call from `start-milestone` with the existing milestone worktree.
The deliverable is a reviewed `Draft` in the milestone branch. Approval belongs to the owner and is
recorded by `start-milestone`.

1. **Locate the milestone.** Reuse the worktree supplied by `start-milestone`. When invoked directly,
   follow that skill's worktree setup, including prune and lookup for existing drafts. If the spec
   already exists, resume the owner discussion or report its status. Create work for one milestone per
   branch and chat. With `--offline` or after a Cargo network error, run Cargo through `tools/offline-rust.sh`.
2. **Read the context.** Read the repository instructions, `docs/PLAN.md`, `docs/CONVENTIONS.md`,
   `docs/DESIGN.md`, `docs/milestones/README.md`, the relevant prior specs and the code the milestone
   builds on. Verify claims about the reference project in its local sources and name their locations.
   If a predecessor's changes matter, read its pull request and follow-ups.
3. **Write the spec.** Use `docs/milestones/NN-<slug>.md` and the template in the milestone README. Match
   the roadmap, specify crate and layer boundaries, and define observable acceptance criteria with
   their tags. List every unsettled design choice, dependency or trade-off as an `[open]` decision
   with options, facts and a recommendation. Check the version requirements for any proposed
   dependency. Keep future decisions in Notes for the plan. Run `cargo xtask specs` on the draft.
4. **Get independent reviews.** Ask the `game-architect` to read the draft in this worktree and give
   a view on each open decision. Record the findings faithfully in English, keeping the drafter's
   recommendation and an owner's choice under each decision. If the expert cannot run, mark its view
   pending and report that before approval. Ask the `planner` to review the resulting draft in this
   worktree. Apply grounded findings and bring unresolved choices to the owner.
5. **Hand back the draft.** Run `cargo xtask check` before committing. Return to `start-milestone` in
   the same chat to present the scope and decisions, or hand the draft path to the owner on a
   draft-only request. Keep draft commits local by default. If the owner wants early publication,
   reuse the milestone's pull request or use `gh pr create --draft` for the single pull request that
   will also carry implementation.
