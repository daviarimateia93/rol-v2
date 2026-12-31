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

1. `cargo xtask check` passes (formatting, clippy without warnings, tests, architecture rules, spec rules), and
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
| `cargo xtask check` | formatting (`cargo fmt --check`), clippy with warnings as errors for this machine **and for the other two target platforms** (macOS, Windows, Linux: checking never links, so no other OS is needed), tests, `cargo-deny`'s licenses, bans and sources (offline, `deny.toml`), architecture rules and milestone spec rules; shows every failure at once. Without `cargo-deny` installed it fails naming the command that installs it |
| `cargo xtask check --quick` | formatting, clippy for this machine only, `cargo-deny`'s offline checks, architecture rules and milestone spec rules (no tests) |
| `cargo xtask deny` (from milestone 13) | every `cargo-deny` check, the **advisories** included (the RustSec database, fetched over the network, so a new advisory can fail an unchanged tree overnight): run by `finish-milestone` and whenever a dependency is added |
| `cargo xtask specs` | only the milestone spec rules (section 13a, `docs/milestones/README.md`) |
| `cargo xtask arch` | only the architecture rules: between crates (section 4), and between the layers of the client's modules (section 7.1) and of the domain's (section 5.1) |
| `cargo xtask accept` (from milestone 3) | the GPU acceptance tests (`acceptance_...`, `#[ignore]`d in the normal check): render offscreen and check pixels. Needs a GPU, so it runs on the owner's Mac and agents running on it, not in the Stop hook |
| workspace lints (`Cargo.toml`) | `unsafe` forbidden; `dbg!`, `todo!`, `unimplemented!`, `println!` and `eprintln!` fail the check (use the `log` crate) |
| Claude Code hooks `Stop` and `SubagentStop` (`.claude/settings.json`, `check-on-stop.sh`) | when an agent finishes, runs `cargo xtask check` on the working copy it was in, if Rust, Cargo or `.claude/` files, the milestone specs or `docs/PLAN.md` changed since the last passing run; on failure the agent is sent back to fix it. A subagent is checked only when it ends inside its own worktree, so read-only subagents (the reviewer) are never blocked for work that is not theirs. When the run fails with a network error and the offline toolkit is complete, it runs the same check again through `tools/offline-rust.sh` (section 3a). The script needs `bash`: macOS, Linux or Git Bash on Windows |
| CI (`.github/workflows/check.yml`) | **manual only** ("Run workflow" in the GitHub Actions tab): `cargo xtask check` natively on Linux, macOS and Windows, when the owner wants the tests run on the other platforms too (for example before a release) |
| GitHub ruleset "protect main" | on the server, for everyone (no bypass, since agents push with the owner's credentials): `main` cannot be deleted or force-pushed and changes only through a pull request, merged by squash (section 13) |
| permissions (`.claude/settings.json`) | `rm -rf`, `git reset --hard`, `git clean -f` and force push are denied to agents; `git switch` and `gh pr merge` always ask |

Every new crate declares `[lints] workspace = true` in its `Cargo.toml`. An exception to a lint is local
(`#[allow(...)]` on the item) and comes with a comment explaining why.

## 3a. Building offline

Some machines cannot download crates (a corporate network without access to crates.io, an agent's sandbox), and
`cargo xtask check` then fails at its first build with `Could not resolve host: index.crates.io` or `failed to
download`. That is not a defect of the tree. The way through is the **offline toolkit**: everything the check needs,
already on disk, with Cargo told never to use the network.

- **What it is.** A directory, by default `~/.cache/rol-v2/offline-rust` (`ROL_OFFLINE_RUST` overrides it):
  `rustup-home/` (the channel and the three targets of `rust-toolchain.toml`), `cargo-home/` (rustup's proxies in
  `bin/` and `registry/` with every crate of `Cargo.lock`) and `cargo-deny-<version>-<target>/` (the prebuilt
  `cargo-deny` of the version `docs/PLAN.md`, section 7 names).
- **How to use it.** `tools/offline-rust.sh cargo xtask check`; any command works the same way (for example
  `tools/offline-rust.sh cargo xtask worktree m19-<slug>`). `tools/offline-rust.sh --available` exits 0 when the
  toolkit is complete, and `--env` prints the exports. The script sets `RUSTUP_HOME`, `CARGO_HOME`,
  `CARGO_NET_OFFLINE=true` and `PATH`, and changes nothing else. It is the same check with the same rules: never a
  weaker one.
- **When.** The owner can ask for it up front: the skills `start-milestone`, `finish-milestone` and `draft-spec`
  take `--offline` after the milestone number and then run every `cargo` command through the script. Without the
  flag, an agent switches as soon as a `cargo` command fails with a network error, without asking. The Stop hook
  does the same by itself: when its run fails with a network error and the toolkit is complete, it runs the check
  again through it. If the toolkit is missing, say so and stop: another route to crates.io is the owner's to give.
- **Loopback.** The end-to-end tests open sockets on `127.0.0.1`: an agent whose sandbox forbids even that must
  allow loopback connections for `cargo xtask check`.
- **Building it,** once, on a network that reaches rustup's servers, `cargo-deny`'s release on GitHub and
  crates.io. With `RUSTUP_HOME=<dir>/rustup-home` and `CARGO_HOME=<dir>/cargo-home` set: (1) install rustup there and
  run `rustup show` inside the repository, which installs the channel and the targets of `rust-toolchain.toml`;
  (2) unpack the `cargo-deny` release for the machine's target into `<dir>/cargo-deny-<version>-<target>/` (or
  `cargo install cargo-deny --version <version> --locked` with the same `CARGO_HOME`); (3) `cargo fetch --locked`
  in the repository, which fetches the crates for every target. Then `tools/offline-rust.sh --available`.
- **Keeping it current.** The cache holds exactly the crates of the `Cargo.lock` it was filled with. A pull request
  that adds or bumps a dependency needs the toolkit refreshed (step 3 again, online) before anyone can check it
  offline, and says so in its description.

## 4. Architecture between crates

| Crate | Role | Style | May depend on | Never depends on |
|---|---|---|---|---|
| `rol-protocol` | network messages, versioned; the preamble, their encoding and the reading of a byte stream into messages, as pure functions over bytes; a model of a connection's conditions (latency, jitter, loss: the network conditioner, milestone 14) | plain data, only primitives and ids; no socket, no clock | `serde`, `postcard` only (a direct-dependency rule) | renderer, rules, server |
| `rol-world` | map and cell format, `height(x, z)`, later navmesh and zones; interprets bytes, never opens files | data and queries | `glam` | renderer, protocol, rules, cooker, server, file decoders (`png`) |
| `rol-sim` | deterministic rules shared by the client (prediction) and the server, and the predicting side's pure core (milestone 14: a client's estimate of the server's clock, `ServerClock`, and its prediction, `Prediction`, shared by the game client and the bots, never used by the server) | functional core | `rol-world`, `glam` | renderer, protocol, server, file decoders (`png`) |
| `rol-cooked` | the cooked data's formats (meshes, materials, textures, the region's far props) and the keys of cooked files, shared by the cooker and the client, as `rol-protocol` is for the network | data, pure encoders and decoders; opens no file | nothing (at most `glam`, `bytemuck`) | renderer, cooker, server, file decoders (`png`, `gltf`, `serde_json`), the texture encoder (`block_compression`) |
| `rol-data` | versioned combat tables, their validation and their stable hash (milestone 15, D8) | pure readers over bytes; opens no file | `ron`, `serde` only | renderer, simulation, domain, protocol, infrastructure, cooker |
| `rol-assets` | cooker: sources (glTF, the region's generator) in, the game format with LODs and HLOD out; a program, `cargo xtask cook` | pure offline functions | `rol-world`, `rol-cooked` | renderer, server |
| `rol-server` | the game domain | **DDD with a rich model** (section 5) | `rol-sim`, `rol-world`, `glam` | renderer, protocol, infrastructure, network (`tokio`), database, `rol-data`, `ron`, `serde` |
| `rol-infrastructure` | server executable: network, protocol ↔ domain translation, persistence, loop clock, wiring | adapters | `rol-server`, `rol-protocol`, `rol-world`, `rol-sim`, `rol-cooked` (the cooked files' keys), `rol-data` (validates combat tables), `glam`, `tokio` (`rol-bot` only as a dev-dependency: its tests run bots) | renderer |
| `rol-bot` | a client without a window driven by code, for the end-to-end tests and load: a library and a program | a client like any other | `rol-protocol`, `rol-sim` and `glam` (it follows walks and predicts with the client's rules, milestone 14), `rol-world` and `rol-cooked` (the manifest's data hash), `rol-data` (the tables hash), `tokio` | `rol-server`, `rol-infrastructure`, renderer |
| `rol-client` | window, renderer, scene, input, camera, UI, network | presentation, **not DDD** (section 7) | `rol-sim`, `rol-world`, `rol-protocol`, `rol-cooked`, `rol-data` (`rol-assets` only as a dev-dependency: its tests cook) | `rol-server`, `rol-infrastructure`, `rol-assets`, `png` (it reads cooked textures, milestone 10), `block_compression`, `tokio` (one connection on two plain threads, milestone 13) |
| `xtask` | project automation | tool | only the standard library | — |

The "never depends on" column is encoded in `crates/xtask/src/architecture.rs`; the rules for crates that do
not exist yet are already there and start applying when the crate is created.

Create a new crate only when (1) the boundary must be enforced by the compiler, (2) another crate will reuse
that piece, or (3) compile times call for it. Inside a crate, organize by modules.

## 5. Server: DDD with a rich model

Inspired by the roseonline-like server (its `docs/architecture/server.md`), adapted to Rust.

1. **Contexts are modules of `rol-server`**, in **layers** checked by `cargo xtask arch`
   (`crates/xtask/src/module_layers.rs`, the reference's `ServerArchitectureTest`): a module uses only modules of
   lower layers, and modules of one layer are independent. The layers by role, lowest first (milestone 13,
   D11 (c)):
   1. **ids and value types** (`id`, `name`, `area`, `facing`, `random`): what aggregates refer to each other by,
      values with rules of their own and the seeded arithmetic that produces rolls (milestone 15);
   2. **rule contexts** (`spatial`, milestone 14: who stands within a distance of a point, for the area of
      interest and the rules; `combat`, strike timing for milestone 15): rules over values, shared
      by several aggregates, owning no entity. The `progression` context owns the level curve, class
      links and point spending rules. The `skill` context holds cast values and timed effect rules, and the
      `item` context holds inventory rules and equipment values. Players own their cast and inventory;
   3. **aggregates** (`player`, `monster`; later items): each protects its own data and refers to others only
      by id;
   4. **the `Space`** (`space`), on top: it owns every aggregate of a map and orchestrates the operations
      between them, so there are no cycles (the reference's `map` orchestrator had seven).

   The check holds the modules that exist; a milestone adding a module places it in its layer here and in
   the check, in the same commit (section 15), with the `planner` reviewing it.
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

- **The client does not decide rules.** It projects the state authorized by the server, **predicts** its own
  movement with `rol-sim` (milestone 14: a click applied at once, stepped ahead of the server by its lead)
  and **reconciles** with the server's word, replaying its commands not yet acknowledged; it checks a goal
  with the rule the server checks before sending it, never instead of the server. **One deliberate
  exception** (milestone 13, D6 (i)): without `--connect` the client runs **offline**, its
  `OfflineCharacter` running `rol-sim` as the authority of a single player, so the captures, the GPU
  acceptance tests and the stress scene work without a server; never online. It ends when the captures
  are fed through `net`'s seam (a scripted link, as `acceptance_remote_player_is_drawn_where_the_server_puts_it`
  already is).
- Client entities are **visual mirrors** of the server's (a walk followed with `rol-sim`'s arithmetic since
  milestone 14, animation, effects), not domain contexts. Client types never use DDD vocabulary (aggregate, domain event, repository).
- **Before writing `wgpu` or `winit` code, read the official example for the pinned version** (the API changes
  a lot between versions; old tutorials are wrong).
- Every shader lives in `crates/client/shaders/*.wgsl` and is validated by the shader test. Every struct sent to
  the GPU has a test comparing the Rust layout with the WGSL one: uniforms with `assert_layout_matches`, vertex
  and instance attributes with `assert_vertex_inputs_match`.
- Colors in linear RGB; right-handed world, +Y up, 1 unit = 1 meter.
- **Three platforms** (macOS, Windows, Linux): no file paths built by hand with `/` (use `std::path`), no
  single-OS API without an alternative for the others, and an optional GPU feature only after checking that
  the adapter supports it (Metal, DX12 and Vulkan do not support the same things).
- Every text visible to the **player** is a localization key, never a string literal in the code. Developer-only
  text (debug overlays, logs, statistics) is plain English and needs no key.

### 7.1 Layers of `rol-client`

The client's top-level modules are **layers**. A module uses only modules of **lower** layers, and modules of the
same layer are independent of each other (the layer above wires them together). This keeps the renderer
reusable and testable, lets each part change without rippling upwards, and is how engines keep a game from
leaking into its renderer. Checked by `cargo xtask arch` (`crates/xtask/src/module_layers.rs`), which also
refuses a top-level module that belongs to no layer.

| Layer | Modules | Role | May not name |
|---|---|---|---|
| 4. application | `app` | the program: command line, modes (window, capture), the frame loop, input handling, wiring, profiler | — |
| 3. presentation | `scene`, `ui` | what the world looks like: scene objects, camera controllers, visual mirrors and terrain presentation; `ui` holds localized text, views and view models (MVVM, milestone 15) | `wgpu`, `winit` |
| 2. tools | `debug` | developer tools on top of the renderer: debug lines, debug text, frame statistics | `wgpu`, `winit` |
| 1. platform | `render`, `net`; later `input`, `audio` | the GPU (contexts, pipelines, shaders, readback); the network adapter (milestone 13: the only module that knows sockets, behind the `Link` seam, on two plain threads, no `tokio`); later raw input to actions, sound | — |

Planned modules are already listed in the check, so they land in the right layer the day they are created. A
new top-level module is added to a layer here and in the check, in the same commit (section 15).

Rules that go with the layers:

1. **The renderer knows nothing about the game.** Every frame the layers above *extract* a `RenderFrame`: plain
   data (a `Viewpoint`, the lighting, mesh instances, line vertices, glyphs) taken from the game's state. The
   renderer draws only that and never reads game state; the game never touches wgpu. This is the "extract"
   phase of Bevy and the render proxies of Unreal: either side can change, be tested or later run on another
   thread without touching the other. While the scene is as simple as today it may hold render data directly
   and extraction only borrows it; once scene objects carry more than what is drawn (mirrors with
   interpolation, animation state), extraction converts them every frame into reused buffers of render data.
   What the world looks like (objects, lighting) is the scene's choice, never a default inside `render`.
2. **Camera control is not camera math.** `render::Viewpoint` is where a frame is seen from (eye, direction,
   field of view) and owns the projection (reversed-Z, camera-relative). Controllers that move the camera (the
   orbit camera, the chase camera of milestone 6) live in `scene` and produce a `Viewpoint`.
3. **The phases of a frame**, in this order, driven by `app` (`app::session`): **input** (applied to
   controllers), **update** (advance the world to a time; from milestone 6 the simulation runs in fixed ticks
   of `rol-sim`, accumulating real time and stepping as many ticks as fit, and the renderer interpolates
   between the last two states: "fix your timestep"), **extract** (build the `RenderFrame`), **prepare** (upload
   to the GPU), **record and submit**, **present** (or read back). Nothing renders from inside an update and
   nothing updates the world from inside rendering.
4. **Reach other layers with `crate::<module>::` paths**; inside a layer, `super::` or `crate::<own module>::`.
   No globs of the crate root (`crate::*`) and no aliases of it (`use crate as ...`). The check reads the code
   without comments and strings: `crate::` paths, `super::` chains that climb to the crate root (inline `mod`
   blocks counted), globs and aliases of the root, the names of forbidden crates as whole identifiers, and the
   modules the crate root declares (`main.rs`, or `lib.rs` for `rol-server`). What a text check cannot see (reaching wgpu through a lower layer's public
   field, a module placed in a layer its role does not belong to) is the reviewer's job.
5. **Debug tools are immediate mode** (collected during the frame, drawn once, cleared) and always compiled in;
   they cost nothing when nothing is drawn.
6. **Names by role**, so a type's job is clear from its name: `Renderer` (draws data that is already decided),
   `Viewpoint`, `RenderFrame` and `*Instance`/`*Vertex` (render data), `Scene` (what is shown), `Mirror` (the
   client's visual copy of a server entity, following the walks the server tells; milestones 13 and 14),
   `PredictedCharacter` (the own character online, predicted and reconciled; milestone 14), `ServerClock` (the
   client's clock: its estimate of the server's tick, which the own character runs ahead of and the mirrors
   behind; milestone 14), `OfflineCharacter`
   (the offline stand-in for the server, never a mirror), `View` and `ViewModel` (UI, MVVM: views draw,
   view models hold presentation state and never import wgpu or winit; game rules never live in the UI),
   `Session` (one run of the frame loop).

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

- Blocking on disk is allowed only before the first frame (startup). Once frames are running, no frame waits for
  disk or network; streaming and loading screens load on another thread. (Startup always loads something: the
  configuration, fonts, the first UI, fallback assets; today, the test scene's textures and the ring of cells
  around the spawn point.) **The one exception is the verification mode** (captures and the GPU acceptance tests,
  milestone 7, D10): a capture frame waits for every load in flight, so frame N is the same image every run; it
  is not real time, so the wait costs nothing visible. The window's frames never wait, which a test checks
  (`the_windows_frame_never_waits_for_a_load`).
- Avoid allocating memory every frame in hot loops (reuse buffers).
- Every feature with a frame cost runs in the stress scene and respects the plan's budget.
- Run the stress scene on the computer currently in use. Record the system, GPU adapter and available
  samples. Use runs on matching hardware to judge regressions and identify the hardware for other results.
- Optimization comes with measurements before and after.

## 10. Errors, logs and security

- Bad data coming from a file, the network or a player becomes a `Result` with a descriptive error, never a
  `panic`.
- `panic`, `unwrap` and `expect` only for programming errors and invariants; `expect` states which invariant.
- Logs through the `log` crate (filterable with `RUST_LOG`), with no sensitive data (passwords, tokens).
- **The server never trusts the client:** every message is validated (format, limits, frequency) and every
  intent is validated by the domain (range, cooldown, ownership, speed). An invalid message disconnects.
  **One exception** (milestone 14, D3 (2)): a command tagged for a tick beyond the server's jitter buffer is
  refused with its reason and the connection kept (a client's clock that ran ahead for a moment, not an
  attack); one tagged absurdly far (more than a minute ahead) still disconnects.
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
  state (since milestone 13: `crates/infrastructure/tests/end_to_end.rs`, the server in the test's process on
  a test clock the test advances, real sockets, `rol-bot`'s bots). Every wait is on a condition with a
  deadline, never a fixed sleep. Recorded replays become regression tests.
- **Every acceptance criterion of a milestone spec is either an automated test or an explicit owner check**
  (tags `[check: ...]`, `[accept: acceptance_...]`, `[owner]`; see `docs/milestones/README.md`). A feature is
  delivered when a machine says so: a criterion with no test and no `[owner]` tag is incomplete.
- GPU acceptance tests check pixels at positions computed from known world points, with a color tolerance, so
  they do not depend on exact images. Golden images (whole-image comparison) only once the look settles, after
  the art style and HDR (milestones 16 and 17), on a synthetic scene (milestone 12, D6 (b)).
- Never disable, ignore or weaken a test to make the check pass; if the test is wrong, fix it and explain why.
  A test whose expected behavior changes **by design** (the milestone spec says so, for example reversed-Z
  inverting the depth range) is rewritten to the new behavior, with the reason in the commit message.

### Live two-client review

For a milestone that needs two windows, an offscreen playthrough can run the production game server,
TCP link, input hit testing, client sessions and renderer on loopback. The milestone 20 review used a
direct client and another with 150 ms round trip, 20 ms jitter and 2% loss. Keep these conditions when
comparing milestones and state the conditions and roles in the review. Script client interactions and
wait for specific private results, public updates and their on-screen state with bounded deadlines.
Game-master commands may stage the encounter. Earn the progression and collect the equipment through
the normal game actions. Record any staging or recovery so elapsed times can be interpreted.

Keep these playthroughs opt-in. They need a built server, cooked assets, loopback and a GPU. The
progression playthrough checks both starting origins through two class tiers and produces offscreen
captures, a server log and a review transcript under `target/live-review/progression-<pid>/`.
Run from the milestone's worktree:

```sh
tools/offline-rust.sh cargo xtask cook
tools/offline-rust.sh cargo build -p rol-infrastructure
tools/offline-rust.sh cargo test -p rol-client live_review_progression -- --ignored --nocapture
```

For the same two origins and conditions with passive purchases and equipment activation, run
`tools/offline-rust.sh cargo test -p rol-client live_review_passives -- --ignored --nocapture`.
For the active skills encounter, run
`tools/offline-rust.sh cargo test -p rol-client live_review_active_skills -- --ignored --nocapture`.
Its captures, transcript and server log are under `target/live-review/active-skills-<pid>/`.
For the ranged encounter, run
`tools/offline-rust.sh cargo test -p rol-client live_review_ranged_projectiles -- --ignored --nocapture`.
Its captures, transcript and server log are under `target/live-review/ranged-projectiles-<pid>/`.

Inspect both clients' captures, report any readability or pacing issues and link to the evidence in
the pull request. Record who performed the review. The playthrough complements `cargo xtask check`,
`cargo xtask accept` and the current-machine stress report.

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

- **One task = one branch = one pull request.** A milestone uses that branch for its spec and implementation.
  Branch names: `mNN-<spec slug>` for new milestone work (spec
  `03-groundwork-tools.md` → `m03-groundwork-tools`), `fix-<slug>`, `docs-<slug>` or `chore-<slug>` otherwise.
  Reuse an existing milestone spec branch and pull request when they already hold the draft.
- **One agent per milestone.** A milestone's scope items edit the same files, so splitting one across agents
  only produces conflicts. Parallel agents work on **different areas**: another milestone that touches other
  crates, design questions, tests or tooling.
- **Agents never commit or push to `main` and never merge.** They commit on their task branch and publish
  one pull request using `.github/pull_request_template.md`. When the owner wants to publish, hand over the
  checked commit, the `git -C` command and the pull request details. The owner reviews and merges.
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
  starts cold or is a slow full copy. Nobody switches the main copy's checkout, which may be in use.
- **Worktrees are pruned after the merge** by `cargo xtask worktree --prune`, which `start-milestone` and
  `draft-spec` run first (anyone may run it by hand). It removes a worktree in `.claude/worktrees`, and its
  local branch, only when GitHub says the branch's pull request is merged (asked with `gh`), the branch is at
  exactly the merged commit (with squash merges git cannot tell a branch is merged, so nothing committed after
  the merge is lost) and the worktree is clean, untracked files included whatever git's configuration says;
  never the worktree it runs in or the current directory. The state is read right before acting, and the branch
  is deleted only if it still points at the checked commit, so a commit made meanwhile keeps it. Local branches
  left behind without a worktree are pruned by the same rule. Everything else is kept, with the reason; without
  `gh` or a network, nothing is removed. What it does not protect: files ignored by git (the build cache, editor
  settings, `.claude/settings.local.json`) go with the worktree, and a session still open in a merged, clean
  worktree loses its directory, so the finished milestone's session is closed (or `/clear`ed and moved back to
  the main copy) before the next one starts.
- **How to run agents in parallel**: give each independent task its own worktree and use that path as the
  working directory. For a milestone, keep the same chat when entering its worktree.
  A subagent's shell returns to the project root after every command: a subagent given a worktree prefixes
  every command with `cd <worktree> &&` (or uses `git -C <worktree>`), and the Stop hook checks a subagent only
  when it ends inside its own worktree, so a subagent working that way runs `cargo xtask check` itself.
- **One chat per milestone.** Keep drafting, owner decisions, approval, implementation and final review in
  the same chat. After handing over milestone N, close that chat before its worktree is pruned. Start N+1 in
  a new chat in the main copy with `/start-milestone N+1` when ready.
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

A milestone starts implementation only after its spec in `docs/milestones/` is approved and committed on
the milestone branch. The spec defines scope, exclusions, acceptance criteria, expected tests and decisions.
Send new scope to the owner for approval or record it as a follow-up. See `docs/milestones/README.md` for format.

1. **Draft.** `start-milestone` resumes the milestone branch or creates its worktree from `origin/main`.
   On that branch, `draft-spec` writes the spec. The `game-architect` gives an independent expert view on
   each open decision and the `planner` reviews roadmap fit, scope and testability. They review the draft in
   the same worktree as read-only reviewers.
2. **Approve.** Mark unsettled game design, dependencies and trade-offs `[open]`, with the drafter's
   recommendation, expert view and a synthesis. The owner chooses, then approves the resulting scope,
   criteria and tests. Record the choices and commit `Approved` in the milestone worktree. This approval
   gate happens in the milestone chat. Keep the draft and approval commits local by default.
3. **Build and verify.** Implement on the same branch and in the same chat. `finish-milestone` verifies the
   spec, updates `docs/PLAN.md`, records `Done` when the acceptance criteria are satisfied, and uses the
   `reviewer` agent on the local branch before publishing. Keep implementation, checks, owner acceptance
   and review local by default, then publish in one push. An earlier publication requires the owner's request.
   Reuse an existing milestone pull request. For manual publication, give the owner the absolute `git -C`
   push command and the pull request details after review. The owner merges the spec, implementation and
   plan update together.

The shape of every spec is checked by `cargo xtask check` (`crates/xtask/src/specs.rs`, rules in
`docs/milestones/README.md`): sections, status, tagged criteria, no open decision or pending view in an approved spec, the
roadmap of the plan ticked exactly for done specs, and the acceptance tests of done specs still in the code.

## 14. Glossary (ubiquitous language)

| Term | In code | Meaning |
|---|---|---|
| space | `Space` | the authoritative simulation of a map; owns every entity in it |
| region | `Region` | a large, continuous overworld map, simulated by a persistent space |
| standalone map | `StandaloneMap` | a dungeon, interior or closed city, loaded whole behind a loading screen |
| cell | `Cell` | a square of the map loaded, exported and simulated as a unit |
| heightmap | `Heightmap` | the heights of a cell's ground on a square grid of samples; its surface is the triangles the terrain mesh draws |
| cell coordinate | `CellCoord` | a cell's integer position in its region's grid |
| loaded cells | `LoadedCells` | the cells of a region in memory now, which answer the ground queries |
| prop | `Prop` | a static object placed in the world (a rock, a tree), an instance of a prop kind, drawn from a cooked mesh with its levels of detail; placed in its cell's props section (milestone 9) |
| prop kind | `PropKind` | what a prop is an instance of: its cooked mesh and materials, named in the region's prop table (milestone 9) |
| ring | `Ring` | the cells within a distance of a center, loaded and kept as a unit of streaming |
| horizon map | `HorizonMap` | the whole region's heights and splat at a low resolution, always loaded, drawn where the full-resolution cells are not |
| area of interest | `AreaOfInterest` (AoI) | the actors and drops a client is told about: those within a radius of its own (~150 m), kept until beyond the radius plus a hysteresis; found through the domain's spatial index, a finer grid than the cells (milestone 14, D2) |
| walk | `Walk` | what the server tells of a character's movement instead of its position every tick: from a tick, from where it stands to its move goal at its speed; every client follows it with `rol-sim`'s arithmetic (milestone 14) |
| prediction | `Prediction` | the client's own character stepped by the walking rule at once on a click, ahead of the server by its lead, before the server's word arrives |
| reconciliation | `reconcile` | taking the server's word about a past tick and replaying the commands not yet acknowledged from it; a difference beyond a tolerance is a correction |
| round trip | `round_trip` | the time a ping takes to the server and back; half of it is the one-way latency |
| jitter buffer | `waiting` | where the server holds a command tagged with a tick still to come until that tick |
| network conditioner | `Conditioner` | a model of a connection's latency, jitter and loss put around a link, for the tests and the owner's window |
| player | `Player` | the aggregate of a player's character |
| monster | `Monster` | the aggregate of an enemy controlled by the server |
| actor | `ActorId` | the shared identity space of players and monsters (the reference's `Animate`) |
| health | `health` | how much damage an actor can take before dying |
| target | `selected` | the actor or drop locally selected for inspection or an action |
| auto-attack | `attack` | a server-managed basic attack repeated at its strike interval |
| chase | `Chase` | the approach towards melee range |
| temperament | `Temperament` | what makes a monster notice a target |
| leash | `leash` | the distance from home beyond which a monster gives up the chase |
| evade | `returning` | the immune state while returning home |
| respawn | `respawn_if_due` | returning to play after the death timer, at full health |
| drop | `GroundDrop` | loot visible on the ground until collected or expired |
| pathfinding grid | `Grid` | the local view of terrain squares that monster routes can cross |
| denial | `Denial` | a named reason why the domain refused an operation |
| domain event | `DomainEvent` | something that happened in the domain, later translated into a network message |
| caster | `caster` | whoever performs a skill |
| cast | `Cast` | one execution of a skill, from authorized start through completion or cancellation |
| cooldown | `cooldown_until` | the server tick at which a skill becomes ready again |
| cast target | `CastTarget` | the self, actor id or ground point the caster selects |
| global cooldown | `global_cooldown` | the server tick at which the caster can start any active skill again |
| mana | `mana` | a resource paid at valid cast completion and recovered on server ticks |
| timed effect | `TimedEffect` | a recipient's modifier or status with a source, start and exclusive expiry tick |
| effect refresh | `apply` | renewing an effect of the same kind on its recipient, retaining a poison's next pulse deadline |
| poison pulse | `PoisonPulse` | one periodic amount of damage, attributed to the effect's current source |
| magical resistance | `magical_resistance` | a monster's flat deduction from the direct magical hit |
| attacker / defender | `attacker` / `defender` | the roles in the damage calculation |
| primary attributes | `PrimaryAttributes` | the six authored player inputs: Strength, Dexterity, Intelligence, Concentration, Charm and Sense |
| combat profile | `CombatProfile` | an actor's effective physical attack values, maximum health, body radius, edge reach and interval |
| hit and dodge | `hit`, `dodge` | the attacker's accuracy and defender's avoidance, compared to choose the chance of contact |
| physical defence | `defence` | the defender's flat reduction from a landed physical strike |
| melee outcome | `MeleeOutcome` | a miss, normal hit or critical, reporting applied damage and remaining health on contact |
| attack target | `attack_target` | the monster the player is approaching or attacking with the current hand |
| melee target | `melee_target` | the player a monster is approaching or attacking |
| projectile | `ProjectileId` | one released ranged basic attack with a server-owned arrival tick and captured offensive inputs |
| projectile launch | `ProjectileLaunch` | the accepted release with its identities, positions, timing and presentation binding |
| projectile end | `ProjectileEnd` | the single damage outcome, terrain block or cancellation of a released shot |
| splash epicenter | `splash_epicenter` | the center of an area effect |
| move goal | `move_goal` | the point the character is walking to |
| movement | `Movement` | where a character stands on the ground, its move goal and its speed: the state `rol-sim`'s walking rule advances one tick at a time |
| facing | `Facing` | the last horizontal direction an actor traveled or turned towards for stationary melee |
| tick | `tick` | one fixed step of the simulation (20 per second on the server) |
| command | `Command` | an order (such as walking to a move goal) and the tick it applies to: what input becomes, what a replay runs again |
| item instance | `ItemInstance` | a concrete item whose id, remaining condition, refinement grade and socket state travel through the drop, bag and hand |
| equipment condition | `condition` | remaining durability points of one instance, from unbroken to zero, with maximum, wear chance and loss authored by definition |
| refinement grade | `grade` | an instance's index into its authored upgrade schedule. An authorized attempt may advance or lower it while charging the declared cost |
| gem socket | `Socket` | absent, empty or filled by a compatible gem. The installed gem contributes while the weapon is usable |
| repair quote | `repair_quote` | the server's cost to restore full condition using the weapon's authored rate and current wear |
| bag | `bag` | the player's carried inventory slots apart from equipped items |
| item stack | `ItemStack` | quantity of interchangeable units of one authored definition |
| stack cap | `limit` | largest quantity of one definition that fits in a bag or loaded slot |
| item cooldown group | `ItemCooldown::Group` | item definitions sharing a server deadline, independent of skill cooldowns |
| periodic recovery | `Recovery` | an item effect that restores a resource at scheduled pulses before expiry |
| loaded ammunition | `loaded` | one equipped stack per ammunition category, independent of the main hand |
| ammunition quality | `quality` | the authored value contributing directly and through an attribute to a ranged shot |
| main hand | `main_hand` | the separate equipment slot for the held weapon |
| weapon family | `WeaponFamily` | the item category that selects which primary attributes contribute to attack power |
| hand stats | `HandStats` | effective attack, strike interval and edge reach of the current hand, captured with each private inventory revision |
| experience threshold | `threshold` | the amount of XP needed to advance out of the current level |
| point balance | `attribute_points`, `skill_points` | unspent points granted on level gain |
| passive skill | `Passive` | a learned effect that contributes to an effective value when its activation conditions hold |
| passive rank | `PassiveRank` | the current purchased tier of a passive skill, with its own cost and effect total |
| passive activation | `active` | whether the current class and hand allow a learned passive to contribute |
| class line | `class_line` | a first class and the second classes it promotes to |
| progression snapshot | `ProgressionState` | the owner's level, XP, class and effective values paired with the inventory revision |
| melee presentation | `MeleePresentation` | the visual binding id and effective interval captured when a melee attempt resolves, used to time the client animation |
| transaction | `Transaction` | an atomic economic operation: everything happens or nothing happens |
| checkpoint | `checkpoint` | a periodic save of the player's state |
| directory | `Directory` | the service that knows which spaces exist and creates instances |
| space transfer | `SpaceTransfer` | moving a player from one space to another, with a single-use token |
| game master | `GameMaster` | a game operator with audited administrative commands |
| bot | `rol-bot` | a client without a window driven by code, for the end-to-end tests and load tests |
| data hash | `data_hash` | what the handshake compares besides the protocol version: the cooked region's `source` stamp, so both sides walk on the same ground |
| tables hash | `tables_hash` | a digest of the versioned shared combat tables, checked separately during the handshake |
| preamble | `Preamble` | the fixed bytes each side sends before any message (magic bytes and the protocol version), readable by every version |
| message | `ClientMessage`, `ServerMessage` | what travels on a connection, behind a length prefix; never called a "frame", which is the render frame |
| connection | `Connection` | the server's link with one client (never a session: the client's `Session` is one run of its frame loop) |
| text key | `TextKey` | the identifier of a visible text, written as a Fluent message id and translated per language |

## 15. Changing a rule

Changed an architecture rule or a convention? Update **together**, in the same commit:
1. this document (and `docs/PLAN.md`, if it is a decision);
2. the matching automated check (`crates/xtask`, lints or the hook);
3. the summary in `CLAUDE.md`, if it mentions the rule.
