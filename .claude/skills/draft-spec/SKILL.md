---
name: draft-spec
description: Draft the spec of a rol-v2 milestone (docs/milestones/NN-*.md) as a Draft in its own branch and pull request, with every open decision listed for the owner. Use when the owner asks for a milestone spec, and from finish-milestone for the next milestone. Never approves a spec.
---

# Draft a milestone spec

The argument is the milestone number (for example `4`), optionally followed by `--offline`. The result is a
**Draft** spec in a pull request of its own, waiting for the owner's answers. Approving is the owner's: this skill never sets `Approved`
(`start-milestone` records the owner's answers, see its step 2). Specs are drafted one milestone ahead, not
further: a spec written long before its turn describes code that will have changed.

As a subagent, your shell returns to the project root after every command: prefix every command with
`cd <worktree> &&` and use absolute paths for files.

**Offline Rust** (docs/CONVENTIONS.md, section 3a). With `--offline`, or as soon as a `cargo` command fails
with a network error (`Could not resolve host`, `failed to download`), run every `cargo` command of this skill
through `tools/offline-rust.sh` (for example `tools/offline-rust.sh cargo xtask check`), in the main copy and in
the worktrees alike, and tell the owner you did. If `tools/offline-rust.sh --available` fails, say so and stop:
another route to crates.io is the owner's to give.

0. Run `cargo xtask worktree --prune` (from the main copy, or as a subagent with
   `cd <main copy> &&`): it removes the worktrees and local branches of merged pull requests, so finished
   copies do not pile up, and lists what it keeps with the reason. If it fails or cannot ask GitHub, go on.
1. **Stop if the spec already exists or is being drafted**, and tell the owner where it is: after
   `git fetch origin`, a `docs/milestones/NN-*.md` on `origin/main`, an open pull request from the branch
   `docs-mNN-spec` (`gh pr list --head docs-mNN-spec`), the remote branch `origin/docs-mNN-spec`, the local
   branch `docs-mNN-spec` or the worktree `.claude/worktrees/docs-mNN-spec` (another agent may be writing it).
   Two writers of one spec would conflict.
2. **Read** `CLAUDE.md`, `docs/PLAN.md` (the roadmap entry of milestone N, the decisions, the open questions of
   section 5 due at N, the notes that earlier specs left for milestone N in its roadmap entry, the lessons),
   `docs/CONVENTIONS.md`, `docs/DESIGN.md`, `docs/milestones/README.md` (the
   template and the rules) and the latest specs (format and lessons). Read the code the milestone builds on.
   When the roadmap entry has a *Reference* line, or DESIGN names a ROSE reference for what the milestone
   decides, read those files in the reference project (`CLAUDE.md` gives its path) before writing: a fact about
   ROSE in the spec cites its file and section, and what the reference does not settle is an `[open]` decision,
   never a fact. If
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
5. **Check and commit**: `cargo xtask specs`, then `cargo xtask check`, in the worktree; fix what fails, then
   commit (English message). Committing before the review keeps the reviewer from finding uncommitted work
   that is not its own.
6. **Expert view**, when the spec has `[open]` decisions: run the `game-architect` agent on the spec (worktree
   path and spec file), giving it the spec and the plan, not your opinion of the options, so its reading is
   independent. Under each decision, after your recommendation, add its verdict and reasons **faithfully,
   translated into English** (its report is in Portuguese; summarize, never soften) as an `- **Expert view**:`
   item, then an `- **Owner's choice**: pending.` item. Never rewrite your recommendation to match it: the owner
   sees both and decides. A choice it raises that this milestone must make becomes a new `[open]` decision
   (marked as raised by the expert review), with your own recommendation if you have one, or only its view.
   Open questions for later milestones and notes for later specs go to the spec's "Notes for the plan" section,
   which the milestone's own pull request moves into `docs/PLAN.md`. Fix plain factual errors it finds, and say
   so in the commit. Check and commit again.
   A subagent that cannot launch agents writes `- **Expert view**: pending (to be added by the agent that
   launched this draft).` and the `Owner's choice` item under each decision, says so in the pull request and in
   its report, and goes on: the agent that launched it adds the expert view (`finish-milestone`, step 8).
7. **Review**: run the `planner` agent on the draft, after the expert view so the decisions it raised are
   reviewed too, giving it the worktree's absolute path and the branch. Apply the findings that are right
   (check and commit again); keep the others for the owner. A subagent that cannot launch agents reads
   `.claude/agents/planner.md` and goes through its checklist itself, and says so.
8. **Pull request**: `git fetch origin`, `git merge origin/main`, `cargo xtask check`, then
   `git push -u origin docs-mNN-spec` and `gh pr create --title "Milestone N spec (draft): <title>"`. The body
   says what the milestone delivers, lists every `[open]` decision with the recommendation and the expert view
   side by side, and ends with how approval works: the agent working with the owner (`start-milestone`) adds its
   synthesis, the owner chooses, the agent records the answers and rewrites the scope to match, the owner
   approves that text, the agent sets `Approved`, and the owner merges.
9. **Report**, in Portuguese: the pull request link and each open decision in a sentence or two, with the
   recommendation and the expert view (or that the expert view is still to be added). Running in the
   background, this report goes to the agent that launched you, which passes it on to the owner.
