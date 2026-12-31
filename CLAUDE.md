# CLAUDE.md

Before anything else, read in full:
- `docs/PLAN.md`: the source of truth for decisions, architecture and status. Update its status at the end of
  every milestone.
- `docs/CONVENTIONS.md`: the normative rules for how to build (architecture, server DDD, determinism, tests,
  dependencies, git, glossary). If this file and it disagree, `CONVENTIONS.md` wins.

And check `docs/DESIGN.md` (the game design) whenever the task involves a game rule or number. Do not invent
design: if what you need is not there, ask the owner and record the answer.

## Language

Everything written into the repository is in **English**: code, comments, logs, docs and commit messages.
Talk to the owner in **Portuguese**, including every explanation of a new concept.

## How to work on this project

- The owner is **learning** graphics and MMO programming while building. Every new concept must be explained
  when it shows up (what it is, why it exists, where it lives in the code), in Portuguese.
- Move forward in small milestones that end in something visible. Do not jump ahead in the plan without
  agreeing first.
- Do not add new dependencies without discussing them first and recording the decision in `docs/PLAN.md`.
- Respect the boundaries between crates (`docs/CONVENTIONS.md`, section 4), between the layers of the
  client's modules (`render` < `debug` < `scene` < `app`, section 7.1) and between the layers of the domain's
  modules (ids and values < rule contexts < aggregates < `space`, section 5.1). All are checked by
  `cargo xtask arch`.
- Server: DDD with a rich model, no ECS (`docs/CONVENTIONS.md`, section 5). Client: presentation, never decides
  rules; the renderer draws plain data extracted every frame and never reads game state.

## Workflow with several agents

- Use `start-milestone` to draft, approve and implement a milestone in the same chat and worktree.
  The `game-architect` gives an independent expert view on each open decision and the `planner` reviews
  the draft. The owner chooses the design and dependencies and approves the resulting spec before any
  implementation. Commit the approved spec on the milestone branch. Use `finish-milestone` to verify the
  result, record stress measurements on the current machine, update the plan, run the `reviewer` and hand
  over the single pull request. Merge the latest `main` into the branch and pass the check before publishing.
- **One task = one branch = one pull request.** Commit and push only on your task branch; never commit or push
  to `main`, never merge. The owner reviews and merges. GitHub enforces this on `main` (a ruleset with no
  bypass: no direct push, no force push, pull requests only, squash merge).
- **One agent per milestone, each in its own worktree** (`cargo xtask worktree <branch>`), never switching the
  main copy's checkout. Run each parallel agent as its own Claude Code session started inside its worktree.
  A subagent's shell returns to the project root after every command, so a subagent given a worktree prefixes
  every command with `cd <worktree> &&`. Details in `docs/CONVENTIONS.md`, section 13.
- **One chat per milestone.** Use it from the first draft through handoff. Keep commits local through
  acceptance and review by default, then publish the spec and implementation in one push. Reuse the
  milestone pull request if one already exists. For manual publication, give the owner the absolute
  `git -C` command and pull request details. Start the next milestone in a new chat in the main copy when ready.
- **Worktrees of merged pull requests are pruned** by `cargo xtask worktree --prune`, which `start-milestone`
  and `draft-spec` run first: it removes a worktree and its local branch only when clean and at exactly the
  merged commit, and keeps anything else. Files ignored by git go with the worktree, and a session still open in
  a merged worktree loses its directory: close the finished milestone's session first.
- `rm -rf`, `git reset --hard`, `git clean -f` and force push are denied by the permissions. If something is
  refused, do not look for a way around it: change approach or ask the owner.

## Definition of done

Nothing is done without `cargo xtask check` passing (formatting, clippy without warnings, tests, `cargo-deny`'s
licenses, bans and sources, architecture, spec rules), `cargo xtask accept` passing when the milestone has GPU acceptance tests, tests for the new code,
the result seen working, the plan updated and the new concepts explained. Every acceptance criterion of a spec is an
automated test or an explicit owner check. Details in `docs/CONVENTIONS.md`, sections 2 and 11.

A Claude Code hook (`.claude/settings.json`) runs `cargo xtask check` when you finish, if Rust, Cargo or
`.claude/` files, the milestone specs or `docs/PLAN.md` changed in the working copy you were in; for subagents, only when they end inside their own
worktree. If it blocks you, fix the cause; never disable or weaken a test, lint or rule to get through.

## Limits of the agent's environment

- If you have a shell **on the owner's Mac** (for example, running in Claude Code inside this folder), run
  `cargo xtask check` and `cargo run -p rol-client` yourself and fix errors in a loop. Before changing code,
  run `cargo xtask check` to know the starting state.
- If you run in a Linux VM without Rust or a GPU (for example, in the Claude chat), **you cannot build or run
  the game**: write the code carefully and ask the owner for the output of `cargo xtask check`.
- If `cargo` cannot download crates (`Could not resolve host`, `failed to download`), **do not look for another
  route**: use the offline toolkit, `tools/offline-rust.sh cargo xtask check` (`docs/CONVENTIONS.md`, section 3a). The
  skills take `--offline` (for example `/start-milestone 19 --offline`) to use it from the first command; the Stop
  hook falls back to it by itself.
- Before writing `wgpu` or `winit` code, read the official example **for the pinned version** (the wgpu API
  changes a lot between versions; old tutorials are wrong for 31):
  - examples: `https://raw.githubusercontent.com/gfx-rs/wgpu/v<version>/examples/features/src/...`
  - crate sources: `https://static.crates.io/crates/<name>/<name>-<version>.crate`
  - versions: `https://index.crates.io/...` (the crates.io index is reachable; rustup is not)
- `git commit` and `git push`: only on your task branch, as part of the workflow above. If you are in a VM with
  the folder mounted, leave the commit to the owner (avoids stuck `.lock` files).
- GitHub repository over SSH (`git@github.com:daviarimateia93/rol-v2.git`), branch `main`. Never rewrite history
  that was already pushed (no `--amend`, `rebase` or `push --force` on published commits).
- The owner's Mac: Apple Silicon, rustup through Homebrew (keg-only), PATH set in `~/.zprofile`; the Rust
  version comes from `rust-toolchain.toml`.

## Reference project

`~/Dev/Repositories/personal/roseonline-like` (Java, JMonkeyEngine, ROSE Online assets). It is only a **design
reference**: combat rules, skills, server structure (its DDD inspired ours), lessons on what went wrong. Do not
copy code or assets from it (the ROSE assets are copyrighted and the new game needs original content). See the
"Lessons from roseonline-like" section of the plan.
