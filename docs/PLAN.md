# rol-v2: plan and decisions

Last updated: 2026-12-24 (milestone 8 done; the previous full review is in `docs/history/PLAN-2026-12-09.md`).
Current status: **milestone 8 done** (the terrain reaches the region's edge: a continuous level of detail (CDLOD)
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
Next: **milestone 9** (asset cooker and instanced props; its spec is being drafted).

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
| Performance | 60 fps (16.6 ms per frame) on the owner's weakest machine | |
| Stress scene | 200 characters, 50 simultaneous spells, maximum and minimum zoom, camera parked at the densest spot of the map | run every week |
| Players per region | 300 to 500 (load bots) | sets the budget of the server and of the AoI |
| Server simulation | 20 ticks per second (50 ms per tick) | same as the reference; the client renders at 60 fps by interpolating |
| Entity AoI radius | ~150 m | players and monsters only exist on the network nearby; far away only the static world shows |
| Bandwidth per player | up to ~10 KB/s on average in a crowded area | fits any home connection; measured with bots |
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
| Profiler: **puffin through the `profiling` facade** (already used inside wgpu): `rol-client` feature `profile-with-puffin`, off by default, with `puffin 0.20` and a `puffin_http 0.17.0` server on `127.0.0.1:8585`; the owner's viewer is `puffin_viewer 0.23.0` (`cargo install`, not a project dependency) (decided for milestone 3, D1) | measuring before optimizing from the start; one timeline for our code and wgpu's; every version in the chain lines up on `puffin 0.20`; pure Rust; normal builds contain no profiler and open no port. Tracy was the first choice but `profiling` reaches it through `tracy-client ^0.18` (Tracy 0.14 protocol), not the 0.15 in Homebrew; revisit when that changes |
| `font8x8` 0.3.1 for debug text, drawn by our own renderer (decided for milestone 3) | no dependencies, public-domain glyphs with Latin-1 accents, and no tie to the wgpu version |
| `png` 0.18.1 to read (and, for generated assets and tests, write) PNG textures (decided for milestone 4, D1) | the image-rs project's PNG codec, the smallest chain for the one format we need (about 7 small MIT/Apache/Zlib crates; `miniz_oxide` 0.8 and 0.9 both in the lock, accepted rather than holding `flate2` back; `zlib-rs` is listed in `Cargo.lock` as a weak optional dependency of `flate2` but never compiled). `image` was rejected: it always pulls a color-management crate (`moxcms`) we do not need, since a texture's color space comes from its use, not from the file. Decoding PNG at run time is temporary: after milestone 9 the client reads cooked textures |
| **wgpu upgrades follow the ecosystem**: move to a new wgpu major only when the crates we depend on support it | at wgpu 31, `egui-wgpu`, `glyphon` and `wgpu-profiler` still target 30; that is why debug text is our own and the profiler has no GPU timeline yet |
| **Everything in the repository in English** (code, comments, logs, docs, commit messages); conversations with the owner in Portuguese; a glossary of domain terms | English is the language of the ecosystem and keeps one vocabulary everywhere; the owner learns in Portuguese |
| Work with several agents: one task per branch and pull request, one agent per milestone, every agent in its own git worktree (`cargo xtask worktree <branch>`; build cache cloned where the filesystem allows it: ~4 s on the owner's Mac instead of a cold build), the owner reviews and merges (squash); every milestone starts from an approved spec in `docs/milestones/` | lets agents work alone without stepping on each other, and nothing reaches `main` unreviewed |
| **One Claude Code session per milestone**, switched once the next spec's draft has its pull request (`finish-milestone` says so); **worktrees and local branches of merged pull requests pruned** by `cargo xtask worktree --prune`, run first by `start-milestone` and `draft-spec` (decided 2026-12-18) | the specs one milestone ahead made one milestone's session run straight into the next, and a long conversation was confusing to the owner; everything that matters is in the repository, so a fresh session loses nothing. Merged worktrees piled up and were removed by hand; the prune removes only a clean branch at exactly the merged commit (asked with `gh`, since squash merges hide that a branch was merged) and keeps anything that could hold work |
| **Public repository** with `main` protected on GitHub by the ruleset "protect main" (no deletion, no force push, pull requests only, squash merge only, **no bypass**); commits use the GitHub noreply e-mail (set in this repository's git config) | branch protection is not available for private repositories on the free plan; agents push with the owner's credentials, so only a server-side rule without exceptions stops an agent mistake. An agent-side shell-parsing guard was tried first and dropped: reading commands as text could never be complete. The owner's personal e-mail remains visible in the commits made before the change |
| **Every acceptance criterion is a test or an owner check** (`[check]`, `[accept]`, `[owner]` in each spec); `cargo xtask accept` runs the GPU acceptance tests | a feature is delivered when a machine says so; a feature with no test is invisible (a missing Cargo feature failed nothing until it was asked for) |
| **Specs one milestone ahead**: finishing milestone N launches an agent that drafts the spec of N+1 (`draft-spec` skill) in its own pull request, reviewed by the `planner` agent; design, dependencies and unsettled trade-offs are `[open]` decisions for the owner; `start-milestone` records the answers and the owner merges. `cargo xtask check` validates every spec's shape (decided 2026-12-16) | the owner should not have to ask for a spec before each milestone; drafting only one ahead keeps specs current (milestone 3 changed the client's architecture midway, which would have made older drafts wrong); the spec's shape is checked by a machine because agents write it, and the judgment (roadmap fit, no invented design) goes to a dedicated reviewer |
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
| `rol-client` in **layers of modules** (decided by the owner during milestone 3): `render` (platform: the GPU; later `input`, `net`, `audio`) < `debug` (tools) < `scene` (presentation; later `ui` with MVVM) < `app` (the program and the frame loop). A module uses only lower layers, peers are independent, `debug` and `scene` never name wgpu or winit; checked by `cargo xtask arch`. The renderer draws a `RenderFrame` of plain data extracted every frame and never reads game state; camera controllers produce a `Viewpoint` (`docs/CONVENTIONS.md`, section 7.1) | the client was a flat list of modules and only crate boundaries were checked; a renderer that knows the game cannot be tested, reused or moved to another thread, and every later milestone (terrain, character, network, UI) would add to the tangle. The same separation as Bevy's extract phase and Unreal's render proxies; the reference's client has the same spirit (views, view models, orchestrators, adapters), adapted to Rust modules |

### World and LOD

| Decision | Reason |
|---|---|
| Continuous world **within each region**; regions connected by a transition | continuity across server processes is the hardest part; left for later |
| Right-handed coordinates, +Y up, 1 unit = 1 meter, `f32` local to the region | the same convention as glTF (assets without axis conversion, a lesson from roseonline-like); in an 8 km region `f32` still has ~1 mm of precision |
| **Camera-relative rendering** and **reversed-Z** | without them, objects far from the origin jitter and depth loses precision in the distance (today 10 m already use 99% of the depth range); this is what Unreal does with *Large World Coordinates* |
| A grid of cells streamed in rings (*World Partition* style) | only what is near is loaded; the same cell serves the server (AoI), the editor and the client |
| **Continuous terrain LOD up to the horizon: CDLOD** (milestone 8, D1 (a), Strugar 2009): one patch of 32 x 32 squares drawn once per node of a quadtree (an instance with integer sample coordinates, a step, a level and a morph range), heights read in the vertex shader; level k drawn up to `R0 x 2^k` m with **R0 = 120 m as data** (D4 (a)), 32 m leaves, a level 3 node a cell, 2 km roots laid from the region's corner (any region size); the **LOD center is the streaming center** (the character, D5 (b)); vertices morph over the last third of each range, each odd vertex onto its even neighbor with the ground query's diagonal, the target selected (not blended) when fully morphed; the selection runs on the CPU every frame (`scene::lod`) with frustum culling per node, boxes from min/max pyramids (85 ranges per cell, built on the loader thread, the horizon map's at load), a split child beyond its range drawn as a quarter of its parent; reused buffers | terrain is what you see kilometers away; CDLOD maps onto the cells and the streamer (a node's data is a cell up to level 2, the horizon map from level 3; data not loaded means "do not split"), culls per node, follows the 3D distance, and the same selection serves milestone 11's shadows with another frustum. Measured at the spawn: 37 376 triangles in the character view, 585 728 for the whole region without culling (milestone 7: 2.36 million) |
| **The horizon map** (milestone 8, D2 (a), D14 (b)): the whole region's heights and splat at one sample every 8 m (1 025 x 1 025 for 8 km), always loaded, in its own versioned file next to the manifest (magic `ROLHRZN`, heights as `i32` steps of the global step in an `HI32` section, the splat in `SPLT`), heights **decimated** (exactly the cells' every 8th sample), splat **averaged** over the 8 m square around each sample; generated with the cells from world positions (each cell's contribution as it is generated); a missing or bad one fails the startup naming its file; about 12 MiB on the GPU, counted as its own kind outside the cells' budget | no hole while cells stream, exact where it meets the cells (no crack between level 2 and 3), the server never reads it; `i32` steps keep the relief limit per cell (a single 16-bit base would cap the whole region at 256 m) |
| **Cells on the GPU as textures** (milestone 8, D13 (b), D6 (a), D7 (b), D3 (a)): a cell's drawn data is its bordered heights as `R32Float` meters (the very values the queries read), its splat map and an `Rg8Snorm` normal map (x and z, the up component rebuilt; central differences of the bordered heights, identical on both sides of an edge), both with odd-size mipmaps (257, 128 ... 1, the half-texel drift accepted), and its uniform: about 0.76 MiB instead of 1.76; one bind group per cell, one pipeline and one vertex function for the cells and the horizon map, instances sorted by source (at most two instanced draws per source) | one layout for both sources so milestone 10's texture array changes only the renderer; normals in a texture keep the lighting independent of the level (far hills keep their shading, the hand-over to the horizon map stays continuous) |
| Mesh LOD **generated offline** by the cooker, plus **per-cell HLOD** and impostors for trees | far away, many objects become few draws; this is the main gain of Unreal's HLOD |
| GPU culling with indirect draws, after measuring | scales to tens of thousands of instances; validate Metal support early |
| *Nanite*-style cluster LOD: **research, not a commitment** | a research project in itself; depends on GPU features that vary by backend, including Metal. Only enters if the stress scene shows HLOD and mesh LOD are not enough |
| Camera zoom as an LOD parameter (limited maximum distance) | the game never needs the worst-case distance |
| **Cell of 256 m at 1 m spacing, 257 × 257 samples, edge samples duplicated** in both neighbors (decided for milestone 5, D1) | the plan's leaning and 1 024 cells per 8 km region; 2^n + 1 halves exactly (257, 129, 65...), which the terrain LOD and a height pyramid for the horizon need. How normals cross a border (border samples, reading the neighbor, or a normal map made by the cooker) is milestone 7's and 8's (notes in their roadmap entries) |
| **Heights as `f32` meters in memory, `base + sample × step` from 16-bit samples**, the step a power of two and the base a multiple of it (test cell: -64 m + sample / 256 m) (D2) | every height is then an exact `f32`, identical on every platform, and height 0 is exactly 0 (a linear map of 0..65535 onto a range would put it at sample 16 383.75). The compact encoding is milestone 7's |
| **The surface is the drawn triangles**: `height(x, z)` lies on the plane of the triangle the mesh draws, every grid square split along the diagonal from sample (i, j) to (i + 1, j + 1) (`Heightmap::triangles`); `normal(x, z)` is the barycentric blend of the vertex normals (central differences, one-sided on the edge), as the GPU shows it | a character standing on the query must not float above or sink into what is drawn; one definition of the diagonal for the query, the mesh and milestone 8's GPU mesh |
| **An exact, watertight ground raycast** (D11): a 2D DDA over the grid squares and a sign test per triangle, carrying its value from piece to piece, the ray clipped to the cell's height range first; `[t_min, t_max]` interval | `rol-world` is shared with the server (line of sight, milestone 14) and the chase camera; an exact answer makes tests simple, where a stepped march skips thin ridges and turns every tolerance into a decision |
| ~~One terrain mesh per cell, built on the CPU, 32-bit indices~~ (D5), replaced in milestone 8 by the CDLOD patch; the terrain keeps its own pipeline and shader, the texturing in functions of a position local to each node (a multiple of every repeat length) and the normal | testable without a GPU, what the roadmap asked; milestone 8 replaced only the geometry (and its vertex stage) |
| **Four terrain layers in a texture array** (256 × 256, sRGB, mipmaps) **blended by a splat map of 257 × 257 aligned with the height samples** (texel i on sample i), RGBA with a weight per layer, uploaded linear with one level; weights normalized in the shader, a texel summing to 0 shows layer 0 (D6) | four layers keep the texture samples per pixel low on the weakest machine; aligning the splat texels with the samples removes by construction the seam between cells that texels between samples would leave, and lets the rules be evaluated where the normals are |
| **Terrain texture coordinates from the cell-local position, planar from above** (D8: no triplanar yet), divided by each layer's repeat length; the cell size is a multiple of every repeat length | refines milestone 4's "UVs from world position": 8 km away an `f32` world coordinate keeps only about 0.5 mm, an eighth of a texel of a texture repeating every meter, and textures would swim |
| **The first terrain is generated by our own seeded code** (fBm value noise reusing milestone 4's, rules for the splat map evaluated at each sample: rock on steep slopes, dirt on moderate ones, moss in the lowest areas, grass elsewhere), committed as PNG under `assets/terrain/` (D3, D7) | no dependency, deterministic, the same file path a tool export would use; the client only reads data, the path a painted map takes in milestone 19. Only correctly rounded float operations, so the committed files match the generator on every platform |
| **The terrain replaced the test slab**, with a flat area at height 0 under the test objects (D9); **an overview of the cell** is a third view (`F`, `--overview`), the main view zooms to 300 m, and there is no movement over the ground before milestone 6 (D10, D12) | the scene is the world, not a test bench; the overview is the known camera the terrain acceptance tests need; moving over the ground is milestone 6's click to walk and chase camera |
| **Where cells sit** (milestone 7, D1): a region centered on the origin, cell `(i, k)`'s corner at `(256 i, 256 k)`, signed `i32` cell coordinates; a point belongs to the cell whose **half-open** square contains it, the index from `floor` (never truncation), and the region's outer +x and +z edges are closed | the usual grid (World Partition's), the best `f32` precision for the size (±4 096 m), and the first border a few steps from the spawn. `x - corner` is exact everywhere except in cell -1 of each axis (Sterbenz's lemma), which only matters to tests comparing a region with one uncut heightmap |
| **The cell format** (milestone 7, D3): our own uncompressed binary files, one per cell, read and written by `rol-world`: a 48-byte header (magic `ROLCELL`, version, `i32` coordinates, samples per side, the height step as a power-of-two exponent, the base in steps, the lowest and highest heights in steps, the source's stamp), then tagged sections a reader may skip (`HGTS` heights, `SPLT` splat map). **One global step (1/256 m) and an integer base per cell**; a cell spans at most 65 535 steps (256 m), and the encoder refuses a taller one. **A region manifest** (D12, magic `ROLREGN`) holds the extent, samples, spacing, step, source stamp and layer keys, and every cell's header is checked against it | no dependency, one reader for the client, the server, the cooker and the tests, room for later sections (props, navmesh); the global step makes duplicated edge samples decode to identical heights (no cracks); exactness comes from the construction; the header's height range gives the cell's box without reading its heights; the manifest tells "outside the region" from "a missing cell" and invalidates the cooked cache. Compression and GPU formats are the cooker's (milestone 9) |
| **A one-sample border** (milestone 7, D4): the heights section holds 259 x 259 samples, the cell's plus one ring of its neighbors'; `Heightmap::with_border` uses it only for the edge samples' central-difference normals, the queries answer on the 257 x 257 core | removes the lighting seam deterministically (the edge normal is identical bit for bit in both cells, no load order), 2 064 B per cell, and it is exactly what milestone 8's CDLOD (heights in a texture, normals from neighbors in the vertex shader) reads |
| **The test region is cooked, not committed** (milestone 7, D2 (b); **32 x 32 cells, 8 km, since milestone 8**, D11 (a), with a **header-only up-to-date check** (D11 (i): a missing or stale cell is cooked again, a damaged body fails when it loads until `target/cooked/` is deleted), the first cooking in parallel on every core (1 024 cells generated in 0.43 s on the M1 Pro, about 3 s more to write them with `sync_all`), the tests cooking it once per process): first 8 x 8 cells (indices -4 to 3, the size one constant) generated from world positions (signed lattice noise, **one constant slope factor of 0.7**, the lattice offset by 128 m so milestone 5's hills stay where they were, 8% lower) and written atomically to `target/cooked/region/` by `app::cooked::ensure_region` before the first frame when missing or stamped by another generator version; the committed PNG heightmap and splat map are gone. The generator is in the client's binary only until milestone 9's cooker writes the cells (a temporary exception to milestone 5's D3) | cooked data belongs out of a public repository (each generator change would have added ~11 MB to its history); the files are read exactly as a cooker's would be; a constant factor keeps every cell a local function of world positions (one cell can be regenerated alone, a 32 x 32 region stays under 48°: the full sweep is an ignored test, the normal check samples 65 cells) |
| **The loaded cells and the `Ground` trait** (milestone 7): `rol_world::LoadedCells` holds the cells in memory by coordinate and answers `height`, `gradient`, `normal` and a raycast over all of them (the cell found by the half-open rule, then its own query); a cell not loaded, or outside the region, has no ground. The raycast walks the cells in order and carries the "height above the ground" across their borders. A small `Ground` trait, implemented by `Heightmap` and `LoadedCells`, is what `rol-sim`'s walking rule, the chase camera, the mouse ray and the debug lines take | one answer everywhere, watertight across borders (as milestone 5's notes asked); the tests on one heightmap keep working; walking across borders gives exactly the same states as on one heightmap |
| **Streaming rings** (milestone 7, D5): a circle in meters centered on the character, cells loaded within 500 m and unloaded beyond 600 m (hysteresis: 16 to 32 cells); `rol_world::Ring` says what to load (nearest first, then by coordinates) and unload (farthest first). The streamer keeps a cell's ground, its drawn data and (milestone 8) its bounds apart; one ring serves the ground and the drawing, and must cover level 2's range (4 x R0 = 480 m) plus a margin (a test) | about PLAN 1's "detailed objects up to ~500 m"; hysteresis stops a border from loading and unloading a cell over and over; the horizon map draws everything beyond the ring |
| **Loader threads and the upload** (milestone 7, D7 (a) and (i)): `app::streaming`'s own pool of 2 `std::thread`s taking generic jobs (a job in, a result out; a panic caught as an error; a dead pool disconnects its channel, so no wait hangs); the frame thread collects with `try_recv` and registers **by priority** (distance, then coordinates) **at most one cell per frame** (the upload cap). Measured on the M1 Pro, dev profile: reading, decoding and building a cell's vertices takes about 1.1 ms on a loader thread, registering it 0.36 ms (at most 0.66 ms) on the frame thread | no dependency (rayon would bring five crates made for CPU work, not reads); registering by priority makes what is drawn independent of the threads' scheduling; the cost per frame is bounded and measured. If spikes appear, the way out is creating the GPU resources on the loader threads (option (iii)) |
| **A cell that fails to load is no ground** (milestone 7, D14 (b)): logged with an error naming its file, treated as not loaded, **drawn from the horizon map** like any cell not loaded (milestone 8, D15 (a), with a crack along its edges while it lasts); a missing spawn cell fails the startup | honest, consistent with the walking rule (a flat cell would be a cliff it does not see) and with the server (milestone 12 treats a missing cell as fatal); the horizon map is real data, not invented ground |
| **Ids that are never reused** (milestone 7, D8 (b)): a terrain cell's `TerrainCellId` comes from a counter that only goes up, the streamer removes a cell's data explicitly, and the renderer's `Registry` accounts the GPU memory by kind (textures, meshes, terrain layers, terrain cells, the horizon map since milestone 8) in logical bytes uploaded. A terrain is split into what cells **share** (the patch, one layer array per layer set) and what each cell **owns** (its textures and uniform: about 0.76 MiB since milestone 8) | a removed id can never draw another cell's data. **Reference-counted handles move to milestone 9**: nothing shared is unloaded yet, and wgpu already keeps GPU resources alive until the GPU is done with them; logical bytes are the only measure common to the three platforms (wgpu 31 has no allocator report on Metal) |
| **The memory budget** (milestone 7, D6 (a)): 64 MiB of logical bytes for terrain cells; when the next cell would go over it, farther cells are unloaded first, farthest first; if the ring itself does not fit, its farthest cells are not loaded and a warning is logged once. The overlay shows the cells loaded and loading, their memory against the budget, the other assets' memory and the character's cell | the mechanism later milestones extend to textures (mip streaming) and props; with the rings of D5 it never limits in practice, so the policy is exercised by tests |
| **Captures wait for every load in flight** (milestone 7, D10 (a)): the verification mode and the acceptance tests run the same streaming code; a capture frame waits, then registers under the window's cap; the window never waits (CONVENTIONS 9's exception, and a test) | a capture stays the same image every run, and the threaded path is the one captured |
| **A render origin** (milestone 8, D8 (a), replacing milestone 7's D13 (b)): the renderer measures what it uploads from the eye snapped to the meter, the remainder (under 1 m) in the view-projection matrix; a vertex shared by two nodes (or a cell and the horizon map) is computed from identical integer inputs through one vertex function and lands on the same bits (`@invariant` clip position) | node corners and samples are whole meters, so their positions from a whole-meter origin are exact in `f32`, where `corner - eye` would round differently per node; a test checks exactness over the 8 km region |
| **Texture mip streaming waits** (milestone 7, D9 (a)) for the cooker's per-level storage (milestone 9 or 10) | nothing to gain with today's 256 x 256 textures; wgpu 31 has no sparse resources |

### Maps, content and data

| Decision | Reason |
|---|---|
| A single **map** format: a grid of versioned cells. The overworld streams; standalone maps (dungeons, interiors) load whole | one format, one editor and one exporter for the server |
| Items and map as **data**, never generated code | a lesson from roseonline-like (ItemDefinitions.java generated by a script) |
| glTF only as an authoring format; the game loads a **cooked** format (with LODs already generated) | glTF for interchange, an optimized format for fast loading |
| Editor inside the client itself (`egui`) | avoids a separate editor; a map made of cells is just data |
| Original content | the ROSE assets are copyrighted |

### Gameplay and presentation

| Decision | Reason |
|---|---|
| Authoritative server, AoI by cells | without AoI the server's cost grows quadratically |
| Movement sent as intent, not position | anti-cheat and reconciliation |
| From BotW come **only the world and the visuals**; no climbing, gliding or elaborate character physics | ROSE-style movement (walk, run, click to walk) keeps authoritative movement simple |
| ROSE-style controls: click on the ground to walk, drag to rotate the camera (telling clicks from drags), scroll to zoom, click on the target | it is the reference game; the old project already validated this flow |
| **Chase camera** (milestone 6, D7): follows the character (aiming at the head, 1.6 m), turned by dragging and zoomed by the wheel (2 to 30 m), never goes below the ground and moves closer when terrain gets in the way, by **one ray against the heightmap (`rol-world`) raised by 0.5 m**, never the drawn mesh; the eye moves along the line through the aim point (never lifted straight up), pulls in at once and goes back out at 10 m/s | like roseonline-like's `CollidableChaseCamera`, but with the exact heightmap raycast of milestone 5: one query covers a hill in between and low ground behind, and keeps the aim point at the image's center by construction (lifting the eye would move it off center). The margin keeps the near plane's corners (0.131 m from the eye at 16:9) out of slopes up to 48° |
| **Walking** (milestone 6, D1, D2, D8, D9): kinematic, following the ground (no gravity); a straight line towards the `move_goal` at the character's own speed (5 m/s horizontal for a player), the same distance per tick in every direction; stops on ground steeper than **45°**, judged by the **drawn triangle's gradient** compared with tan² (no trigonometry), both ways; from steep ground a tick may only end walkable or not climb; the speed is an input of the rule | the smallest rule the server and milestone 14's A* grid can share exactly; the gradient is the plane `height(x, z)` lies on; `acos` could differ in its last bit between client and server; a character put on steep ground is never stranded and never climbs a cliff |
| **Fixed step** (milestone 6): the client steps `rol-sim` at the server's 20 ticks per second from an integer `Duration` accumulator, at most 5 ticks per frame (the excess dropped and logged), and draws the character between its last two states (`from + (to - from) * alpha`, exact when standing still) at the ground's height; commands carry the tick they apply to; captures step 16 666 667 ns per frame (1/60 s rounded up), so ticks fall exactly on every third frame | the same rule everywhere and replays; integer time does not drift; the cap avoids the "spiral of death"; interpolating x and z and re-reading the height keeps the capsule on the ground between ticks |
| **Clicks and drags** (milestone 6, D4): the left button does both, 4 logical pixels apart, acting on release; the goal is the ground point under the cursor at the press; the camera turns only once the threshold is crossed; leaving the window or losing focus cancels a press | what roseonline-like's `DragClickGuard` did; a shaky click never turns the view, and the chase camera moving between press and release cannot change the goal |
| **A "character" view** (milestone 6, D5) is the window's start view and the first of `F` (character, main, overview, far); the character spawns at (9, 0, 13), outside the main view, and is not one of the scene's objects | milestones 3 to 5's acceptance tests stay unchanged; the developer views stay one key away |
| **Meshes by id** (milestone 6, D6): `MeshId`s in registration order (the cube is mesh 0, the capsule mesh 1), a bounding box per mesh from its vertices, instances drawn grouped by mesh and material; the character is a CPU-built capsule (1.8 m × 0.35 m, origin at its feet) with a flat material | the step from one hard-coded cube to the cooker's many meshes (milestone 9) at a small cost; bounds for tests now and culling later; the origin at the feet as a skinned glTF character's |
| Skill effects as data (a timeline of emitters, meshes, light, sound), particles on the GPU | GLB is not the right format for effects; CPU particles were a bottleneck in the old project |
| Stylized visuals: forward rendering, shadows in few cascades, no global illumination, atmospheric sky and fog | fits one person's effort and the budget; it is BotW's visual path |
| **The sky** (milestone 8, D9 (a)): a stylized gradient (zenith, horizon, below the horizon, blended by the view direction's height) plus a warm glow around the sun, scene data next to `Lighting` (provisional values); one triangle covering the screen at depth 0, drawn after the opaque geometry with a depth test of "equal" and no depth writes, before the debug lines. The per-frame globals and the atmosphere's functions live once in `shaders/common.wgsl`, prepended to every 3D shader | stylized and free, no HDR needed; on tile-based GPUs the hidden pixels cost almost nothing; one source so the sky and the fog never disagree (WGSL has no `#include`) |
| **The fog** (milestone 8, D10 (b) with (b2)): exponential height fog, `density x exp(-falloff x height)` integrated in closed form along the ray (Beer-Lambert), a series branch for nearly horizontal rays (no `expm1` in WGSL), times a distance term `1 - (distance / end)^4` so the region's edge is fully fogged whatever its height; its color the sky's at the direction with the elevation clamped to at least 0; on the terrain and meshes, not on debug lines or text; density, falloff and end are scene data (provisional: 0.00035 /m, 0.02 /m, 3 900 m) | BotW's hazy valleys for little more than distance fog; fully fogged terrain matches the sky above its silhouette; the edge stays hidden until regions get designed edges |
| Colors in linear RGB in code; the sRGB surface converts on output | lighting only adds and multiplies correctly in linear space |
| **Textures** (milestone 4): color textures uploaded in sRGB formats, decoded to linear by the GPU; full mip chains built on the CPU with a 2 × 2 box filter averaged in linear space, carried in f32 and quantized per level through sRGB tables (D2); power-of-two sides up to 4096, checked from the PNG header before anything is allocated; UVs in glTF's convention ((0, 0) top-left, v down) | testable without a GPU (an sRGB black and white checker averages to 188, not 128), deterministic, and the code moves as it is to the cooker (milestone 9), which generates mips offline. The CPU-side texture code has no wgpu types, so it can also move to the loader thread (milestone 7) |
| **One sampler** for color textures: repeat addressing, trilinear filtering and 16× anisotropic filtering, a renderer parameter (`TextureFiltering`), the seed of a graphics setting (milestone 4, D6). **A second, clamp-to-edge sampler** for the terrain's splat map (milestone 5), trilinear and 16× anisotropic since milestone 8 (D3 (a)), also for the normal maps | the usual desktop choice; its cost grows with samples per pixel, to be measured on the weakest machine (integrated M1) once the stress scene and the terrain layers exist. Repeating the splat map would blend a cell's last texels with its first ones; clamping in the shader would avoid the second sampler, but the hardware's clamp is exact at the texel edge and free |
| **Materials as data** (D3): a base color texture, a linear tint and a UV scale (glTF's base color and `KHR_texture_transform`'s scale), one shader for all. `MaterialId` and `TextureId` are opaque; bind groups go frame = 0, material = 1, object = 2; the material uniform is laid out in 16-byte blocks; the material bind group is made by one reusable function | the material's data is kept apart from how it is bound, so GPU-driven rendering (indirect draws, milestones 9 and 10, a material as an index into arrays) and streaming mips (milestone 7, rebinding) replace the binding without touching materials or their users. Materials are Rust values in the scene's table for now; material files arrive with the cooker and the data tables |
| **GPU-compressed textures prepared** (D8): `TextureData` carries a format and the upload computes bytes per row by block size | BC formats (encoded offline by the cooker in milestone 9) are what fits a big world into a memory budget (a 2048² texture with mips: ~21 MiB as RGBA8, ~5.3 MiB as BC7); Metal on every Mac, DX12 and Vulkan all have BC, so one family serves the three platforms |
| **Logical asset keys** (D5): the scene names assets by relative keys (`"textures/ground.png"`); one function in `app` resolves a key under the asset root (`assets/` at the workspace root, from `CARGO_MANIFEST_DIR`), joining its components, never building paths by hand. Since milestone 7 there is **a second root**, the cooked root (`target/cooked/`, found the same way), for data cooked from source by code | if scenes stored file paths, every later milestone would touch them (handles, cooked data by id, versioned packages); with keys only the resolver changes (milestone 24). No `--assets` option yet: nobody needs it before distribution. `target/` is ignored by git, cloned into every worktree and cleaned by `cargo clean` |
| **Startup loading** (D7): blocking on disk is allowed only before the first frame; once frames run, no frame waits for disk or network (CONVENTIONS 9) | startup always loads something (configuration, fonts, first UI, fallback assets); loading on a thread now would bring pop-in and timing-dependent captures for no gain before milestone 7 |
| **First textures generated by code** (D4): deterministic test patterns written as PNG by an ignored test, checked by a normal test to decode to the generator's pixels; every asset listed with source and license in `assets/README.md` (a test enforces it) | original, ours and reproducible, and they exercise the real file loading path; they are test patterns, not the game's art (decided before milestone 15) |
| Transient `Depth32Float` depth | maximum precision, ready for reversed-Z; on Apple GPUs it lives only in tile memory |

## 3. Architecture

### Crates

| Crate | Role | Status |
|---|---|---|
| `rol-protocol` | client/server messages; no network, no rendering, no rules | skeleton |
| `rol-client` | window, renderer, scene, input, camera, UI; modules in layers `render` < `debug` < `scene` < `app` (CONVENTIONS 7.1) | milestone 8 |
| `xtask` | automation: `cargo xtask check` (formatting, clippy, tests, architecture rules), `cargo xtask accept` (GPU acceptance tests) | in use |
| `rol-world` | map and cell format, heights, the `height(x, z)`, `normal(x, z)` and `gradient(x, z)` queries and the ground raycast over the loaded cells of a region, the grid of cells and the streaming rings, the horizon map and min/max pyramids (no GPU, no file IO, no threads) | milestone 8 (horizon map, pyramids) |
| `rol-sim` | shared deterministic rules (a functional core, `glam` and `rol-world` only, no `png`): the tick, walking on the ground (any `rol_world::Ground`), later formulas | milestone 7 (walking on a region) |
| `rol-assets` | cooker (glTF to the game format, LODs, HLOD), registry by id | planned (milestone 9) |
| `rol-server` | the game domain (DDD with a rich model): spaces, aggregates, AoI, authoritative rules | planned (milestone 12) |
| `rol-infrastructure` | server executable: network, protocol ↔ domain translation, persistence, loop | planned (milestone 12) |
| editor | editing mode (`egui`) inside the client; a module of `rol-client` or its own crate, decided in milestone 19 | planned (milestone 19) |

Each crate's role, style and allowed dependencies are in `docs/CONVENTIONS.md`, section 4, and are checked by
`cargo xtask arch`. Summary: nothing but the client depends on the renderer; the client never depends on the
server; `rol-server` knows no network, database or protocol.

### Spaces, regions and standalone maps

- A **space** is an authoritative simulation over a map, with AoI by cell.
- **Overworld region** = a persistent space over a large map, streamed on the client.
- **Standalone map** (dungeon, interior, closed city) = a small space, instanced on demand or shared, loaded
  whole on the client behind a loading screen.
- Transition = portal: the server moves the player to another space and the client shows the loading screen.
- Border between regions: hidden behind a pass (canyon, bridge) or a short loading screen.

### MMO architecture (proposals, to be validated in the milestones shown)

**Service topology** (milestones 12, 20, 21 and 22). All are built from `rol-server` (domain) and
`rol-infrastructure` (adapters). In milestone 12 everything runs in a single process; services split apart as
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

**Network, tick and area of interest** (milestones 12 and 13)
- The server simulates at 20 ticks/s; the client renders at 60+ fps interpolating between states (~100 ms
  behind) and predicts only its own movement.
- State goes out 10 to 20 times per second, only for entities inside the AoI (~150 m), quantized (position in
  centimeters, angles in 16 bits) and as a difference from the last acknowledged state.
- Events (damage, skill, item) are reliable; position may be unreliable (the next state replaces it). This
  guides the choice of transport.
- Terrain view distance (kilometers) and the AoI (~150 m) are different things: far away only the static world
  shows.

**Persistence and economy** (milestone 21)
- Equipment items are **instances with a unique id** (refining, gems and durability live on the instance);
  stackable items have a quantity.
- Economic operations (trade, shop, mail, picking up a drop) are **atomic transactions**: everything happens or
  nothing happens. A server crash in the middle can neither duplicate nor lose anything.
- Player checkpoint periodically (1 to 5 min), when changing spaces, on logout and right after transactions.
- An economy audit log (who, what, from where, to where, when).
- Writes happen off the tick thread (an asynchronous queue, like the reference's `AsyncPlayerPersistQueue`).

**Security** (milestones 12 and 21)
- Passwords with a strong hash (argon2), token sessions with expiry, no secrets in the repository.
- Encrypted traffic (TLS; QUIC already includes it).
- A message rate limit per connection; an invalid or over-the-limit message disconnects.
- Every client intent is validated by the domain (range, cooldown, item ownership, speed).
- GM permissions by role; every GM command goes to the audit log.

**Operations and observability** (milestones 12 and 24)
- Metrics per space: tick duration (average and worst), players, entities, bandwidth per player, memory; an
  alert when the tick goes over budget.
- Structured logs with player and space ids; crash reports.
- GM commands from milestone 12 (teleport, spawn, heal, kick); ban and inspect later.
- Server configuration in a file, no recompiling; data tables reloadable during development.
- One space crashing does not take the others down (separate processes).

**Data versions and distribution** (milestones 12 and 24)
- The handshake checks the protocol version **and** the hash of the data tables; if they differ, the client
  must update.
- Assets in versioned packages; a launcher downloads only what changed (milestone 24).

**Threads and memory** (milestones 7 and 12)
- Client: rendering and input on the main thread; asset loading and decoding in a thread pool; network on its
  own thread.
- Server: each space simulates on a single thread (deterministic, no locks in the domain); network and
  persistence are asynchronous in `rol-infrastructure`.
- Assets accessed through reference-counted handles (milestone 9; milestone 7's ids are never reused and removed
  explicitly); cells that leave the rings are unloaded; a fixed GPU memory budget for textures and meshes, with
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
- **Objects**: each mesh arrives from the cooker with its LOD chain; each cell has an HLOD (all static objects
  merged and simplified) for when it is far; distant trees become impostors.
- **Culling**: by frustum on the CPU first, on the GPU later; instanced draws.
- Cell loading runs on another thread and never stalls the frame (milestone 7: a pool of loader threads, an upload
  cap of one cell per frame, registration by priority).

### Map (authoring and export)

Authored only in the game's own format, in cells. Export produces, per cell, the lightweight data the server
needs: heights and collision, navmesh, zones, spawns, interactive objects. Changing an area = re-exporting only
those cells, with a version. At first the heightmap comes from procedural generation or an external tool; our
own editor arrives in milestone 19.

**Producing content is the real bottleneck** of a 64 km² world made by one person. So the world is born from
**rules**: terrain and biomes generated procedurally, vegetation, rocks and details scattered automatically by
biome, slope and altitude rules. Manual work goes to what matters (cities, dungeons, points of interest) and to
touching up what was generated. The rules are versioned data, and generation is deterministic (same seed, same
world).

**Navigation**: monsters move with A* pathfinding on a grid over the heightmap (slope and obstacles mark blocked
cells) from milestone 14; a navmesh only if the grid is not enough.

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
and damage numbers. Technology to be decided before milestone 14 (section 5). Every visible text is a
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
| Network under bad conditions | bots with simulated latency, jitter and loss (150 ms, 2%); prediction converges | no |
| Economy | property tests: no sequence of operations creates or destroys items or money outside the rules; a crash in the middle of a transaction duplicates nothing | no |
| Load | 300 to 500 bots against one space; tick within budget | no |
| Shaders | validate the WGSL with `naga` in a test, without opening a window | no |
| Milestone acceptance | `cargo xtask accept`: GPU tests named `acceptance_...` render offscreen and check pixels at projected positions, one per `[accept]` criterion of the spec (from milestone 3) | yes |
| Renderer | draw into an offscreen texture, read the pixels back and compare against a reference image (golden image) with tolerance | yes |
| Performance | the stress scene without a window, measuring ms per frame against the budget | yes |

Rules (the normative ones are in `docs/CONVENTIONS.md`, sections 2, 6 and 11):
- `cargo xtask check` must always pass before closing a milestone (it lints macOS, Windows and Linux); the
  GitHub workflow runs the tests natively on all three when started by hand.
- Fixed time step and seeded random numbers in the simulation, so it is deterministic.
- Record a match's inputs and replay them in a test to catch combat bugs.
- Property tests (for example with `proptest`) for invariants: damage never makes health negative, a player
  never walks through a wall.
- Load bots (200 to 500 fake clients) against the server as soon as it exists.
- Golden images only for stable renderer milestones (terrain, shadows), not for everything.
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
      triangles (8 km in view, where milestone 7 showed 500 m). The integrated M1, the weakest target, is not
      measured yet
- [ ] 9. **Asset cooker** (the `rol-assets` crate: glTF to the game format, LOD chain) + instanced props with
      culling.
      *Notes from milestone 7*: the cooker writes milestone 7's cell format (adding sections for props and their
      LODs) and decides compression and GPU formats; mip streaming (D9) needs per-level storage; the generator
      leaves the client's binary once the cooker writes the cells; **reference-counted asset handles are built
      here** (D8 (b)), for meshes, materials and textures shared by props, with deduplication by key, loading
      states and dependencies (a material holding its textures); the loader pool's generic jobs load props too.
      *Notes from milestone 8*: the cooker writes the horizon map with the cells (D2), and a baked color map for the
      far terrain (D3 (b)) if the stress scene finds the far fragments expensive; the terrain's normal maps (built on
      the loader threads today, D7 (b)) may be cooked instead (D7 (c)), possibly as BC5. Heights are never
      block-compressed: BC4 is lossy and would break both "the ground is the drawn triangle" and the crack-free
      decimation (expert review). Writing the cooked files with `sync_all` costs about 3 s of the first cooking
      of 1 024 cells (0.1 s without it); a cache could skip it
- [ ] 10. **Per-cell HLOD, impostors and alpha-tested foliage**; the world stress scene becomes routine.
      *Note from milestone 8*: the terrain's nodes are the first candidates for GPU culling and indirect draws; a
      texture array of cell slots (milestone 8, D6 (b)) makes the whole terrain one draw (one layout for both
      sources already, so only the renderer changes)
      *Note from milestone 4*: with the 4× MSAA already in place, alpha-to-coverage is the way to draw
      alpha-tested foliage; its mips must preserve alpha coverage, which is the cooker's job
- [ ] 11. **Cascaded shadows**
      *Note from milestone 8 (expert review)*: the terrain in the shadow pass uses the same selection (the same
      center and ranges) with the light's frustum, or the geometry casting shadows differs from the drawn one
      (acne); `scene::lod` already takes the frustum and the center apart

### Phase 3: minimal MMO (ROSE style)

- [ ] 12. **Networking**: protocol with the chosen codec and transport + a minimal server (`rol-server` and
      `rol-infrastructure`, with the layer graph between the domain modules checked by `xtask`) + a bot client
      and the first end-to-end test; basic server metrics and minimal GM commands; a handshake with the
      protocol version and the data hash; two players see each other walking.
      *Notes from milestone 7*: the server reads the same cell files (`rol_world::Cell::decode` with
      `with_splat: false`); a missing or bad cell is a fatal error on the server, never flat ground; a GM
      teleport waits for the destination's ring, as the client's startup does
- [ ] 13. **Authoritative movement** with client-side prediction and reconciliation + AoI by cells; tests with
      simulated latency and loss.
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
- [ ] 14. **Combat against a monster**: click to target, auto-attack, health, death, a simple drop, basic AI with
      pathfinding (A* on a grid over the heightmap); a HUD with texts as localization keys, damage numbers and a
      selection circle (decal).
      *Note from milestone 5*: line of sight can use `rol-world`'s raycast (a segment: `[t_min, t_max]`)
      *Notes from milestone 6*: the A* grid marks blocked squares with `rol-sim`'s slope rule (`is_walkable` on the
      triangle's gradient), so monsters and players agree; a square is blocked if either of its triangles is
      steep, more conservative than the player, which is acceptable. Monsters walk with the same function at
      their own speed (`Movement` carries it). The game interface must take a click before it becomes a walk.
      Whether players get pathfinding: an open question (section 5)

### Phase 4: looking like a game

- [ ] 15. **Character** with GPU skinning, animation with events, equipment in sockets.
      *Note from milestone 8*: remote characters beyond 80 m stand on the 1 m ground while the terrain is drawn
      morphing (see milestone 13's note)
      *Notes from milestone 6*: the capsule is replaced by the skinned character (mesh origin at the feet, as the
      capsule's); the head height the camera aims at comes from the skeleton; facing and turning start here (the
      server sends angles); the provisional numbers of `DESIGN.md` section 4 (speed, size, camera) are revisited
      with the character's proportions (section 14); hide or fade the character when the chase camera pulls in
      closer than about 1 m
- [ ] 16. **Effects**: GPU particles with a budget, HDR, tonemapping and bloom, AoE decals.
      *Note from milestone 8*: a physically based sky and aerial perspective (milestone 8, D9 (c), D10 (c)) need HDR
      and tonemapping; the sky's and fog's colors, and the ambient light, may then come from one atmosphere model
- [ ] 17. **Skills and items**: casting, cooldown, effect as a compact event; item table, inventory with
      instanced items (unique id), equipping changes the visuals.
      *Note from milestone 6*: speed buffs (for example 0.5 m per tick at 10 m/s) call for checking the slope
      along the tick's segment (the raycast's DDA, stopping exactly at the border) instead of only at its end
      point, which lets a move cut across a steep triangle's corner
- [ ] 18. **Audio**: music, sound effects, positional sound, footsteps and impacts triggered by animation events

### Phase 5: content and an MMO world

- [ ] 19. **Editor and procedural generation** (`egui`): terrain and biomes generated by rules, automatic scattering
      of vegetation and rocks; sculpt, paint and touch up; place spawns; export cells.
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
      averaged splat; mountains taller than 256 m need a larger step in the cells and the horizon map alike
- [ ] 20. **Standalone maps**: a dungeon with a portal and a loading screen, an instance per party; the directory
      service and player transfer between spaces.
      *Note from milestone 7*: the startup path "ask for the ring and wait" (`Streamer::load_ring_now`) becomes
      "wait for the ring behind a loading screen" for portals
- [ ] 21. **Accounts and persistence**: login and character selection, database, checkpoints, atomic economic
      transactions and the audit log
- [ ] 22. **ROSE systems**, each as its own milestone when its turn comes: NPC and shop, party, chat, quests, trade,
      classes (jobs), refining and gems, elements, clan; the social service across spaces
- [ ] 23. **Second region** and the transition between regions.
      *Note from milestone 8*: a region's edge seen from afar is designed (a pass, PLAN 3), not only fogged
- [ ] 24. **Operations**: deploying the services, a launcher that updates assets, monitoring, a load test with
      500 bots and a closed play session with real people.
      *Note from milestone 7*: cells are always read through a `CellSource` (the streaming tests' fake loader is
      that seam), so loose files can become packages without touching the streamer

### Research and polish (when the stress scene or the game asks for it)

- Nanite-style cluster LOD (only with a measured reason and confirmed Metal support)
- Water with reflections and waves; dense grass with wind; day and night cycle; weather
- Graphics quality levels; highlighting the selected target (outline). *From milestone 8*: R0 and the fog's
  density, falloff and end are data, the seeds of quality settings
- Picking far away (milestone 8): the mouse ray has no ground beyond the loaded cells; a raycast against the
  horizon map's ground (`HorizonMap::ground`, 8 m heightmaps) could let a click far away walk towards it
- On macOS winit 0.30.13 delivers the click that focuses an inactive window (`accepts_first_mouse` is `true` by
  default), so focusing the window makes the character walk (milestone 6; polish, when it bothers)

## 5. Open questions

| Question | When to decide | Current leaning |
|---|---|---|
| GPU timelines in the profiler | when a profiler integration supports our wgpu | until then GPU time comes from our own timestamp queries (supported on the owner's M1 Pro at pass level) |
| Mesh simplification in the cooker | milestone 9 | `meshopt` (bindings to meshoptimizer), to be discussed |
| GPU-compressed texture formats and their container | milestone 9 | BC7 for colors (sRGB), BC5 for normal maps (the terrain's too, milestone 8), BC4 for masks (never heights: lossy, milestone 8's expert review), encoded offline by the cooker, in KTX2 or a container of our own. Candidate encoders in the crates.io index (not evaluated): `intel_tex_2` 0.5.0, `texpresso` 2.0.2; `basis-universal` 0.3.1 brings a C++ build |
| Where the cooked format's types live | milestone 9 | `rol-client` may not depend on `rol-assets` (CONVENTIONS 4), yet it reads what the cooker writes: either the client depends on `rol-assets` with the heavy encoders behind a feature, or a small crate holds only the format, as `rol-protocol` does for the network. The mip generator moves as it is; `TextureData` is needed by both sides |
| Normal maps and the material model | before milestone 9 | the terrain's part is answered (milestone 8, D7 (b): a normal map per cell and for the horizon map, `Rg8Snorm`, built on the loader threads); for props, having normal maps changes the cooked vertex format (tangents, MikkTSpace in the cooker) and the cooked material, both defined in milestone 9; deciding after the cooker means re-cooking everything. The stylized look may not need them |
| How materials are bound for GPU-driven rendering | milestones 9 and 10 | texture arrays (`texture_2d_array`) work everywhere; binding arrays ("bindless") exist on all three wgpu 31 backends, on Metal with MSL 3.0 and Tier 2 argument buffers, which Apple Silicon has |
| Network codec and transport | milestone 12 | `postcard`; QUIC (`quinn`, which brings encryption and both reliable and unreliable messages) or TCP+UDP |
| Granularity of the area of interest (raised by milestone 5's expert review) | milestone 13 | with 256 m cells an AoI of the 3 × 3 cells around a player covers 768 × 768 m, about 8 times the ~150 m circle, so about 8 times more replicated entities, which threatens the ~10 KB/s per player target. Leaning: the AoI has its own granularity (a 32 to 64 m grid, or a distance filter after finding the cell); "AoI by cells" (section 2), "the same cell serves the server (AoI)" (section 3) and the glossary's "area of interest" would then read "the same grid of cells for content; the AoI uses a finer grid or a distance filter" |
| Movement replication: snapshots or walk events (raised by milestone 6's expert review) | milestone 13 | movement is a pure function of (position, goal, starting tick, ground), so the server could send "walks from P to G at tick T" and remote clients simulate it with `rol-sim`, as ROSE does; may cut bandwidth well below snapshots at 10 to 20 Hz, important for the ~10 KB/s per player target |
| Pathfinding for players (milestone 6) | milestone 14 | players walk straight and stop at steep ground today; with the A* grid of monsters, clicking behind a cliff could walk around it |
| Whether the server loads a whole region or only the cells near players (raised by milestone 7) | milestone 12 | every cell of an 8 km region as `f32` heights is about 1 024 x 264 KB = 270 MB (half keeping the 16-bit samples); the client's rings and `LoadedCells` already handle a partial set |
| Async runtime for `rol-infrastructure` | milestone 12 | `tokio` |
| Structured logs and server metrics | milestone 12 | `tracing` for logs; metrics to be discussed |
| Format of the data tables (items, skills, monsters, drops) | milestone 14 | versioned RON or CSV, validated by tests, with its hash in the handshake |
| Localization format and first languages | milestone 14 | key → text files per language (for example Fluent); first languages to be decided (Portuguese and English are the natural candidates) |
| Audio crate | milestone 18 | `kira` or `rodio`, to be discussed |
| Authentication | milestone 21 | argon2 for passwords, session tokens with expiry |
| Hosting and deployment of the servers | milestone 24 | to be discussed (server on Linux) |
| Renderer tests in CI, without a GPU | when there are golden images | Lavapipe (software Vulkan) on Linux |
| ECS for the client's scene (the server is decided: no ECS) | when the scene grows (milestones 9, 10 or 15) | only if it measurably helps; standalone `bevy_ecs` or `hecs` |
| Layers between the modules of `rol-server` (the graph, like the reference's) | milestone 12 | start from the reference's graph, without the cycles (the `Space` orchestrates) |
| Game interface technology | before milestone 14 | `egui` for the game too at first (draggable windows are its strength), once `egui-wgpu` supports our wgpu; reassess later |
| Server database | milestone 21 | SQLite to begin with (atomic transactions already cover the economy); Postgres if the services move to separate machines |
| Repository license | now (the repository is public) | without a license the code is visible but all rights reserved; choose one (permissive such as MIT/Apache-2.0, or keep all rights reserved) |
| `cargo-deny` (dependency licenses, banned crates, security advisories) | when assets and the server arrive | an external tool, to be discussed |
| Art style and source of assets | before milestone 15 | original content; Blender pipeline to glTF |
| Plan B trigger | always | if phase 2 stalls for weeks, swap the render crate for Bevy |

## 6. Lessons from roseonline-like (`~/Dev/Repositories/roseonline-like`)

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
- Apple Silicon Mac (M1 Pro); Rust through `brew install rustup` (keg-only); PATH set in `~/.zprofile`.
  The Rust version comes from `rust-toolchain.toml` (1.100.1); rustup installs it on the first build.
- Pinned versions: Rust 1.100.1, `wgpu 31` (31.0.1), `winit 0.30` (0.30.13), `glam 0.34` (0.34.3),
  `bytemuck 1` (1.25.2), `naga 31` (31.0.1, tests only), `font8x8 0.3.1`, `png 0.18.1`, `profiling 1.0.18`, and with the
  `profile-with-puffin` feature only `puffin_http =0.17.0` (on `puffin 0.20`, the same as `puffin_viewer 0.23.0`).
- CI: `.github/workflows/check.yml` runs `cargo xtask check` on Linux, macOS and Windows, **only when started by
  hand** (GitHub "Actions" tab, "Run workflow"). The targets for the other platforms are listed in
  `rust-toolchain.toml`, so rustup installs them automatically.
- Run: `cargo xtask check` (the single gate), `cargo xtask accept` (GPU acceptance tests) and
  `cargo run -p rol-client` (left click on the ground: walk there; left drag: turn the camera; wheel: zoom; `F`:
  character, main scene, overview around the origin, far view; `M`: mipmaps off and on; `G`: outline the steep
  ground; `C`: outline the cells near the character, green loaded, orange loading; `L`: tint the terrain by level
  of detail; the overlay shows the ground point under the mouse, the character's position, tick and cell, the
  cells' and the horizon map's memory and the terrain's nodes per level); logs with `RUST_LOG=debug`. Without a
  window: `cargo run -p rol-client -- --frames <N> --capture <file.bmp> [--character | --far | --overview]
  [--walk-to <x>,<z>] [--no-mipmaps] [--lod-tint]` (frames of 1/60 s, a tick every third). Generated
  textures: `cargo test -p rol-client regenerate_textures -- --ignored` after changing their generator. The test
  region (32 x 32 cells and its horizon map) is cooked into `target/cooked/region/` by the client itself before its
  first frame (missing cells, or cells of another `GENERATOR_VERSION`, judged by their headers); raise that version when the region's generator changes, and run
  `cargo test -p rol-client no_slope_of_a_32_by_32_region -- --ignored` to check its slopes. Worktrees of merged
  pull requests: `cargo xtask worktree --prune`. Profiler:
  `cargo run -p rol-client --features profile-with-puffin`, then `puffin_viewer`.
- Study material: `docs/vertex-matrix.html` (an interactive vertex × matrix page).
- Repository: `git@github.com:daviarimateia93/rol-v2.git` (SSH, public), branch `main` protected by the ruleset "protect main"; commits use the GitHub noreply e-mail.
