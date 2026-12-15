# Milestone specs

Every milestone of the roadmap (`docs/PLAN.md`, section 4) gets a spec here **before** work starts. The spec is
what lets an agent work alone: it says what to build, what not to build and how to know it is done.

Lifecycle, written in the spec's `Status` line:
1. **Draft**: written by an agent or the owner; may contain open questions.
2. **Approved**: the owner answered the open questions and approved the scope. Only now can work start.
3. **Done**: set in the pull request as `Done (<date>, PR #<number>)`, so it reaches `main` exactly when the
   owner merges; `docs/PLAN.md` updated in the same pull request.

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
items. A criterion without a tag is incomplete: the reviewer reports it.

## Template

```markdown
# Milestone NN: title

Status: Draft | Approved (date) | Done (date, PR #number)

## Goal
One paragraph: what the owner sees when this milestone is done.

## Scope
The parts to build, each small enough to be reviewed on its own.

## Out of scope
What this milestone deliberately does not do (and which later milestone does it).

## Decisions needed before starting
Open questions for the owner, each with the options and a recommendation. Empty when approved.

## Acceptance criteria
Observable checks: what is seen on screen, what a test proves, what a number must be. Each one tagged
`[check: ...]`, `[accept: acceptance_...]` or `[owner]` (see above).

## Tests
The automated tests this milestone adds, split into `cargo xtask check` tests (no GPU) and
`cargo xtask accept` tests (GPU, named `acceptance_...`).

## New concepts
The concepts the owner will learn here, to be explained in Portuguese in the pull request.
```
