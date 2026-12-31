# Milestone specs

Every milestone of the roadmap (`docs/PLAN.md`, section 4) gets a spec here **before** implementation starts.
It defines the scope, exclusions and how to verify the result. Draft, approve and implement in the same
chat and milestone worktree, as described in `docs/CONVENTIONS.md`, section 13a.

Lifecycle, written in the spec's `Status` line:
1. **Draft.** Write the spec on the milestone branch. The `game-architect` adds an independent view to every
   open decision and the `planner` reviews the draft. Record the owner's choices and keep the status `Draft`
   until the owner approves the resulting text.
2. **Approved** (`Approved (<date>)`). Commit this status on the same branch after the owner's approval in
   the milestone chat. Implementation now starts in that worktree.
3. **Done** (`Done (<date>)` or `Done (<date>, PR #<number>)`). After acceptance, update the spec and
   `docs/PLAN.md` in the same commit. Include the pull request number when already available. The spec and
   its implementation reach `main` together when the owner merges the milestone pull request. Keep the
   work local through acceptance and review by default, then publish in one push. Reuse the milestone's
   pull request if one already exists.

File name: `NN-short-slug.md` (for example `03-groundwork-tools.md`). The task branch uses the same number:
`m03-<slug>`.

## Every acceptance criterion is a test or an owner check

A milestone is delivered when a machine says so, not when someone believes it. So **every acceptance criterion
is tagged** with how it is verified, and nothing is left in between:

- `[check: <how>]`: verified by `cargo xtask check` (no GPU): a named test, a clippy step, a build with a feature.
  Runs on every machine, in the agents' Stop hook and before every push.
- `[accept: <test name>]`: verified by `cargo xtask accept`: a test that needs a GPU, usually rendering offscreen
  and checking pixels. Test names start with `acceptance_` and are `#[ignore]`d, so the normal check skips them;
  `cargo xtask accept` runs them. Runs on a machine with a GPU (the owner's Mac, agents running on it).
- `[owner]`: verified by a person, because a machine cannot judge it well (motion, feel, an external viewer).
  These become the "Owner checks" of the pull request, and an agent never claims them as verified.

A milestone is done when `cargo xtask check` and `cargo xtask accept` pass and the owner ticked the `[owner]`
items. A criterion without a tag is incomplete: `cargo xtask check` reports it.

## Open decisions

Each decision the owner must take is its own list item in "Decisions needed before starting", marked `[open]`,
with the options, the facts behind each one and up to three views, each written by a different agent, none
editing another's:

1. the **drafter's recommendation** (`draft-spec`), which looks at the milestone;
2. the **expert view** (the `game-architect` agent), judged against where the game must end up; a drafter
   running in the background, which cannot launch agents, writes `Expert view: pending` and the agent that
   launched it fills it in;
3. the **synthesis** (the agent working with the owner, in `start-milestone`), which weighs the two with what the
   conversation knows: the owner's preferences, the size of the milestone, work in progress elsewhere.

Then comes the `Owner's choice` item, pending until the owner answers. The owner may follow any view or answer
otherwise. A decision raised by the expert may carry only its view and the later ones. When the owner answers,
`[open]` becomes `(answered <date>)` and the choice is written with its reason; the agent rewrites the scope for
the answers, and the owner approves that text before the status becomes `Approved`. An approved spec has no
`[open]` and no pending item left.

Open questions for later milestones and notes for later specs go to the spec's optional "Notes for the plan"
section; the milestone's pull request moves them into `docs/PLAN.md` (open questions into section 5, notes into
the later milestone's roadmap entry, where its drafter reads them).

## Milestone numbers in the specs

A milestone number in a spec's text points to the roadmap of `docs/PLAN.md` **as it stands now**: the specs were
rewritten to the numbers of 2026-12-30, when eight milestones (19 to 26: combat attributes and formulas, equipment,
progression, passive skills, active skills and statuses, ranged combat, consumables, equipment degree) were
inserted before Audio, which became 27 (the editor 28, standalone maps 29, accounts 30, ROSE systems 31, the second
region 32, operations 33). The rewrite followed each spec's own era (a spec written before 2026-12-25 used a
roadmap of 24 milestones, whose 11 to 24 are today's 12 to 18 and 27 to 33).

Three kinds of text keep the numbers they had, on purpose: sentences that **describe** a renumbering, which are
history and not pointers (specs 08, 09, 10 and 11: "renumbers milestones 11 to 24 as 12 to 25", "milestones 12 to 25
become 13 to 26 if the cards move"); a **quotation** of an older plan; and a few notes that name milestone 10 for
GPU culling, materials as indices into texture arrays and the props' memory budget: milestone 10's spec moved
those to "Research and polish" in `docs/PLAN.md`, so they now point to no milestone.

## Checked by a machine

`cargo xtask check` (and `cargo xtask specs` alone) checks every spec here:

- the file is `NN-slug.md` and starts with `# Milestone N: title`, then the `Status` line;
- every section of the template is present (the decisions section may be renamed once answered, as long as it
  starts with "Decisions");
- every acceptance criterion carries a tag, and `acceptance_...` names are not repeated;
- an `Approved` or `Done` spec has no `[open]` decision and no pending expert view, synthesis or owner's choice,
  each named by its decision;
- the milestone is in the roadmap of `docs/PLAN.md`, ticked exactly when the spec is `Done`;
- every acceptance test named by a `Done` spec still exists in the code.

## Template

```markdown
# Milestone N: title

Status: Draft | Approved (date) | Done (date) | Done (date, PR #number)

## Goal
One paragraph: what the owner sees when this milestone is done.

## Scope
The parts to build, each small enough to be reviewed on its own.

## Out of scope
What this milestone deliberately does not do (and which later milestone does it).

## Decisions needed before starting
- **D1. Short name** [open]: the question, the options with the facts behind each one (versions checked,
  platform support), and the drafter's recommendation. Becomes `(answered <date>)` once the owner answers.
  - **Expert view**: the `game-architect` agent's verdict (keep, change, reframe or defer) and reasons.
  - **Synthesis**: added by the agent working with the owner when the decisions are presented.
  - **Owner's choice**: pending. (Then the owner's answer and its reason.)

## Acceptance criteria
Observable checks: what is seen on screen, what a test proves, what a number must be. Each one tagged
`[check: ...]`, `[accept: acceptance_...]` or `[owner]` (see above).

## Tests
The automated tests this milestone adds, split into `cargo xtask check` tests (no GPU) and
`cargo xtask accept` tests (GPU, named `acceptance_...`).

## New concepts
The concepts the owner will learn here, to be explained in Portuguese in the pull request.

## Notes for the plan
Optional: open questions for later milestones and notes for later specs, moved into `docs/PLAN.md` by the
milestone's pull request.
```
