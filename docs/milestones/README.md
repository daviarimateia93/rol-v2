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
Observable checks: what is seen on screen, what a test proves, what a number must be.

## Tests
The automated tests this milestone adds (no GPU unless stated).

## New concepts
The concepts the owner will learn here, to be explained in Portuguese in the pull request.
```
