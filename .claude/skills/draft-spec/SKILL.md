---
name: draft-spec
description: Draft the spec of a rol-v2 milestone (docs/milestones/NN-*.md) as a Draft in its own branch and pull request, with every open decision listed for the owner. Use when the owner asks for a milestone spec, and from finish-milestone for the next milestone. Never approves a spec.
---

# Draft a milestone spec

The argument is the milestone number (for example `4`). The result is a **Draft** spec in a pull request of
its own, waiting for the owner's answers. Approving is the owner's: this skill never sets `Approved`
(`start-milestone` records the owner's answers, see its step 2). Specs are drafted one milestone ahead, not
further: a spec written long before its turn describes code that will have changed.

As a subagent, your shell returns to the project root after every command: prefix every command with
`cd <worktree> &&` and use absolute paths for files.

1. **Stop if the spec already exists**: a `docs/milestones/NN-*.md` on `origin/main` (after `git fetch origin`),
   or an open pull request from the branch `docs-mNN-spec` (`gh pr list --head docs-mNN-spec`). Tell the owner
   where it is instead.
2. **Read** `CLAUDE.md`, `docs/PLAN.md` (the roadmap entry of milestone N, the decisions, the open questions of
   section 5 due at N, the lessons), `docs/CONVENTIONS.md`, `docs/DESIGN.md`, `docs/milestones/README.md` (the
   template and the rules) and the latest specs (format and lessons). Read the code the milestone builds on. If
   milestone N-1 is still in a pull request, read its diff and its "Out of scope / follow-ups" too
   (`gh pr list`, `gh pr view`, `gh pr diff`): the spec builds on what N-1 really did.
3. **Create the working copy**: `cargo xtask worktree docs-mNN-spec` (NN with two digits), and work only there.
4. **Write `docs/milestones/NN-<slug>.md`** from the template, with `Status: Draft`. The slug comes from the
   roadmap title (`Textures and materials` → `04-textures-materials.md`).
   - **Scope**: exactly the roadmap entry, small enough to end in something visible; nothing from later
     milestones. Say where new code goes in the client's layers (CONVENTIONS 7.1) or which crate.
   - **Decisions**: never decide for the owner. Every game design choice (DESIGN.md), every new dependency and
     every trade-off the plan does not settle goes in "Decisions needed before starting" as its own item marked
     `[open]`, with the options, the facts behind each one, and a recommendation. For a dependency, check the
     whole chain of version requirements in the crates.io index (CONVENTIONS 12) and say which versions you
     checked. The open questions of PLAN section 5 due at milestone N are decisions here.
   - **Acceptance criteria**: observable, each tagged `[check: ...]`, `[accept: acceptance_...]` or `[owner]`
     (only what a machine cannot judge).
   - **Tests** and **New concepts**: complete enough for the owner, who is learning.
   - **Only the spec file changes.** No edit to `docs/PLAN.md`: the milestone's own pull request records its
     decisions there, and a second writer of the plan would conflict with the milestone in progress.
5. **Check**: `cargo xtask specs`, then `cargo xtask check`, in the worktree. Fix what fails.
6. **Review**: run the `planner` agent on the draft, giving it the worktree's absolute path and the branch.
   Apply the findings that are right; keep the others for the owner. A subagent that cannot launch agents
   reads `.claude/agents/planner.md` and goes through its checklist itself, and says so.
7. **Pull request**: commit (English message), `git push -u origin docs-mNN-spec`, and
   `gh pr create --title "Milestone N spec (draft): <title>"`. The body says what the milestone delivers, lists
   every `[open]` decision with its options and the recommendation, and ends with how approval works: the owner
   answers the decisions, an agent records the answers and sets `Approved`, and the owner merges.
8. **Tell the owner**, in Portuguese: the pull request link and each open decision in a sentence or two, with
   the recommendation.
