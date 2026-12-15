## What

<!-- What changed, in a few lines. Link the milestone spec if any: docs/milestones/NN-*.md -->

## Why

<!-- The reason for the change and the decisions taken. New decisions also go into docs/PLAN.md. -->

## New concepts (in Portuguese, for the owner)

<!-- Explain every concept that is new to the project: what it is, why it exists, where it lives in the code.
     The owner reads this later, so write it so it stands on its own. Write "none" if there is nothing new. -->

## How it was verified

- [ ] the latest `main` is merged into this branch and `cargo xtask check` passes locally (it lints macOS, Windows and Linux)
- [ ] `cargo xtask accept` passes (milestones with GPU acceptance tests)
- [ ] every acceptance criterion of the spec is covered: its `[check]` or `[accept]` test exists and passes, or it is listed below as an owner check
- [ ] the result was seen working (`cargo run -p rol-client`, or the end-to-end test)
- [ ] new code has tests (rules, protocol, world, formats, shaders)
- [ ] `docs/PLAN.md` updated (status, decisions, dependencies)

<!-- Capture or short description of what was seen running. -->

## Owner checks

<!-- What only a person can verify (mouse interaction, an external viewer such as a profiler, judging motion),
     as a checklist for the owner. Never claim these as verified. Write "none" if everything was checked above. -->

## Out of scope / follow-ups

<!-- Anything noticed but not done here: it becomes a note for the owner, never silent scope creep. -->
