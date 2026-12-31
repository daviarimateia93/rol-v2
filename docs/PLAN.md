# rol-v2: plan and decisions

Last updated: 2026-12-31 (milestone 26 local verification).
Current status: **milestone 16 done** (original Blender player, monster variants and held item,
versioned character cooking from GLB and annotations, vertex skinning in the image and shadows,
protocol 5 facing and authoritative impact presentation, and a 200-character stress scene), on top of
**milestone 15** (the first fight: click to select, click again to attack or
pick up, server-timed strikes, monster temperaments and bounded A* pathfinding, health, respawn and
reserved coin drops. Versioned RON tables, protocol 4, an English and Brazilian Portuguese HUD,
and game master commands for spawning and healing), on top of **milestone 14** (the click answers at once and the network gets its shape: `rol-protocol`
version 3 tells **walks** instead of every position every tick (from tick T, from here to there at this speed),
every client following them with `rol-sim`'s arithmetic, bit for bit on one platform; the client keeps an estimate
of the server's **clock** from pings, **predicts** its own character ahead of the server by its lead and
**reconciles** with the server's word by replaying the commands not yet acknowledged, a correction smoothed; the
server holds commands in a **jitter buffer** until the tick they are tagged with, checks a goal with the rule the
client checks (`rol-sim`'s `check_goal`, at most 1 km), compares the **rules' version** (the golden walk's digest)
in the handshake, and tells each client only the players in its **area of interest** (150 m, 20 m of hysteresis,
a spatial index of 64 m buckets in the domain); a **network conditioner** (TCP's latency, jitter and loss, pure) in
the tests, the window and the bots; predicting bots end bit for bit where the server puts them at 150 ms and 2% of
loss, deterministically; 100 players in view clicking every 0.5 to 1 s cost each client 4.4 KB/s), on top of
milestone 13 (the game gets its server: `rol-protocol` version 2 (a fixed **preamble**,
then `postcard` messages behind a length prefix, read whole whatever the split of the reads, fuzzed in the gate);
the domain, `rol-server`, in DDD with a rich model (a `Space` owning `Player` aggregates by id, named denials,
domain events, a determinism test), its modules in layers checked by `cargo xtask arch`; the server,
`rol-infrastructure`, holding the whole region's core heights, its tick loop on a thread of its own scheduled by a
pure function over an injected clock (at most 5 ticks of catch-up), connections on `tokio` validated message by
message (rate, idle limit, a bounded outgoing queue, a cap on connections), metrics as one log line per 10 s, the
game master's console; `rol-bot`, and the first **end-to-end tests**, real sockets on a test clock; the client
online with `--connect` and `--name`: a connection on two plain threads behind a seam, every character a **mirror**
drawn 100 ms behind the server's states, `T` a game master's teleport; offline as before; `cargo-deny` in the gate),
on top of milestone 12 (the world gets the sun's shadows: **cascaded shadow maps**, three layers of
2048 texels of one `Depth32Float` array, fitted every frame to the view by the practical split, each box around a
sphere of its slice and **snapped to whole texels** so shadows hold still, stretched toward the sun to the highest
caster; one **depth-only pass** per cascade before the main pass draws the terrain (selected per cascade with the
main view's LOD center) and the props within the reach at the main view's levels, off screen too, leaves cut by a
plain alpha test; every receiver reads the finest cascade whose box holds it with **Castaño's 5 x 5 PCF** in 9
comparison taps, blended across a band to the next, moved along its normal against acne, and faded out by its
distance from the eye toward the **reach**, which follows the impostor distance (200 m): impostors and far props
neither cast nor receive; `K` tints by cascade; the window takes its first options, `--sun-elevation`,
`--shadow-reach` and `--impostor-distance`; the stress scene measures every view with and without shadows), on top
of milestone 11 (the trees and bushes get leaves and the far trees stop costing a mesh each:
**masked materials** read from glTF (`alphaMode`, `alphaCutoff`, `doubleSided`; `ROLMATL` version 2) draw their
alpha as a share of each pixel's MSAA samples (`@builtin(sample_mask)`), each surface in an order of its own so
overlapping cards add up, double-sided ones lit on the back face with the normal reversed; **masked textures** are
cooked for their use, their transparent texels' color filled and their mipmaps keeping their coverage at the cutoff
(measured again after BC7 on the small levels); the tree's crown and the bush are **leaf cards**; a tree becomes its
**impostor** from 200 m: 8 x 8 hemi-octahedral pictures baked offline by our own CPU rasterizer with baked normals,
drawn as one quad per copy from far records (now 32 bytes), the switch a dithered **cross-fade** of complementary
sample masks from one number; the far trees are impostors, 2 triangles each; a fifth stress view under a tree's
crown), on top of milestone 10 (the world stops ending at the ring, and a stress scene measures it: the
region's **far props**, an HLOD of instances per cell cooked into one file always loaded, draw trees out to 3 km and
rocks to 1.5 km beyond the loaded cells, each cell's slice of records copied on the GPU and placed by the vertex
shader, at a level chosen per cell, the near path handing over the props of loaded cells beyond 600 m, every kind
**fading** out where it ends (a share of each pixel's samples, `@builtin(sample_mask)`); **textures are cooked** to
BC7 (`block_compression`, a container of our own with levels smallest first), a quarter of the memory, the client
requiring `TEXTURE_COMPRESSION_BC` and no longer decoding PNG; the props get textures through the glTF importer, and
the asset table holds materials and textures as entries shared by key; `cargo xtask stress` renders fixed views in
the release profile and reports the frame's CPU and GPU times, triangles, draws and memory; the roadmap renumbered,
foliage and impostors becoming milestone 11), on top of milestone 9 (the world gets its first objects: our own **cooker**, `rol-assets`, run by
`cargo xtask cook` (or `cargo xtask run`, which cooks and starts the client), writes the region, now with props, and
turns glTF into cooked meshes and materials read through the small `rol-cooked` crate; a rock, a tree and a bush
generated by code as `.glb` files, scattered over the cells by rules on one jittered grid, each prop kind loaded once
for every cell that uses it (explicit counts, freed when the last cell leaves), drawn **instanced** after culling by
cell and by prop, each at the coarsest level of its **LOD chain** (made offline by our own quadric-error simplifier,
each level's error measured) whose error stays under a pixel; the cubes and the capsule drawn the same way; `L`
tints the props by level), on top of milestone 8 (the terrain reaches the region's edge: a continuous level of detail (CDLOD)
draws one patch of 32 x 32 squares per node of a quadtree, levels 0 to 2 from the loaded cells and 3 and up from an
always-loaded **horizon map** of the whole region at 8 m, morphing so levels never pop or crack, about a quarter of
milestone 7's triangles; the test region grew to 32 x 32 cells, 8 km; a stylized sky behind everything and an
exponential height fog fading distant terrain into it; `L` tints the terrain by level of detail), on top of milestone 7
(the world stops being one cell: a test region of 8 x 8 cells of 256 m,
cooked by our own generator into a versioned cell format under `target/cooked/`, streamed around the character
in rings of 500 / 600 m by a pool of loader threads, registered by priority at one cell per frame under a 64 MiB
budget; neighbor cells meet without cracks or lighting seams thanks to a one-sample border; the walking rule, the
chase camera and the mouse read the loaded cells through a `Ground` trait; `C` outlines the cells by state and the
overlay shows their memory), on top of milestone 6 (the first playable version, without a network: the `rol-sim` crate with a
50 ms tick and the walking rule as a functional core, a capsule that walks in a straight line to where you click on
the ground, following it and stopping before ground steeper than 45°, drawn between its last two ticks by a fixed
step with an integer `Duration` accumulator; a ROSE-style chase camera that pulls in when a hill gets in the way;
click versus drag on the left button; mesh ids in the renderer; a slope query in `rol-world`), on top of milestone 5
(one 256 m cell of terrain from a 16-bit heightmap, lit by normals from its
heights and painted by four layers in a texture array blended by a splat map; the `rol-world` crate with
`height(x, z)`, `normal(x, z)` and an exact, watertight raycast; the ground under the mouse marked and shown in
the overlay; an overview of the cell; a backdrop behind the debug text), on top of milestone 4 (textures loaded
from PNG with mipmaps built on the CPU in linear space, sRGB handled by the GPU, trilinear and 16× anisotropic
filtering, materials as plain data with one shader, logical asset keys, a fallback texture, an `M` key that turns
mipmaps off), milestone 3 (debug lines and text,
frame statistics with GPU time, an optional puffin profiler, 4× MSAA, reversed-Z, camera-relative rendering, a far
view 8 km away, a verification mode that writes a frame to BMP, and GPU acceptance tests run by
`cargo xtask accept`), milestone 2 (cubes with an orbit camera, depth buffer and simple lighting) and the
automated checks (`cargo xtask check`, locally and in the agents' hook, linting macOS, Windows and Linux; CI on
demand).
**Milestone 17** is implemented and has passed the local checks. The in-game art and timing review
and review of the current machine's stress report are owner checks before closing it.
**Milestone 18** is implemented and locally verified on its task branch. The two-window review
and review of the current machine's stress report are owner checks before closing it.

**Milestone 19** is implemented and locally verified on its task branch. The two-window encounter review
and review of the current machine's stress report are owner checks before closing it.

**Milestone 20** is done (PR #45). The owner accepted the two-client playthrough with offscreen
captures on the current machine.

**Milestone 21** is done (PR #48). Codex performed the owner's requested two-client
progression review and inspected captures from both clients.

**Milestone 22** is done (PR #50). The owner accepted the two-client playthrough with
offscreen captures and the current machine's stress report.

**Milestone 23** is done (PR #51). The owner accepted the offscreen two-client encounter,
the near and far effect scenes and the current machine's stress report.

**Milestone 24** is done. The owner accepted the two-client captures and the current-machine
stress report.

**Milestone 25** is done. The owner accepted the two-client captures and the
current-machine stress report.

**Milestone 26** is implemented and locally verified on its milestone branch. The owner review
of the two-client equipment loop and the current-machine stress report gates closure.

Project documents:
- this one (`docs/PLAN.md`): what was decided, why, the architecture and the status;
- `docs/CONVENTIONS.md`: the rules for how to build (architecture, DDD, determinism, tests, glossary);
- `docs/DESIGN.md`: the game design (classes, progression, combat, economy, world), filled in over time.

## 1. Vision

An **MMORPG with ROSE Online's gameplay in a world like Breath of the Wild's**, built solo on a home-grown
Rust foundation that grows together with the game (the way Minecraft was born), not a generic engine.
Learning by building is part of the goal.

Three pillars, in order of technical risk:

1. **A world like BotW's.** Large, continuous, no loading while walking, with the horizon visible (distant
   mountains, atmospheric fog), stylized visuals. The map can be changed and improved later.
2. **Efficient LOD, in the spirit of Unreal.** A grid of cells streamed automatically by distance (like
   *World Partition*), simplified versions generated offline for far away (mesh LOD and per-cell *HLOD*),
   GPU culling and a measured budget. This is what lets pillar 1 run at 60 fps.
3. **ROSE-style MMORPG gameplay.** Click on the ground to walk, a camera that follows the character, click
   to target, auto-attack, skills with effects, items with refining and gems, classes, party, NPCs and
   shops. Authoritative server.

**Dungeons, interiors and closed cities are standalone maps**: their own small map files, loaded whole behind
a loading screen, connected to the world through portals.

### Measurable targets (to be validated with the stress scene)

| Target | Initial value | Why this value |
|---|---|---|
| Size of a continuous region | 8 × 8 km (64 km²) | the order of magnitude of BotW's map (estimated at around 70 km²) |
| View distance | terrain up to the region's edge, with fog; detailed objects up to ~500 m, HLOD up to ~3 km | BotW's horizon is what sells its size |
| Performance | 60 fps (16.6 ms per frame) on the computer currently in use | run the stress scene on the current hardware and record the system and GPU. Compare regressions with runs on matching hardware and report other results with their hardware identified (owner decision, 2026-12-30) |
| Stress scene | 200 characters, 50 simultaneous spells, maximum and minimum zoom, camera parked at the densest spot of the map | run at the end of every milestone (`cargo xtask stress`, milestone 10; the characters and spells come with milestones 16 to 18) |
| Players per region | 300 to 500 (load bots) | sets the budget of the server and of the AoI |
| Server simulation | 20 ticks per second (50 ms per tick) | same as the reference; the client renders at 60 fps by interpolating |
| Entity AoI radius | ~150 m (milestone 14: a circle of 150 m, out beyond 170 m) | players and monsters only exist on the network nearby; far away only the static world shows |
| Bandwidth per player | up to ~10 KB/s on average in a crowded area: the payload, the messages with their length prefixes (milestone 14, D10 (a)); measured 4.4 KB/s with 100 players in view clicking every 0.5 to 1 s (about 9.9 KB/s with the headers' estimate), 0.9 KB/s wandering | fits any home connection; measured with bots |
| Maximum loss in a server crash | the checkpoint interval (1 to 5 min), **never** a duplicated item | a sound economy is what keeps an MMO alive |

## 2. Decisions and reasons

### Technical foundation

| Decision | Reason |
|---|---|
| Rust on the client and the server | predictable performance, no GC in the loop; shared crates |
| Target platforms: **macOS, Windows and Linux** (client); server on Linux | `wgpu` covers Metal, DX12 and Vulkan; `cargo xtask check` lints all three from any machine so none falls behind |
| Rust toolchain **pinned** (`rust-toolchain.toml`, 1.100.1) with `rust-version` equal to it | the same compiler and the same clippy on every machine, agent and CI runner; upgrading is a decision recorded here. When the declared version was corrected (it said 1.87), clippy started flagging an API use the old version was hiding |
| **Checking is local**: `cargo xtask check` (also run by the agents' Stop hook) lints all three platforms with `cargo clippy --target` (checking never links, so no other OS is needed); the GitHub Actions workflow only runs manually | decided while the repository was private (macOS minutes counted 10x) and hosted macOS runners were often unavailable (a job sat 15 minutes in the queue and was cancelled). Since the repository became public, Actions minutes are free; automatic runs can be turned back on at any time, the owner chose to keep checking local |
| Own renderer on top of `wgpu` (`winit` for windowing) | native Metal on the Mac, Vulkan/DX12 on Windows; full control; the owner wants to learn |
| No off-the-shelf engine (Unity, Unreal, Godot) | the goal is our own foundation; Rust is not first-class in them |
| Bevy as the client's plan B | generic renderer and unstable API; still the way out if our own renderer stalls (trigger in section 5) |
| `glam 0.34` for math | the ecosystem standard (Bevy, wgpu's examples), SIMD, well tested (decided in milestone 2) |
| **`rol-world` holds in-memory types and queries only, with `glam`**; it interprets bytes but never opens or decodes files: whoever reads a file hands the bytes over, and the conversion from 16-bit samples to meters lives in `rol-world` (a pure constructor). Its architecture rule forbids `png` and `rol-assets` (decided for milestone 5, D4). Since milestone 7 it also encodes and decodes the cell format and the region manifest | the server will depend on it and must not carry an image decoder; the client, the cooker and the server share one formula for heights and one reader of cells instead of three copies |
| `bytemuck` (with `derive`) to send structs to the GPU | turns `&[Vertex]` into bytes without copying and without `unsafe`; already came with wgpu |
| `naga 31` as a dev-dependency | validates the WGSL shaders in `cargo test` with the same compiler wgpu uses |
| New dependencies only after being discussed and recorded here | rule from `docs/CONVENTIONS.md` |
| `ron` 0.12.3 for versioned combat tables in `rol-data` (milestone 15, D8) | approved with the milestone spec: named fields and comments, syntax and type diagnostics with positions, and a shared reader for the server adapter, client and bots. The game domain receives validated values and never reads RON |
| `ron` 0.12.3 and `serde` 1.0.230 from the existing lockfile are direct client dependencies for the versioned effects catalog (milestone 17, D1) | `app` loads visual data at startup and `scene` validates it. The catalog is independent of the combat tables, their hash and the cooker |
| Profiler: **puffin through the `profiling` facade** (already used inside wgpu): `rol-client` feature `profile-with-puffin`, off by default, with `puffin 0.20` and a `puffin_http 0.17.0` server on `127.0.0.1:8585`; the owner's viewer is `puffin_viewer 0.23.0` (`cargo install`, not a project dependency) (decided for milestone 3, D1) | measuring before optimizing from the start; one timeline for our code and wgpu's; every version in the chain lines up on `puffin 0.20`; pure Rust; normal builds contain no profiler and open no port. Tracy was the first choice but `profiling` reaches it through `tracy-client ^0.18` (Tracy 0.14 protocol), not the 0.15 in Homebrew; revisit when that changes |
| `font8x8` 0.3.1 for debug text, drawn by our own renderer (decided for milestone 3) | no dependencies, public-domain glyphs with Latin-1 accents, and no tie to the wgpu version |
| `png` 0.18.1 to read (and, for generated assets and tests, write) PNG textures (decided for milestone 4, D1); **in the cooker only since milestone 10** (an architecture rule forbids it in `rol-client`) | the image-rs project's PNG codec, the smallest chain for the one format we need (about 7 small MIT/Apache/Zlib crates; `miniz_oxide` 0.8 and 0.9 both in the lock, accepted rather than holding `flate2` back; `zlib-rs` is listed in `Cargo.lock` as a weak optional dependency of `flate2` but never compiled). `image` was rejected: it always pulls a color-management crate (`moxcms`) we do not need, since a texture's color space comes from its use, not from the file. The client reads cooked textures (milestone 10) |
| `block_compression` 0.11.0 (`default-features = false`, feature `bc7` only), in the cooker only (decided for milestone 10, D3 (a)) | a port of Intel's ISPC texture compressor to pure Rust (MIT, its one dependency `bytemuck` already in the lock: 1 new crate), BC7 encoding and a decoder the tests measure the loss with; without its default features it never pulls a second wgpu (its GPU path wants wgpu 30). Since milestone 11 its `alpha_basic` preset (the same `bc7` feature) encodes masked textures and impostor atlases. Uses no threads and only `+ - * /` and square roots, so a source gives the same bytes on a machine. `intel_tex_2` was rejected (prebuilt native kernels through FFI). An architecture rule forbids it in `rol-client` and `rol-cooked` |
| **`TEXTURE_COMPRESSION_BC` required** at device creation (milestone 10, D3): an adapter without it is refused with an error naming the feature | every cooked color texture is BC7; Metal reports it on every Apple Silicon Mac, DX12 always, Vulkan wherever `textureCompressionBC` is (every desktop GPU), so there is no uncompressed path to keep |
| **The world stress scene** (milestone 10, D11 (a), (i), (α), (1)): `cargo xtask stress` builds the client in the release profile and renders fixed views found from the cooked data (the densest spot at the chase camera's nearest and farthest zoom, the highest summit looking towards the region's center, the overview; since milestone 11 (D8 (a)) a fifth, the chase camera at its nearest zoom looking up under the densest spot's nearest tree, the foliage's overdraw) offscreen at 1920 x 1080, 120 frames warmed then 300 measured each, waiting for the GPU after every frame; the report (`target/stress/<commit>.md`) names the commit, profile, system and adapter and gives each view's CPU time (the frame's own work) and GPU time (median, 95th percentile, longest), draws and triangles by kind and GPU memory by kind. A report judged by people, never a failing threshold; the props' CPU-side budgets stay `[check]` tests. Run at the end of every milestone (`finish-milestone`) | fixed views make numbers comparable from milestone to milestone; the release profile is what a player runs (the dev profile builds our own code at `opt-level = 1`); a machine-dependent threshold does not belong in a single gate. A scripted walk with streaming (D11 (b)) measures the spikes, when streaming changes; the densest spot moves when the content changes (milestone 28), so the report records the positions used |
| `gltf` 1.4.1 (`default-features = false`, features `utils`, `KHR_texture_transform`, `names`), in the cooker only (decided for milestone 9, D3 (a)) | the ecosystem's reader (Bevy's, with the same features), complete and validated, pure Rust; its default `import` feature would pull `image`, rejected in milestone 4. 8 new crates (`gltf`, `gltf-json`, `gltf-derive`, `inflections`, `serde_json`, `itoa`, `zmij`, `lazy_static`), all MIT or MIT/Apache-2.0, checked by hand (D15 (b): `cargo-deny` waits for the server's dependencies). Its JSON types, re-exported as `gltf::json`, also write the generated test props. A primitive without normals is refused (glTF asks a reader to compute flat ones: a deliberate subset, D3 (i)); a mirrored node's winding is reversed. Since milestone 11 (D1 (x)) an `alphaCutoff` outside 0 to 1 is refused naming the file (glTF allows one above 1, a fully transparent material: a content mistake far more often than an intent), and `BLEND` is drawn as `MASK` at 0.5 and logged (Blender exports a leaf whose texture's alpha is wired straight to the shader as `BLEND`, D1 (ii)) |
| **wgpu upgrades follow the ecosystem**: move to a new wgpu major only when the crates we depend on support it | at wgpu 31, `egui-wgpu`, `glyphon` and `wgpu-profiler` still target 30; that is why debug text is our own and the profiler has no GPU timeline yet |
| **Everything in the repository in English** (code, comments, logs, docs, commit messages); conversations with the owner in Portuguese; a glossary of domain terms | English is the language of the ecosystem and keeps one vocabulary everywhere; the owner learns in Portuguese |
| Work with several agents: one task per branch and pull request, one agent per milestone, every agent in its own git worktree (`cargo xtask worktree <branch>`; build cache cloned where the filesystem allows it: ~4 s on the owner's Mac instead of a cold build), the owner reviews and merges (squash); every milestone starts from an approved spec in `docs/milestones/` | lets agents work alone without stepping on each other, and nothing reaches `main` unreviewed |
| **One chat per milestone**, from draft through final review. `start-milestone` creates or resumes the worktree, and `finish-milestone` hands off the finished milestone. Start the next milestone in a new chat. `cargo xtask worktree --prune` keeps worktrees with unpublished or uncommitted work and prunes clean worktrees whose branch head is the head of a merged pull request | the milestone decisions stay in context, and a closed chat releases its worktree for pruning |
| **Public repository** with `main` protected on GitHub by the ruleset "protect main" (no deletion, no force push, pull requests only, squash merge only, **no bypass**); commits use the GitHub noreply e-mail (set in this repository's git config) | branch protection is not available for private repositories on the free plan; agents push with the owner's credentials, so only a server-side rule without exceptions stops an agent mistake. An agent-side shell-parsing guard was tried first and dropped: reading commands as text could never be complete. The owner's personal e-mail remains visible in the commits made before the change |
| **Every acceptance criterion is a test or an owner check** (`[check]`, `[accept]`, `[owner]` in each spec); `cargo xtask accept` runs the GPU acceptance tests | a feature is delivered when a machine says so; a feature with no test is invisible (a missing Cargo feature failed nothing until it was asked for) |
| **One milestone branch and pull request for spec and implementation** (owner decision, 2026-12-31, starting with milestone 23): `draft-spec` and its reviewers work on the milestone branch. `start-milestone` records the owner's decisions and commits the owner-approved spec there before implementation. `finish-milestone` keeps the branch local through acceptance and review by default, then hands off or publishes the completed milestone in one push. Reuse an existing spec pull request for a milestone already in progress. `cargo xtask check` validates the spec in the current working copy | keeps the owner approval gate and independent reviews with fewer branches and pushes. The spec, implementation and plan reach `main` in the same squash merge |
| **An independent expert view on every open decision of a spec** (`game-architect` agent, decided 2026-12-16 after its first use on milestone 4): a senior game engine engineer reading the plan's long-term goals gives a verdict (keep, change, reframe, defer) next to the drafter's recommendation, verifying facts; when the decisions are presented, the agent working with the owner adds a **synthesis** weighing both with the conversation's context; the owner chooses any of the three or answers otherwise, then approves the spec as rewritten for the answers | a draft is written for its milestone; the expert reads it against where the game must end up. On milestone 4 it reframed two decisions, corrected a fact and raised GPU-compressed textures, which shape the memory budget of milestone 7. A separate agent from the `planner`, which checks process, not technique; it reads the plan every time instead of holding a copy that would go stale. The synthesis was asked for by the owner: only the agent in the conversation knows their preferences and what else is in progress |
| `cargo xtask check` as the single gate (formatting, clippy without warnings, tests, architecture rules), workspace lints and a Claude Code hook that runs the check when an agent finishes | a written rule alone holds nothing; a rule checked by a machine does. No new dependency (`xtask` only uses the standard library) |

### Code architecture

| Decision | Reason |
|---|---|
| Server in **DDD with a rich model**: aggregates that protect their own data, meaningful operations, named denials (`Result<_, Denial>`), "Tell, don't ask" | the DDD of the roseonline-like server worked well; MMO rules (inventory, skills, economy) call for protected invariants |
| **No ECS on the server**: aggregates are structs stored by id in the `Space`, which orchestrates the operations between them | ECS spreads the rules across systems and any system can change any component, the opposite of an aggregate; 500 players per region do not need ECS's bulk performance |
| Server in **two crates**: `rol-server` (pure domain) and `rol-infrastructure` (executable: network, persistence, loop, wiring) | the same `server` / `infrastructure` split as the reference, but enforced by the compiler: the domain cannot do IO |
| `rol-server` does not know `rol-protocol`; translating message ↔ command and event ↔ message happens in `rol-infrastructure` | the protocol is shared with the client and only has primitives; the domain stays 100% pure (the reference's "convert at the boundary" rule, taken all the way) |
| Aggregates refer to each other only by id; operations record domain events instead of sending messages | in Rust, objects pointing at each other fight the borrow checker; events make the domain testable and deterministic |
| The client is **presentation**, not DDD: visual mirrors, predicts with `rol-sim`, never decides rules | like the reference's client; authority belongs to the server |
| `rol-client` in **layers of modules** (decided by the owner during milestone 3): `render` and `net` (platform: the GPU, the network adapter since milestone 13; later `input`, `audio`) < `debug` (tools) < `scene` (presentation, the mirrors since milestone 13; later `ui` with MVVM) < `app` (the program and the frame loop). A module uses only lower layers, peers are independent, `debug` and `scene` never name wgpu or winit; checked by `cargo xtask arch`. The renderer draws a `RenderFrame` of plain data extracted every frame and never reads game state; camera controllers produce a `Viewpoint` (`docs/CONVENTIONS.md`, section 7.1) | the client was a flat list of modules and only crate boundaries were checked; a renderer that knows the game cannot be tested, reused or moved to another thread, and every later milestone (terrain, character, network, UI) would add to the tangle. The same separation as Bevy's extract phase and Unreal's render proxies; the reference's client has the same spirit (views, view models, orchestrators, adapters), adapted to Rust modules |
| **Cooker and client** (milestone 9, D1 (b), D2 (c)): the cooker, **`rol-assets`**, is pure offline functions and a program (`cargo xtask cook [--force]`, the dev profile, only stale outputs, an up-to-date prop not even imported, stamps a stable FNV-1a hash of what made them); **`rol-cooked`** holds only the cooked formats (mesh, material; since milestone 10 the textures, `TextureData` and the mip builder, and the region's far props) and the cooked files' keys, with no dependency at all, as `rol-protocol` holds the network's messages; the client depends on `rol-cooked` and **never on `rol-assets`** (an architecture rule; its tests cook through it as a dev-dependency, which the check does not see), and fails its start naming `cargo xtask cook` when the cooked region is missing or of another version; `cargo xtask run` cooks, then starts the client. Cooked files are written atomically without `sync_all` (a cache). The tie: a C++ build script in `rol-assets` would break the client's cross-target lint (through the dev-dependency), which is why `meshopt` waits (D4) | the client links only what it reads, the boundary enforced by the compiler; one daily command; no manual step for the tests |

### Network and server (milestones 13 and 14)

| Decision | Reason |
|---|---|
| **TCP** with Nagle's algorithm off (`set_nodelay`), behind a seam with **two ways to send** from the start: reliable events and state where the newest wins, both reliable over TCP (`rol-infrastructure::outbox`, the client's `net::Link`) (D1 (a)) | the smallest chain and the three-platform lint kept: `quinn` (QUIC) pulls `ring` or `aws-lc-rs`, whose C build scripts break the cross-target clippy from the Mac (probed); head-of-line blocking shows only under loss, which milestone 14 measures; the two ways to send let milestone 14 move the state to an unreliable channel ((c) TCP+UDP or (d) `renet` with `renet_netcode`, which passes the lint) without touching the call sites |
| **`postcard` 1.2.0 with `=1.2.0`** (`default-features = false`, `alloc`; new crates `postcard`, `cobs`), each message behind a little-endian `u32` length prefix, decoded with `take_from_bytes` and refused if bytes remain; a test of **fixed bytes**; the decoder fuzzed by a seeded generator in a normal test (D2 (a), (i), (x)) | the plan's leaning, `serde`'s derives already written, a format declared stable; `=` because a wire format must match bit for bit (CONVENTIONS 12: the pair is the client's and the server's, built from one lock), and 2.0 (in release candidates) will be a deliberate move; a round trip cannot see a format change, the fixed bytes can; `cargo-fuzz` needs nightly, so the fuzzing in the gate is seeded (6 000 cases) |
| **A fixed preamble** before any message: magic `ROLN` and the protocol version as a little-endian `u32`, each way; the server answers another version with its own preamble and closes, and drops bytes without the magic unanswered (D15 (a)) | with `postcard` a message's layout is its type's, so a later `Hello` of another shape could not be read to answer "another version"; the preamble never changes; it also turns away port scanners and browsers |
| **"Message"** is the network's unit (its length prefix part of the codec); "frame" is only the render frame (D16 (a)) | names by role (CONVENTIONS 7.1, rule 6) |
| **`tokio` 1.55.1 on the server and the bots** (`rt-multi-thread`, `net`, `time`, `sync`, `io-util`; the runtime built with `Builder`, no `macros`; new crates `mio` 1.2.6, `socket2` 0.6.7; `tokio` was already in the lock for WebAssembly), **two plain threads in the client** (one reads, one writes), an architecture rule that `rol-client` never depends on `tokio`; the parts without IO (the preamble, the accumulator of bytes into messages) in `rol-protocol` (D3 (a)) | an async runtime where many connections live (500 players, 500 bots in one process for load tests), nothing to learn or link where there is one; sharing the reading in `rol-protocol` makes the end-to-end test cover what the client reads |
| **The whole region at startup, core heights only** (`Cell::core_heightmap`: about 258 MiB for the 8 km region, the ground queries bit for bit as the client's; measured: 1 024 cells in under a second, 327 MB resident), every cell checked: a missing or bad one stops the start naming its file (D4 (a)) | cell errors at startup, never in play; a GM teleport never waits; `rol_world::Ground` keeps the rings around players (b) cheap for when regions grow or one process holds several spaces |
| **The tick loop**: a thread of its own, the only owner of the `Space`; a **scheduler as a pure function** (`rol-infrastructure::scheduler`): every due tick back to back, **at most 5**, the rest dropped and counted, tick numbers contiguous; the state sent after every tick run; time from an **injected monotonic clock** (`SystemClock`, `ManualClock` for the tests) (D5 (b), (1)) | the client's cap; a long stall is a visible pause, logged, never a server that falls further behind; clients following tick numbers see no gap; time dilation (c) waits for the load tests of milestone 33. The owner deferred this topic on 2026-12-24 to this milestone |
| **The client online**: with `--connect <address:port> --name <name>` every character is a **mirror** of the server's state, the own one included (no prediction before milestone 14: a click shows after about one tick plus the delay); **without `--connect` the client runs offline** as before, `OfflineCharacter` running `rol-sim` as the authority of one player, **a deliberate exception** to "the client does not decide rules" for the captures, the GPU acceptance tests and the stress scene only (CONVENTIONS 7), ending when the captures are fed through `net`'s scripted link (D6 (a), (i)) | one truth, the server's, from the first day; the latency milestone 14 removes is visible; every existing test and the stress scene unchanged. The owner deferred this topic on 2026-12-24 to this milestone |
| **Replication of this milestone**: the whole state every tick (each player's id and `f32` position, 20 times a second; measured 5.4 KB/s to each client with 20 players), mirrors drawn **2 ticks (100 ms) behind** the newest state, the playback clock driven by the client's fixed step and snapped back when it leaves a window of 1 tick; state of an unannounced id ignored (D7 (a), (i), (1)) | the simplest to read and test on a local network; milestone 14 rewrites it (area of interest, quantization, deltas, snapshots or walk events) |
| **Players without accounts**: the handshake compares the protocol version (preamble) and the **data hash**, the cooked manifest's `source` stamp; names of 1 to 24 ASCII letters, digits, `_` and `-`, unique regardless of case; every player enters at one spawn point, (9, 13); limits as options with defaults: capacity 500, messages of at most 1 KiB, 30 a second with bursts of 30 (a token bucket), 5 s for the handshake, 30 s idle (the client sends `KeepAlive`) (D8 (a), (i), (α)) | the stamp is exactly what both sides must agree on; stricter names close the log-forging hole of format characters until accounts (milestone 30); ROSE's single spawn; every intent and every message validated (CONVENTIONS 10) |
| **Back-pressure and exposure**: each connection's outgoing queue bounded (64 KiB by default) and a client that does not drain it disconnected; a cap on open connections that counts handshakes (capacity + 32); the server listens on **127.0.0.1** by default (D18) | the whole state every tick would grow a stalled client's queue without end; half-open connections cannot exhaust the server before the space is full; a game master by name without a password must not be reachable from the network |
| **Game master commands**: the server's **console** (standard input: `teleport <name> <x> <z>`, `kick <name>`, `list`, `metrics`, `help`, `spawn <kind> <x> <z>` and `heal <name>`), and in the game a `GameMaster` message (teleport oneself to the ground under the cursor, the `T` key), accepted only from names the server lists (`--game-master`, none by default; another name is disconnected); every command logged naming who, what and the target; a teleport is the reliable event `PlayerTeleported { id, position, tick }`, so a mirror never flies across the jump (D9 (iii), D17 (a)) | the console needs no text input in the client (milestone 15); `T` is the tool the owner uses most (within the loaded cells, about 500 m); roles and the audit log come with accounts (milestone 30) |
| **Logs, metrics and configuration**: `log` and `env_logger` with their `kv` features (no new crate; `conn=` and `player=` fields), metrics computed in the server and logged as **one line per 10 s window** (the tick's average and worst, overruns, dropped ticks, players, connections, bytes in and out per second), a tick over 50 ms a warning at most once per window; the configuration as command-line options (D10 (a), (i), (α)) | the server's log points are few; `tracing` pays with several services and tracing across them (milestones 29 and 33), where the move is mechanical; metrics need somewhere to go before an exporter (milestone 33); a file comes with the database or deployment |
| **The domain's layers** (D11 (c)): CONVENTIONS 5.1 describes them by role (ids and value types < rule contexts < aggregates < the `Space`), and `cargo xtask arch` holds the modules that exist (`id`, `name` < `player` < `space`), reading `lib.rs` as the crate root | the direction written where agents read it, without placing future contexts (`skill`, `item`) before their milestones; no cycles: the `Space` orchestrates |
| **`rol-bot`**, a crate of its own (a library and a program), on `rol-protocol`, `rol-world` and `rol-cooked` (the manifest's data hash) and `tokio`, never on the server's crates or the renderer (an architecture rule); its goals from its own seeded generator (D12 (a)) | the compiler keeps the bot honest, a client like any other; one process holds hundreds |
| **`cargo-deny` 0.22.3** (installed with `cargo install`, configured by `deny.toml`): licenses (an allow list), bans (duplicate versions a warning; `ring`, `aws-lc-sys` and `openssl-sys` banned, the machine-readable "no C"), sources (crates.io only) offline in `cargo xtask check`; the advisories in `cargo xtask deny`, run by `finish-milestone` and when a dependency is added; the manual CI workflow installs it (D13 (c)) | what a commit can break is checked on every commit without the network; what the world can break overnight is checked when a milestone ends |
| **The end-to-end tests** (`crates/infrastructure/tests/end_to_end.rs`): the server in the test's process on port 0 over a small region the test writes with `rol-world`'s encoder, its tick loop on a `ManualClock` the test advances tick by tick, real sockets, bots; every wait on a condition with a real-time deadline (a tick costs microseconds, so a bound in ticks raced the network) | the first test of the whole chain; deterministic positions compared bit for bit with `rol-sim` alone |
| **Walks, not states** (milestone 14, D1 (b) with (ii), D5 (a), D12 (a)): the server tells a player's walk when it changes (from tick T, from where it stands before T's step, to its `move_goal`, at its speed; a stop short of the goal is a walk without one; arriving is implied), at most one a player a tick, from the state after the tick's commands; positions as exact `f32`; every client follows a walk tick by tick with `rol-sim`'s arithmetic (`stride_toward`, `WalkCursor`); remote mirrors drawn at the client's clock minus a delay (the one-way latency, a tick and a margin), so they keep walking through a stall; nothing is sent every tick (no heartbeat), so the outbox's second way to send (state where the newest wins) went; a slow safety-net state (D1 (c)) deferred | exact positions on one platform (the end-to-end tests compare bits), a few messages a walk instead of 20 states a second (5.4 KB/s for 20 players became 0.1 KB/s), the format milestone 15's monsters reuse, the reference game's way; drawing from the clock rather than from what arrives spares the mirrors TCP's stalls |
| **The client's clock and commands at their tick** (D3 (a) with (iii) and (2), D13 (a)): pings once or twice a second, answered by the connection's task with the tick and how far into it; the estimate from the lowest round trip of 16 pongs; the client's clock drifts up to 5% towards it and snaps beyond 2 ticks; the client predicts at the clock plus its lead (the one-way latency, the median round trip's excess and a tick) and tags each `WalkTo` with the tick it applies at; the server holds it in a **jitter buffer** in the infrastructure (the domain never sees a tag) until that tick, applies a late one at the next tick, refuses one more than 10 ticks ahead with its reason (CONVENTIONS 10's exception) and disconnects one more than a minute ahead; every `WalkTo` is acknowledged (`Acknowledged`, after the walk it changed) | a correction then means a real disagreement (a late command, a refused goal), never a timing artifact; the clock combat's casting times and cooldowns need; the jitter as the median's excess, not the highest round trip, since a stalled pong pushed commands beyond the window in the first test |
| **Prediction and reconciliation** (D4 (ii), (x), (α), (2)): a pure core in `rol-sim` (`Prediction`) shared by the client and the bots: commands kept by tick, applied at once, replayed from the server's word with the same functions; a difference within 1 mm is not a correction; a step onto ground not loaded is held (the client then draws the own mirror); a teleport resets it; the client draws its own character between its last two predicted ticks, a correction fading over about 150 ms and one beyond 2 m snapping, only the drawn position smoothed (the streaming's center and the goal's check use the prediction) | the click answers within two ticks whatever the latency (milestone 13: about one tick, the delay and the round trip); the end-to-end tests run the client's own reconciliation; CONVENTIONS 6 promises nothing across platforms, hence the tolerance |
| **The goal's validation** (D7 (b) with (i)): `rol_sim::check_goal`, checked by the server before it accepts a walk and by the client before it predicts one: a goal must have ground and be at most 1 km away; a goal on steep ground is accepted and the walk stops at its foot (DESIGN unchanged) | the rule both sides share, so an honest client is refused only where its ground differs; the distance bounds what a walk asks of the server (milestone 15's pathfinding) beyond any honest click (loaded ground reaches about 862 to 962 m) |
| **The rules' version** (D8 (b')): `rol_sim::RULES_VERSION` is the digest of a golden walk (walks over a fixed synthetic ground with a cliff and edges, the mirrors' arithmetic, the goal's check and its limit, the constants), recorded as a constant; `Hello` carries it and another one is refused by name (`RulesMismatch`) | a client predicting by other rules would disagree on every walk; with the digest as the version, recording the new bits is the bump and cannot be forgotten |
| **The area of interest** (D2 (b), (ii), (x)): a circle of 150 m around a client's player, a player going out beyond 170 m; the domain's spatial index (`rol-server`'s `spatial`, a rule context in layer 2: buckets of 64 m) answers who stands within a distance; the infrastructure recomputes each connection's view after every tick: `PlayerAppeared` with the walk, `PlayerDisappeared`, walks and teleports only to those who see the player; the radius in `Welcome` (`I` draws it) | the plan's ~150 m; cells (768 x 768 m for 3 x 3) would send about 8 times as many players; the hysteresis keeps a player at the edge from coming and going; milestone 15's rules ask the same question in the domain |
| **The network conditioner** (D9 (i), (1), (x), (α)): `rol_protocol::Conditioner`, a pure model of TCP under latency, jitter and loss (in order; a lost segment holds the stream for a round trip and the fast retransmit when dense, the larger of 200 ms and two round trips when sparse), over the times its caller passes; both ways around the window's link (`--simulate-latency <ms>` round trip, `--simulate-jitter`, `--simulate-loss`) and the bot program's; the plan's 150 ms read as the round trip, 300 ms an extra test | the transport we have; deterministic on the test clock; the owner sees a bad connection without root; the operating system's tools (dummynet, Apple's Network Link Conditioner) remain for the real thing |
| **The transport under loss stays TCP** (D6 (a)): measured with the conditioner at 150 ms, 20 ms of jitter and 2% of loss over two minutes: 3.1% of the others' walks late for their mirrors, the 99th percentile 262 ms beyond the mirrors' delay, about 1 correction a minute a player, each a command that arrived late | with walks every message must arrive anyway; D6 reopens when combat's events need better than these numbers |
| **Bots that predict** (D14 (a), (i)): `rol-bot` on `rol-sim` (and `glam`), the region's ground loaded once per bot program and shared, a clock trait of its own (the end-to-end tests drive it with their manual clock), driven by `pump`; groups and a player's pace in the program (`--groups`, `--spread`, `--center`, `--restless`) | the end-to-end tests run the client's reconciliation; a deterministic run needs one time for the server, the conditioners and the bots; the tests settle (every byte sent handled, every byte queued read) before moving the clock |

### World and LOD

| Decision | Reason |
|---|---|
| Continuous world **within each region**; regions connected by a transition | continuity across server processes is the hardest part; left for later |
| Right-handed coordinates, +Y up, 1 unit = 1 meter, `f32` local to the region | the same convention as glTF (assets without axis conversion, a lesson from roseonline-like); in an 8 km region `f32` still has ~1 mm of precision |
| **Camera-relative rendering** and **reversed-Z** | without them, objects far from the origin jitter and depth loses precision in the distance (today 10 m already use 99% of the depth range); this is what Unreal does with *Large World Coordinates* |
| A grid of cells streamed in rings (*World Partition* style) | only what is near is loaded; the same grid of cells serves the server's content, the editor and the client; the area of interest is a distance found through a finer grid (milestone 14, D2) |
| **Continuous terrain LOD up to the horizon: CDLOD** (milestone 8, D1 (a), Strugar 2009): one patch of 32 x 32 squares drawn once per node of a quadtree (an instance with integer sample coordinates, a step, a level and a morph range), heights read in the vertex shader; level k drawn up to `R0 x 2^k` m with **R0 = 120 m as data** (D4 (a)), 32 m leaves, a level 3 node a cell, 2 km roots laid from the region's corner (any region size); the **LOD center is the streaming center** (the character, D5 (b)); vertices morph over the last third of each range, each odd vertex onto its even neighbor with the ground query's diagonal, the target selected (not blended) when fully morphed; the selection runs on the CPU every frame (`scene::lod`) with frustum culling per node, boxes from min/max pyramids (85 ranges per cell, built on the loader thread, the horizon map's at load), a split child beyond its range drawn as a quarter of its parent; reused buffers | terrain is what you see kilometers away; CDLOD maps onto the cells and the streamer (a node's data is a cell up to level 2, the horizon map from level 3; data not loaded means "do not split"), culls per node, follows the 3D distance, and the same selection serves the shadows (milestone 12): each cascade selects with its box and the same center, so a node both select is the same node with the same morph. Measured at the spawn: 37 376 triangles in the character view, 585 728 for the whole region without culling (milestone 7: 2.36 million) |
| **The horizon map** (milestone 8, D2 (a), D14 (b)): the whole region's heights and splat at one sample every 8 m (1 025 x 1 025 for 8 km), always loaded, in its own versioned file next to the manifest (magic `ROLHRZN`, heights as `i32` steps of the global step in an `HI32` section, the splat in `SPLT`), heights **decimated** (exactly the cells' every 8th sample), splat **averaged** over the 8 m square around each sample; generated with the cells from world positions (each cell's contribution as it is generated); a missing or bad one fails the startup naming its file; about 12 MiB on the GPU, counted as its own kind outside the cells' budget | no hole while cells stream, exact where it meets the cells (no crack between level 2 and 3), the server never reads it; `i32` steps keep the relief limit per cell (a single 16-bit base would cap the whole region at 256 m) |
| **Cells on the GPU as textures** (milestone 8, D13 (b), D6 (a), D7 (b), D3 (a)): a cell's drawn data is its bordered heights as `R32Float` meters (the very values the queries read), its splat map and an `Rg8Snorm` normal map (x and z, the up component rebuilt; central differences of the bordered heights, identical on both sides of an edge), both with odd-size mipmaps (257, 128 ... 1, the half-texel drift accepted), and its uniform: about 0.76 MiB instead of 1.76; one bind group per cell, one pipeline and one vertex function for the cells and the horizon map, instances sorted by source (at most two instanced draws per source) | one layout for both sources so a texture array of cell slots (GPU-driven rendering, "Research and polish") changes only the renderer; normals in a texture keep the lighting independent of the level (far hills keep their shading, the hand-over to the horizon map stays continuous) |
| Mesh LOD **generated offline** by the cooker, plus **per-cell HLOD** and impostors for trees | far away, many objects become few draws; this is the main gain of Unreal's HLOD. Since props are instanced, milestone 10's HLOD is instances (below); since milestone 11 a kind's last level may be its **impostor** (below), which a tree of leaf cards (whose cards no simplifier reduces) needs |
| GPU culling with indirect draws, after measuring | scales to tens of thousands of instances; validate Metal support early |
| *Nanite*-style cluster LOD: **research, not a commitment** | a research project in itself; depends on GPU features that vary by backend, including Metal. Only enters if the stress scene shows HLOD and mesh LOD are not enough |
| Camera zoom as an LOD parameter (limited maximum distance) | the game never needs the worst-case distance |
| **Cell of 256 m at 1 m spacing, 257 × 257 samples, edge samples duplicated** in both neighbors (decided for milestone 5, D1) | the plan's leaning and 1 024 cells per 8 km region; 2^n + 1 halves exactly (257, 129, 65...), which the terrain LOD and a height pyramid for the horizon need. How normals cross a border (border samples, reading the neighbor, or a normal map made by the cooker) is milestone 7's and 8's (notes in their roadmap entries) |
| **Heights as `f32` meters in memory, `base + sample × step` from 16-bit samples**, the step a power of two and the base a multiple of it (test cell: -64 m + sample / 256 m) (D2) | every height is then an exact `f32`, identical on every platform, and height 0 is exactly 0 (a linear map of 0..65535 onto a range would put it at sample 16 383.75). The compact encoding is milestone 7's |
| **The surface is the drawn triangles**: `height(x, z)` lies on the plane of the triangle the mesh draws, every grid square split along the diagonal from sample (i, j) to (i + 1, j + 1) (`Heightmap::triangles`); `normal(x, z)` is the barycentric blend of the vertex normals (central differences, one-sided on the edge), as the GPU shows it | a character standing on the query must not float above or sink into what is drawn; one definition of the diagonal for the query, the mesh and milestone 8's GPU mesh |
| **An exact, watertight ground raycast** (D11): a 2D DDA over the grid squares and a sign test per triangle, carrying its value from piece to piece, the ray clipped to the cell's height range first; `[t_min, t_max]` interval | `rol-world` is shared with the server (line of sight, milestone 15) and the chase camera; an exact answer makes tests simple, where a stepped march skips thin ridges and turns every tolerance into a decision |
| ~~One terrain mesh per cell, built on the CPU, 32-bit indices~~ (D5), replaced in milestone 8 by the CDLOD patch; the terrain keeps its own pipeline and shader, the texturing in functions of a position local to each node (a multiple of every repeat length) and the normal | testable without a GPU, what the roadmap asked; milestone 8 replaced only the geometry (and its vertex stage) |
| **Four terrain layers in a texture array** (256 × 256, sRGB, mipmaps) **blended by a splat map of 257 × 257 aligned with the height samples** (texel i on sample i), RGBA with a weight per layer, uploaded linear with one level; weights normalized in the shader, a texel summing to 0 shows layer 0 (D6) | four layers keep the texture samples per pixel low on the reference machine; aligning the splat texels with the samples removes by construction the seam between cells that texels between samples would leave, and lets the rules be evaluated where the normals are |
| **Terrain texture coordinates from the cell-local position, planar from above** (D8: no triplanar yet), divided by each layer's repeat length; the cell size is a multiple of every repeat length | refines milestone 4's "UVs from world position": 8 km away an `f32` world coordinate keeps only about 0.5 mm, an eighth of a texel of a texture repeating every meter, and textures would swim |
| **The first terrain is generated by our own seeded code** (fBm value noise reusing milestone 4's, rules for the splat map evaluated at each sample: rock on steep slopes, dirt on moderate ones, moss in the lowest areas, grass elsewhere), committed as PNG under `assets/terrain/` (D3, D7) | no dependency, deterministic, the same file path a tool export would use; the client only reads data, the path a painted map takes in milestone 28. Only correctly rounded float operations, so the committed files match the generator on every platform |
| **The terrain replaced the test slab**, with a flat area at height 0 under the test objects (D9); **an overview of the cell** is a third view (`F`, `--overview`), the main view zooms to 300 m, and there is no movement over the ground before milestone 6 (D10, D12) | the scene is the world, not a test bench; the overview is the known camera the terrain acceptance tests need; moving over the ground is milestone 6's click to walk and chase camera |
| **Where cells sit** (milestone 7, D1): a region centered on the origin, cell `(i, k)`'s corner at `(256 i, 256 k)`, signed `i32` cell coordinates; a point belongs to the cell whose **half-open** square contains it, the index from `floor` (never truncation), and the region's outer +x and +z edges are closed | the usual grid (World Partition's), the best `f32` precision for the size (±4 096 m), and the first border a few steps from the spawn. `x - corner` is exact everywhere except in cell -1 of each axis (Sterbenz's lemma), which only matters to tests comparing a region with one uncut heightmap |
| **The cell format** (milestone 7, D3): our own uncompressed binary files, one per cell, read and written by `rol-world`: a 48-byte header (magic `ROLCELL`, version, `i32` coordinates, samples per side, the height step as a power-of-two exponent, the base in steps, the lowest and highest heights in steps, the source's stamp), then tagged sections a reader may skip (`HGTS` heights, `SPLT` splat map). **One global step (1/256 m) and an integer base per cell**; a cell spans at most 65 535 steps (256 m), and the encoder refuses a taller one. **A region manifest** (D12, magic `ROLREGN`) holds the extent, samples, spacing, step, source stamp and layer keys, and every cell's header is checked against it | no dependency, one reader for the client, the server, the cooker and the tests, room for later sections (props, navmesh); the global step makes duplicated edge samples decode to identical heights (no cracks); exactness comes from the construction; the header's height range gives the cell's box without reading its heights; the manifest tells "outside the region" from "a missing cell" and invalidates the cooked cache. Compression and GPU formats are the cooker's (milestone 9) |
| **A one-sample border** (milestone 7, D4): the heights section holds 259 x 259 samples, the cell's plus one ring of its neighbors'; `Heightmap::with_border` uses it only for the edge samples' central-difference normals, the queries answer on the 257 x 257 core | removes the lighting seam deterministically (the edge normal is identical bit for bit in both cells, no load order), 2 064 B per cell, and it is exactly what milestone 8's CDLOD (heights in a texture, normals from neighbors in the vertex shader) reads |
| **The test region is cooked, not committed** (milestone 7, D2 (b); **32 x 32 cells, 8 km, since milestone 8**, D11 (a), with a **header-only up-to-date check** (D11 (i): a missing or stale cell is cooked again, a damaged body fails when it loads until `target/cooked/` is deleted), the first cooking in parallel on every core (1 024 cells generated in 0.43 s on the M1 Pro, about 3 s more to write them with `sync_all`), the tests cooking it once per process): first 8 x 8 cells (indices -4 to 3, the size one constant) generated from world positions (signed lattice noise, **one constant slope factor of 0.7**, the lattice offset by 128 m so milestone 5's hills stay where they were, 8% lower) and written atomically to `target/cooked/region/` when missing or of another stamp; the committed PNG heightmap and splat map are gone. Since milestone 9 the cooker writes it (`rol-assets`, `cargo xtask cook`, without `sync_all`: the row "The region cooked by the cooker" below), and the client only reads it | cooked data belongs out of a public repository (each generator change would have added ~11 MB to its history); the files are read exactly as a cooker's would be; a constant factor keeps every cell a local function of world positions (one cell can be regenerated alone, a 32 x 32 region stays under 48°: the full sweep is an ignored test, the normal check samples 65 cells) |
| **The loaded cells and the `Ground` trait** (milestone 7): `rol_world::LoadedCells` holds the cells in memory by coordinate and answers `height`, `gradient`, `normal` and a raycast over all of them (the cell found by the half-open rule, then its own query); a cell not loaded, or outside the region, has no ground. The raycast walks the cells in order and carries the "height above the ground" across their borders. A small `Ground` trait, implemented by `Heightmap` and `LoadedCells`, is what `rol-sim`'s walking rule, the chase camera, the mouse ray and the debug lines take | one answer everywhere, watertight across borders (as milestone 5's notes asked); the tests on one heightmap keep working; walking across borders gives exactly the same states as on one heightmap |
| **Streaming rings** (milestone 7, D5): a circle in meters centered on the character, cells loaded within 500 m and unloaded beyond 600 m (hysteresis: 16 to 32 cells); `rol_world::Ring` says what to load (nearest first, then by coordinates) and unload (farthest first). The streamer keeps a cell's ground, its drawn data and (milestone 8) its bounds apart; one ring serves the ground and the drawing, and must cover level 2's range (4 x R0 = 480 m) plus a margin (a test) | about PLAN 1's "detailed objects up to ~500 m"; hysteresis stops a border from loading and unloading a cell over and over; the horizon map draws everything beyond the ring |
| **Loader threads and the upload** (milestone 7, D7 (a) and (i)): `app::streaming`'s own pool of 2 `std::thread`s taking generic jobs (a job in, a result out; a panic caught as an error; a dead pool disconnects its channel, so no wait hangs); the frame thread collects with `try_recv` and registers **by priority** (distance, then coordinates) **at most one cell per frame** (the upload cap). Measured on the M1 Pro, dev profile: reading, decoding and building a cell's vertices takes about 1.1 ms on a loader thread, registering it 0.36 ms (at most 0.66 ms) on the frame thread | no dependency (rayon would bring five crates made for CPU work, not reads); registering by priority makes what is drawn independent of the threads' scheduling; the cost per frame is bounded and measured. If spikes appear, the way out is creating the GPU resources on the loader threads (option (iii)) |
| **A cell that fails to load is no ground** (milestone 7, D14 (b)): logged with an error naming its file, treated as not loaded, **drawn from the horizon map** like any cell not loaded (milestone 8, D15 (a), with a crack along its edges while it lasts); a missing spawn cell fails the startup | honest, consistent with the walking rule (a flat cell would be a cliff it does not see) and with the server (milestone 13 treats a missing cell as fatal); the horizon map is real data, not invented ground |
| **Ids that are never reused** (milestone 7, D8 (b)): a terrain cell's `TerrainCellId` comes from a counter that only goes up, the streamer removes a cell's data explicitly, and the renderer's `Registry` accounts the GPU memory by kind (textures, meshes, terrain layers, terrain cells, the horizon map since milestone 8) in logical bytes uploaded. A terrain is split into what cells **share** (the patch, one layer array per layer set) and what each cell **owns** (its textures and uniform: about 0.76 MiB since milestone 8) | a removed id can never draw another cell's data. **Reference-counted handles move to milestone 9**: nothing shared is unloaded yet, and wgpu already keeps GPU resources alive until the GPU is done with them; logical bytes are the only measure common to the three platforms (wgpu 31 has no allocator report on Metal) |
| **The memory budget** (milestone 7, D6 (a)): 64 MiB of logical bytes for terrain cells; when the next cell would go over it, farther cells are unloaded first, farthest first; if the ring itself does not fit, its farthest cells are not loaded and a warning is logged once. The overlay shows the cells loaded and loading, their memory against the budget, the other assets' memory and the character's cell | the mechanism later milestones extend to textures (mip streaming) and props; with the rings of D5 it never limits in practice, so the policy is exercised by tests |
| **Captures wait for every load in flight** (milestone 7, D10 (a)): the verification mode and the acceptance tests run the same streaming code; a capture frame waits, then registers under the window's cap; the window never waits (CONVENTIONS 9's exception, and a test) | a capture stays the same image every run, and the threaded path is the one captured |
| **A render origin** (milestone 8, D8 (a), replacing milestone 7's D13 (b)): the renderer measures what it uploads from the eye snapped to the meter, the remainder (under 1 m) in the view-projection matrix; a vertex shared by two nodes (or a cell and the horizon map) is computed from identical integer inputs through one vertex function and lands on the same bits (`@invariant` clip position) | node corners and samples are whole meters, so their positions from a whole-meter origin are exact in `f32`, where `corner - eye` would round differently per node; a test checks exactness over the 8 km region |
| **Texture mip streaming waits** (milestone 7, D9 (a)); the cooked texture container stores levels smallest first with a table of their offsets (milestone 10), so a reader can stop after a prefix | nothing to gain with today's 256 x 256 textures; wgpu 31 has no sparse resources. The trigger: the textures' memory measured by the stress scene nearing a budget |

| **The region cooked by the cooker** (milestone 9, scope item 2, D17 (a)): the generator moved to `rol-assets` byte for byte (checked against digests recorded before the move); the cooker owns the region's description and the **manifest, version 2, sectioned**, carries it (layers' keys and repeat lengths, the horizon map's stride, the prop table); the stamp is a stable hash of (terrain generator version, scatter rules version, seed) | a cell from an older generator or older rules never passes for current; the client reads data instead of keeping constants of its own |
| **Props in the cells** (milestone 9, D8 (a) with (i), D9 (a)): a `PROP` section per cell (a `u16` kind index into the manifest's prop table, a cell-local `f32` position with its height written, a rotation about +y, a scale; 22 bytes each), the cell format still version 1 (readers choose their sections; the server skips it); scattered by the cooker on **one jittered 8 m grid for every kind** (the jitter from 18 bits of a hash, so a candidate never rounds onto the next square), a function of world positions only, correctly rounded operations only; the cooker and the client check every prop against the manifest's table (its kind in the table, its position in the cell); the region's stamp covers the prop table too; provisional rules of a test region: densities per splat layer (trees 15 per ha on grass and 5 on moss, bushes 30 on grass and moss, rocks 20 on dirt and rock), nothing but rocks on ground steeper than 45° (the walking rule's), nothing within 32 m of the origin; about 220 props per cell. Bases are authored below the origin (D20 (a)) | the props stream with their cell; two props never share a square; a cell cooks alone; the server could find the same props; the rules are the seed of milestone 28's |
| **Materials and textures in the asset table** (milestone 10, scope item 3): materials are entries of their own, shared by key, each acquiring its base color texture, shared by key too (two kinds sharing a texture load it once); textures load on the loader threads (a job next to cells and kinds), a kind is registered once its textures are registered or failed (a failed texture is logged naming its file and its materials sample the fallback checkerboard); each level is released at zero and freed in the prepare phase; the renderer can remove a texture, ids never reused | the table milestone 9 shaped for it; the shared bark of a forest is one texture |
| **Prop kinds' assets, counted** (milestone 9, D10 (b) with (i)): an entry per asset key (the kind's cooked mesh), `acquire` giving an opaque id the cell keeps and `release(id)`; a kind holds its mesh and materials, loaded and freed together (materials become entries of their own, shared by key, with milestone 10's textures); one count per (cell, kind), taken when the cell's data arrives and released when it is unloaded or thrown away; loaded once on the same loader threads (jobs of their own, through an `AssetSource`, the mirror of `CellSource`), registered by priority (the nearest cell that asked) under a cap of one per frame, all before the first frame; loading, arrived, registered or failed (logged naming its file, its props not drawn); a count of zero frees the mesh and materials in the prepare phase; ids never reused (meshes and materials can now be removed). A cell is placed when its terrain arrives; its props show once their kinds are ready, and its props box is computed then from the kinds' bounds | deterministic and testable like milestone 7's explicit cell removal; the table is shaped for an LRU under a budget (milestone 28, milestone 10's D13 (a)) |
| **Props' LOD chain** (milestone 9, D4 (b)): our own simplifier, half-edge collapses ordered by quadric error metrics, a priority queue with lazy invalidation, the link condition, no flips or slivers; borders of open surfaces slide only along straight runs, seams and material borders stay; each level about half the triangles of the one before down to 48, its **error measured** (two-way Hausdorff distance to level 0, by sampling). The tree: 1 792 to 56 triangles in six levels, error up to 0.89 m | pure Rust, no C++ build script, so the three-platform lint holds; the selection trusts a measured number; milestone 10's HLOD merged nothing (instances), so `meshopt` waits for merged HLODs of unique meshes (milestone 28) |
| **Per-cell HLOD: the region's far props** (milestone 10, D10 (a) with (i) and (2), D15 (b), D16 (b), D1 (b')): a kind of the prop table may have a **far distance** (manifest version 3: trees 3 km, rocks 1.5 km, bushes none; the region's stamp hashes which kinds have one); the cooker writes, for every cell, its props of those kinds with the very `f32` values of its `PROP` section, grouped by kind, into one file next to the manifest (`ROLFARP`, `region/region.farprops`, about 2 MiB of records for the test region), always loaded like the horizon map (a missing or bad file fails the startup naming it); the client registers each kind's records once on the GPU (28 bytes: the cell's corner, the position, the yaw, the scale) and holds the far kinds for good. **One rule by distance**: the near path draws a prop of a cell drawn from its own props within its kind's near distance and **hands over** those beyond it (it measures every prop already); the far path (`scene::far_props`) draws the cells not drawn from their own props, culled by their box and the frustum, cut at the far distance, plus the handed-over props, **at a level chosen per cell** from the box's nearest point (never coarser than the per-prop choice), the same level whether the cell is loaded or not; every visible slice of a (kind, level) is **copied on the GPU** into one range of the frame's instances (neighboring slices in one copy), drawn once per submesh, the vertex shader placing each record. Measured from the summit: 7 787 far props in 482 532 triangles and 10 draws | no merged geometry: instancing already draws every copy of a kind in one call, so a far cell needs only where its props are; no `meshopt`, no second streaming ring; the cost per frame follows the visible cells, not the props, and the records are what a GPU culling would consume later; the hand-over at the ring's edge moves a prop by at most a level switch (a test checks a tree 520 m away loaded and unloaded) |
| **A kind fades where it ends for good** (milestone 10, D16 (b) with (i)): over the last 10% of its distance (the bushes' 150 m, the trees' and rocks' far distances) each copy covers a falling share of each pixel's 4 samples, written by the shader to `@builtin(sample_mask)` with a 2 x 2 dither (16 levels, a function of the distance alone, no state); fading draws go after every opaque surface (on tile-based GPUs a sample mask hinders hidden surface removal); a hand-over never fades. The mesh instance carries its fade (80 bytes) | the fog alone does not hide a prop at 3 km (23% to 62% of its color still shows); the same machinery serves milestone 11's cross-fade from a mesh to its impostor |
| **Masked and double-sided materials** (milestone 11, scope items 1 and 3, D1 (a') with (a'1), (ii), (1), (x)): the cooked material (`ROLMATL` **version 2**: a reader of version 1 would skip a section and draw a masked material opaque) carries glTF's alpha mode (opaque, or masked at a cutoff), `doubleSided` and the base color factor's alpha; masked and double-sided materials draw with **the masked pipeline** (`fs_masked`), after every opaque and fading surface, culling nothing: the alpha, sharpened by its screen-space derivative (`fwidth`) so the cut edge is about a pixel wide at any distance, becomes one of `fade_mask`'s 16 levels of the pixel's 4 MSAA samples (`@builtin(sample_mask)`) **in an order of its own per surface** (a seed hashed from its flat normal: overlapping leaf cards cover different samples, so their coverage adds up; in one order, two cards of 27% would write the same 27%), ANDed with its fade's mask; a double-sided material's back face is lit with its normal reversed (glTF's rule), a single-sided one's back face writes nothing | the same image on the three platforms, combinable with the fade and the cross-fade by bit operations; hardware alpha-to-coverage guarantees only alpha 0 and 1; `discard` aliases (it keeps all or nothing of a pixel). Measured: 69% of the pixels a cut edge crosses show an in-between share. Graphics settings without MSAA need `discard` variants ("Research and polish") |
| **Masked textures, cooked for their use** (milestone 11, scope item 2, D2 (1) with (i), D3 (a)): the props cook first; a **planning step** reads every kind's cooked materials (and the main scene's leaf card) into a map from texture key to use (opaque, or masked at a cutoff), refusing a texture two masked materials cut at different cutoffs (naming both), cooking one named by an opaque and a masked material for the masked use (logged); the sweep then cooks every texture under `assets/textures/` for its use, one writer per file, the use in the stamp (an opaque texture keeps milestone 10's stamp and bytes, a test pins their digests). A masked texture: every texel of alpha 0 gets the color of its nearest visible texels (grown ring by ring), its mipmaps average color **weighted by alpha** and scale each level's alpha (the middle of the step that matches, found by bisection) so the share of texels at or above the cutoff stays level 0's; the levels of 16 x 16 and under are fixed again **after BC7** (whose alpha moved the leaf texture's 8 x 8 level from 27% to 20%); BC7's `alpha_basic` preset | leaves do not thin out or darken far away (the card covers 28.0% at 2.6 m, 27.6% at 20.8 m, its texture 26.9%); the cutoff comes with glTF's material, so deriving the texture's use from the cooked materials is the cheapest, and a conflict is seen even with up-to-date props; per-texture settings (D2 (2)) wait for the editor (milestone 28) |
| **Impostors** (milestone 11, scope items 5 to 7, D5 (a) with (ii), (α), (3), (x); D6 (a); D7 (a), (ii), (1), (α)): a kind of `rol-assets::impostor::IMPOSTOR_SETTINGS` (the tree: 8 x 8 frames of 64 texels, an 8-texel margin, sampled down to level 3, 4 x 4 samples per texel) is **baked** by our own CPU rasterizer (fixed-point edge functions with a top-left rule, a depth buffer; each material's texture, tint, UV scale, alpha, cutoff and sides read as the mesh's drawing reads them) from the directions of a **hemi-octahedral map** (the upper hemisphere folded onto a square: `+ - * /` and a square root, the same in the cooker and the shader), each frame an orthographic picture of the kind's bounding sphere holding **unlit albedo with its coverage** (BC7 sRGB) and **the normal in the prop's own space** (linear BC7), filled and given its mipmaps frame by frame; the atlas's alpha is a coverage drawn as that share of the samples (its mipmaps keep the mean), never cut again, in an order of its own per copy (a seed from where it stands: overlapping impostors add their coverage up, and in the cross-fade a porous crown keeps its share of the impostor's half instead of losing the samples the mesh's half takes first). A cooked file of its own (`ROLIMPS`: the layout, the sphere, the atlases' keys, the channels' layout) with a stamp of the prop's stamp, its textures' stamps, the settings and the baker's version. The client loads it with its kind and draws it (`vs_impostor`, `fs_impostor`) as one quad per copy facing the camera, the three nearest frames and their weights chosen once per copy in the vertex shader (flat: per pixel would break the UVs' derivatives along the seams), lit by the blended normals, fogged. The kind's **last level** from a distance per kind in the manifest (**version 4**; the tree: 200 m; within the kind's draw distance, which the manifest checks; the cooker refuses one for a kind without an impostor and warns below where a frame's texel is under a pixel, about 137 m), near and far alike: over the last 10% before it a **cross-fade**, the mesh covering a share `f` of each pixel's samples and the impostor `!fade_mask(f)`, both from the one CPU number written into the impostor's far record (32 bytes: a fade field, or a sentinel for the far fade computed on the GPU); the near path hands its impostor copies over as records, so one impostor path draws near and far, one draw per kind; the far trees are impostors, rocks keep their levels | a tree from 200 m costs two triangles and one draw for every copy; the same lighting on both sides of the switch; the cooker and the check stay free of a GPU. Measured: the bake about 0.2 s, 3.4 s with BC7 in the dev profile; from the summit 6 792 impostors in one draw where milestone 10 drew 482 532 triangles of far trees (0.85 to 0.67 ms of GPU with opaque crowns); the cross-fade leaves no background (0.009 at most from the mix). A flat quad sinks into slopes seen from above (baked depth out of scope) |
| **Props drawn** (milestone 9, D11 (a), (i'), (2); D12 (a), (α)): every frame `scene::props` culls a cell's props box, then each prop's sphere, against the frustum, applies its kind's draw distance (600 m for trees and rocks, the ring; 150 m for bushes), and draws each prop at the **coarsest level whose error, seen from the eye at its sphere's distance, stays under one pixel of a 720-line image** (no hysteresis: a pure function of the view); one instanced draw per (mesh, part, material). Measured: the overview draws 336 props in 35 888 triangles and 7 draws (515 584 triangles at level 0 alone), the spawn's character view 15 props in 6 544 | the error in pixels is what the eye judges; a switch moves a silhouette by at most a pixel. `acceptance_prop_levels_switch_unnoticed` checks the spec's 2% away from the finer level's silhouette and lets the silhouette move by that pixel (4% of a tree's pixels at 93 m, 18% at 473 m: the share grows as the prop gets smaller), a reading the owner accepted on 2026-12-25 |

### Maps, content and data

| Decision | Reason |
|---|---|
| A single **map** format: a grid of versioned cells. The overworld streams; standalone maps (dungeons, interiors) load whole | one format, one editor and one exporter for the server |
| Items and map as **data**, never generated code | a lesson from roseonline-like (ItemDefinitions.java generated by a script) |
| glTF only as an authoring format; the game loads a **cooked** format (with LODs already generated) | glTF for interchange, an optimized format for fast loading |
| Editor inside the client itself (`egui`) | avoids a separate editor; a map made of cells is just data |
| Original content | the ROSE assets are copyrighted |

| **Base color textures from glTF** (milestone 10, D4 (ii), D17 (c) with (α)): the importer reads a material's base color texture, an image file by a URI relative to the `.glb` (resolved to an asset key; a scheme, an absolute or percent-encoded path, or one leaving the root is refused) or a PNG embedded in the `.glb` (cooked under the kind's key, `props/<kind>/<image>.texture`), and writes its source key into the cooked material; a texture named by URI must be a file the textures' sweep cooks. Every texture under `assets/textures/` is a color (BC7 sRGB) unless a material says otherwise; a client test checks that every key the scene and the terrain name is cooked | loose PNG files are checked by their decoded pixels, robust to a `png` update where embedded ones would change the `.glb` bytes; a texture shared by kinds is stored once |
| **glTF in, cooked mesh and material out** (milestone 9, D3, D5 (a), D18 (a), D19 (a)): the importer applies the default scene's node tree, merges primitives by material into **submeshes**, and logs what the game does not use yet (base color textures until milestone 10, other UV sets, skins, animations, `alphaMode`, `doubleSided`...); a **cooked mesh** (`ROLMESH`, version 1) has one vertex buffer (today's 32-byte vertex: no normal maps), the vertex layout and index width (`u16` when it fits) in its header, the submeshes' material keys and, per level, its error and an index range per submesh; a **cooked material** (`ROLMATL`) a tint, a UV scale and an optional base color texture key | tangents, vertex colors or quantization become a layout value and a re-cook; milestone 10's cooked textures add data to the material, not a format |
| **The test props textured** (milestone 10, D4 (ii)): generated bark (8 dark and light bands around the trunk, whose UVs go around it with a seam column), stone and one opaque foliage texture the tree's crown and the bush share (replaced in milestone 11 by the leaf cards' leaf texture), PNG under `assets/textures/` named by URI | every kind shows a texture, and sharing is exercised by real content |
| **Leaf cards** (milestone 11, scope item 4, D4 (b)): the tree's crown (140 cards of 1.1 m) and the bush (40 of 0.7 m) are quads scattered by the props' generator over milestone 9's lumps' volume (correctly rounded operations only), facing mostly outward, each showing a generated leaf texture with alpha once (seven pointed leaves on transparent texels), a double-sided `MASK` material at 0.5; the cards stay in **every level** (the simplifier locks a card's corners), only the trunk simplified: the tree has two levels (472 and 328 triangles), its real last level its impostor | the cheapest leaves that read as leaves; thinning cards with scaled survivors (D4 (a), SpeedTree's way) waits for a stress number asking for it |
| **The first props generated by code** (milestone 9, D7 (a)): a rock, a tree and a bush written as `.glb` under `assets/props/` by a generator using only correctly rounded operations (no `sin` or `cos`), committed and checked to equal its output (`cargo test -p rol-assets regenerate_props -- --ignored` rewrites them) | original, reproducible on the three platforms, through the real glTF path a Blender export takes |

### Gameplay and presentation

| Decision | Reason |
|---|---|
| Authoritative server, an area of interest by distance (150 m, found through a grid of 64 m buckets; milestone 14) | without an area of interest the server's cost grows quadratically |
| Movement sent as intent, not position | anti-cheat and reconciliation |
| From BotW come **only the world and the visuals**; no climbing, gliding or elaborate character physics | ROSE-style movement (walk, run, click to walk) keeps authoritative movement simple |
| ROSE-style controls: click on the ground to walk, drag to rotate the camera (telling clicks from drags), scroll to zoom, click on the target | it is the reference game; the old project already validated this flow |
| **Chase camera** (milestone 6, D7): follows the character (aiming at the head, 1.6 m), turned by dragging and zoomed by the wheel (2 to 30 m), never goes below the ground and moves closer when terrain gets in the way, by **one ray against the heightmap (`rol-world`) raised by 0.5 m**, never the drawn mesh; the eye moves along the line through the aim point (never lifted straight up), pulls in at once and goes back out at 10 m/s | like roseonline-like's `CollidableChaseCamera`, but with the exact heightmap raycast of milestone 5: one query covers a hill in between and low ground behind, and keeps the aim point at the image's center by construction (lifting the eye would move it off center). The margin keeps the near plane's corners (0.131 m from the eye at 16:9) out of slopes up to 48° |
| **Walking** (milestone 6, D1, D2, D8, D9): kinematic, following the ground (no gravity); a straight line towards the `move_goal` at the character's own speed (5 m/s horizontal for a player), the same distance per tick in every direction; stops on ground steeper than **45°**, judged by the **drawn triangle's gradient** compared with tan² (no trigonometry), both ways; from steep ground a tick may only end walkable or not climb; the speed is an input of the rule | the smallest rule the server and milestone 15's A* grid can share exactly; the gradient is the plane `height(x, z)` lies on; `acos` could differ in its last bit between client and server; a character put on steep ground is never stranded and never climbs a cliff |
| **Fixed step** (milestone 6): the client steps `rol-sim` at the server's 20 ticks per second from an integer `Duration` accumulator, at most 5 ticks per frame (the excess dropped and logged), and draws the character between its last two states (`from + (to - from) * alpha`, exact when standing still) at the ground's height; commands carry the tick they apply to; captures step 16 666 667 ns per frame (1/60 s rounded up), so ticks fall exactly on every third frame | the same rule everywhere and replays; integer time does not drift; the cap avoids the "spiral of death"; interpolating x and z and re-reading the height keeps the capsule on the ground between ticks |
| **Clicks and drags** (milestone 6, D4): the left button does both, 4 logical pixels apart, acting on release; the goal is the ground point under the cursor at the press; the camera turns only once the threshold is crossed; leaving the window or losing focus cancels a press | what roseonline-like's `DragClickGuard` did; a shaky click never turns the view, and the chase camera moving between press and release cannot change the goal |
| **A "character" view** (milestone 6, D5) is the window's start view and the first of `F` (character, main, overview, far); the character spawns at (9, 0, 13), outside the main view, and is not one of the scene's objects | milestones 3 to 5's acceptance tests stay unchanged; the developer views stay one key away |
| **Meshes by id** (milestone 6, D6): `MeshId`s in registration order (the cube is mesh 0, the capsule mesh 1), a bounding box per mesh from its vertices, instances drawn grouped by mesh and material; the character is a CPU-built capsule (1.8 m × 0.35 m, origin at its feet) with a flat material | the step from one hard-coded cube to the cooker's many meshes (milestone 9) at a small cost; bounds for tests now and culling later; the origin at the feet as a skinned glTF character's |
| **Meshes drawn instanced** (milestone 9, D12 (a), (α)): a mesh has **parts** (index ranges drawn with one material); a frame's `MeshBatch` lists every copy's placement and the draws of a part with a material over a range of instances; one reused instance buffer (three rows of the model matrix relative to the render origin and a debug tint, 64 bytes, stepped per instance); normals by the inverse transpose rebuilt in the shader from the rows' cross products; the cubes and the capsule go the same way | one mesh path and shader, fog and `L` in one place; the per-object bind group is gone |
| Skill effects as data (a timeline of emitters, meshes, light, sound), particles on the GPU | GLB is not the right format for effects; CPU particles were a bottleneck in the old project |
| Stylized visuals: forward rendering, the sun's shadows in three cascades to about 200 m (milestone 12), no global illumination, atmospheric sky and fog | fits one person's effort and the budget; it is BotW's visual path |
| **Cascaded shadow maps** (milestone 12, D2 (a) with (i), D3 (b) with (ii) and (2)): three cascades of 2048 x 2048 in one `Depth32Float` texture array (48 MiB), split by the practical split (lambda 0.75: about 17.6, 45.2 and 200 m); each cascade's orthographic box bounds the **sphere** around its slice of the view, its radius analytic, the texel rounded up to 2^-12 m, the box holding the sphere, a blend band (a tenth of the radius) and the filter's margin, and is **snapped to whole texels** in the light's space of the world (`f64`), its matrix built relative to the render origin (`render::shadow`); the boxes stretched toward the sun to the highest ground, prop or object loaded (D4 (i)). One depth-only pass per cascade before the main pass, the maps stored; the shadow passes bind a group 0 of their own. The lookup (`common.wgsl`): the finest cascade whose box less its margin holds the point (selection by box), Castaño's 5 x 5 kernel in 9 bilinear comparison taps (the scene's filter size, 2, 3 or 5, selects his weights for that size: the weights follow from the size rather than being data of their own), the next cascade blended in across the band, no lookup where the surface faces away from the sun; the sun's term only multiplied (D7 (a): a shadow keeps the ambient). Settings are scene data (`Scene::shadows`), the seed of a quality setting; a test-only switch turns the stable fit off | stable shadows for a camera that always turns; finer cascades reach farther for free with selection by box; soft edges at a fixed, measured cost; `Depth32Float` keeps under a millimeter of depth over kilometers, so a low sun or kilometer mountains need no new bias. Measured at 1920 x 1080 on the M1 Pro: the shadow passes 0.29 to 0.36 ms, a frame 0.3 to 1.2 ms more with shadows than without |
| **Acne and contact** (milestone 12, D4 (c) as the expert reframed it, (i), (1)): one set of values for every cascade, a slope-scaled depth bias of 1.5 clamped at 0.002 of depth where the adapter reports `DEPTH_BIAS_CLAMP` (0 elsewhere), no constant; the receiver moved along the normal it is lit by (reversed on a double-sided back face) by 0.6 texels of the cascade read per texel of the filter's radius (1.5 texels), mixed across the band; closed casters cull back faces, the terrain and double-sided materials nothing | each part small, no new required feature; a cube resting on the ground keeps its shadow touching it (tested 3 cm from its base); a leaf touching the ground loses a few centimeters of shadow at its foot, within the bias |
| **Shadow casters** (milestone 12, D5 (b) with (1), D8 (a2)): the props' selection walks the loaded cells once with two outputs, the main view's copies and each cascade's casters: every prop within the reach whose mesh is drawn at its distance casts, off screen too, **at the level the main view's rule gives it**, into each cascade whose box holds it; a fading bush and a cross-fade's mesh half cast fully; the scene's objects cast into the cascades holding them; the terrain casts, selected per cascade (three more CDLOD selections); masked casters last, through a plain `discard` (no sample mask in a single-sampled pass). Budgets per cascade: 300 000 triangles and 30 draws, 400 000 triangles in all (measured: up to 197 000 + 58 000 in the last cascade at the densest spot) | no shadow popping at the screen's edges as the camera turns; a caster at another level than the one drawn would shadow itself in stripes; the terrain casting is the plan's design and day and night will need it, though today's sun (58.6 degrees up, kept by the owner) is too high for any slope of the region to shadow itself |
| **The reach** (milestone 12, D1 (b) with (α), (i), (y), and the owner's addition): shadows end at the smallest impostor distance of a kind with an impostor (200 m), fading over its last 10% (the props' `FADE_SHARE`) by the point's **distance from the eye**; the scene or `--shadow-reach` may ask for less, a larger reach is clamped and logged naming the kind; `--impostor-distance` sets, when the client starts and without a re-cook, every such kind's impostor distance (refused beyond its draw distance), and the reach follows it. Impostors and far props neither cast nor receive; beyond the reach surfaces keep their Lambert shading | trees change representation exactly where their shadows end, so nothing is shadowed on one side of the switch and not on the other; the passes' cost stays bounded by the loaded cells near the eye; the owner wanted both distances adjustable to judge them in the window |
| **The window's options** (milestone 12, D8 and the owner's addition): `--sun-elevation`, `--shadow-reach` and `--impostor-distance` work in the window and in captures, the session taking them when it is made; captures also take `--no-shadows` (no shadow pass at all) and `--cascade-tint` (`K` in the window) | judging art values by looking, without editing code |
| **The sky** (milestone 8, D9 (a)): a stylized gradient (zenith, horizon, below the horizon, blended by the view direction's height) plus a warm glow around the sun, scene data next to `Lighting` (provisional values); one triangle covering the screen at depth 0, drawn after the opaque geometry with a depth test of "equal" and no depth writes, before the debug lines. The per-frame globals and the atmosphere's functions live once in `shaders/common.wgsl`, prepended to every 3D shader | stylized and free, no HDR needed; on tile-based GPUs the hidden pixels cost almost nothing; one source so the sky and the fog never disagree (WGSL has no `#include`) |
| **The fog** (milestone 8, D10 (b) with (b2)): exponential height fog, `density x exp(-falloff x height)` integrated in closed form along the ray (Beer-Lambert), a series branch for nearly horizontal rays (no `expm1` in WGSL), times a distance term `1 - (distance / end)^4` so the region's edge is fully fogged whatever its height; its color the sky's at the direction with the elevation clamped to at least 0; on the terrain and meshes, not on debug lines or text; density, falloff and end are scene data (provisional: 0.00035 /m, 0.02 /m, 3 900 m) | BotW's hazy valleys for little more than distance fog; fully fogged terrain matches the sky above its silhouette; the edge stays hidden until regions get designed edges |
| Colors in linear RGB in code; the sRGB surface converts on output | lighting only adds and multiplies correctly in linear space |
| **Textures** (milestone 4): color textures uploaded in sRGB formats, decoded to linear by the GPU; full mip chains built on the CPU with a 2 × 2 box filter averaged in linear space, carried in f32 and quantized per level through sRGB tables (D2); power-of-two sides up to 4096, checked from the PNG header before anything is allocated; UVs in glTF's convention ((0, 0) top-left, v down) | testable without a GPU (an sRGB black and white checker averages to 188, not 128), deterministic, and the code moves as it is to the cooker (milestone 9), which generates mips offline. The CPU-side texture code has no wgpu types, so it can also move to the loader thread (milestone 7) |
| **One sampler** for color textures: repeat addressing, trilinear filtering and 16× anisotropic filtering, a renderer parameter (`TextureFiltering`), the seed of a graphics setting (milestone 4, D6). **A second, clamp-to-edge sampler** for the terrain's splat map (milestone 5), trilinear and 16× anisotropic since milestone 8 (D3 (a)), also for the normal maps | the usual desktop choice; its cost grows with samples per pixel, measured by the stress scene on the owner's notebook. Repeating the splat map would blend a cell's last texels with its first ones; clamping in the shader would avoid the second sampler, but the hardware's clamp is exact at the texel edge and free |
| **Materials as data** (D3): a base color texture, a linear tint and a UV scale (glTF's base color and `KHR_texture_transform`'s scale), one shader for all. `MaterialId` and `TextureId` are opaque; bind groups go frame = 0, material = 1, object = 2; the material uniform is laid out in 16-byte blocks; the material bind group is made by one reusable function | the material's data is kept apart from how it is bound, so GPU-driven rendering (indirect draws, after measuring: "Research and polish", a material as an index into arrays) and streaming mips (milestone 7, rebinding) replace the binding without touching materials or their users. Materials are Rust values in the scene's table for now; material files arrive with the cooker and the data tables |
| **Cooked textures, BC7** (milestone 10, D2 (a), D3 (a) with (i)): the cooker turns every PNG under `assets/textures/` into a cooked texture (`ROLTEXT`: a table of each level's offset and length, the levels smallest first, each holding all its layers, aligned to 16 bytes), its mipmaps built in linear space then compressed to BC7 with the `opaque_basic` preset (about 1 s for the six 256² textures in the dev profile, every level over 40 dB of PSNR), levels under 4 x 4 padded into one block; every level is copied to the GPU with its physical extent in whole blocks; a terrain layer that fails becomes the fallback checkerboard made of solid BC7 blocks built in code. The textures' memory is a quarter (the scene's 0.7 to 0.4 MiB with three more textures, the layers 1.3 to 0.3) | a GPU reads compressed blocks directly; our own container is a page of code, versioned like every cooked file, and a prefix holds the small levels. BC5 for the terrain's normal maps and BC4 for masks when those textures are cooked; the impostors' normal atlases (milestone 11, D5 (α)) are **BC7 with linear values** instead (`Bc7Linear`, a format code of the same feature: three channels, so a normal in any direction, the fourth free for a baked depth) |
| **GPU-compressed textures prepared** (D8): `TextureData` carries a format and the upload computes bytes per row by block size | BC formats (encoded offline by the cooker in milestone 9) are what fits a big world into a memory budget (a 2048² texture with mips: ~21 MiB as RGBA8, ~5.3 MiB as BC7); Metal on every Mac, DX12 and Vulkan all have BC, so one family serves the three platforms |
| **Logical asset keys** (D5): the scene names assets by relative keys (`"textures/ground.png"`); one function in `app` resolves a key under the asset root (`assets/` at the workspace root, from `CARGO_MANIFEST_DIR`), joining its components, never building paths by hand. Since milestone 7 there is **a second root**, the cooked root (`target/cooked/`, found the same way), for data cooked from source by code | if scenes stored file paths, every later milestone would touch them (handles, cooked data by id, versioned packages); with keys only the resolver changes (milestone 33). No `--assets` option yet: nobody needs it before distribution. `target/` is ignored by git, cloned into every worktree and cleaned by `cargo clean` |
| **Startup loading** (D7): blocking on disk is allowed only before the first frame; once frames run, no frame waits for disk or network (CONVENTIONS 9) | startup always loads something (configuration, fonts, first UI, fallback assets); loading on a thread now would bring pop-in and timing-dependent captures for no gain before milestone 7 |
| **First textures generated by code** (D4): deterministic test patterns written as PNG by an ignored test, checked by a normal test to decode to the generator's pixels; every asset listed with source and license in `assets/README.md` (a test enforces it) | original, ours and reproducible, and they exercise the real file loading path; they are test patterns, not the game's art (decided before milestone 16) |
| Transient `Depth32Float` depth | maximum precision, ready for reversed-Z; on Apple GPUs it lives only in tile memory |

## 3. Architecture

### Crates

| Crate | Role | Status |
|---|---|---|
| `rol-protocol` | client/server messages, the preamble, their encoding (`postcard`) and the reading of a byte stream into messages, the network conditioner's model; no sockets, no clock, no rendering, no rules | milestone 26 (version 14) |
| `rol-client` | window, renderer, scene, input, camera, UI, the network adapter (`net`), the mirrors and the predicted character; modules in layers `render`, `net` < `debug` < `scene` < `app` (CONVENTIONS 7.1) | milestone 14 (prediction) |
| `xtask` | automation: `cargo xtask check` (formatting, clippy, tests, `cargo-deny` offline, architecture rules), `cargo xtask accept` (GPU acceptance tests), `cargo xtask deny`, `cook`, `run`, `server` and `stress` | in use |
| `rol-world` | map and cell format, heights, the `height(x, z)`, `normal(x, z)` and `gradient(x, z)` queries and the ground raycast over the loaded cells of a region, the grid of cells and the streaming rings, the horizon map and min/max pyramids (no GPU, no file IO, no threads) | milestone 11 (manifest version 4: impostor distances) |
| `rol-sim` | shared deterministic rules (a functional core, `glam` and `rol-world` only, no `png`): the tick, walking on the ground (any `rol_world::Ground`), the walks clients follow, the goal's check, the rules' version, a client's clock and its prediction; later formulas | milestone 14 (prediction) |
| `rol-cooked` | the cooked data's formats (mesh with its levels, material, texture with `TextureData` and the mip builder, the region's far props, the impostor with the hemi-octahedral map's math) and the cooked files' keys, shared by the cooker and the client (no file IO) | milestone 11 (material version 2, impostor, linear BC7) |
| `rol-assets` | the cooker: the region's generator and the scatter, glTF import, the LOD chain, the textures (PNG, the texture generator, masked textures, BC7), the far props, the impostor baker, writing every cooked file; a program (`cargo xtask cook`). The asset table (counts, loading states) lives in the client's `app::streaming` | milestone 11 |
| `rol-server` | the game domain (DDD with a rich model): the `Space`, the `Player` aggregate, the spatial index, denials, domain events; later every authoritative rule | milestone 14 |
| `rol-infrastructure` | server executable: the region, connections on `tokio`, protocol ↔ domain translation, the tick loop and its jitter buffer, each client's area of interest, metrics, the console; later persistence | milestone 14 |
| `rol-bot` | windowless clients that predict as the game client does, for the end-to-end tests and the owner (`cargo run -p rol-bot -- --count 20`, in groups, behind a simulated bad connection); later load tests | milestone 14 |
| editor | editing mode (`egui`) inside the client; a module of `rol-client` or its own crate, decided in milestone 28 | planned (milestone 28) |

Each crate's role, style and allowed dependencies are in `docs/CONVENTIONS.md`, section 4, and are checked by
`cargo xtask arch`. Summary: nothing but the client depends on the renderer; the client never depends on the
server; `rol-server` knows no network, database or protocol.

### Spaces, regions and standalone maps

- A **space** is an authoritative simulation over a map; each client is told what is within its area of interest
  (a distance, milestone 14).
- **Overworld region** = a persistent space over a large map, streamed on the client.
- **Standalone map** (dungeon, interior, closed city) = a small space, instanced on demand or shared, loaded
  whole on the client behind a loading screen.
- Transition = portal: the server moves the player to another space and the client shows the loading screen.
- Border between regions: hidden behind a pass (canyon, bridge) or a short loading screen.

### MMO architecture (proposals, to be validated in the milestones shown)

**Service topology** (milestones 13, 21, 22 and 23). All are built from `rol-server` (domain) and
`rol-infrastructure` (adapters). In milestone 13 everything runs in a single process; services split apart as
the milestones arrive, without changing the domain.

| Service | Role |
|---|---|
| login | account, authentication, issues the session token |
| characters | lists, creates and deletes characters; picks the entry space (may live together with login) |
| space | the authoritative simulation of a region or instance; one process per region |
| directory | knows which spaces exist, where they are and how full; creates standalone map instances |
| social | global and guild chat, party and guild **across spaces**, friends |

**Transfer between spaces** (portal, region change): the source space saves the player and removes them; the
directory returns the destination and a single-use token; the client reconnects to the destination behind the
loading screen. A player never exists in two spaces at the same time.

**Network, tick and area of interest** (milestones 13 and 14)
- The server simulates at 20 ticks/s; the client renders at 60+ fps, keeps an estimate of the server's clock,
  predicts its own movement ahead of it by its lead and draws the others behind it by a delay ("you see yourself
  in the future and the others in the past"; milestone 14).
- Movement goes out as **walks** (milestone 14, D1 (b)): told once when they change, followed by every client,
  only for entities inside the area of interest (150 m, out beyond 170 m), exact `f32` (quantizing and deltas, the
  plan's first idea for per-tick states, became unnecessary).
- Everything is reliable over TCP (milestone 14, D6 (a), measured under loss); an unreliable channel returns if
  combat's events need it.
- Terrain view distance (kilometers) and the AoI (~150 m) are different things: far away only the static world
  shows.

**Persistence and economy** (milestone 30)
- Equipment items are **instances with a unique id** (refining, gems and durability live on the instance);
  stackable items have a quantity.
- Economic operations (trade, shop, mail, picking up a drop) are **atomic transactions**: everything happens or
  nothing happens. A server crash in the middle can neither duplicate nor lose anything.
- Player checkpoint periodically (1 to 5 min), when changing spaces, on logout and right after transactions.
- An economy audit log (who, what, from where, to where, when).
- Writes happen off the tick thread (an asynchronous queue, like the reference's `AsyncPlayerPersistQueue`).

**Security** (milestones 13 and 22)
- Passwords with a strong hash (argon2), token sessions with expiry, no secrets in the repository.
- Encrypted traffic (TLS; QUIC already includes it).
- A message rate limit per connection; an invalid or over-the-limit message disconnects.
- Every client intent is validated by the domain (range, cooldown, item ownership, speed).
- GM permissions by role; every GM command goes to the audit log.

**Operations and observability** (milestones 13 and 25)
- Metrics per space: tick duration (average and worst), players, entities, bandwidth per player, memory; an
  alert when the tick goes over budget.
- Structured logs with player and space ids; crash reports.
- GM commands from milestone 13 (teleport, spawn, heal, kick); ban and inspect later.
- Server configuration in a file, no recompiling; data tables reloadable during development.
- One space crashing does not take the others down (separate processes).

**Data versions and distribution** (milestones 13 and 25)
- The handshake checks the protocol version **and** the hash of the data tables; if they differ, the client
  must update.
- Assets in versioned packages; a launcher downloads only what changed (milestone 33).

**Threads and memory** (milestones 7 and 13)
- Client: rendering and input on the main thread; asset loading and decoding in a thread pool; network on its
  own two threads (milestone 13: one reads, one writes).
- Server: each space simulates on a single thread (deterministic, no locks in the domain; milestone 13: the tick
  loop's thread, the only owner of the `Space`); network (milestone 13: `tokio` tasks talking to it through
  channels) and persistence are asynchronous in `rol-infrastructure`.
- Assets counted explicitly (milestone 9: a prop kind's mesh and materials, one count per (cell, kind), freed in the
  prepare phase at zero; ids never reused; milestone 10: materials and textures entries of their own, shared by key); cells that leave the rings are unloaded; a fixed GPU memory budget for textures and meshes, with
  mipmap levels loaded according to distance (terrain cells: 64 MiB since milestone 7).
- Since milestone 7 the client loads cells on a pool of 2 loader threads (`app::streaming`, generic jobs) and the
  frame thread registers them, at most one per frame; nothing on the frame thread waits for them, except the
  verification mode (D10).

### World and LOD

- **Cell**: the square of world that is loaded, exported and simulated as a unit: 256 m with 1 height sample per
  meter, 257 × 257 samples (milestone 5, D1).
- **Streaming rings**: near, full cells; middle, mesh LOD and HLOD; far, only low-resolution terrain (the horizon
  map since milestone 8), sky and fog.
- **Terrain**: a heightmap per cell, drawn with a continuous LOD (CDLOD since milestone 8: one patch per node of a
  quadtree, heights in textures, the horizon map beyond the loaded cells), texturing by blending layers (grass,
  dirt, rock) painted in a *splat map*.
- **Objects**: each mesh arrives from the cooker with its LOD chain (props since milestone 9: our own simplifier,
  each level's error measured, chosen by its size on screen); each cell has an HLOD for when it is far (since
  milestone 10 its props as instances, the region's far props, out to 3 km; merged geometry for unique meshes
  later); trees become impostors from 200 m (milestone 11: baked hemi-octahedral pictures, one quad per copy, near
  and far, a cross-fade at the switch), their crowns leaf cards cut by their alpha.
- **Culling**: by frustum on the CPU first, on the GPU later; instanced draws.
- Cell loading runs on another thread and never stalls the frame (milestone 7: a pool of loader threads, an upload
  cap of one cell per frame, registration by priority).

### Map (authoring and export)

Authored only in the game's own format, in cells. Export produces, per cell, the lightweight data the server
needs: heights and collision, navmesh, zones, spawns, interactive objects. Changing an area = re-exporting only
those cells, with a version. At first the heightmap comes from procedural generation or an external tool; our
own editor arrives in milestone 28.

**Producing content is the real bottleneck** of a 64 km² world made by one person. So the world is born from
**rules**: terrain and biomes generated procedurally, vegetation, rocks and details scattered automatically by
biome, slope and altitude rules. Manual work goes to what matters (cities, dungeons, points of interest) and to
touching up what was generated. The rules are versioned data, and generation is deterministic (same seed, same
world).

**Navigation**: monsters move with A* pathfinding on a grid over the heightmap (slope and obstacles mark blocked
cells) from milestone 15; a navmesh only if the grid is not enough.

### Items

A readable table (JSON/RON/CSV or SQLite) with a stable numeric id, a text key, slot, stats, durability, gem
sockets, and visual and icon references. The server reads the table without knowing asset paths. The client
has a visual-to-mesh registry. Automated validation: every item has a valid mesh, icon and slot. The equipped,
dropped-on-the-ground and icon visuals all come from the same registry.

### Characters and animation

A skeleton shared per race/gender; a modular body (head, torso, hands, feet) on the same skeleton; weapons and
shields as rigid meshes in sockets; animations in a separate library with authored events (hit frame, footstep
sound) inside the clip. GPU skinning. Remote players with mesh and animation LOD, equipment merged into one mesh
with an atlas.

### Effects and budget

A global per-frame budget (emitters, particles, lights) with priority: the player themself, the target, the
party, everyone else. Each effect has LOD variants (high, low, off). The real cost is the overdraw of large
transparent quads. Ground AoE as a decal. On the network, an effect is a compact event (skill id, origin,
target); an AoE on 30 targets is one event, not 30.

### Game interface

HUD (health, mana, skill bar), ROSE-style windows (inventory, skill book, character, shop), names over heads
and damage numbers. Technology to be decided before milestone 15 (section 5). Every visible text is a
**localization key** from day one. Remappable keys, graphics options and player preferences saved in a
configuration file.

### Audio

Music per region and situation, sound effects, 3D positional sound and sounds triggered by animation events
(footsteps, impacts). Skill sounds are part of the effects timeline. The same budget rule as effects: a limit
on simultaneous voices, prioritizing the player themself and the target.

### Automated tests

Test in layers, according to what needs a GPU. Most things do not.

| What | How | GPU? |
|---|---|---|
| Game rules (movement, damage, skills, inventory) | unit tests in `rol-sim` and `rol-server` | no |
| Protocol | round trip (serialize and deserialize) and fuzzing the decoder | no |
| World and cells | tests in `rol-world`: load a cell, `height(x, z)`, format version | no |
| Procedural generation | the same seed generates the same world; biome rules are respected | no |
| Cooker | LODs with fewer triangles than the original, error bounds, versioned output format | no |
| Server (end-to-end) | bots (windowless clients) that connect, walk and attack; assertions on the state | no |
| Network under bad conditions | predicting bots behind `rol-protocol`'s conditioner (150 ms of round trip, 20 ms of jitter, 2% of loss; and 300 ms) on the test clock, settled before every step: each ends bit for bit where the server puts it, every correction a late command, the same seed the same run (milestone 14) | no |
| Economy | property tests: no sequence of operations creates or destroys items or money outside the rules; a crash in the middle of a transaction duplicates nothing | no |
| Load | 300 to 500 bots against one space; tick within budget | no |
| Shaders | validate the WGSL with `naga` in a test, without opening a window | no |
| Milestone acceptance | `cargo xtask accept`: GPU tests named `acceptance_...` render offscreen and check pixels at projected positions, one per `[accept]` criterion of the spec (from milestone 3) | yes |
| Renderer | draw into an offscreen texture, read the pixels back and compare against a reference image (golden image) with tolerance | yes |
| Performance | the stress scene without a window, measuring ms per frame against the budget (`cargo xtask stress`, milestone 10) | yes |

Rules (the normative ones are in `docs/CONVENTIONS.md`, sections 2, 6 and 11):
- `cargo xtask check` must always pass before closing a milestone (it lints macOS, Windows and Linux); the
  GitHub workflow runs the tests natively on all three when started by hand.
- Fixed time step and seeded random numbers in the simulation, so it is deterministic.
- Record a match's inputs and replay them in a test to catch combat bugs.
- Property tests (for example with `proptest`) for invariants: damage never makes health negative, a player
  never walks through a wall.
- Load bots (200 to 500 fake clients) against the server as soon as it exists.
- Golden images once the look settles, after the art style and HDR (milestones 16 and 17), on a synthetic scene
  (milestone 12, D6 (b)); until then GPU tests probe pixels at projected world points.
- GPU-less CI: a software rasterizer (for example Lavapipe on Linux) for the renderer tests.

## 4. Roadmap

A single sequence, in phases. Each milestone ends in something visible and tested. The initial focus is the
renderer and the world (pillars 1 and 2); gameplay starts early with the character walking alone (milestone 6)
and gets networking in phase 3.

### Phase 1: renderer foundations

- [x] **1. Window and triangle** (winit, wgpu, WGSL shader, pipeline, render pass)
- [x] **2. Mesh with camera, depth and simple lighting** (buffers, uniforms, bind groups, matrices; 15 GPU-less tests)
- [x] **3. Groundwork tools** (`docs/milestones/03-groundwork-tools.md`): debug drawing (lines, boxes, axes,
      spheres), our own debug text, frame statistics on screen (CPU and GPU time), a puffin profiler as an
      optional feature, 4× MSAA, reversed-Z, camera-relative rendering, a far-origin test view (`F`) and a
      verification mode that renders frames to a BMP file for agents; 6 GPU acceptance tests
- [x] **4. Textures and materials** (`docs/milestones/04-textures-materials.md`): PNG loading (`png` crate),
      mipmaps on the CPU in linear space, sRGB textures, a trilinear and anisotropic sampler, materials as data
      (texture, tint, UV scale) with bind groups per frame, material and object, logical asset keys, a fallback
      texture, an `M` key and `--no-mipmaps` to see aliasing; 3 new GPU acceptance tests (10 in total)
- [x] 5. **Terrain of one cell** (`docs/milestones/05-terrain-one-cell.md`): the `rol-world` crate (a heightmap
      with `height(x, z)`, `normal(x, z)` and a watertight raycast), a 256 m cell from a generated 16-bit
      heightmap drawn as one CPU mesh with 32-bit indices by a terrain pipeline of its own, four layers in a
      texture array blended by a 257 × 257 splat map, the ground under the mouse marked and shown in the overlay,
      an overview view (`F`, `--overview`), a backdrop behind the debug text; 3 new GPU acceptance tests (13 in
      total). Measured on the M1 Pro, overview: in the window's overlay about 1 ms of GPU with mipmaps and 1.1 to
      1.5 ms without; offscreen 0.22 and 0.74 ms at 1280 × 720 (0.35 and 1.59 ms at 2560 × 1440); terrain memory computed from its sizes, about 4.6 MiB per cell
      (vertices 1.5 MiB, 32-bit indices 1.5 MiB, layers with mipmaps 1.3 MiB, splat map 0.25 MiB)
- [x] 6. **Walking on the terrain** (`docs/milestones/06-walking-terrain.md`): the `rol-sim` crate (a 50 ms tick,
      commands tagged with their tick, walking as a functional core with a determinism test), the slope of the
      drawn triangle in `rol-world`, a capsule that walks in a straight line to where you click and stops before
      ground steeper than 45°, a fixed step with an integer accumulator and interpolation, a chase camera that
      pulls in behind hills, click versus drag, mesh ids, `G` for the steep ground, `--character` and
      `--walk-to`; 2 new GPU acceptance tests (15 in total). The default 30° pitch looks down too steeply for any
      hill of the test cell to come between camera and character, so the hill's acceptance test looks from 20°

### Phase 2: large world (BotW + Unreal-style LOD)

- [x] 7. **Streaming cells in rings** (`docs/milestones/07-streaming-cells-rings.md`): a test region of 8 x 8 cells
      cooked by our own generator into a versioned cell format (with a one-sample border) and a region manifest
      under `target/cooked/`, the loaded cells answering the ground queries and a watertight raycast across
      borders, rings of 500 / 600 m around the character with hysteresis, a pool of loader threads, registration
      by priority at one cell per frame under a 64 MiB budget, ids never reused, shared index buffer and layer
      array, `C` to outline the cells, the cells' memory in the overlay; 2 new GPU acceptance tests (17 in total).
      Measured on the M1 Pro (dev profile): a cell takes about 1.1 ms on a loader thread and 0.36 ms to register;
      the spawn's ring is 18 cells, 31.7 MiB, 2.4 million triangles drawn (all cells, no culling yet). Measured
      by the owner in the window on an M2 with that ring: character view cpu 2 ms, gpu 4 ms; overview cpu 2 ms,
      gpu 5 ms
- [x] 8. **Terrain LOD up to the horizon, sky and fog** (`docs/milestones/08-terrain-lod-sky-fog.md`): CDLOD (one
      patch of 32 x 32 squares per quadtree node, heights in `R32Float` textures read by the vertex shader, morphing
      over the last third of each range, R0 = 120 m, the LOD center the character, frustum culling per node with
      min/max pyramids), a horizon map of the whole region at 8 m always loaded (its own file, `i32` steps), cells as
      textures (heights, splat and normal maps with mipmaps: 0.76 MiB each), a render origin snapped to the meter,
      the test region grown to 32 x 32 cells (8 km) with a header-only up-to-date check and parallel cooking, a
      stylized sky drawn where nothing else is, exponential height fog with a distance term, `L` and `--lod-tint`;
      4 new GPU acceptance tests (21 in total). Measured at the spawn: 37 376 terrain triangles in the character
      view, 585 728 for the whole region without culling (milestone 7: 2.36 million); horizon map 12 MiB; the 1 024
      cells generated in 0.43 s on 10 cores (writing them about 3 s more, `sync_all` included). GPU time on the M1
      Pro, offscreen at 1280 x 720, both milestones measured the same way: character view at the spawn 0.17 ms
      (milestone 7: 0.90 ms), overview 0.48 ms (1.52 ms), looking at the horizon from a summit 0.98 ms with 164 351
      triangles (8 km in view, where milestone 7 showed 500 m)
- [x] 9. **Asset cooker and instanced props** (`docs/milestones/09-asset-cooker-props.md`): the `rol-assets` cooker
      (`cargo xtask cook`, `cargo xtask run`) writing the region (moved from the client byte for byte, the manifest
      version 2 carrying its description) and the props; `rol-cooked` with the cooked mesh and material formats;
      `gltf` 1.4.1 reading the test props (a rock, a tree, a bush generated by code); our own quadric-error
      simplifier making each prop's LOD chain with measured errors; props scattered on one jittered grid into each
      cell's `PROP` section; prop kinds counted and loaded with the cells on the loader threads; instanced drawing
      for every mesh (the cubes and the capsule too), culling by cell and by prop, the level from the error in
      pixels, `L`, `--no-props`, the props' line in the overlay; 3 new GPU acceptance tests (24 in total), the crack,
      horizon and fog tests capturing the bare terrain. Measured: the first cooking (3 props and 1 024 cells) 2.1 s;
      the overview's props 336 in 35 888 triangles and 7 draws (515 584 at level 0), the character view's 15 in
      6 544; the window's CPU and GPU times with props are the owner's check
- [x] 10. **Cooked textures and per-cell HLOD; the world stress scene** (`docs/milestones/10-cooked-textures-hlod.md`):
      `cargo xtask stress` (four fixed views in the release profile, CPU and GPU times, draws, triangles and memory
      by kind); cooked BC7 textures (`block_compression`, our own container with levels smallest first, the upload
      in whole blocks, `TEXTURE_COMPRESSION_BC` required, `png` out of the client); textured props through the glTF
      importer (by URI or embedded) and materials and textures shared by key in the asset table; the region's far
      props (an HLOD of instances per cell, one file always loaded, records copied on the GPU, a level per cell,
      the near path handing over beyond 600 m), every kind fading where it ends through the sample mask; the
      roadmap renumbered (foliage and impostors split off as milestone 11); 5 new GPU acceptance tests (29 in
      total). Measured on the M1 Pro, release, 1920 x 1080, medians: milestone 9 as it stood (the baseline)
      0.26 / 0.44 / 0.58 / 0.82 ms of GPU (densest spot near and far, summit, overview) and 0.23 to 0.47 ms of CPU;
      after the cooked textures and textured props unchanged within noise (0.25 / 0.43 / 0.55 / 0.81); with the far
      props 0.26 / 0.43 / 0.85 / 0.96 ms of GPU and 0.26 to 0.56 ms of CPU, the summit drawing 7 787 far props in
      482 532 triangles and 10 draws; far props 2.8 MiB, textures 0.4 and layers 0.3 MiB (a quarter). The baked
      color map for the far terrain (milestone 8, D3 (b)) is not needed by these numbers: the summit's terrain is
      under a millisecond of GPU on that run
- [x] 11. **Alpha-tested foliage and impostors** (`docs/milestones/11-alpha-tested-foliage-impostors.md`): masked and
      double-sided materials from glTF (`ROLMATL` version 2, a cutoff outside 0 to 1 refused, `BLEND` as `MASK`),
      drawn by a masked pipeline writing the alpha as a share of the MSAA samples in an order of its own per surface,
      the back face lit with the normal reversed; masked textures cooked for their use (a planning step over the
      cooked materials) with filled transparent texels and coverage-preserving mipmaps; leaf cards on the tree (140)
      and the bush (40), kept in every level; tree impostors (8 x 8 hemi-octahedral frames baked by our own CPU
      rasterizer, albedo, coverage and object-space normals, a linear BC7 normal atlas), drawn from 200 m as one quad
      per copy from 32-byte far records, near and far, with a cross-fade of complementary sample masks; the manifest
      version 4; a fifth stress view under a tree's crown; 5 new GPU acceptance tests (34 in total). Built impostors
      first (D9 (b)): the stopping point after them kept the leaf cards in this milestone. Measured on the owner's
      notebook (Apple M1 Pro), release, 1920 x 1080, medians of GPU (densest spot near and far, summit, overview, under
      a crown): milestone 10 0.26 / 0.43 / 0.85 / 0.96 ms; impostors of the opaque tree 0.26 / 0.44 / 0.67 / 0.98 /
      0.32 ms; with the leaf cards 0.27 / 0.56 / 0.74 / 0.99 / 0.65 ms (the cards' overdraw doubles the view under a
      crown) and 0.26 to 0.59 ms of CPU; from the summit the far props drew 55 056 triangles of rocks and 6 792
      impostors in 13 584 triangles and one draw, where milestone 10 drew 482 532 triangles of far meshes; impostor
      atlases 0.7 MiB, far records 3.2 MiB (2.8 at 28 bytes); the bake 0.2 s, 3.4 s with BC7 (dev profile). The
      owner's notebook became the performance reference at the time (the integrated M1 dropped, 2026-12-28)
- [x] 12. **Cascaded shadows** (`docs/milestones/12-cascaded-shadows.md`): three stable cascades of 2048 x 2048
      (`render::shadow`: the practical split, a sphere around each slice, the box snapped to whole texels in the
      light's space of the world, stretched toward the sun to the highest caster), one depth-only pass per cascade
      (`render::gpu_shadow`) before the main pass drawing the terrain selected per cascade with the main view's LOD
      center and the props within the reach at the main view's levels (off screen too, one walk with two outputs),
      leaves through a plain `discard`; the lookup in `common.wgsl` (selection by box, Castaño's 5 x 5 PCF in 9 taps,
      a blend band, a normal offset, a radial fade to the reach, which follows the impostor distance); `K` and
      `--cascade-tint`; the window's first options (`--sun-elevation`, `--shadow-reach`, `--impostor-distance`);
      `--no-shadows`; four timestamps (the shadow passes' time apart); the overlay keeps its height (the shadows' line
      shares the mipmaps' and, with `K`, shows each cascade's casters); 8 new GPU acceptance tests (42 in total).
      Measured on the owner's notebook (Apple M1 Pro), release, 1920 x 1080, medians of GPU (densest spot near and
      far, summit, overview, under a crown): without shadows 0.28 / 0.58 / 0.76 / 1.01 / 0.69 ms (milestone 11: 0.27
      / 0.56 / 0.74 / 0.99 / 0.65), with shadows 1.25 / 1.75 / 1.38 / 1.28 / 1.11 ms, the shadow passes 0.36 / 0.36 /
      0.34 / 0.29 / 0.32 ms of it; CPU 0.54 to 0.63 ms with shadows, 0.26 to 0.53 without; the casters up to 318 728
      triangles in 36 draws (the last cascade 196 096 of terrain and 58 256 of props at the densest spot); the
      overview's last cascade draws 116 736 triangles of terrain with no visible shadow (its nearest ground lies
      beyond the reach); shadow maps 48 MiB. The sun stays 58.6 degrees up and the shadows' darkness as it is
      (the owner's walk, D7 (a), D8)

### Phase 3: minimal MMO (ROSE style)

- [x] 13. **Networking** (`docs/milestones/13-networking.md`): `rol-protocol` version 2 (a preamble, `postcard`
      messages behind a length prefix, a reader of byte streams into messages, round trips, recorded bytes, seeded
      fuzzing); `rol-server`, the domain (`Space`, `Player`, `PlayerFactory`, denials, domain events, ids never
      reused, a determinism test), its modules in layers checked by `xtask`; `rol-infrastructure`, the server (the
      whole region's core heights at startup, a missing or bad cell fatal; the tick loop's pure scheduler over an
      injected clock; connections on `tokio` behind the outbox's seam; every limit of D8 and D18; metrics as a log
      line per 10 s; the console's `teleport`, `kick`, `list`, `metrics`); `rol-bot` and 14 end-to-end tests (two bots
      see each other walk bit for bit as `rol-sim` alone; refusals, disconnections, back-pressure, the cap, the
      catch-up, game master commands); the client online (`net`: `TcpLink` on two threads and `ScriptedLink`;
      `scene::mirror`; `app::online`; `--connect`, `--name`, `T`; the overlay's network line), offline as before
      (`OfflineCharacter`); `cargo xtask server` and `cargo xtask deny`; `cargo-deny` in the check; 1 new GPU
      acceptance test (43 in total). Measured: 20 bots cost the tick 0.16 ms on average and 2.7 ms at worst, each
      client receiving 5.4 KB/s (the whole state every tick: milestone 14's baseline); the region loads in under a
      second, 327 MB resident. The renderer is unchanged, and so are the stress scene's numbers on the owner's
      notebook (Apple M1 Pro), release, 1920 x 1080, GPU medians with shadows 1.25 / 1.75 / 1.37 / 1.28 / 1.10 ms
      (milestone 12: 1.25 / 1.75 / 1.38 / 1.28 / 1.11), without 0.28 / 0.58 / 0.76 / 1.02 / 0.69 ms, CPU 0.54 to
      0.63 ms with shadows (one 13.9 ms frame at the summit, its p95 0.92: a one-off stall of the machine).
      The stopping point of D14 (b) was reached after the client online (step 3); the owner kept step 4 (the game
      master's console, the stress run, the walk) in this milestone (2026-12-28). The owner's walk: two windows, `T`,
      20 bots and a stopped server all worked as the spec says.
      *Notes from milestone 7*: the server reads the same cell files (`rol_world::Cell::decode` with
      `with_splat: false`); a missing or bad cell is a fatal error on the server, never flat ground; a GM
      teleport waits for the destination's ring, as the client's startup does.
      *Notes from milestone 9*: the cell decoder takes `Sections` now (`Sections::GROUND` for the server: no splat
      map, no props); if the server ever cooks its own cells, the props' positions match the client's because the
      scatter uses only correctly rounded operations; `cargo-deny` comes with the server's dependencies (milestone
      9, D15 (b))
- [x] 14. **Authoritative movement** (`docs/milestones/14-authoritative-movement.md`): `rol-protocol` version 3
      (walks, `WalkTo` tagged with its tick and acknowledged, `Ping`/`Pong`, the rules' version in `Hello`,
      players appearing and disappearing, the conditioner); `rol-sim`'s walk and cursor, `check_goal`,
      `RULES_VERSION` (the golden walk's digest), `ServerClock` and `Prediction`; the domain's goal denials, one walk
      a player a tick and its spatial index (layer 2), `Area` moved to the value types; the infrastructure's jitter
      buffer, pings, area of interest per connection and bytes per client; bots that predict (ground loaded once, a
      clock of their own, `pump`, groups, a player's pace); the client's clock, predicted character, mirrors
      following walks, `--simulate-latency/-jitter/-loss`, `I` (the area of interest) and the overlay's second
      network line (round trip, ahead, behind, corrections); 16 new end-to-end tests (32 in all) and 1 new GPU
      acceptance test (44). Measured: the click moves the own capsule within two ticks whatever the latency (milestone
      13: a tick, the delay and the round trip); 20 bots cost each client about 0.1 KB/s (milestone 13: 5.4 KB/s); 100
      players in view clicking every 0.5 to 1 s, 4.4 KB/s of payload (about 9.9 KB/s with the headers), wandering
      0.9 KB/s; under 150 ms, 20 ms of jitter and 2% of loss, 3.1% of the others' walks late for their mirrors, p99
      262 ms beyond the delay, about 1 correction a minute a player, each a late command (D6's measure); the tick
      0.04 ms on average with 10 bots. The renderer changed only by a debug drawing, and so did the stress scene's
      numbers on the owner's notebook (Apple M1 Pro), release, 1920 x 1080, GPU medians with shadows 1.24 / 1.75 /
      1.37 / 1.27 / 1.10 ms (milestone 13: 1.25 / 1.75 / 1.37 / 1.28 / 1.10), without 0.28 / 0.58 / 0.76 / 1.01 /
      0.69 ms, CPU 0.54 to 0.63 ms with shadows.
      The stopping point of D11 was reached after prediction (step 2); the owner kept step 3 (the area of interest,
      the crowd's bandwidth, the bots' groups) in this milestone (2026-12-29).
      *Note from milestone 5*: the granularity of the area of interest is an open question (section 5)
      *Notes from milestone 6*: the client steps `rol-sim` at the server's 20 ticks per second and draws one tick
      behind by interpolation; prediction replays the unacknowledged commands (already tagged with their tick)
      from the server's state with the same functions. The command sent is the `move_goal` (movement as intent);
      the server checks the goal is on the ground and walkable with the same rule. Dropping time beyond the cap of
      5 ticks per frame becomes resynchronizing with the server's tick; decide whether the authoritative state is
      quantized every tick; measure the click-to-movement latency (release, plus up to one tick, plus one tick of
      interpolation: up to about 200 ms). Bandwidth: an open question (section 5).
      *Note from milestone 7*: the client's prediction needs the cells under its character loaded; a cell missing
      on the client is "no ground" for `rol-sim` while the server has it, so the client must never predict into a
      cell it has not loaded.
      *Note from milestone 8 (expert review)*: level 0's morph starts at 80 m and the area of interest reaches about
      150 m: remote monsters and players stand on the 1 m query while the ground is drawn morphing, a few
      centimeters off (about a pixel there); raise R0 or adjust the drawn position with the morph's CPU twin
      (`render::terrain::patch_vertex`) if it shows
      *Notes from milestone 13*: the rules' version in the handshake and what the ~10 KB/s counts are open
      questions (section 5); D1's unreliable channel, if head-of-line blocking shows under 2% loss and 150 ms: TCP+UDP
      or `renet` with `renet_netcode` (it passes the lint and polls without `tokio`, which would then shrink to the
      listener, cheaply since it is confined to the adapter); the outbox's two ways to send and D7's tolerance of
      unknown ids are ready for it; `WalkTo` gains the client's tick for prediction; D7's replication is replaced
      (snapshots or walk events, quantization, deltas, the area of interest); the client's clock follows the
      server's tick numbers (with D5's dropped ticks: numbers stay contiguous); the server checks a goal's
      walkability before accepting it (today any finite goal in the region is accepted); the own character stops
      being a plain mirror (prediction on top of `scene::mirror`); the measured baseline is 5.4 KB/s to each client
      with 20 players. The domain has no `Command` type yet: the infrastructure's inbox queues what clients ask and
      the tick loop calls the `Space`'s operations in arrival order (milestone 13's review); with ticks on `WalkTo`
      and replays, a domain command (the glossary's, what a replay runs again) may take the inbox's place
- [x] 15. **Combat against a monster** ([spec](milestones/15-combat-against-monster.md)).
      Click to select a monster, player or coin drop. Click the same monster again to approach and auto-attack,
      or the same drop to approach and pick it up. The server owns range, strike intervals, damage, death and
      respawn. Two monster kinds, one retaliating and one aggressive, wander, chase and return home at their leash.
      Coins go to the highest damage contributor within pickup range and expire after 60 s. The console supports
      `spawn <kind> <x> <z>` and `heal <name>`.
      *Pathfinding (D7, D19)*: monster chases use the 1 m terrain squares and check both triangles' slopes.
      The search uses eight neighbors, an octile estimate, a box around the endpoints with 24 m of margin,
      and at most 4096 expansions. A straight leg checks every square it touches, including shared edges
      and vertices. The server sends each leg as a walk. Ordinary clicks still walk straight and props
      remain outside the collision rules. A synthetic cliff test exercises the actual server chase.
      *Presentation and networking (D6, D8–D12, D18, D20)*: RON 0.12.3 tables under `assets/tables`, and
      English and Brazilian Portuguese Fluent-subset messages under `assets/text`. Protocol 4 compares a
      separate tables hash and sends actors and drops through the area of interest. Fight events carry ticks
      and follow their subject's drawn time. The own character follows the server's delayed walk during an
      approach. There is no lag compensation in melee. The HUD uses the current glyph renderer and draws the
      selection ring in the terrain shader. Click and drag retain their existing meanings.
      *Measurements*: 100 bots in view with 100 monsters over 20 s stayed below **4.3 KB/s per client**,
      beside milestone 14's 4.4 KB/s with frequent walk clicks. At 150 ms RTT, 20 ms jitter and 2% loss the
      conditioned test measured 0 of 18 combat events late and about 384 ms to the drawn approach. The direct
      and conditioned tests produced the same strikes, death and pickup with matching command ticks. The
      one-fight server fixture averaged about 0.01 ms per tick (milestone 14: 0.04 ms with ten predicting bots).
      On Apple M4, the release stress run kept the five original views and added one scripted combat view
      with the HUD. Combat CPU medians stayed below 1 ms. Metal produced reversed or invalid frame timestamps
      on most frames, so the report counts valid samples and its frame GPU percentiles are exploratory.
      This run uses a different adapter from the M1 Pro baseline.

### Phase 4: looking like a game

- [x] 16. **Character** with GPU skinning, animation events and an equipment socket.
      See [the spec](milestones/16-character.md) and the [asset guide](../assets/README.md).
      *Asset pipeline (D1, D4)*: original Blender rigs with one skin per GLB, a player and a monster with
      two variants, and one rigid staff. Versioned annotations resolve clip roles, markers, gait distance,
      the camera reference and the hand socket. The cooker preserves the rig hierarchy, mesh bind transform
      and glTF palette order, accepts linear and stepped keys with positive uniform scale, and plans texture
      coverage for actor and attachment materials. Changing an annotation alone recooks its character.
      A future compatible asset uses the same import, playback and render contracts.
      *Presentation and rendering (D2, D3, D5–D7)*: the player's rest head anchors the chase camera.
      The own body and held item are hidden in the main pass below 1.0 m and reappear above 1.1 m, while
      remaining eligible to cast shadows. The client keeps poses by actor identity and samples an in-place
      gait from drawn travel. The renderer uses one uploaded palette per actor for vertex skinning in the
      main and shadow passes. Posed bounds cover the mesh and the held asset, which follows the joint before
      inverse bind. Protocol 5 carries appearance facing and stationary melee turns. The attack pose reaches
      its authored marker when the strike is shown, immediately for a late strike. Existing rules still own
      health, loot, death and respawn. Scene state and frame extraction use the existing layer boundaries.
      *Measurements*: Apple M4 (Metal), release, 1920 x 1080, 120 warm-up and 300 measured frames
      per series. Both views submitted 200 visible characters and 610,400 skinned main-pass triangles.
      The near view submitted 137 / 200 / 200 character casters by cascade and the far view 0 / 200 / 200.
      Animation had a median of 0.11 ms at both zooms with shadows, with 172,800 bytes of pose uploads per
      frame, a 262,144-byte palette buffer and 625,920 bytes of shared skin weights. Whole-frame CPU
      medians with shadows were 0.81 / 0.74 ms near / far and 0.43 / 0.44 ms without shadows. The GPU
      shadow passes had medians of 1.70 / 1.44 ms (300 valid timestamps each). Median whole-frame GPU
      estimates were 4.15 / 3.99 ms with shadows (42 / 34 valid samples) and 1.95 / 1.93 ms without them
      (13 / 14 valid samples). The repeated shadow triangles are measurable. Keep vertex skinning and
      revisit animation cadence, mesh LOD, atlases or compute only when the crowd budget needs them.
      Reviewing the current machine's stress results and the conditioned two-window art and timing are owner checks.
- [ ] 17. **Effects**: GPU particles with a budget, HDR, tonemapping and bloom, AoE decals.
      See [the spec](milestones/17-effects.md) and the [effect catalog guide](../assets/README.md#effects).
      *Impact and particles (D1–D4)*. The versioned catalog defines an original timed melee burst and
      an area preview. When a resolved strike is displayed, `app::online` emits one contact with attacker,
      defender and tick. The scene synchronizes the marker and resolves the visible defender or the visible
      attacker's posed hand. The renderer expands analytic sparks from emitter records in one additive,
      depth-tested draw. The initial limits are 64 visible emitters, 4,096 particles and 96 pixels per
      sprite, with stable priority and age across quality changes. At the fixture sample, both zooms
      see 50 effects and select 64 of 100 emitters, drawing 704 of 1,100 particles from 32 effects.
      *Output and terrain (D5–D8)*. The 4x scene renders into transient `Rgba16Float`, resolves to a
      filterable image and adds soft-threshold bloom from half- and quarter-resolution textures before
      neutral fixed-exposure tone mapping. The sRGB composition pass draws the UI and glyphs after the
      curve. Preview settings start with exposure 1.0, bloom strength 0.15 and highlight threshold 1.25.
      The terrain shader draws an outlined decal with a light fill on the morphed terrain under the
      existing selection ring. Captures use the current lighting values and focused GPU probes.
      *Measurements*. Release at 1920 x 1080 on Apple M4 Metal, 120 warm-up and 300 measured frames.
      With effects and bloom enabled, the near and far crowd scene medians were 3.08 and 3.12 ms, and the
      bloom pass envelope was 1.69 and 2.03 ms, with 300 valid samples for each. The paired scene median
      change with particles alone was -0.01 and +0.04 ms. Whole-frame estimates had 1 and 3 valid samples
      with particles and bloom, too few for a frame-budget conclusion. The previous 200-character crowd
      views gave 4.99 and 4.72 ms now (4 and 1 valid samples), beside milestone 16's 4.15 and 3.99 ms
      (42 and 34). The HDR scene is 79.1 MiB logical including transient samples. Bloom uses 4.9 MiB
      and emitter records use 4 KiB. Review of the current machine's stress results and the visual review are owner checks.
      *Follow-ups*. Revisit whole-image baselines once the look is approved. Wider particle simulation,
      local lighting, arbitrary decal receivers and atmosphere need a visual or measured reason.
      *Note from milestone 16*: animation's named impact marker can drive an authored hit effect on the
      existing presentation clock. Review shadow strength, bent foliage normals and leaf translucency
      with the new lighting and keep whole-image goldens until the look settles.
      *Note from milestone 15*: reuse the selection circle technique for ground AoE, add hit effects, and
      consider projected decals with a depth prepass.
      *Note from milestone 14*: effects as compact reliable events (PLAN 3), counted against the ~10 KB/s budget
      (the payload per client, which the server's metrics line reports)
      *Note from milestone 8*: a physically based sky and aerial perspective (milestone 8, D9 (c), D10 (c)) need HDR
      and tonemapping; the sky's and fog's colors, and the ambient light, may then come from one atmosphere model
      *Note from milestone 10*: impostors baked with lighting or with normals behave differently under HDR, day and
      night; baked normals (milestone 11) keep them right
      *Notes from milestone 12*: under HDR and tonemapping the shadowed and sunlit levels are retuned; point and spot
      lights' shadows (if any) are effects' own; alpha-blended effects do not cast; golden images (D6 (b)) once the
      look settles after this milestone
- [ ] 18. **Skills and items** ([spec](milestones/18-skills-and-items.md)).
      *Casting (D1–D2)*. Ground Burst aims at a fixed ground point within 8 m. It resolves after
      12 ticks, for 12 damage per eligible monster within 2.5 m, including the edge. The server filters
      living, vulnerable monsters before taking up to eight in distance and ID order. Ground and reach
      are checked at start and resolution. Starting stops movement and clears the approach in progress.
      Commands, movement and melee run before due casts. A legal walk, explicit cancellation, death,
      teleport or departure interrupts the cast. A valid completion, even on empty ground, starts the
      50-tick cooldown. The cooldown end tick survives respawn.
      *Protocol 6 (D3)*. The bounded queue orders explicit actions and the surviving coalesced walk
      by input order. Cumulative walk acknowledgements still drive prediction. Request IDs correlate
      private results, including admission denials. Execution IDs join public cast phases for the caster
      and nearby observers, with active wind-up on entry. The client skips elapsed wind-up, shows a
      still-relevant late completion once and presents individual damage through the combat audience.
      *Items (D4–D6)*. The retaliating monster drops a guaranteed waystaff and rolls coins separately.
      Pickup follows the contributor reservation, 60 s expiry and 2 m reach. Eight non-stacking slots
      and a separate main hand are owned by the player. An equipped item swaps into the vacated bag
      slot on replacement, and unequipping requires a free slot. The staff has no stat bonus. An
      instance keeps its monotonic, space-lifetime ID across ground, bag and hand. Possessions are
      discarded on departure. The server logs changes under that ID, sends revisioned snapshots to
      the owner and sends the equipped visual ID to nearby observers, including on entry.
      *Data and presentation (D7–D8, D10–D11)*. The versioned RON skill and item tables contribute to
      the gameplay hash. The separate client catalog resolves visual references. The bilingual glyph
      HUD uses `1` and ground click to cast, `Esc` to cancel and `B` for the bag and hand panel, which
      captures gestures until release. Cast, waystaff attack and empty-hand attack bind independently
      to the compatible `Attack` clip and `impact` marker. Basic attacks fall back to the attack role and
      unbound casts keep the normal pose and timed world cue. The single terrain decal prioritizes
      the local accepted cast, then aim, then developer preview. The selection ring remains visible,
      and remote cues share the world-space effect budget. No dependencies added.
      *Measurements (D9)*. At 1920 x 1080 in release on Apple M4 Metal, both zooms posed and drew
      200 actors. At the crowd sample both requested 50 in-view casts and drew 32 effects (64 of
      100 emitters and 1,024 of 1,600 particles). With particles and bloom, near/far CPU medians
      were 0.99/0.92 ms, with 0.11 ms for clips and poses at both zooms. Scene and bloom medians
      were 3.05/3.06 ms and 1.66/1.99 ms (300 valid samples per pass and zoom), beside milestone
      17's 3.08/3.12 ms and 1.69/2.03 ms. The scene used 79.1 MiB logical HDR memory, 4.9 MiB
      of bloom textures and 4 KiB of emitter records. The full frame returned four valid GPU
      samples near and zero far, which limits whole-frame comparisons for that report.
      The separate 20 s real-socket trace with 100 players and 100 monsters produced matching
      authoritative results at matching applied ticks, directly and with 150 ms round trip,
      20 ms jitter and 2% loss. Peak client averages were 3,906 and 3,907 B/s, including length
      prefixes, below the approximately 10 KB/s target. Single-tick peaks were 10,746 and 10,755 B.
      The conditioned run had 69,875 late cues across all clients and zero expired cues. Milestone
      14's 4.4 KB/s click trace gives context for the budget and uses a different workload.
      *Owner checks*. Review the current machine's release report at both zooms. Review cast timing,
      late cues, held-item placement and the bag and cooldown HUD in two windows.
      *Follow-ups*. Revisit a window toolkit, a scalable font and remote nameplates when the interface
      needs them. Consider predicting an approach and lag compensation when their combat rules exist.
      Speed buffs may require testing slope along each walk step to avoid crossing a steep corner.
- [ ] 19. **Attributes and combat formulas** ([spec](milestones/19-attributes-combat-formulas.md)).
      *Profiles and resolution (D1–D6, D10 and D13)*. The six authored player primaries provide
      attack power, physical defence, hit, dodge, critical chance and movement speed for the two
      opening profiles. Strength is the default, and `--test-profile <name=profile>` switches a
      named player on a loopback server. The two monster kinds author their effective values
      directly. Version 2 of the player and monster tables contributes to the existing handshake
      hash. Each eligible physical melee attempt spends the interval and resolves one contact roll.
      On contact, signed variance and defence determine damage before the critical multiplier and
      the defender's remaining-health cap. A miss leaves retaliation and loot contribution alone.
      Ground Burst keeps its milestone 18 rules. No dependencies added.
      *Cadence, reach and movement (D7–D9)*. The server rounds the authored period and speed index
      up to whole ticks, preserving the scheduled deadline through movement and retargeting.
      The 2 m edge reach and the two body radii give a 2.6 m center threshold shared by approach,
      facing and strike. Primary and weapon contributions to cadence and reach move to milestone 20.
      The authoritative player speeds are 4.8 and 5.2 m/s. Client and bot prediction consume the
      server's walk speed, and the shared rule checks every crossed terrain triangle against the
      slope limit, including narrow corners. The golden walk pins the changed rules version.
      *Presentation (D14)*. Protocol 7 carries a ticked result (miss, hit or critical), actual
      damage and remaining health on contact, and maximum health on appearance. The standing
      prediction adopts speed changes even when its position agrees. The presentation clock releases
      missed swings into recovery and the bilingual HUD displays feedback at the visible
      defender, with an attacker fallback.
      *Network measurement*. The 20 s real-socket trace with 100 players and 100 monsters produced
      the same 1,295 attempts in both runs (177 misses, 1,074 normal hits and 44 criticals).
      The maximum average length-prefixed traffic per client was 1,582 B/s directly and 1,583 B/s
      at 150 ms round trip, 20 ms jitter and 2% loss, under the 10 KB/s target. This trace uses
      basic attacks. Repeating milestone 18's cast and item workload on protocol 7 gave
      3,938 and 3,939 B/s, versus its 3,906 and 3,907 B/s baseline.
      *Render measurement*. Release at 1920 x 1080 on Apple M4 Metal, 120 warm-up and 300 measured
      frames. With HDR, particles and bloom, the near and far views kept 200 visible characters
      and 50 requested effects. CPU medians were 1.15 and 0.98 ms, compared with milestone 18's
      0.99 and 0.92 ms. Scene medians were 3.05 and 3.06 ms and bloom medians 1.67 and 1.98 ms,
      with 300 valid samples each. Milestone 18 measured 3.05 and 3.06 ms for the scene and
      1.66 and 1.99 ms for bloom. Whole-frame GPU timings had seven valid samples near and two far.
      *Owner checks*. Compare both profiles in the two-window encounter, including outcome cue
      readability, casting and equipping the dropped waystaff. Compare the two crowd zooms against
      the 16.6 ms frame target using the current machine's release report.
- [x] 20. **Equipment stats and weapon types** ([spec](milestones/20-equipment-stats-and-weapon-types.md)).
      *Data and composition (D1–D5, D8–D9)*. The bag has eight slots beside MainHand. The
      retaliating monster guarantees the waystaff and the aggressive monster guarantees the
      original light blade. Both families use physical melee and share the existing eligibility
      rules. The server adds base attack, half of the family primary rounded down, and a flat
      attack bonus to compose the effective attack. The empty hand and waystaff use Strength,
      and the blade uses Dexterity. The encounter rows yield 20, 24 and 16 ticks per attempt,
      and edge reaches of 2.0, 2.4 and 1.6 m. Version 3 of `player.ron` and version 2 of
      `items.ron` carry the authored values into the gameplay hash. Startup validates every
      supported profile and weapon combination. No dependencies added.
      *Swaps (D6, D8)*. Inventory and effective hand stats change together. A successful swap
      preserves vitality, target and the absolute tick of the next strike. A reach change
      discards the cached melee approach, and an eligible attempt schedules the following
      one at the current interval. Both body radii are added to edge reach.
      *Presentation (D7, D10–D11)*. Protocol 8 sends the resolved strike's visual id and
      rounded interval, and sends attack, interval and reach in each private inventory
      snapshot. The client scales the selected clip to that interval and uses the saved
      binding even after equipment changes. The current equipment still supplies the mesh.
      The bilingual bag panel shows the values from its current revision.
      *Network measurement*. Over 20 s with 100 players and 100 monsters, the basic melee
      trace matched milestone 19's 1,295 outcomes and measured maxima of 1,712 B/s direct
      and 1,713 B/s conditioned, up from 1,582 and 1,583 B/s with protocol 7. The separate
      cast and equipment trace starts with 100 monsters, uses both monster kinds and adds two
      targets for the equipped weapons. It recorded three matching equipped attempts and a
      maximum of 3,940 length-prefixed B/s per client in both runs. Both traces use 150 ms
      round trip, 20 ms jitter and 2% loss in the conditioned run.
      *Render measurement*. Release at 1920 x 1080 on Apple M4 Metal, 120 warm-up and 300
      measured frames. With HDR, particles and bloom, both zooms had 200 visible characters
      and 50 requested effects. Near and far CPU medians were 1.27 and 1.03 ms, versus 1.15
      and 0.98 ms at milestone 19. Scene medians were 3.03 and 3.02 ms, compared with 3.05 and
      3.06 ms. Bloom medians were 1.66 and 1.98 ms, compared with 1.67 and 1.98 ms. Each scene
      and bloom series had 300 valid samples. Whole-frame GPU medians were 5.29 and 4.98 ms
      from four and three valid samples. The separate blade and inventory view measured
      0.58 ms median CPU with shadows, with two valid whole-frame GPU samples.
      *Owner acceptance*. The owner accepted the two-client TCP playthrough with offscreen
      captures. Both profiles acquired the dropped weapons, compared them with the empty hand
      and equipped a different weapon during pursuit. The conditioned observer saw Ground
      Burst and the new attachment during the prior weapon's motion. The final render test
      verifies that the bag covers floating combat feedback where they overlap.
- [x] 21. **Progression** ([spec](milestones/21-progression.md)).
      *Data and progression (D1–D5, D8)*. Level 1 Visitor starts with zero XP and both point balances
      empty. The two local test origins are independent of class. Levels 2 through 5 consume 30,
      45, 60 and 90 XP in sequence. Each grants two attribute points and one skill point. The cap
      discards leftover and future XP. A point buys one Strength, Dexterity, Concentration or Sense.
      A retaliating monster awards 15 XP and an aggressive monster 30 XP. Distribute the reward in
      proportion to eligible applied damage and round each share down. Eligibility is living and present at the lethal
      event. Melee and Ground Burst use the same contribution ledger, including its resets. Loot
      keeps its existing reservation. Death retains progression. The starting class can choose
      Soldier, Muse, Hawker or Dealer at level 2 and follow the chosen line at level 4.
      *Profile (D6–D7)*. Each level gained adds three maximum health. Only the current class
      contributes its bonus. The Soldier line adds eight or sixteen maximum health and the Hawker line
      adds four or eight maximum health plus one or two hit. A living player keeps the same health
      deficit when the maximum increases. Recomposition keeps the scheduled strike and issues a new
      walk when the speed changes. Equipment can require level, class or class line, and permanent
      primaries. The starter weapons stay usable at entry. An ineligible hand blocks a promotion
      atomically. The new table and updated monster and item rows feed the gameplay hash. No
      dependencies added.
      *Presentation (D9)*. Protocol 9 carries a private progression view alongside the bag and
      hand in one revision. `P` opens the localized character panel. The owner sees level and promotion
      cues. Observers receive health and walk changes through the existing area of interest.
      *Network measurement*. The 20-second cast and equipment trace with 100 clients and 100 opening
      monsters includes XP, promotions and purchases. Maximum average length-prefixed traffic per
      client was 4,005 B/s in each run (direct and 150 ms round trip with 20 ms jitter and 2% loss).
      The previous cast and equipment trace measured 3,940 B/s. The melee-only trace measured
      1,714 B/s direct and 1,715 B/s conditioned.
      *Render measurement*. Apple M4 Metal, release at 1920 x 1080 with 120 warm-up and 300 measured
      frames. Both crowd zooms retained 200 visible characters and 50 requested effects. Near and
      far CPU medians were 0.97 ms with HDR, particles and bloom, compared with 1.27 and
      1.03 ms at milestone 20. Scene medians were 3.06 and 3.08 ms, compared with 3.03 and 3.02 ms.
      Bloom medians were 1.67 and 2.00 ms, compared with 1.66 and 1.98 ms. Scene and bloom each
      had 300 valid samples. Whole-frame GPU medians were 6.25 and 6.01 ms from three and eight valid
      samples. The combat view with the progression panel had a 0.47 ms CPU median and a 1.92 ms
      whole-frame GPU median from two valid samples.
      *Requested playthrough*. Two production TCP sessions ran offscreen, with Mobility on the
      conditioned link. Each origin reached its second tier after five kills. Strength used the
      waystaff and became a Knight with 125 maximum health. Mobility used the light blade and became
      a Scout with 117. Both cameras confirmed the changes in hand and public vitality. This review
      used staged fights and healing between fights. The reusable procedure lives in
      [Live two-client review](CONVENTIONS.md#live-two-client-review).
- [x] 22. **Passive skills** ([spec](milestones/22-passive-skills.md)).
      *Data and learning (D1–D4, D6).* The versioned `passives.ron` table supplies one shared
      passive and one for each of the Soldier, Muse, Hawker and Dealer lines. The current
      roster is Trail Rhythm, Firm Grip, Focused Strike, Keen Edge and Quick Step. The
      server checks level, points, exact next rank and class line in the command phase.
      Rank 1 costs one point from level 2. Rank 2 costs two points from level 3 and first
      fits the encounter's budget at level 4. Death and a cast block a purchase. A matching
      main hand activates weapon-dependent effects. Ranks and points survive death and
      promotion. The new table contributes to the gameplay hash. No dependencies added.
      *Composition (D5).* Fixed attack and speed benefits add to the milestone 21 profile.
      The server sums permanent-primary-scaled attack contributions before rounding down
      once. It validates weapon inputs, base hand values and reachable passive-adjusted
      builds. The encounter reaches 28 waystaff attack, 23 light-blade attack and 7.6 m/s.
      Rank and hand changes preserve the scheduled strike. A speed change publishes its
      first walk step. Ground Burst retains its own cast, damage and cooldown.
      *Presentation (D7).* Protocol 10 puts rank, activation and purchase eligibility in
      the same private revision as the hand and progression. `U` opens the localized skill
      book. The client captures its mouse gestures and displays correlated purchase results.
      *Network measurement.* Over 20 seconds with 100 clients and 100 opening monsters,
      the cast and equipment trace with passive purchases peaked at 4,079 length-prefixed
      B/s per client in both runs. The conditioned run used 150 ms round trip, 20 ms jitter
      and 2% loss. Both runs produced matching authoritative results and three equipped
      attempts. The milestone 21 trace peaked at 4,005 B/s.
      *Two-client playthrough.* Codex ran the production TCP sessions offscreen on Apple M4
      Metal, with Mobility on the conditioned link. In both origins, a player bought rank 1
      empty-handed at level 2, activated it by equipping the earned weapon and bought rank 2
      at level 4. Rank 2 raised the Strength waystaff from 23 to 25 attack and the Mobility
      light blade from 18 to 19. Captures showed rank and activation alongside the effective
      attack in the character panel and bag. Game master commands staged and healed the fights.
      *Render measurement.* Apple M4 Metal, release at 1920 x 1080 with 120 warm-up and
      300 measured frames. Both crowd zooms drew 200 characters with the book open and
      requested 50 effects. With HDR, particles and bloom, near and far CPU medians were
      1.63 and 1.45 ms, beside 0.97 ms at both zooms in the prior replay. The book adds UI
      work to this comparison. Scene medians were 3.12 and 3.16 ms, beside 3.06 and 3.08 ms.
      Bloom medians were 1.74 and 2.08 ms, beside 1.67 and 2.00 ms. Each scene and bloom
      series had 300 valid samples. Whole-frame GPU medians were 4.87 and 4.96 ms from four
      and one valid samples. The combat view with the book had a 0.58 ms CPU median and
      2.28 ms GPU median from two valid whole-frame samples. The small whole-frame sample
      counts limit comparison of that measurement across milestones.
      *Owner acceptance.* The owner accepted Codex's two-client playthrough for purchase,
      rank-up and weapon activation, and the current machine's stress report, on 2026-12-31.
- [x] 23. **Active skills, buffs, debuffs and statuses**: the timed state system, the skill target filters, buffs,
      debuffs and heals.
      [Spec and owner decisions D1–D11](milestones/23-active-skills-and-statuses.md).
      Both origins start with Ground Burst, Field Mend, Wind Step and Binding Thorn. Skill
      points still buy passive ranks. The server validates the ground, self or actor target
      at start and resolution. Valid completion pays mana and starts the individual and shared
      cooldowns. The shared cooldown lasts five ticks (250 ms). Individual cooldowns survive
      respawn. Both origins have 24 mana and recover up to 2 per second after any casts due on
      the same tick. Walking, explicit cancellation, death, teleport and departure interrupt
      casts. Rejected requests preserve the existing cast.
      Field Mend restores up to 16 health. Wind Step grants 10% movement speed for three seconds.
      Binding Thorn applies a resisted magical hit, 20% slow for three seconds and lethal poison
      for 3.5 seconds. One instance of each effect is tracked per actor. Reapplication refreshes
      expiry and source and preserves the next poison pulse. The server composes timed speed
      after permanent and eligible hand bonuses. Effective speed publishes from the first
      affected step. Healing, pulses and effects travel on protocol 11, including effects already
      active when an actor enters the area of interest. Mana and the correlated cast result stay
      private. Keys `1`–`4` select the four skills and `Esc` cancels. No new dependencies.
      *Network verification.* The fixed 20-second, 100-client trace matched authoritative results
      on direct and conditioned TCP (150 ms RTT, 20 ms jitter and 2% packet loss). Each trace
      included 100 heals, three poison pulses and 204 effect changes. The largest per-client
      average length-prefixed payload was 5,388 B/s in each run, against the 10,000 B/s target.
      *Local verification.* The full check and all 60 GPU acceptance tests passed. Codex ran
      two production clients offscreen against the same TCP server, one direct in Brazilian
      Portuguese and one conditioned in English. Both showed a heal after monster damage,
      the 5.28 m/s walk after Wind Step and the slow and poison from Binding Thorn. The replay
      included cancellation and confirmed effect expiry. Codex inspected captures from both
      clients and from both stress zooms. The offline RustSec check used the local database.
      *Stress* (`7ffaa5e`, Apple M4, Metal, macOS aarch64). Release at 1920 × 1080 with 4× MSAA,
      120 warm-up frames and 300 measured frames per view. Each crowd zoom drew 200 actors.
      The sample requested 50 effects and drew 32 under the 64-emitter budget. With HDR, particles
      and bloom, near and far CPU medians were 0.99 and 0.93 ms. GPU scene medians were 3.06 and
      3.04 ms, beside 3.12 and 3.16 ms at milestone 22. Bloom medians were 1.67 and 1.98 ms,
      beside 1.74 and 2.08 ms. Each scene and bloom series had 300 valid samples. The GPU
      whole-frame median was 4.89 ms from 13 valid near samples. The far run had none. The
      scripted combat view with shadows measured 0.63 ms CPU and 1.88 ms GPU from two valid
      whole-frame GPU samples.
      *Owner acceptance.* On 2026-12-31, the owner accepted Codex's two-client playthrough,
      the near and far captures and the current machine's stress results.
      *Depends on*: 22.
- [x] 24. **Ranged combat and projectiles**: bows, crossbows and launchers, and a projectile that carries the strike
      to the target.
      *Implemented*. Three original main-hand weapons drop from their own encounter monsters.
      Bow and crossbow scale from Dexterity, and the launcher combines Strength and Concentration.
      They share the existing physical hit, critical and defence calculation, with Focused
      Strike contributing to eligible hands. The space assigns each projectile an identity,
      snapshots its attack and visual at release and schedules damage at arrival. It
      raycasts over the terrain at release and arrival. Protocol 12 carries launch and terminal
      results. The client presents them on its combat clock. No dependencies changed.
      See the [approved spec](milestones/24-ranged-combat-and-projectiles.md).
      *Network*. A 20-second TCP trace with 100 clients produced the same 1,539 launches and
      1,539 terminal results on the direct and conditioned paths (150 ms RTT, 20 ms jitter and 2%
      loss). The highest average length-prefixed payload was 9,787 B/s per client in each run,
      below the 10,000 B/s target.
      *Current-machine stress*. MacBook Pro (Mac16,1), macOS 26.7.4 (25G429), Apple M4 GPU
      using Metal. Release at 1920 x 1080 with 4x MSAA, 120 warm-up and 300 measured frames per
      view. Both zooms showed 200 characters, 50 requested spell effects and 32 drawn. The added
      projectile run requested and drew 50 shots in each view. Near and far scenes measured
      3.06 ms each with all shots versus 3.04 and 3.05 ms without them, with 300 valid GPU scene
      samples in each run. The GPU whole-frame medians with shots were 4.98 ms near (1 valid
      sample) and 4.63 ms far (2). Both paired views without shots had zero valid whole-frame
      samples. Those counts do not support a whole-frame comparison. CPU medians were 0.92 and
      0.97 ms with shots, and 0.98 and 0.92 ms without them.
      *Owner acceptance*. On 2026-12-31, the owner accepted the direct and conditioned offscreen captures,
      including the three weapons' flight and impact, the private terrain denial and a shot from a clear
      position, and the launcher shot that arrived after the bow swap. The owner also accepted the
      near and far captures and the current-machine stress report. Codex ran and inspected the captures.
      *Depends on*: 20 and 23.
      *Follow-up*. Decide ammunition in milestone 25. Future encounter scopes can address ranged
      monster AI and obstacle-aware positioning, additional physical and magical deliveries,
      approach prediction and lag compensation.
- [x] 25. **Consumables, stacking and inventory breadth**: consumable and material types, stacks and the inventory
      limit.
      [Spec and owner decisions](milestones/25-consumables-stacking-and-inventory-breadth.md).
      *Implementation*. The 16-slot shared bag keeps equipment identities and bounded
      stacks. Pickups, loading and unloading apply in full, and confirmed bag discard
      checks the displayed entry. The versioned supply table authors immediate recovery,
      periodic health or mana recovery and temporary haste. An item may have an individual
      or shared cooldown or no deadline. The two ranged ammunition slots persist across
      weapon changes. Every accepted release spends one unit and captures the direct
      and attribute-scaled quality contribution with the attack. Protocol 13 sends the
      owner's inventory and a small revisioned update on each shot. No dependencies added.
      *Network verification*. A 20-second TCP trace with 100 clients carrying full bags
      and ammunition produced 1,539 matching launches and terminal results on both the
      direct and conditioned links (150 ms RTT, 20 ms jitter, 2% loss). The highest average
      length-prefixed payload was 9,843 B/s per client in each run, below 10,000 B/s.
      Each bot's remaining ammunition matched its releases and its final private inventory
      was identical across links.
      *Local verification*. The two production-server playthroughs on Apple M4 Metal used a
      direct client and a conditioned client. They verified four separate drops, immediate
      and periodic recovery, shared medicine cooldown, both loaded slots across weapon
      changes, private empty-slot feedback and resumed fire. The playthrough emptied the
      arrow slot by unloading it. A domain test verifies spending the last round.
      The full check, 62 GPU acceptance tests and the cached RustSec advisories passed.
      *Current-machine stress*. MacBook Pro (Mac16,1), macOS 26.7.4 (25G429), Apple M4 GPU
      using Metal. Release at 1920 x 1080 with 4x MSAA, 120 warm-up and 300 measured
      frames per view. Both zooms showed 200 characters, 50 requested effects with 32
      drawn, and all 50 projectiles. With the bag closed and open, near GPU scene medians
      were 3.07 and 3.07 ms and far were 3.05 and 3.06 ms, with 300 valid samples per view.
      CPU medians were 1.05 and 0.93 ms near and 0.99 and 0.87 ms far in the same order.
      GPU whole-frame and composition had one to three valid samples per view, too few
      to compare the overlay's GPU cost reliably.
      *Owner acceptance*. On 2026-12-31 the owner accepted the direct and conditioned
      offscreen captures and the current-machine stress report with the bag open and
      closed. Codex ran and inspected both playthroughs and the stress captures.
      *Follow-up*. Extend the full original consumable catalog by behavior family as
      its supporting rules become available. Further medicine and food definitions
      use the existing behaviors. Travel items depend on milestone 29, while items
      that teach or execute skills and other specialized items need their own rules.
      Add the bullet category with firearms and revisit ammo-specific projectile looks.
      *Note from milestone 24*. Decide the ammunition categories, renewable sources, stacks,
      equipment-slot transfers and shot spending rules together with the inventory changes.
      *Note from milestone 23*. Reuse the resource and timed effect rules for item outcomes.
      Decide consumable targeting, recovery, cooldown lengths and shared groups, and use during
      casts. Keep the item-use cooldown independent of active skills, its effect expiry and
      any pulse cadence.
      *Starting point*. The bag has eight non-stacking slots beside the main hand, item instances live as long as the
      space, and the HUD has the bag panel (`B`). The two encounter monsters drop coins and
      a guaranteed weapon, and the owner's panel shows the current hand's stats (milestone 20).
      *Reference*. Consumable and material items next to weapons and armor; consumables with their own cooldown
      and buffs that share an expiry (potions, food); ammunition and materials kept as stacks with a quantity.
      *Open for the spec* (DESIGN 7: inventory limits and rarities are open): the bag's size and growth; which items
      stack and how many; how an item is used (click or shortcut) and its cooldown, shared or per item; rarities;
      whether a consumable can be used while casting; the interface (a window toolkit and a scalable font,
      noted in milestones 15 and 18).
      *Depends on*: 23 for buffs from consumables.
- [ ] 26. **Equipment degree: durability, refining and gems**: the persistent state of an equipped item promised by
      DESIGN 7.
      [Spec and owner decisions](milestones/26-equipment-degree.md).
      *Implementation*. Versioned item, drop and supply tables author weapon condition, wear
      chance, grade transitions and bonuses, socket availability, gem compatibility and repair
      rates. The server keeps equipment identity and upgrades through inventory moves, charges a
      refine attempt atomically and applies any authored downgrade on failure. The last attack
      uses its captured stats. The broken weapon stays held and suppresses its weapon bonuses
      and basic attacks. Protocol 14 sends private wear and ammo as one revision, and sends the
      updated balance with the item for paid actions. The localized bag handles inspection,
      confirmation and feedback. No dependencies added.
      *Network verification*. The same 100-client, 20 s ranged workload produced 1,539 releases
      and 1,539 results on both links, at 9,846 length-prefixed B/s peak average per client
      (milestone 25: 9,843 B/s). The busiest client received 252 bytes of combined ammunition
      and wear updates over 20 s on each link. The measurement fixture wears the weapon on every
      shot and preserves the milestone 25 combat workload.
      *Playthrough*. Codex ran the production server and two offscreen clients on Apple M4
      (Metal). The Portuguese client used a direct TCP link. The English client used 150 ms RTT,
      20 ms jitter and 2% loss. The captures show the refine terms, socket confirmation, broken
      hand, attack refusal and repair of the same item for four coins. The TCP fixture forces
      a downgrade on both links. The compact English capture uses that failure outcome to show
      the changed grade and attack. See the [spec](milestones/26-equipment-degree.md) for commands.
      The full check, 63 GPU acceptance tests and the cached RustSec advisories passed.
      *Current-machine stress*. macOS 26.7.4 (25G429), Apple M4 GPU using Metal. Release at
      1920 x 1080 with 4x MSAA, 120 warm-up and 300 measured frames per view. Both zooms
      showed 200 characters, 50 requested effects with 32 drawn, and all 50 projectiles.
      With the bag closed and open, near GPU scene medians were 3.07 and 3.47 ms and far
      were 3.07 and 3.06 ms, with 300 valid samples per view. The corresponding milestone 25
      measurements on the same hardware were 3.07 and 3.07 ms near and 3.05 and 3.06 ms far.
      CPU medians were 1.37 and 1.57 ms near and 1.08 and 1.03 ms far in the same order.
      Whole-frame and composition had one to four valid GPU samples per view, too few
      to compare the overlay's GPU cost reliably.
      *Note from milestone 23*. Apply the temporary modifiers after composing the permanent
      and eligible hand values from refining, gems and wear.
      *Note from milestone 21*. Compose refining, gems and wear with equipment eligibility. Decide how
      to represent a held item that loses effectiveness.
      *Starting point*. An item instance is its id and its definition (milestone 18); DESIGN 7 decides equipment as
      unique instances with refining, gems and durability, every transaction atomic and audited.
      *Reference*. Refining from +0 to +9 with a bonus per grade and gems in sockets. Two separate numbers: a static
      durability from the item table (0 to 100, which the hit and avoid formulas read) and a runtime life that wears
      (0 to 1000, starting at 1000). A weapon loses one life per attack with a chance that falls as its durability
      rises; armor, with a chance, loses one per hit taken, on a random slot. At zero life an item is broken: it adds
      no stats, a broken weapon cannot attack and it cannot be equipped again. An NPC repairs it to full life for a
      price that grows with the wear; dropped items start partly worn; only players wear their equipment
      (`docs/plans/item-durability.md`, still partly pending in the reference).
      *Follow-ups*. Revisit armor wear, production risk, socket creation and gem removal with their
      own scopes. Add NPC access to repair in milestone 31 using the same domain rule.
      *Note from milestone 19*: revisit the reference's grade and durability contributions to hit and dodge.
      *Note from milestone 20*: compose refining, gems, grade and wear with the item definition
      and effective hand stats. Schedule remaining slots, armour, off-hand restrictions and
      item previews when their mechanics and presentation are chosen.
      *Depends on*: 20, 21 and 25. Durable, audited transactions arrive with milestone 30: until then the state
      lives in memory like the instances of milestone 18.
- [ ] 27. **Audio**: music, sound effects, positional sound, footsteps and impacts triggered by animation events.
      *Note from milestone 23*. Use cast phases and authoritative hit, heal and poison pulse
      timing for the corresponding cues.
      *Note from milestone 18*: consume cast phases and authored markers with the same execution
      identity when scheduling sound.
      *Note from milestone 17*: connect sound dispatch to the presentation timeline alongside the authored markers.
      *Note from milestone 16*: connect the existing named marker dispatch to footsteps and impacts.

### Phase 5: content and an MMO world

- [ ] 28. **Editor and procedural generation** (`egui`): terrain and biomes generated by rules, automatic scattering
      of vegetation and rocks; sculpt, paint and touch up; place spawns; export cells.
      *Note from milestone 16*: use an authored stretch with points of interest and spawns to review scale,
      visual cohesion and traversal with the original characters. Keep the region and cell export pipeline.
      *Note from milestone 15*: author spawn areas and obstacles with stable identities. Consider a per-cell
      walkability bitset if repeated terrain queries become costly. Revisit routes for ordinary player clicks
      when authored content can exercise them.
      *Note from milestone 5*: the test generator (`app::generated_terrain`: fBm hills and splat rules on slope
      and height) is the seed of the rule-based generation; gradient (Perlin) noise gives less blocky hills at the
      same cost; a layer index map (milestone 5, D6 (b)) if four layers per cell are not enough.
      *Notes from milestone 6*: align rock with the walkable limit ("rock means you cannot climb", then perhaps
      lower the limit from 45°) and separate walkable ground from cliffs clearly; cliffs steeper than 48° need a
      larger chase camera margin, or a sphere instead of a ray.
      *Notes from milestone 7*: editing a cell rewrites its file, its neighbors' border samples (D4) and their
      duplicated edges; the region generator (`app::generated_terrain`, cells from world positions) is the seed of
      the rule-based generation. A cell spans at most 256 m of height at the 1/256 m step; mountains taller than
      that within one cell need a larger step, which is in the header, so changing it is only re-cooking.
      *Note from milestone 8*: editing a cell rewrites the horizon map's samples over it (every 8th sample) and its
      averaged splat; mountains taller than 256 m need a larger step in the cells and the horizon map alike.
      *Notes from milestone 9*: the generator is now `rol-assets::terrain` and the scatter `rol-assets::scatter`
      (one jittered grid, rules per splat layer and slope), the seed of the rule-based vegetation; editing a cell
      re-scatters its props, which changes their indices, so a prop moved by hand is a per-cell override with a
      stable identity, not an index (expert review)
      *Notes from milestone 11*: the per-kind table of the impostor bake's parameters (`IMPOSTOR_SETTINGS`) is the seed
      of impostors for many kinds; per-texture settings (a cutoff stored on the texture, D2 (2) or (ii)) when the
      editor has them
      *Notes from milestone 10*: a classic merged HLOD (milestone 10, D10 (b)) becomes worth it for unique meshes
      (buildings, hand-placed sets), with `meshopt`'s sloppy simplifier and its C++ build script reopened then
      (milestone 9, D4); scatter rules with many kinds make the props' assets budget (milestone 10, D13: "a count of
      zero = evictable" as an LRU) worth building; with more density and kinds the far props' file may keep a subset
      (only large trees beyond some distance, scaled to compensate), or move to one file per cell streamed in an
      outer ring (D10 (ii)) for regions larger than 8 km; editing a cell rewrites its far props; the stress scene's
      densest spot moves with the content: its report records the positions used
      *Note from milestone 13*: the spawn point becomes region data (today `rol_server::SPAWN_POINT`, (9, 13), the
      same as the client's offline `SPAWN`)
- [ ] 29. **Standalone maps**: a dungeon with a portal and a loading screen, an instance per party; the directory
      service and player transfer between spaces.
      *Note from milestone 23*. Decide which resource values, cooldowns and effects to carry
      over and how their deadlines map to the destination space.
      *Note from milestone 22*. Carry learned passive ranks and unspent points through the
      transfer policy and rebuild the effective profile in the destination.
      *Note from milestone 21*. Decide how in-memory progression moves between spaces before persistence.
      *Note from milestone 18*: agree how item identity stays stable through a space transfer
      before carrying equipment and inventory across spaces.
      *Note from milestone 7*: the startup path "ask for the ring and wait" (`Streamer::load_ring_now`) becomes
      "wait for the ring behind a loading screen" for portals
      *Note from milestone 13*: `tracing` (spans) when there are several services and tracing across them (D10's
      expert view); one process holding several spaces makes D4's whole-region loading worth revisiting (rings
      around players through `rol_world::Ground`)
- [ ] 30. **Accounts and persistence**: login and character selection, database, checkpoints, atomic economic
      transactions and the audit log
      *Note from milestone 23*. Decide which resource values, cooldowns and effects to restore
      across a restart and how to represent their remaining time.
      *Note from milestone 22*. Restore learned ranks by stable skill id and rebuild effects
      from the class, permanent attributes and current hand. Decide the catalog migration
      and refund policy with persistent characters.
      *Note from milestone 21*. Persist level, XP remainder, class, both balances and purchased primaries.
      Keep loopback fixture setup independent of account entry and restoration.
      *Note from milestone 19*: load persistent attributes from the chosen character. Keep the
      milestone 19 name-to-profile mapping confined to the loopback fixture.
      *Note from milestone 18*: replace space-lifetime instance IDs with a durable identity policy
      and persist item creation, transfers and removals in the audit log.
      *Note from milestone 15*: persist health and balances, with a pickup credit in the economy's transaction
      and audit trail.
      *Notes from milestone 13*: encryption (D1: TLS over TCP with a pure-Rust provider first; `rustls-graviola`
      passes the three-platform lint but needs x86_64 CPUs from about 2014, with `adx`, `bmi2`, `avx2`, so a
      RustCrypto provider is the alternative to weigh, not verified); game durations (buffs, cooldowns) count ticks
      while checkpoints count real time (simulated time lags when D5 drops ticks); the entity's id apart from the
      character's id; accounts replacing names, GM roles replacing the `--game-master` list, the audit log of GM
      commands (today a log line naming who, what and the target); the configuration file (D10, today command-line
      options); reconnecting after a lost connection, with sessions and their tokens (today the connection is lost
      for good and the window says so)
      *Note from milestone 14*: the unreliable channel and encryption together if combat's events and D6's measure
      ask for one (`renet` with `renet_netcode`'s connect tokens fit a login service); TCP stays until then
- [ ] 31. **ROSE systems**, each as its own milestone when its turn comes: NPC and shop, party, chat, quests, trade,
      elements, clan; the social service across spaces (classes moved to milestone 21, refining and gems to 26)
      *Note from milestone 23*. Review active skill acquisition and ranks with trainers and
      quests. Define group targeting and any PvP relationships before adding those target filters.
      *Dedicated passive catalog milestone (owner decision, 2026-12-31).* Once the relevant
      combat and acquisition rules are known, author the complete original passive catalog.
      Its spec enumerates shared skills and those for all first and second classes, with their
      ranks, acquisition and activation conditions. Verify each entry in game. Keep learned
      identities stable through catalog growth and define the acquisition and reset rules.
      *Note from milestone 21*. Connect promotion to NPCs or quests and decide party credit and remote
      progression visibility.
      *Note from milestone 15*: decide party drop sharing, PvP, regeneration and what health each observer sees
      (the attribute-based formulas moved to milestone 19).
      *Note from milestone 18*: its target filters, weapon requirements, stats, resources, skill learning and wider
      equipment rules moved to milestones 19 to 23 and 26, where those systems are designed.
      *Note from milestone 19*: decide observer health, regeneration, PvP and elemental formulas,
      and the scope of extra monster temperaments when those encounter types are chosen.
      *Note from milestone 16*: revisit approach slots if crowded melee needs attackers to stay apart.
- [ ] 32. **Second region** and the transition between regions.
      *Note from milestone 8*: a region's edge seen from afar is designed (a pass, PLAN 3), not only fogged
- [ ] 33. **Operations**: deploying the services, a launcher that updates assets, monitoring, a load test with
      500 bots and a closed play session with real people.
      *Note from milestone 15*: use monsters in the load test, measure AI with hundreds active, and consider
      sleeping monsters outside every view and staggering AI by id. Revisit server-only tables and cooking
      data packages.
      *Notes from milestone 13*: `rol-bot`'s program is the seed of the load tests (one process holds hundreds of
      bots); metrics exported (D10 (ii): the `metrics` crate with an exporter, today one log line per window); time
      dilation (D5 (c)) if sustained overload shows; the server's region streamed (D4 (b)) if regions grow; a
      graceful shutdown telling the clients, the metrics of entities and memory, crash reports (PLAN 3's
      operations); `cargo-deny`'s advisories in a scheduled job; `postcard` 2.0 once stable (the fixed-bytes test
      shows whether the format changed)
      *Notes from milestone 14*: the load test reads the bytes per client (the metrics line) and the area of
      interest's cost with 300 to 500 bots (recomputing it every 4 or 5 ticks is enough with 20 m of hysteresis,
      teleports at once); an adaptive delay for the mirrors following measured jitter if the owner's walk under the
      conditioner shows stutter; a journal of the applied commands for replays; a variable-length length prefix
      (3 bytes a message) only if bandwidth asks; the bytes per connection among the exported metrics
      *Note from milestone 7*: cells are always read through a `CellSource` (the streaming tests' fake loader is
      that seam), so loose files can become packages without touching the streamer.
      *Note from milestone 9*: the prop kinds' assets are read through an `AssetSource`, the same seam for packages

### Research and polish (when the stress scene or the game asks for it)

- Nanite-style cluster LOD (only with a measured reason and confirmed Metal support)
- Water with reflections and waves; dense grass with wind; day and night cycle; weather
- *From milestone 14*: the terrain morph's offset under remote players beyond 80 m (milestone 8's note), if the
  owner's walk shows it (raise R0, or the morph's CPU twin)
- Graphics quality levels; highlighting the selected target (outline). *From milestone 8*: R0 and the fog's
  density, falloff and end are data, the seeds of quality settings. *From milestone 12*: the shadows' settings
  (`Scene::shadows`: cascades, resolution, split, filter, bias) and the options `--shadow-reach`,
  `--impostor-distance` and `--sun-elevation` are the seeds of saved settings; `--impostor-distance` sets every kind
  with an impostor alike, so a per-kind value (or a scale) comes when content has several such kinds (milestone 28)
- **Shadows** (milestone 12): a precomputed shadow of the far terrain for the fixed sun, from the horizon map, for
  distant relief beyond the reach (D1 (ii): something to show only with a sun below about 45 degrees); caching the
  far cascades (the sun is fixed) or skipping a cascade whose box holds no visible ground within the reach (the
  overview's last cascade draws 117 000 triangles of terrain for no visible shadow) if the stress scene shows the
  shadow passes costing; the main pass's lookup costs about as much as the passes (9 taps a pixel): fewer taps far
  away, or the filter's size per cascade, if it shows; PCSS or filterable shadow maps (D3 (c), (d)) if the art style
  asks for contact-hardening or softer shadows; a sun that moves (day and night) makes any cache or baked shadow
  depend on the time and turns the light's grid, which the stable fit no longer holds still: the usual remedy is
  moving the sun in steps (expert review)
- Picking far away (milestone 8): the mouse ray has no ground beyond the loaded cells; a raycast against the
  horizon map's ground (`HorizonMap::ground`, 8 m heightmaps) could let a click far away walk towards it
- On macOS winit 0.30.13 delivers the click that focuses an inactive window (`accepts_first_mouse` is `true` by
  default), so focusing the window makes the character walk (milestone 6; polish, when it bothers)
- **GPU-driven rendering** (milestone 10, D12 (a)): the props' and terrain nodes' selection ported to a compute
  shader with indirect draws, the materials to texture arrays or bindless, and the terrain's texture array of cell
  slots (milestone 8, D6 (b): the whole terrain one draw). The trigger, from the stress scene: the props' selection
  or the draws over about a tenth of the frame on the computer currently in use (milestone 10 measured 0.23 to 0.56 ms of CPU
  for a whole frame on the M1 Pro, 46 draws at most). The far props' records already on the GPU are what a compute
  culling would consume
- **Textures** (milestone 10): mip streaming when the textures' memory measured by the stress scene nears a budget
  (the container stores levels smallest first); BC5 for the terrain's normal maps (built on the loader threads)
  when the cells' memory or bandwidth matters; normal maps and tangents for props with the art style, before
  milestone 16
- **Foliage and impostors** (milestone 11): leaf cards thinned with scaled survivors (D4 (a)) if the stress scene
  finds the cards' cost (the view under a crown went 0.32 to 0.65 ms of GPU); a depth prepass for masked materials if
  their overdraw shows; impostors for bushes; baked depth for impostors on steep slopes seen from above; more frames
  (12 x 12 still fits both atlases in about 1.5 MiB) before a distribution favoring the horizon (D5 (y)) if the
  switch shows: at 200 m the impostor covers 14% (level) to 23% (from above) more than the mesh, whose distant cards
  read the leaf texture's smallest levels, and from above it blends frames 30 degrees apart; graphics settings
  without MSAA need `discard` variants of the masked pipelines (the masks assume 4 samples)
- **Far forests** (milestone 10, expert review): beyond about 2 to 3 km, trees of 1 to 2 pixels shimmer even with
  MSAA; open world games often replace very distant forests by a canopy tone in the distant terrain's texture (here,
  the horizon map's splat), only if the stress scene or the eye asks for it
- **The stress scene** (milestone 10): a scripted walk with streaming (D11 (b)) measures the spikes that break 60
  fps, when streaming changes
- The sky's pipeline (milestone 8) tests depth "equal" with a vertex shader whose position is not `@invariant`:
  wgpu warns it may show artifacts on some machines; mark it `@invariant` if they appear

## 5. Open questions

| Question | When to decide | Current leaning |
|---|---|---|
| GPU timelines in the profiler | when a profiler integration supports our wgpu | until then GPU time comes from our own timestamp queries and the capabilities of the current adapter |
| How materials are bound for GPU-driven rendering | when the stress scene on the computer currently in use shows the draws or selection costing about a tenth of the frame (milestone 10, D12 (a); "Research and polish") | a bind group per material until then; texture arrays (`texture_2d_array`) work everywhere; binding arrays ("bindless") exist on all three wgpu 31 backends, on Metal with MSL 3.0 and Tier 2 argument buffers, which Apple Silicon has |
| The area of interest's cadence and the query's cost with 500 players (milestone 14's expert review) | milestone 33 | recomputed every tick today; every 4 or 5 ticks is enough with 20 m of hysteresis, teleports at once |
| Audio crate | milestone 27 | `kira` or `rodio`, to be discussed |
| Authentication | milestone 30 | argon2 for passwords, session tokens with expiry |
| Hosting and deployment of the servers | milestone 33 | to be discussed (server on Linux) |
| Golden images (milestone 12, D6 (b)) | after milestones 16 and 17, when the look settles | on a synthetic scene (the test cubes, the leaf card, the character on the flat area), small captures compared with a tolerance, rewritten by an ignored test, run by `cargo xtask accept` on the computer currently in use |
| Renderer tests in CI, without a GPU | when there are golden images | Lavapipe (software Vulkan) on Linux |
| Server database | milestone 30 | SQLite to begin with (atomic transactions already cover the economy); Postgres if the services move to separate machines |
| Repository license | now (the repository is public) | without a license the code is visible but all rights reserved; choose one (permissive such as MIT/Apache-2.0, or keep all rights reserved) |
| Authorized local asset samples and conversion | separate tools and asset policy task | agree on local use and provenance before evaluating the candidate naROSE 667 catalog. Keep distribution rights separate. Use a repeatable offline tool under `tools/` with stable source IDs, accepted and unresolved entries and links between meshes, materials, clips and sockets. Cook GLBs and annotations under the game's own logical keys |
| First encounter with telegraphed monster casts and hard control (milestone 23) | owner chooses the roadmap slot | specify warnings, interruption and recovery before authoring the encounter |
| Summons, resurrection, stealth and other deferred active types (milestone 23) | a future active catalog spec | choose the rules for each type with the content that needs it |
| Player running and walking modes | when the gameplay calls for separate movement intents | milestone 19 uses one derived speed per profile |
| Personal shops | when their economy scope is decided | DESIGN section 7 lists them as a reference mechanic |
| Plan B trigger | always | if phase 2 stalls for weeks, swap the render crate for Bevy |

## 6. Lessons from roseonline-like (`~/Dev/Repositories/personal/roseonline-like`)

The old project loaded ROSE's native formats at runtime (ZMS/ZMD/ZMO/ZSC/DDS/EFT/PTL/STB).

**Avoid:**
- proprietary formats with hand-written loaders and table columns inferred by reverse engineering;
- axis and scale conversion at runtime (done vertex by vertex in the loader);
- CPU skinning as the final solution;
- particles simulated on the CPU, with one mesh per emitter and buffers rewritten every frame;
- tens of thousands of loose versioned files (including data the game does not even use);
- items as code generated by a script from numbered columns;
- building the game on third-party assets.

**Reuse as ideas:**
- the server only knows opaque ids (`visualId`, `iconId`), never asset paths;
- each map as an independent process (generalized here as "spaces");
- events authored inside animation clips (hit frame);
- equipment sockets (hand, back, head) on named bones;
- effects described as data (a timeline of emitters), cached and loaded on demand;
- a chase camera that moves closer when terrain gets in the way and never goes into the ground
  (`client/.../camera/CollidableChaseCamera.java`);
- telling clicks from drags with a pixel threshold (`DragClickGuard`).

**Where to look for game rules:**
`docs/architecture/server.md`, `docs/plans/skill-system.md`, `docs/reference/combat-units.md`,
`docs/ROADMAP.md` (the list of ROSE systems still pending), `docs/guides/rose-assets.md` (as design reference
only).

## 7. Environment

- Where to work: implementation in a loop (compile, run, test, fix) works much better in **Claude Code** in the
  Mac's terminal, inside this folder, because it runs `cargo` directly. The Claude chat is better for
  explanations with visuals, design decisions and research. `CLAUDE.md` applies to both.
- On the development Mac, Rust comes from `brew install rustup` (keg-only) with PATH set in `~/.zprofile`.
  The Rust version comes from `rust-toolchain.toml` (1.100.1); rustup installs it on the first build.
- Server and bots (milestone 13): `tokio 1.55.1` (never in the client), `postcard =1.2.0` (the wire format, client and
  server); `cargo-deny 0.22.3` installed with `cargo install cargo-deny --version 0.22.3 --locked` (`cargo xtask check`
  fails naming that command without it).
- Pinned versions: Rust 1.100.1, `wgpu 31` (31.0.1), `winit 0.30` (0.30.13), `glam 0.34` (0.34.3),
  `bytemuck 1` (1.25.2), `naga 31` (31.0.1, tests only), `font8x8 0.3.1`, `profiling 1.0.18`, and with the
  `profile-with-puffin` feature only `puffin_http =0.17.0` (on `puffin 0.20`, the same as `puffin_viewer 0.23.0`); in
  the cooker only, `gltf 1.4.1`, `png 0.18.1` and `block_compression 0.11.0`.
- CI: `.github/workflows/check.yml` runs `cargo xtask check` on Linux, macOS and Windows, **only when started by
  hand** (GitHub "Actions" tab, "Run workflow"). The targets for the other platforms are listed in
  `rust-toolchain.toml`, so rustup installs them automatically.
- Offline: where crates.io cannot be reached, `tools/offline-rust.sh cargo xtask check` runs the same gate on a
  toolchain, a `cargo-deny` and a crate cache kept on disk, with Cargo's network off (CONVENTIONS 3a; the skills
  take `--offline`, and the Stop hook falls back to it on a network error).
- Run: `cargo xtask check` (the single gate), `cargo xtask accept` (GPU acceptance tests), `cargo xtask stress`
  (the world stress scene in the release profile; its report goes to `target/stress/<commit>.md`, run at the end of
  every milestone), `cargo xtask cook` (cooks what is stale under `target/cooked/`: the props, the textures for the use
  their cooked materials give them, the impostors, then the region with its horizon map and far props; `--force` all
  of it) and
  `cargo xtask run [args]` (cooks, then `cargo run -p rol-client -- args`: the daily command; `cargo run -p
  rol-client` alone fails naming `cargo xtask cook` when nothing is cooked) (left click on the ground: walk there; left drag: turn the camera; wheel: zoom; `F`:
  character, main scene, overview around the origin, far view; `M`: mipmaps off and on; `G`: outline the steep
  ground; `C`: outline the cells near the character, green loaded, orange loading; `L`: tint the terrain and the props by level
  of detail, the far props pink, the impostors black; `K`: tint the shadows' receivers by cascade (red, green, blue),
  the overlay then showing each cascade's casters; the overlay shows the ground point under the mouse, the character's position, tick and cell, the
  cells' and the horizon map's memory, the textures' BC7 part, the terrain's nodes per level, the props drawn per level, culled and their
  kinds' memory, and the far props drawn, their cells, culled, the impostors drawn and the records' and atlases' memory); logs with `RUST_LOG=debug`. Without a
  window: `cargo run -p rol-client -- --frames <N> --capture <file.bmp> [--character | --far | --overview]
  [--walk-to <x>,<z>] [--no-mipmaps] [--lod-tint] [--no-props] [--no-shadows] [--cascade-tint]` (frames of 1/60 s, a
  tick every third; `--no-props` leaves out the far props too; `--no-shadows` records no shadow pass); the window
  and captures take `--sun-elevation <degrees>` (today's sun is 58.6), `--shadow-reach <meters>` (at most the impostor
  distance) and `--impostor-distance <meters>` (at most the kind's draw distance); `--stress <report.md> [--commit <text>]` runs the stress scene. Generated
  textures: `cargo test -p rol-assets regenerate_textures -- --ignored` after changing their generator; generated
  props: `cargo test -p rol-assets regenerate_props -- --ignored`. The test region (32 x 32 cells with their props
  and its horizon map) is cooked into `target/cooked/region/` by the cooker (missing cells, or cells of another
  stamp, judged by their headers); raise `GENERATOR_VERSION` (`rol-assets::terrain`) when the terrain's generator
  changes, `SCATTER_RULES_VERSION` (`rol-assets::region`) when the props' placement does, `PROP_COOKER_VERSION`
  (`rol-assets::prop_cook`) when the props' cooking does, `TEXTURE_COOKER_VERSION` (`rol-assets::texture_cook`)
  when the textures' does (`MASKED_COOKER_VERSION` when only the masked textures' does) and
  `IMPOSTOR_BAKER_VERSION` (`rol-assets::impostor`) when the impostors' bake does, and run
  `cargo test -p rol-assets no_slope_of_a_32_by_32_region -- --ignored` to check the region's slopes. Worktrees of merged
  pull requests: `cargo xtask worktree --prune`. Profiler:
  `cargo run -p rol-client --features profile-with-puffin`, then `puffin_viewer`.
- Study material: `docs/vertex-matrix.html` (an interactive vertex × matrix page).
- Repository: `git@github.com:daviarimateia93/rol-v2.git` (SSH, public), branch `main` protected by the ruleset "protect main"; commits use the GitHub noreply e-mail.
