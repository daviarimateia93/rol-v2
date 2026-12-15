# rol-v2: conventions

This document is **normative**: it applies to all code, tests and documents in the project, whether written by
a person or by an agent. Every rule states its reason. Decisions, architecture and status live in
`docs/PLAN.md`; this document holds the rules for how to build.

Rules a machine can check are checked by `cargo xtask check` (section 3). Everything else is protected by
review and by behavior tests.

## 1. Language

- **Everything in the repository is in English**: names, comments, log and error messages, documentation,
  commit messages. English is the language of the Rust ecosystem and of the libraries we use, and one
  language everywhere keeps one vocabulary.
- **Conversations with the owner are in Portuguese**, including explanations of new concepts.
- Domain terms have a single name, defined in the glossary (section 14). A new game concept enters the glossary
  first.

## 2. Definition of done

A milestone, or any task that touches code, is only done when:

1. `cargo xtask check` passes (formatting, clippy without warnings, tests, architecture rules), and
   `cargo xtask accept` passes when the milestone has GPU acceptance tests;
2. all new rule, protocol, world or format code has tests; every new shader is validated by the shader test;
3. the result was **seen working** (`cargo run -p rol-client`, or the end-to-end test once there is a server),
   not just compiled;
4. `docs/PLAN.md` is up to date (milestone status, new decisions, new dependencies);
5. the new concepts were explained to the owner, in Portuguese (the project is also a study project): in the
   conversation, and in the "New concepts" section of the pull request so nothing is lost when the owner was
   not watching;
6. the work is in a pull request that follows the template, with the latest `main` merged into the branch and
   `cargo xtask check` passing after that merge (section 13).

## 3. Automated checks

| Where | What |
|---|---|
| `cargo xtask check` | formatting (`cargo fmt --check`), clippy with warnings as errors for this machine **and for the other two target platforms** (macOS, Windows, Linux: checking never links, so no other OS is needed), tests and architecture rules; shows every failure at once |
| `cargo xtask check --quick` | formatting, clippy for this machine only and architecture rules (no tests) |
| `cargo xtask arch` | only the architecture rules |
| `cargo xtask accept` (from milestone 3) | the GPU acceptance tests (`acceptance_...`, `#[ignore]`d in the normal check): render offscreen and check pixels. Needs a GPU, so it runs on the owner's Mac and agents running on it, not in the Stop hook |
| workspace lints (`Cargo.toml`) | `unsafe` forbidden; `dbg!`, `todo!`, `unimplemented!`, `println!` and `eprintln!` fail the check (use the `log` crate) |
| Claude Code hooks `Stop` and `SubagentStop` (`.claude/settings.json`, `check-on-stop.sh`) | when an agent finishes, runs `cargo xtask check` on the working copy it was in, if Rust, Cargo or `.claude/` files changed since the last passing run; on failure the agent is sent back to fix it. A subagent is checked only when it ends inside its own worktree, so read-only subagents (the reviewer) are never blocked for work that is not theirs. The script needs `bash`: macOS, Linux or Git Bash on Windows |
| CI (`.github/workflows/check.yml`) | **manual only** ("Run workflow" in the GitHub Actions tab): `cargo xtask check` natively on Linux, macOS and Windows, when the owner wants the tests run on the other platforms too (for example before a release) |
| GitHub ruleset "protect main" | on the server, for everyone (no bypass, since agents push with the owner's credentials): `main` cannot be deleted or force-pushed and changes only through a pull request, merged by squash (section 13) |
| permissions (`.claude/settings.json`) | `rm -rf`, `git reset --hard`, `git clean -f` and force push are denied to agents; `git switch` and `gh pr merge` always ask |

Every new crate declares `[lints] workspace = true` in its `Cargo.toml`. An exception to a lint is local
(`#[allow(...)]` on the item) and comes with a comment explaining why.

## 4. Architecture between crates

| Crate | Role | Style | May depend on | Never depends on |
|---|---|---|---|---|
| `rol-protocol` | network messages, versioned | plain data, only primitives and ids | `serde` | renderer, rules, server |
| `rol-world` | map and cell format, `height(x, z)`, later navmesh and zones | data and queries | — | renderer, protocol, rules, server |
| `rol-sim` | deterministic rules shared by the client (prediction) and the server | functional core | `rol-world` | renderer, protocol, server |
| `rol-assets` | cooker: glTF in, the game format with LODs and HLOD out | pure offline functions | `rol-world` | renderer, server |
| `rol-server` | the game domain | **DDD with a rich model** (section 5) | `rol-sim`, `rol-world` | renderer, protocol, infrastructure, network, database |
| `rol-infrastructure` | server executable: network, protocol ↔ domain translation, persistence, loop clock, wiring | adapters | `rol-server`, `rol-protocol`, `rol-world`, `rol-sim` | renderer |
| `rol-client` | window, renderer, scene, input, camera, UI, network | presentation, **not DDD** (section 7) | `rol-sim`, `rol-world`, `rol-protocol` | `rol-server`, `rol-infrastructure` |
| `xtask` | project automation | tool | only the standard library | — |

The "never depends on" column is encoded in `crates/xtask/src/architecture.rs`; the rules for crates that do
not exist yet are already there and start applying when the crate is created.

Create a new crate only when (1) the boundary must be enforced by the compiler, (2) another crate will reuse
that piece, or (3) compile times call for it. Inside a crate, organize by modules.

## 5. Server: DDD with a rich model

Inspired by the roseonline-like server (its `docs/architecture/server.md`), adapted to Rust.

1. **Contexts are modules of `rol-server`** (`combat`, `stat`, `skill`, `item`, `player`, `monster`,
   `space`...). The layer graph between them will be documented here and checked by `cargo xtask arch` when
   the crate is created (milestone 12), in the role of the reference's `ServerArchitectureTest`.
2. **Rich model, "Tell, don't ask".** The aggregate performs the operation and decides; the caller does not
   read its state to decide for it. Handlers in `rol-infrastructure` are thin.
3. **Real encapsulation.** Aggregate fields are private. No generic setters: the aggregate exposes operations
   that mean something in the domain (`equip`, `learn_skill`, `take_damage`).
4. **Denials are domain vocabulary.** An operation that can be refused returns
   `Result<T, OperationNameDenial>`, with an enum of named reasons. Never `bool`, never `panic`.
5. **Aggregates refer to each other only by id.** An aggregate does not hold another aggregate or the space.
   Operations across aggregates (attacking, trading, entering the map) are orchestrated by the **`Space`**,
   which owns every entity in that space.
6. **Outgoing events.** Operations record domain events (what happened); the domain never sends anything over
   the network. `rol-infrastructure` translates the events into `rol-protocol` messages and decides who
   receives them (private to the player or visible to those around).
7. **Repositories are traits** in the domain; the implementations live in `rol-infrastructure`.
8. **Time is injected.** The domain advances by the loop's tick (fixed step) and uses `Duration` and its own
   types; milliseconds and primitives exist only at the boundary with the protocol and the database.
9. **The server only knows opaque visual and icon ids** (`visual_id`, `icon_id`), never asset paths or
   rendering concepts.
10. **One factory per aggregate** is the only construction path used by the infrastructure (loading from the
    database, creating a character); domain tests may construct directly.
11. **No ECS on the server.** Aggregates are plain structs stored by id in the `Space`.
12. **Roles have names.** Use the role's name, not a generic one: `caster`, `attacker`/`defender`,
    `melee_target`, `splash_epicenter`, `move_goal` (glossary).

## 6. Simulation and determinism

Applies to `rol-sim` and to the domain in `rol-server`.

- Fixed time step; no system clock inside the rules.
- Randomness only through a seeded generator, passed in from outside.
- No iterating a `HashMap`/`HashSet` where the order affects the result (use a `BTreeMap` or sort).
- No IO, threads or global state.
- A mandatory determinism test: the same seed and the same inputs produce the same final state.
- **The limit of determinism:** it is guaranteed within the same binary and the same platform. The client
  (for example ARM on a Mac) and the server (x86 on Linux) may differ in the last bit of an `f32`. That is why
  the server is the authority, the client's prediction only approximates and gets corrected, and replays run on
  the platform they were recorded on. Do not try to get bit-for-bit equality across platforms.
- Procedural generation is deterministic too: the same seed and the same rules give the same world.

## 7. Client and renderer

- **The client does not decide rules.** It projects the state authorized by the server, predicts its own
  movement with `rol-sim` and accepts the server's correction.
- Client entities are **visual mirrors** of the server's (interpolated position, animation, effects), not
  domain contexts.
- Interface: views draw, view models hold the presentation state; game rules never live in the UI.
- **Before writing `wgpu` or `winit` code, read the official example for the pinned version** (the API changes
  a lot between versions; old tutorials are wrong).
- Every shader lives in `crates/client/shaders/*.wgsl` and is validated by the shader test. Every struct sent to
  the GPU has a test comparing the Rust layout with the WGSL one.
- Colors in linear RGB; right-handed world, +Y up, 1 unit = 1 meter.
- **Three platforms** (macOS, Windows, Linux): no file paths built by hand with `/` (use `std::path`), no
  single-OS API without an alternative for the others, and an optional GPU feature only after checking that
  the adapter supports it (Metal, DX12 and Vulkan do not support the same things).
- Every text visible to the **player** is a localization key, never a string literal in the code. Developer-only
  text (debug overlays, logs, statistics) is plain English and needs no key.

## 8. Data, content and formats

- Content (items, skills, monsters, map) is **data**, never generated code.
- Every file format has a version number and a loading test.
- The cooker's output is deterministic: the same input gives the same bytes.
- Data tables (items, skills, monsters, drops) are validated by tests and identified by a hash that the client
  and the server compare in the handshake.
- **Economy:** equipment items are instances with a unique id; every operation that moves items or money between
  owners is an atomic transaction (all or nothing) and records an entry in the audit log. No code creates items
  or money outside a source foreseen in the design (drop, shop, reward).
- Content is original; every asset records its source and license. No ROSE assets.

## 9. Performance and the frame

- No disk or network reads on the frame thread; loading happens on another thread.
- Avoid allocating memory every frame in hot loops (reuse buffers).
- Every feature with a frame cost runs in the stress scene and respects the plan's budget.
- Optimization comes with measurements before and after.

## 10. Errors, logs and security

- Bad data coming from a file, the network or a player becomes a `Result` with a descriptive error, never a
  `panic`.
- `panic`, `unwrap` and `expect` only for programming errors and invariants; `expect` states which invariant.
- Logs through the `log` crate (filterable with `RUST_LOG`), with no sensitive data (passwords, tokens).
- **The server never trusts the client:** every message is validated (format, limits, frequency) and every
  intent is validated by the domain (range, cooldown, ownership, speed). An invalid message disconnects.
- No secret (password, key, token) enters the repository; sensitive configuration comes from the environment.
- Passwords only with a strong hash (argon2); every GM command is recorded in the audit log.

## 11. Tests

- Test names describe the behavior in `snake_case`: `equip_is_denied_below_required_level`,
  `triangles_are_counter_clockwise_from_outside`.
- Cover the accepted path, the denied path, lifecycle transitions and cancellation.
- An event test checks the **exact event** emitted, not just that some event came out.
- A test involving time advances the simulation's tick; it never sleeps waiting for the clock.
- Protocol messages: a round-trip test (serialize and deserialize) and fuzzing of the decoder.
- **End-to-end**: a real windowless server and bot clients that connect, walk and attack, with assertions on the
  state (from milestone 12). Recorded replays become regression tests.
- **Every acceptance criterion of a milestone spec is either an automated test or an explicit owner check**
  (tags `[check: ...]`, `[accept: acceptance_...]`, `[owner]`; see `docs/milestones/README.md`). A feature is
  delivered when a machine says so: a criterion with no test and no `[owner]` tag is incomplete.
- GPU acceptance tests check pixels at positions computed from known world points, with a color tolerance, so
  they do not depend on exact images. Golden images (whole-image comparison) only in stable milestones
  (terrain, shadows).
- Never disable, ignore or weaken a test to make the check pass; if the test is wrong, fix it and explain why.
  A test whose expected behavior changes **by design** (the milestone spec says so, for example reversed-Z
  inverting the depth range) is rewritten to the new behavior, with the reason in the commit message.

## 12. Dependencies

- A new dependency only after being discussed with the owner and recorded in `docs/PLAN.md` (decision and
  reason). Declared once in `[workspace.dependencies]`; the exact versions are locked by the committed
  `Cargo.lock`. Use an exact `=` requirement where two pieces must match precisely (a wire protocol, for
  example a profiler client and its viewer), and record the pair in the plan.
- Before choosing a crate that integrates with another (a wgpu helper, a profiler backend), check the **whole
  chain** of version requirements in the crates.io index, not only the crate itself.
- Prefer the standard library and what is already in the project.
- The Rust version is pinned in `rust-toolchain.toml`, with the same `rust-version` in `Cargo.toml`. Upgrading
  is a task of its own: change both together, fix what the new lints point out and record it in the plan.

## 13. Git and pull requests

Several agents may work at the same time. The flow keeps them apart and keeps `main` always green.

- **One task = one branch = one pull request.** Branch names: `mNN-<spec slug>` for milestone work (spec
  `03-groundwork-tools.md` → `m03-groundwork-tools`), `fix-<slug>`, `docs-<slug>` or `chore-<slug>` otherwise.
- **One agent per milestone.** A milestone's scope items edit the same files, so splitting one across agents
  only produces conflicts. Parallel agents work on **different areas**: another milestone that touches other
  crates, drafting the next milestone specs, design questions, tests or tooling.
- **Agents never commit or push to `main` and never merge.** They commit on their task branch, push it and
  open a pull request with the template (`.github/pull_request_template.md`). The owner reviews and merges.
- **Checking is local** (no automatic CI): before opening or updating a pull request, merge the latest `main`
  into the branch (`git fetch origin` + `git merge origin/main`) and run `cargo xtask check`; say so in the pull
  request. Conflicts in shared files (`docs/PLAN.md`, `Cargo.lock`) are resolved in that merge.
  The owner merges only branches that are up to date with `main` (GitHub shows "out-of-date" otherwise).
  Prefer **squash merge**, so `main` gets one commit per task.
- **Every agent works in its own git worktree**, created with `cargo xtask worktree <branch>`: a working copy
  in `.claude/worktrees/<branch>` of the main copy (ignored by git). A new task branches from `origin/main`
  without tracking it (`--no-track`); an existing branch (local or pushed) is resumed. Where the filesystem
  clones instantly (APFS on macOS; btrfs or xfs on Linux) the build cache is cloned too, keeping file times:
  a worktree is ready in about 4 s and its first check takes about 15 s on the owner's Mac, instead of a cold
  build of several minutes and ~2 GB. On other filesystems (ext4, NTFS, a non-APFS Mac volume) the first build
  starts cold or is a slow full copy. Nobody switches the main copy's checkout, which may be in use. Remove the
  worktree after the merge: `git worktree remove .claude/worktrees/<branch>`.
- **How to run agents in parallel**: one Claude Code session per worktree, started inside it (`cd
  .claude/worktrees/<branch>`, then `claude`), so its shell, the Stop hook and its permissions all work there.
  A subagent's shell returns to the project root after every command: a subagent given a worktree prefixes
  every command with `cd <worktree> &&` (or uses `git -C <worktree>`), and the Stop hook checks a subagent only
  when it ends inside its own worktree, so a subagent working that way runs `cargo xtask check` itself.
- To bring `main` into a task branch, **merge** it (`git merge origin/main`); never rebase a branch that was
  pushed.
- Never rewrite history that was already pushed (`--amend`, `rebase`, `push --force` on published commits).
- Commit messages in English, describing what changed and why. `cargo xtask check` passes before every commit.
- **`main` is protected on GitHub** by the ruleset "protect main" (the repository is public, which makes it
  available on the free plan): no deletion, no force push, changes only through a pull request, squash merge
  only, branches deleted after the merge. There is **no bypass, not even for the owner**, because agents push
  with the owner's credentials: an exception for the owner would be an exception for every agent. In an
  emergency the owner disables the ruleset in Settings → Rules. Locally, the permissions deny `rm -rf`,
  `git reset --hard`, `git clean -f` and force push.
- The Stop hook runs the check when an agent ends its turn, also when it stops mid-task to ask the owner a
  question; it blocks once and lets the agent stop the second time. An agent stopping with work in progress
  says so plainly.

## 13a. Milestone specs

A milestone starts only from an approved spec in `docs/milestones/` (format in `docs/milestones/README.md`):
scope, what is out of scope, acceptance criteria (each one a test or an owner check), expected tests and the
decisions it depends on. An agent
does not widen the scope; anything new becomes a note in the pull request or a question to the owner.

## 14. Glossary (ubiquitous language)

| Term | In code | Meaning |
|---|---|---|
| space | `Space` | the authoritative simulation of a map; owns every entity in it |
| region | `Region` | a large, continuous overworld map, simulated by a persistent space |
| standalone map | `StandaloneMap` | a dungeon, interior or closed city, loaded whole behind a loading screen |
| cell | `Cell` | a square of the map loaded, exported and simulated as a unit |
| area of interest | `AreaOfInterest` (AoI) | the nearby cells whose events a player receives |
| player | `Player` | the aggregate of a player's character |
| monster | `Monster` | the aggregate of an enemy controlled by the server |
| actor | `Actor` | what players and monsters have in common (the reference's `Animate`) |
| denial | `Denial` | a named reason why the domain refused an operation |
| domain event | `DomainEvent` | something that happened in the domain, later translated into a network message |
| caster | `caster` | whoever performs a skill |
| attacker / defender | `attacker` / `defender` | the roles in the damage calculation |
| melee target | `melee_target` | the target of the basic attack in progress |
| splash epicenter | `splash_epicenter` | the center of an area effect |
| move goal | `move_goal` | the point the character is walking to |
| tick | `tick` | one fixed step of the simulation (20 per second on the server) |
| item instance | `ItemInstance` | a concrete item, with a unique id, refining, gems and durability |
| transaction | `Transaction` | an atomic economic operation: everything happens or nothing happens |
| checkpoint | `checkpoint` | a periodic save of the player's state |
| directory | `Directory` | the service that knows which spaces exist and creates instances |
| space transfer | `SpaceTransfer` | moving a player from one space to another, with a single-use token |
| game master | `GameMaster` | a game operator with audited administrative commands |
| text key | `TextKey` | the identifier of a visible text, translated per language |

## 15. Changing a rule

Changed an architecture rule or a convention? Update **together**, in the same commit:
1. this document (and `docs/PLAN.md`, if it is a decision);
2. the matching automated check (`crates/xtask`, lints or the hook);
3. the summary in `CLAUDE.md`, if it mentions the rule.
