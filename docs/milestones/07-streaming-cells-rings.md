# Milestone 7: streaming cells in rings

Status: Done (2026-12-24, PR #16)

## Goal

The world stops being one cell. The owner walks the character across a **region** of terrain made of many 256 m
cells, and never sees a loading screen or a stall: the cells around the character are read from disk and prepared
on **loader threads**, appear before the character gets near them, and the ones left far behind are **unloaded**,
so memory stays bounded and is shown in the overlay (a **budget** of 64 MiB, D6). Neighbor cells meet without
cracks or seams in the lighting, and the character, the chase camera and the mouse cross cell borders as if the
ground were one piece. Each cell is a file in a **versioned cell format** that `rol-world` reads (the server will
read the same files in milestone 12), and the GPU data of an unloaded cell is freed and can never be named again
(ids that are never reused, D8; counted handles come with milestone 9). A debug key (`C`) outlines the cells and
their state, so the rings can be watched as they move.

## Scope

Where the code goes (CONVENTIONS 4 and 7.1): the region's grid, the cell format, the region-level ground queries
and the choice of which cells to load in **`rol-world`** (data and pure functions, no IO, no threads; its role in
CONVENTIONS 4 already says "map and cell format"); the walking rule's ground in **`rol-sim`**; in `rol-client`, the
loader threads, reading files and the per-frame hand-over in **`app`** (a new `app::streaming`, next to
`app::assets`, which already reads files: IO and threads are the application's), the cells' presentation (meshes,
instances, debug outlines) in **`scene::terrain`**, unregistering and memory accounting in **`render`**, and the
overlay's lines in **`debug::stats`**. This spec is written against milestone 6 as built (pull request #14, branch
`m06-walking-terrain`): `rol_world::Heightmap` with `height`, `gradient`, `flat_normal`, `normal` and a raycast over
`[t_min, t_max]`; `rol-sim`'s `Movement::step(&Heightmap)` whose every query goes through one private function,
`ground_at`; `Scene::ground: Heightmap` read by the character, the chase camera (`ChaseCamera::follow`), the mouse
ray, the `G` lines and the ground marker; one terrain registered before the first frame
(`Registrar::add_terrain`, `TerrainData` = mesh + layer array + splat map) and drawn through
`RenderFrame::terrains: &[TerrainInstance]`, which already takes several cells; the test cell's generator in
`app::generated_terrain` and its two committed PNG files.

1. **The region's grid** (D1; milestone 5's note: "decide where cells sit in a region"): `rol-world` gets integer
   **cell coordinates** and the rule that places a cell: its corner is its index times 256 m (milestone 5, D1:
   256 m at 1 m spacing, 257 × 257 samples, edge samples duplicated), and a point belongs to the cell whose
   **half-open** square `[corner, corner + 256 m)` contains it (milestone 5's note: the single cell is closed on its
   edges today); the index comes from `floor`, never from truncating towards zero, which would make the cell at 0
   511 m wide (expert review). The region's own outer edges on the +x and +z sides are **closed**, as the single
   cell's are today, so the last row and column of samples have ground (found by the planner review). A region has
   an extent in cells, written in its manifest (D12); the test region is 8 × 8 cells, indices −4 to 3 (D2). The
   region is centered on the origin and cell (0, 0)'s corner is at the origin (D1 (a)): cell `(i, k)` covers
   `[256 i, 256 (i + 1))` in x and `[256 k, 256 (k + 1))` in z.
2. **The cell format** (D3; roadmap: "versioned cell format"; CONVENTIONS 8: "every file format has a version
   number and a loading test"): one file per cell, encoded and decoded by pure functions of `rol-world` (it
   interprets bytes and never opens files: milestone 5, D4), our own uncompressed binary format (D3 (a)): a header with a magic tag, the format version,
   the cell's signed `i32` coordinates, samples per side, the height step as a power-of-two exponent, the cell's
   base as an integer number of steps, the cell's minimum and maximum height (they clip the raycast and give the
   cell's box for culling) and the source's stamp; then **tagged sections** (a tag, a length, the payload) that a
   reader may skip (the server needs no splat map): the cell's heights (little-endian 16-bit) and its splat map
   (8-bit RGBA). Heights use the **compact encoding** milestone 5
   left for this milestone (its note on D2): one **global step** (1/256 m, the test cell's) and an **integer base
   per cell**, both exact, never a (min, max) range per cell, which would decode the duplicated edge samples to
   different heights and open cracks; with 16 bits at 1/256 m a cell spans 256 m of height, so the encoder refuses
   a cell whose heights do not fit (expert review). Bad bytes (wrong magic, unknown version, truncated data, sizes
   that do not match, coordinates other than the file's) are a `Result` with a descriptive error, never a panic
   (CONVENTIONS 10).
   The heights carry a **one-sample border** (D4 (a)): 259 × 259 samples, the cell's 257 × 257 plus one ring of its
   neighbors' samples, so every edge normal is a central difference identical in both cells; the ground queries
   answer on the 257 × 257 core.
   **A region manifest** (D12 (a)): one small versioned file read by the same reader, with the extent in cells, the
   cell size, samples per side, the spacing, the global height step, the source's stamp (the generator's version and
   seed) and the keys of the layer set; every cell's header is checked against it, it tells "outside the region"
   from "a missing cell", and it marks the cooked cells of D2 (b) as out of date.
3. **The ground of a region** (`rol-world`; milestone 6's note: "walking across a cell's border needs a
   region-level height and slope query"): a type holding the cells loaded now, by coordinate, that answers
   `height`, `gradient`, `normal` and `raycast` over the whole region with the same meaning as `Heightmap`'s: the
   point's cell is found by the half-open rule, then the cell's own query answers. On a border both cells give the
   same height (the duplicated samples); the gradient there is the one of the cell the half-open rule picks, so the
   query has one answer everywhere, as `Half::of` does inside a cell. A point in a cell that is not loaded, or
   outside the region, has no ground (`None`), as outside a heightmap today. The **region-level raycast** walks
   the cells in order along the ray and keeps it watertight across borders: the "height above the ground" carried
   from piece to piece inside a cell (milestone 5, D11) is carried across cell borders too, or a ray touching the
   ground exactly on a border could slip between two cells (milestone 5's note); it keeps the `[t_min, t_max]`
   interval and skips cells that are not loaded. Normals on a cell's edge come from the border samples (D4 (a)). Its name is **not**
   `Region`: the glossary's region is the whole map a space simulates, and this type holds only the cells loaded
   now (expert review). Proposed for the glossary, which a new concept enters first (CONVENTIONS 1 and 14), for the
   owner to approve with the scope: **loaded cells** (`LoadedCells`), "the cells of a region in memory now, which
   answer the ground queries"; **cell coordinate** (`CellCoord`), "a cell's integer position in its region's
   grid"; **ring** (`Ring`), "the cells within a distance of a center, loaded and kept as a unit of streaming".
4. **Walking on the region** (`rol-sim`; milestone 6's note): `ground_at` and the steps take the region's ground
   instead of one `&Heightmap` (a concrete type or a small trait both implement, the implementer's choice, so the
   existing tests on one heightmap keep working). The rule does not change: a tick that would end where there is no
   ground (outside the region, or in a cell not loaded) does not move the character and clears its goal. The
   client never lets that happen near the character (item 8 loads its cells before the first frame and the rings
   keep them loaded).
5. **The test region's content** (D2; milestone 5, D3: generated by our own seeded code): the test cell's generator
   becomes the test region's: its noise is evaluated at **world** sample positions, so the hills continue across
   borders and the duplicated edge samples, the border samples of D4 (a) and the splat map's duplicated edge texels
   (milestone 5's note) come out identical in both neighbors. Two conditions found by the expert review: what the
   generator does to the whole cell today (`hill_heights` lowers every hill by one factor until the steepest
   triangle is under 48°) becomes **one constant factor**, never computed per cell (neighbors would disagree on
   their edge) nor over the region (its size would change every height, and one cell could not be regenerated
   alone), chosen so a 32 × 32 region stays under the generator's limit, with a test; and the noise's lattice
   coordinates become **signed** (`div_euclid`, `rem_euclid`), since `lattice_noise` takes `u32` and wrapping
   negative positions would put a cliff near x = −128. Each cell is then a function of world positions only. The
   cooked files (D2 (b)) live in a subdirectory of `target/` (for example `target/cooked/region/`: ignored by git,
   cloned into every worktree, cleaned by `cargo clean`), reached through a **second root** next to `asset_root()`,
   resolved the same way; a missing cell, or one stamped by another generator version, is generated before the
   first frame; the files are written atomically (a temporary file, then a rename), since parallel tests and two
   sessions may generate at once, and generating in the client puts the generator (today `#[cfg(test)]`) in the
   binary until milestone 9's cooker writes the cells: a temporary exception to milestone 5's D3, behind a single
   entry point in `app`. The flat area at height 0 around the origin and the hills of milestones 5 and 6 stay where
   they are if the generator can reproduce them (the chase camera's acceptance test walks to one of them); if not,
   the tests that depend on a particular hill are re-pointed by design. The constant factor's bound is proved
   without generating a 32 × 32 region in every check (about 67.6 million samples at the client's opt-level 1): from
   the noise's maximum gradient (its octave weights and lattice sizes), which does not depend on the region's size,
   or on a sample of cells (planner review). The cells replace the test cell's two PNG files (`assets/terrain/heightmap.png` and
   `splat-map.png`, removed) and the PNG path of `app::assets::load_terrain` (replaced by the cell reader); the
   layers stay PNG textures. Every asset file stays listed in `assets/README.md` (the test that enforces it is
   milestone 4's).
6. **Rings** (D5; PLAN 3: "only what is near is loaded"): a pure function in `rol-world` that, from a center point,
   the radii of D5 and the cells loaded now, says which cells to load (nearest first) and which to unload. A cell is
   loaded within the load radius and unloaded only beyond a larger unload radius (**hysteresis**), so walking back
   and forth over one border does not load and unload the same cell every few seconds. The rings are a circle in meters centered on the character (D5): load
   within 500 m, unload beyond 600 m (16 to 32 cells, at most 56.3 MiB and 4.2 million triangles). The streamer keeps
   a cell's two products apart (its ground data for the queries and its drawn data), even though they load together
   now, since milestone 8 gives them different radii (expert review). Only the
   near ring exists in this milestone: the middle ring (mesh LOD and HLOD) and the far one (low-resolution terrain)
   need milestones 8 and 10.
7. **Loading on threads** (D7; roadmap: "loading in a thread pool"; CONVENTIONS 9: "once frames are running, no
   frame waits for disk or network"): `app::streaming` sends each wanted cell to a small pool of **loader threads** (our own `std::thread`s, no
   new dependency, D7 (a)),
   which read its file, decode it (`rol-world`), and build its mesh vertices (`scene::terrain::terrain_mesh`, made
   per cell); the frame thread collects finished cells without ever waiting (a non-blocking receive), registers
   them with the renderer at most a few per frame (an **upload cap**, one cell per frame to start, a constant the pull request measures;
   D7 (i)), and unregisters the cells the rings drop.
   Finished cells are registered **by priority** (distance to the center, then coordinates), never in order of
   arrival, so what is drawn does not depend on the threads' scheduling (expert review). A request for a cell
   already loading is not sent twice, and a cell dropped while loading is discarded when it arrives. A cell that
   fails to load (missing or bad file), or whose loader thread panics, is logged with an error naming the file and
   becomes **no ground** (D14 (b)): treated as not loaded and drawn as missing, and no wait (startup, captures) can hang on it (expert review). The pool takes generic
   jobs (a job in, a result out), the cell its first use, so milestone 9 reuses it.
8. **Startup** (milestone 4, D7: blocking on disk is allowed before the first frame): `Session::new` loads the
   cells of the ring around the spawn point before the first frame, on the same path (asking the pool and waiting),
   and registers the whole ring regardless of the upload cap, so the character always starts on loaded ground;
   streaming then takes over.
9. **Cells in the renderer** (milestone 5's notes): a terrain registration is split into what cells **share** and
   what each cell **owns**. Shared: one **index buffer** for every cell (they all have the same triangles,
   `Heightmap::triangles`) and the **layer array** (one for all the cells using the same four layers, today all of
   them). Owned: the vertex buffer, the splat map and the cell's uniform. That leaves about 1.76 MiB of GPU memory per
   cell instead of 4.6 MiB (vertices 66 049 × 24 B = 1.51 MiB, splat map 257² × 4 B = 0.25 MiB; the 1.5 MiB index
   buffer and the 1.3 MiB layer array once). The renderer learns to **remove** a cell's data and to account for its
   GPU memory by kind (textures, meshes, terrain layers, terrain cells), computed from the sizes it uploads. A
   removed id never names another cell's data (item 10).
10. **Ids that cannot go stale** (D8 (b); roadmap: "asset handles"): the renderer's ids are never reused (monotonic,
    the simplest, or generational, the implementer's choice), so a removed id is detected and never draws another
    asset; the streamer removes a cell's data explicitly. Reference-counted handles move to milestone 9, where props
    share meshes and materials, with the requirements the expert review listed (deduplication by key, loading
    states, dependencies such as a material holding its textures); wgpu already keeps GPU resources alive until the
    GPU is done with them. Render data stays plain (CONVENTIONS 7.1, rule 1): `RenderFrame` carries copyable ids.
11. **The memory budget** (D6; roadmap: "a memory budget"; milestone 4's note: "texture memory in the statistics
    overlay comes with this milestone's budget", its D9): the streamer keeps the terrain cells' GPU memory under a
    budget of **64 MiB** (D6 (a)), counted in logical bytes uploaded (wgpu 31 has no allocator report on Metal, so
    this is the measure common to the three platforms): loads go nearest first; when the next load would go over the
    budget, cells beyond the load radius are unloaded first, farthest first; if the ring itself does not fit, its
    farthest cells are not loaded and a warning is logged once; and the overlay shows, as developer text, the cells loaded and loading, the terrain
    cells' memory against the budget, and the memory of textures, terrain layers and meshes, for example
    `cells: 21 loaded, 2 loading (37.0 / 64 MiB); textures 1.0 MiB, layers 1.3 MiB, meshes 0.1 MiB`, plus the
    character's cell coordinate.
12. **Seeing the cells**: a debug key (`C`, off by default, like `G`) outlines on the ground the borders of the
    cells near the character, in one color for loaded cells and another for cells still loading, with milestone 3's
    immediate-mode lines (the same pieces-that-follow-the-ground technique as the mouse marker), so the owner sees
    the rings move as the character walks.
13. **Every consumer on the region**: the character (`scene::character`), the chase camera's ray (`ChaseCamera`),
    the mouse ray and its marker, the `G` lines and the overlay read the region's ground instead of one heightmap
    (`Scene::ground` changes type); the extract phase builds one `TerrainInstance` per loaded cell every frame, in a
    reused buffer, each placed at its cell's corner (texture coordinates stay cell-local, milestone 5, D8; the cell
    size is a multiple of every repeat length, so the tiling continues across cells).
14. **Captures stay deterministic** (D10): the verification mode and the acceptance tests run the same streaming
    code, and a capture is the same image every run (milestone 3's `acceptance_capture_is_the_same_every_run`)
    (D10 (a)): a capture frame waits for every job in flight, then registers in item 7's priority order under the
    same upload cap as the window, frame by frame; the window never waits. `--walk-to` keeps working across
    borders.
15. **Recording**: the pull request records the decisions in `docs/PLAN.md` (including the plan's "World and LOD"
    rows, section 3's "Threads and memory", PLAN 2's "Logical asset keys" row (D2 (b) adds a second root for
    cooked data), and PLAN 7's `regenerate_terrain` instruction), writes D10's exception into CONVENTIONS 9 ("the
    verification mode may wait"), with the test that the window's path never blocks (CONVENTIONS 15), records that
    reference-counted asset handles move to milestone 9 (D8), adds the glossary terms of item 3 (CONVENTIONS 14), and updates
    `assets/README.md` for D2.

## Out of scope

- Terrain LOD, the middle and far rings, distance fog that hides the ring's edge, sky: milestone 8. Until then the
  world visibly ends where the loaded cells end.
- Culling cells outside the view: CDLOD culls per node in milestone 8; here every loaded cell is drawn, and the pull
  request measures the GPU time (CONVENTIONS 9: optimize with measurements).
- Streaming texture mip levels by distance (D9 (a)), GPU-compressed formats and compressed cooked data: milestone
  9's cooker.
- Reference-counted asset handles: milestone 9 (D8 (b)).
- Props, collision, navmesh, zones and spawns inside cells (PLAN 3, "Map"): the cell format is versioned so they can
  be added (milestones 9, 14 and 19).
- Different layer sets per cell (biomes) and a layer index map: milestone 19 (milestone 5, D6 (b)); every cell uses
  the same four layers here, although the shared layer array is ready for more than one set.
- The server loading the region (milestone 12) and the area of interest (milestone 13; its granularity is an open
  question of PLAN 5).
- Editing cells and exporting them (milestone 19); standalone maps loaded whole behind a loading screen (milestone
  20); a second region and the transition between regions (milestone 23); a launcher downloading cells (milestone
  24).
- Seams of the debug views: the overview and the far view stay as they are (the overview still looks at the origin,
  which the spawn's ring covers).

## Decisions needed before starting

Each decision lists the options with the facts behind them and the drafter's recommendation, then the views of the
later agents and the owner's choice. Facts checked on 2026-12-21 against the code of pull request #14 (branch
`m06-walking-terrain`), the committed test cell's files and the crates.io index; the expert review
(`game-architect`, 2026-12-21) checked the index again, wgpu 31.0.1's sources, the cell counts and `f32` rounding
with scripts. D12 and D13, and D7's option (iii), were raised by the expert review; D14 and D11's option (e) by the
planner review. Sizes in MiB are 2^20 bytes.

- **D1. Where cells sit in a region** (answered 2026-12-24) (milestone 5's note: "is the region's origin a corner or its center;
  integer cell coordinates, corner = index × 256 m; milestone 5 centered one cell on the origin by hand"). The
  target region is 8 × 8 km, 32 × 32 cells (PLAN 1). Positions are `f32` local to the region (PLAN 2): the spacing
  between representable values is 0.49 mm at 4 096 m and 0.98 mm at 8 192 m.
  - **(a) The region centered on the origin, cell (0, 0)'s corner at the origin**: cell `(i, k)` covers
    `[256 i, 256 (i + 1))` in x and `[256 k, 256 (k + 1))` in z, with signed indices (-16 to 15 for 8 km);
    coordinates stay within ±4 096 m (the best `f32` precision for the size); the rule is the usual one (World
    Partition and most grids: `floor(x / 256)`). The origin and the test objects then sit on the corner shared by
    four cells, and the spawn (9, 0, 13) inside cell (0, 0), 9 m and 13 m from that corner (corrected by the expert
    review: the first draft put the spawn on the corner), so crossing a border is a few steps away; the test cell,
    centered on the origin today, is cut into four quarters of new cells (the generator works in world positions,
    item 5, so its hills can stay where they are).
  - **(b) The region's corner on the origin**: unsigned indices (0 to 31), coordinates 0 to 8 192 m, simpler indexing
    (no negatives), half the precision at the far edge; the test objects and the spawn sit at the region's corner,
    with nothing on two sides, unless they move (which changes milestones 3 to 6's acceptance tests).
  - **(c) The origin at the center of cell (0, 0)**: corner = 256 i − 128, so the test cell keeps exactly its place
    (its corner (-128, -128)); a region centered on the origin then has an odd number of cells per side (31 or 33,
    not 32), and every cell corner carries the half-cell offset.
  - **Recommendation: (a)**: the conventional grid, the best precision, signed indices that cost nothing in Rust,
    and the first border is a few steps from the spawn, where it is easiest to test.
  - **Expert view** (`game-architect` review, 2026-12-21): **keep (a)**: the conventional grid; (c) spreads the
    half-cell offset through the code forever, and (b) only gains "no negatives", which costs nothing in Rust. The
    `f32` spacing (0.488 mm from 4 096 m, 0.977 mm from 8 192 m) was verified. Two things the draft missed: the
    cell index must come from `floor`, never truncation (`as i32` would make cell 0 511 m wide; a test at
    x = −0.5); and the local coordinate `x − corner` is exact (Sterbenz's lemma) in every cell except cell −1 of
    each axis, where `x + 256` rounds for x in (−128, 0) (33% of random points inexact, about 30 µm). Harmless for
    the game (client and server compute the same thing), but it breaks two tests as the draft wrote them (the
    region against one uncut heightmap "exactly", and walking "bit for bit"): the uncut heightmap must have its
    corner at (0, 0) and the test's cells indices ≥ 0, or the test uses a tolerance; the raycast keeps its
    tolerance (1e-4) as today. (The tests are now written that way.)
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both, who agree: (a). The usual grid, the best `f32` precision, and the first border a few steps from the spawn; the `floor` rule and the exact-local-coordinate caveat are already in scope and tests.
  - **Owner's choice** (2026-12-24): the expert view: (a), the region centered on the origin, cell (0, 0)'s corner at the origin, indices from `floor`.
- **D2. The test region: its size and where its cells come from** (answered 2026-12-24) (milestone 5, D3 generated the test cell
  by our own seeded code and committed it as PNG, checked by a test against the generator). Measured on the
  committed test cell: one cell in the format of D3 is about 398 KB uncompressed (heights 259² × 2 B with D4's
  border, splat map 257² × 4 B); compressed by zlib (level 9) about 171 KB (heights 111 KB, splat 60 KB; the test
  cell has a flat area, so real cells may compress less); its two PNG files are 114 KB. Git stores files
  zlib-compressed and keeps every committed version forever. Sizes: **8 × 8 cells** (2 km): 25 MB on disk, about
  11 MB per committed version; **32 × 32** (8 km): 408 MB, about 175 MB. For the rings to show anything, the region
  must be larger than the loaded set (D5: about 21 to 28 cells within 500 to 600 m).
  - **(a) Commit a small generated region** as cell files under `assets/` (for example 8 × 8 cells), checked by a
    test against the generator, as today: the client only reads data (milestone 5, D3), no new mechanism; every
    change to the generator commits another ~11 MB to the history.
  - **(b) A cooked region, not committed**: the cells are generated by code into a directory ignored by git (the
    client generates any missing or out-of-date cell before using it, or a command does it once), so the region can
    be any size up to 8 km at no cost to the repository; the source of the world is the generator's code and seed,
    as the editor's data will be in milestone 19, and the files are what the cooker (milestone 9) will write. Costs:
    a cache to invalidate (a generator version in the header), the asset listing test told to skip that directory,
    and the first run or a clean checkout spending a few seconds generating. The directory (for example
    `target/cooked/region/`, as the expert view below suggests) sits outside the asset root, so it is reached through
    a **second root** next to `asset_root()`, resolved the same way (logical keys, `std::path`), and PLAN 2's
    "Logical asset keys" row is extended (found by the planner review).
  - **(c) Generated at run time on the loader threads, no files**: the Minecraft way; the format is then exercised
    only in tests, and the loading path the server and the cooker need is not.
  - **Recommendation: (b)**, with an **8 × 8 cell** (2 km) region for now (the size a constant, so the stress scene
    can grow it to 32 × 32 later): cooked data belongs out of the repository, the region can grow to the real size
    to measure streaming, and the files on disk are read exactly as committed ones would be. (a) is the simpler
    choice if the owner prefers committed files and accepts the history growth.
  - **Expert view**: **keep (b), 8 × 8 cells, with four conditions** the draft did not state. Cooked data does not
    belong in the repository: with (a) every generator change writes about 11 MB more into a public repository.
    (1) The slope factor must not depend on the region's size: computed over the region, growing it from 8 × 8 to
    32 × 32 would change every height (the chase camera test's hill included), and one missing cell could not be
    regenerated alone; use a **constant**, chosen once so a 32 × 32 region stays under 48°, with a test, so every
    cell is a local function of the world position (also good for generating in parallel and for milestone 19's
    editor). (2) The noise needs **signed** lattice coordinates: `lattice_noise` takes `u32`, and with
    `(w + 128) as u32` for w < −128 the value wraps near 2³², then `(cx + 1) % u32::MAX` does not return to 0: a
    discontinuity (a cliff) near x = −128; a version with `div_euclid` and `rem_euclid` reproduces today's hills bit
    for bit (with the same factor), so keeping the hills is feasible. (3) The files go in a subdirectory of
    `target/`: already ignored by git, cloned into every worktree by `cargo xtask worktree` (so agents do not
    regenerate), cleaned by `cargo clean`; writes must be **atomic** (a temporary file, then `rename`), since
    `cargo xtask check` and `accept` run tests in parallel and two sessions can generate at once. (4) A cost the
    draft does not list: the generator is `#[cfg(test)]` today, and generating in the client puts it in the binary,
    against milestone 5's D3 ("the client only reads data"); accept that explicitly as **temporary** (generation
    happens before the first frame, which may block, and goes away when milestone 9's cooker writes the cells),
    cheap to swap with a single entry point in `app`. (Conditions (1) and (2) are now in scope item 5.)
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: (b), 8 × 8 cells, with the expert's four conditions (now in scope item 5). Committing ~11 MB per generator change into a public repository is the cost the owner would feel; cooked data in `target/` is what milestone 9's cooker writes anyway.
  - **Owner's choice** (2026-12-24): the expert view: (b), a cooked region of 8 × 8 cells outside git (`target/`), with a constant slope factor, signed noise, atomic writes and the generator in the client's binary only until milestone 9.
- **D3. The cell format** (answered 2026-12-24) (roadmap: "versioned cell format"; PLAN 2: `rol-world` interprets bytes and never
  opens files, the server must not carry an image decoder; PLAN 3, "Map": export produces per cell what the server
  needs, heights and collision, navmesh, zones, spawns).
  - **(a) Our own binary format, uncompressed, in sections**: a header (a magic tag, the format version, the cell's
    coordinates, samples per side, the height step and the cell's integer base), then **tagged sections** (a tag,
    a length, the payload: little-endian 16-bit heights, then 8-bit RGBA splat texels); a reader skips the sections
    it does not need (the server needs no splat map) and a later version adds sections (props, navmesh) without
    breaking the layout. Encoded and decoded by `rol-world` with no dependency (the standard library's
    `from_le_bytes`). About 398 KB per cell; reading 21 cells is about 8 MB, a few milliseconds from an SSD.
  - **(b) (a) compressed** (deflate): about 171 KB per cell, through `miniz_oxide` (0.8.9 and 0.9.1 are already in
    `Cargo.lock`, pulled by `png`), a **new direct dependency** to discuss, and decompression would sit in the
    client and the server, before `rol-world` sees the bytes (CONVENTIONS 4 lets `rol-world` depend only on `glam`).
  - **(c) Two PNG files per cell plus a small manifest**: compressed for free with the `png` crate already used, but
    `rol-world` could not read them, and the server would have to carry an image decoder (PLAN 2 rules that out).
  - **Recommendation: (a)**: no dependency, one reader shared by the client, the server, the cooker and the tests,
    and room to grow. Compression and GPU formats are the cooker's (milestone 9, PLAN 5), and with D2 (b) the size
    on disk costs the repository nothing. If D2 is (a), (b) weighs more.
  - **Expert view**: **keep (a) and reframe**: our own binary format in tagged sections is right and compression is
    the cooker's (`miniz_oxide` 0.9.1, the latest in the index, depends on `adler2`; CONVENTIONS 4 lets `rol-world`
    depend only on `glam`). Small things to decide now: **a region manifest** (now D12); **header fields**: `i32`
    coordinates (signed, D1), the base as an integer **in steps** and the step as a power-of-two exponent, so
    exactness comes from the construction and not from a convention, the cell's **minimum and maximum height**
    (they clip the raycast without scanning the data and give the cell's box for culling), and the source's stamp;
    and **a relief limit per cell**: with a 1/256 m step and 16 bits a cell spans only **256 m** of height (Unreal,
    with its default Z scale of 100, spans −256 to 256 m, about 7.8 mm per step, per Epic's documentation), so the
    writer must refuse a cell beyond it with an error; a note for milestone 19 (mountains): the step is in the
    header, so changing it later is only re-cooking.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow the expert: (a) reframed. The header fields cost a few bytes and settle exactness, culling bounds and cache invalidation now, before any file exists to re-cook.
  - **Owner's choice** (2026-12-24): the expert view: (a), our own uncompressed binary format in tagged sections, with signed `i32` coordinates, the base in steps, the step as a power-of-two exponent, the cell's minimum and maximum height and the source's stamp in the header, and the writer refusing a cell spanning more than 256 m of height.
- **D4. How cells share their edges for normals** (answered 2026-12-24) (milestone 5's note: "border samples, reading the
  neighbor, or a normal map made by the cooker, which sees the whole region; the choice depends on milestone 8,
  D1"). Today a vertex normal on the cell's edge is a **one-sided** difference (`Heightmap::sample_normal`), so two
  neighbors give the shared edge's vertices different normals and the lighting shows a seam along every border; the
  splat rules evaluated at the edge samples (slope) can disagree too. Milestone 8's D1 (CDLOD or clipmaps; PLAN 5
  leans to CDLOD) is not decided yet.
  - **(a) A one-sample border in the cell's data**: the file stores 259 × 259 heights, the cell's 257 × 257 plus one
    ring of its neighbors' samples, so every edge normal is a central difference, identical in both cells; a cell is
    self-contained (no load order, no rebuilding when a neighbor arrives); about 2 KB more per cell. The border is
    written by the generator now and the cooker later, which both see the whole region. The ground queries ignore the
    border (they answer on the 257 × 257 core).
  - **(b) Read the loaded neighbor**: edge normals are recomputed, and the cell's vertex buffer uploaded again, when
    a neighbor arrives; until then, and at the edge of the ring, they stay one-sided. Load-order dependent, so a
    capture's lighting depends on what is loaded.
  - **(c) A normal map per cell, baked offline**: the shader reads normals from a texture instead of the vertices;
    resolution-independent, which a terrain LOD needs anyway (a coarse LOD's vertex normals are wrong), but it
    changes the terrain shader and pipeline, and belongs with milestone 8's LOD and milestone 9's cooker.
  - **Recommendation: (a)** now: the smallest change that removes the seam, deterministic, and compatible with both
    of milestone 8's options; (c) may replace it in milestone 8 if the LOD asks for it (a note for the plan).
  - **Expert view**: **keep (a), with conviction**: the choice that best protects milestone 8. In a typical CDLOD the
    heights go into a texture read by the vertex shader and the normals are computed there from the neighbors,
    which is exactly what a one-sample border provides; a normal map baked by the cooker ((c)) comes from the same
    bordered heights too. It costs 2 064 B per cell (259² − 257² = 1 032 samples of 2 B, verified). A test worth
    having: the edge normal is identical **bit for bit** in both cells, which needs the same operand order in the
    central difference.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: (a). It removes the lighting seam deterministically and is what milestone 8's CDLOD reads.
  - **Owner's choice** (2026-12-24): the expert view: (a), a one-sample border (259 × 259 heights), edge normals identical bit for bit in both cells.
- **D5. The rings: shape, radii and center** (answered 2026-12-24) (PLAN 3: "streaming rings: near, full cells"). Only the near ring
  exists here (item 6), and until milestone 8 it is also the view distance of the terrain. A cell counts as "within
  R" when its nearest point is within R meters of the center; the number of such cells is about
  `(256² + 4 × 256 R + π R²) / 256²` on average over the center's position: about 14 cells at 384 m, 21 at 500 m,
  28 at 600 m, 65 at 1 000 m. The count depends on where the center is inside its cell (counted by the expert
  review): at 500 m from 16 to 23 cells, at 600 m from 25 to **32**. Each cell is 131 072 triangles, all drawn (no
  culling before milestone 8) and about 1.76 MiB of GPU memory (item 9). At 5 m/s a cell is crossed in 51 s, so a
  500 m radius gives the loader about 100 s of warning.
  - **The shape**: **(a) a circle in meters** (fewest cells for a given view distance) or **(b) a square of cells**
    (for example 5 × 5, loaded within 2 cells and kept within 3: up to 49 cells, 86 MiB).
  - **The radii**: load within L, unload beyond U > L (hysteresis). For example **L = 500 m and U = 600 m** (16 to
    32 cells loaded, at most 56.3 MiB and 4.2 million triangles; corrected by the expert review, the first draft gave
    the averages, 21 to 28 cells, as the range), or L = 384 m and U = 512 m (about 14 to 22 cells on average).
  - **The center**: **the character** (the game: the server's area of interest is a player's too), or the active
    camera (the developer views, such as the overview, would then stream what they look at).
  - **Recommendation: a circle, L = 500 m, U = 600 m, centered on the character**: about the "detailed objects up
    to ~500 m" of PLAN 1's targets, inside D6's budget, and the developer views keep looking at the origin, which the
    spawn's ring covers. The GPU time is measured in the pull request on the owner's machine; the radii are one
    constant each.
  - **Expert view**: **keep**: a circle, L = 500 m, U = 600 m, centered on the character, with the counts corrected
    (above: with hysteresis up to 32 cells, 56.3 MiB, 4.2 million triangles). Measure on PLAN 1's target, the
    **weakest machine** (an integrated M1), not only the M1 Pro, or at least record the gap; the cheap way out if
    the measurement asks for it is the radius (a constant) or per-cell frustum culling on the CPU, about 30 lines
    from the box in the header (D3). For milestone 8: the set the ground queries need (character, mouse, server) and
    the set drawn will have different radii and resolutions, so design the streamer with the two products of a cell
    kept apart, even if they load together now.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: a circle, 500 / 600 m, on the character, with the corrected counts; the weakest machine's measurement is already an `[owner]` criterion.
  - **Owner's choice** (2026-12-24): the expert view: a circle in meters centered on the character, load within 500 m, unload beyond 600 m (up to 32 cells, 56.3 MiB, 4.2 million triangles); measured on the weakest machine too, or the gap recorded; the streamer keeps a cell's ground data and drawn data apart for milestone 8.
- **D6. The memory budget** (answered 2026-12-24) (roadmap: "a memory budget (cells that leave the rings are unloaded)"; PLAN 3: "a
  fixed GPU memory budget for textures and meshes"). Only terrain cells are loaded and unloaded in this milestone;
  the scene's textures (three of 256 × 256, about 1 MiB with mipmaps), the terrain's layer array (1.3 MiB) and the
  meshes are loaded at startup and never freed.
  - **(a) A GPU budget in bytes for terrain cells**, counted from what is uploaded (item 9), for example **64 MiB**
    (36 cells): loads go nearest first; when the next load would go over the budget, the cells beyond the load radius
    are unloaded first (farthest first); if the ring itself does not fit, its farthest cells are not loaded and a
    warning is logged once. The overlay shows it (item 11). Textures and meshes are counted and shown, not limited.
  - **(b) A number of cells** instead of bytes: simpler, but it says nothing once cells differ in size (props in
    milestone 9) and is not the "memory budget" the plan names.
  - **(c) Measure and show only**, no limit yet: the ring's radii already bound the memory; the budget comes with
    the stress scene.
  - **Recommendation: (a), 64 MiB**: the number is one constant, covers D5's recommendation with room (at most 32
    cells, 56.3 MiB), and the mechanism is what later milestones extend to textures (mip streaming) and props.
  - **Expert view**: **keep (a), 64 MiB**, knowing that with D5's radii (at most 56.3 MiB) **the budget never limits
    in practice**: the policy is exercised only by tests. Accepted because it is small and is what the plan names.
    To record: the count is **logical bytes** uploaded, not what the driver really takes (alignment and padding of a
    257-wide texture); in wgpu 31 `Device::generate_allocator_report` is implemented only on DX12 and Vulkan and
    returns `None` on Metal (verified in wgpu-hal 31), so logical bytes are the only measure common to the three
    platforms; and real memory is freed late, since wgpu keeps a resource alive until the submission using it
    finishes.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: (a), 64 MiB, knowing it never limits with these radii and is exercised by tests; logical bytes are the only measure common to the three platforms.
  - **Owner's choice** (2026-12-24): the expert view: (a), a budget of 64 MiB of logical bytes uploaded for terrain cells.
- **D7. The loader threads and the upload to the GPU** (answered 2026-12-24) (roadmap: "a thread pool"; PLAN 3: "asset loading and
  decoding in a thread pool"; CONVENTIONS 12: a new dependency only after discussion). The work per cell is reading
  about 400 KB (usually already in the system's file cache, well under a millisecond), decoding it and building
  66 049 vertices with their normals (CPU work): a few milliseconds per cell, to be measured in the pull request
  (corrected by the expert review: the first draft said "mostly waiting on the disk"). The owner's machine has 10
  cores. On native backends wgpu's `Device` and `Queue` can be used
  from any thread.
  - **The pool**: **(a) our own, a few `std::thread`s** (for example 2) taking jobs from a shared queue
    (`std::sync::mpsc` with the receiver behind a `Mutex`, or one channel per thread) and returning results on a
    channel the frame thread drains with `try_recv`; no dependency, about a hundred lines and their tests. **(b)
    `rayon`** 1.12.0 (with `rayon-core` 1.13.0, `crossbeam-deque` 0.8.8, `crossbeam-epoch` 0.9.21,
    `crossbeam-utils` 0.8.23, `either` 1.19.0; every `rust-version` at most 1.80, checked in the crates.io index): a
    work-stealing pool made for splitting CPU work, not for blocking reads, and five new crates. **(c)
    `crossbeam-channel`** 0.5.17 (already in `Cargo.lock`, but only under the `profile-with-puffin` feature) for a
    channel several threads can receive from: one new direct dependency for what a `Mutex` does.
  - **The upload**: **(i) on the frame thread, at most a few cells per frame** (for example one cell, 1.76 MiB): the
    renderer stays single-threaded and the cost per frame is bounded and measurable; **(ii) on the loader threads**
    (`create_buffer_init` and `write_texture` from there): no upload cost on the frame thread, but the renderer's
    registry becomes shared between threads; **(iii) the GPU buffers and textures created on the loader threads,
    only registered on the frame thread** (raised by the expert review): no upload cost on the frame thread and no
    shared registry.
  - **Recommendation: (a) and (i)**: no dependency, the simplest model that keeps every frame free of waits, and the
    upload cap is a constant the pull request measures (the frame's CPU and GPU time with and without a cell
    arriving).
  - **Expert view**: **keep (a) + (i)**, with three additions. Verified: `Device` and `Queue` are `Send + Sync` on
    native platforms (`#[cfg(send_sync)]`, wgpu 31.0.1), and rayon's chain matches the index. (1) **Register by
    priority, not by arrival**: with an upload cap per frame, registering in arrival order makes the image depend on
    the threads' scheduling (see D10). (2) A **panic in a loader thread** becomes an error and flat ground, and
    never hangs the capture's or the startup's wait (the channel's disconnection signals it). (3) A **generic pool**
    (job in, result out), with the cell as its first use, is cheap and milestone 9 reuses it. If spikes appear, the
    cheap way out is option (iii), which the first draft missed. (The first two are now in scope items 7 and 14.)
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: (a) + (i) with the expert's three additions (in scope items 7 and 14); no new dependency, and (iii) stays the way out if spikes appear.
  - **Owner's choice** (2026-12-24): the expert view: (a) our own pool of `std::thread`s with generic jobs, (i) the upload on the frame thread under a cap, registering by priority, and a loader's panic surfacing as an error that never hangs a wait.
- **D8. What an asset handle is now** (answered 2026-12-24) (roadmap: "asset handles"; PLAN 3: "assets accessed through
  reference-counted handles"; milestone 4's note: "`MaterialId` and `TextureId` are opaque so they can become
  handles"). Today ids are indices given in registration order and nothing is ever removed. Once cells are removed,
  an id kept by mistake could name the data of another cell registered later in the same slot. In this milestone
  each cell's own data has exactly one owner (the streamer); the only shared asset that comes and goes is the layer
  array, held by every cell that uses it (all of them, today).
  - **(a) Generational ids in the renderer and reference-counted handles above it**: an id is a slot and a
    generation, so a stale id is detected and never draws another asset; a handle (in `app`, or wherever the
    implementer places it within CONVENTIONS 7.1) counts its holders and, when the last one drops it, queues its id
    for removal, which the renderer applies at the next prepare phase; cells hold a handle to their own data and one
    to their layer array. Render data keeps plain ids.
  - **(b) Generational ids and explicit removal only**: the streamer removes a cell's data itself; reference counting
    waits until an asset really has several owners that come and go (milestone 9's props sharing meshes and
    materials). Less code now; the roadmap's "handles" become ids that cannot go stale.
  - **(c) Reference-counted handles everywhere, in the render data too** (Bevy's model, a handle dropped on any
    thread signals the renderer): one model for every asset, but `RenderFrame` would carry handles instead of plain
    copyable ids, against CONVENTIONS 7.1, rule 1.
  - **Recommendation: (a)**: what the roadmap and PLAN 3 name, at its smallest: two kinds of assets use handles
    (terrain cells and layer arrays), tested on their own, and the textures, materials and meshes of the startup
    scene keep their ids until something unloads them. (b) is the trim if the owner wants a smaller milestone
    (D11).
  - **Expert view**: **change to (b)**, and move counted handles to milestone 9. The draft says reference counting
    protects the shared layer array, removed only with its last cell: that **never happens in this milestone** (one
    layer set, alive for the whole session), so it would be machinery tested for a case the program does not have.
    And wgpu already counts references to GPU resources and delays their destruction until the GPU is done (verified
    in wgpu-core 31: a `TextureView` holds an `Arc<Texture>`, a bind group holds `Arc`s, submissions keep resources
    alive): freeing safely is not what a handle buys. The right handle design depends on milestone 9 (deduplication
    by key for props sharing meshes and materials, loading states, dependencies such as a material holding
    textures); doing it now risks getting the API wrong. Ids that cannot go stale fix this milestone's real bug:
    generational ids work, and **monotonic ids never reused** are simpler still and just as safe. Record in the plan
    that "asset handles" move to milestone 9, with these requirements.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow the expert: (b), departing from the drafter's (a). Nothing shared is unloaded in this milestone and wgpu already delays freeing GPU resources, so counted handles would be untested machinery; their design depends on milestone 9's props.
  - **Owner's choice** (2026-12-24): the expert view: (b), ids that are never reused (monotonic, the simplest, or generational, the implementer's choice) and explicit removal by the streamer; reference-counted handles move to milestone 9, with the requirements the expert listed.
- **D9. Streaming texture mip levels** (answered 2026-12-24) (PLAN 3: "a fixed GPU memory budget for textures and meshes, with
  mipmap levels loaded according to distance"; milestone 4's notes: wgpu 31 has no sparse textures, so streaming a
  mip means recreating the texture with more or fewer levels, or limiting sampling with a view's `base_mip_level`,
  and rebuilding the material's bind group; cooked storage should make each level addressable, smallest first, as
  KTX2 does). Today's textures are seven 256 × 256 test patterns (the three of the materials and the four layers),
  about 2.3 MiB with mipmaps.
  - **(a) Not in this milestone**: nothing to gain with today's textures, and the per-level storage it needs is the
    cooker's (milestone 9); the memory accounting of item 9 and the budget of D6 are where it plugs in. A note for
    milestone 9 or 10.
  - **(b) In this milestone**, with the textures' levels in separate files: exercises the mechanism early, on
    textures too small to show any effect.
  - **Recommendation: (a)**.
  - **Expert view**: **keep (a)**: nothing to gain with 256² textures; wgpu-types 31 has no sparse resources
    (verified). A note for milestone 9 or 10.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: (a).
  - **Owner's choice** (2026-12-24): the expert view: (a), not in this milestone; a note for milestone 9 or 10.
- **D10. Captures with loader threads** (answered 2026-12-24) (milestone 3's verification mode, "a verification mode that renders
  frames to a BMP file for agents" (PLAN 4), is how an agent sees the result; milestone 3's
  `acceptance_capture_is_the_same_every_run` requires the same image every run; CONVENTIONS 9: no frame waits for
  disk once frames run). With threads, what is loaded at a given frame depends on timing.
  - **(a) In captures, each frame waits for the cells it asked for** before it is drawn (a capture is not real time,
    so the wait costs nothing visible); the window never waits. Same code path, deterministic images. CONVENTIONS 9
    gets the exception written ("the verification mode may wait"), with a test that the window's path never blocks.
  - **(b) Captures load synchronously on the frame thread** (no loader threads in captures): deterministic, but the
    threaded path is then never exercised by a capture or an acceptance test.
  - **(c) No special case**: captures race the loaders, and the repeatability test fails at random.
  - **Recommendation: (a)**.
  - **Expert view**: **keep (a), with adjustments**: registration in a **deterministic order** (distance, then
    coordinates), or the upload cap makes the capture depend on the order of arrival; a capture frame waits for
    **every job in flight**, not only "the ones it asked for"; a failure or panic in a loader thread must not hang
    the wait; and the region generated concurrently by parallel tests (D2, condition (3)). (Now in scope items 7 and
    14.)
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: (a) with the expert's adjustments (in scope items 7 and 14).
  - **Owner's choice** (2026-12-24): the expert view: (a), a capture frame waits for every job in flight, registration in a deterministic order, no hung wait on a failed or panicking loader; the window never waits.
- **D11. Trimming the scope** (answered 2026-12-24). Fifteen scope items with a file format, region queries and a region raycast, a
  generator change, threads, handles, a budget and renderer changes put this milestone at least at milestone 5's and
  6's size, the upper end of one pull request.
  - **(a) Keep the whole scope.**
  - **(b) Handles as generational ids only** (D8 (b)).
  - **(c) Budget measured and shown, not enforced** (D6 (c)).
  - **(d) No cell outlines** (item 12): the overlay's counts only.
  - **(e) Split into two milestones (or two pull requests)** (raised by the planner review; a roadmap change, the
    owner's call): **7a, a region from the versioned format, all loaded at startup**: items 1 to 5, 8 (synchronous,
    every cell of the small test region), 9 (the shared index buffer and layer array) and 13, with D1 to D4, D12 and
    D14; the owner sees the character walk across seamless borders, and the format, the region queries and the
    raycast are reviewed on their own. **7b, streaming on threads**: items 6, 7, 10 to 12 and 14, with D5 to D10 and
    D13; the owner sees the rings load and unload under the budget. Each ends in something visible; the trims (b) to
    (d) still apply to 7b.
  - **Recommendation: (e)**, changed from the first draft's (a) after the planner review: the trims (b) to (d) are
    small, while the weight is in two independent halves (the data and its queries; the threads and the streaming
    state), each about the size of milestone 6, and the split boundary is clean (7a's startup load is the path 7b's
    loader reuses). If the owner prefers one milestone, (b) is the trim worth making.
  - **Expert view**: **change to (b)**, consistent with its view of D8; the rest fits: the budget and the cell
    outlines (`C`) are small and give something to see. (Given before option (e) existed.)
  - **Synthesis** (the agent working with the owner, 2026-12-24): the owner chose the expert's view, given before option (e) existed: one milestone, trimmed only by D8 (b). The drafter's split (e) would give two smaller reviews; the expert's single milestone keeps the format, the queries and the streaming tested together. Either fits the owner's pace; this spec follows (b).
  - **Owner's choice** (2026-12-24): the expert view: (b), one milestone with the whole scope except reference-counted handles (D8 (b)).
- **D12. A region manifest** (answered 2026-12-24) (raised by the expert review). As drafted, the region's extent, the cell size,
  the samples per side, the spacing and the height step are constants of the client, so "outside the region" and "a
  missing cell" are told apart only by code. The server (milestone 12) also needs the extent, milestone 8's far ring
  needs a height pyramid of the whole region, and D2 (b) needs a stamp of the generator's version and seed to know
  when the cooked cells are out of date.
  - **(a) A versioned region manifest**, one small file read by the same `rol-world` reader as the cells: the extent
    in cells, the cell size, samples per side and spacing, the global height step, the source's stamp (the
    generator's version and seed), and the keys of the layer set; the cells' headers are checked against it.
  - **(b) Constants in code for now**, the manifest with the cooker (milestone 9) or the server (milestone 12).
  - **Recommendation: (a)**: small (a header-only file with the cells' own reader), it makes the cache of D2 (b)
    checkable in one place, and it is the file the server and milestone 8 will need anyway.
  - **Expert view**: (raised it) **in this milestone**: without it, "outside the region" and "a missing cell" are
    client constants; it is small, and the natural place for milestone 8's height pyramid.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: (a), small, and what the cooked cache, the server and milestone 8 all need.
  - **Owner's choice** (2026-12-24): the expert view: (a), a versioned region manifest in this milestone.
- **D13. Cracks from camera-relative rounding** (answered 2026-12-24) (raised by the expert review, by reasoning, not measured).
  Each cell is drawn relative to the eye (milestone 3's camera-relative rendering): a vertex on a shared edge is
  `256 + fl(corner_A − eye)` in one cell and `fl(corner_A + 256 − eye)` in the other, which can differ by about one
  ulp (about 3e-5 m at 300 m; the comment of `relative_to_eye` says the subtraction "is exact", which is not true in
  general). With 4× MSAA that can leave isolated samples showing the background along a border, and make
  `acceptance_cells_meet_without_cracks` fail now and then.
  - **(a) Fix it by construction now**: a **render origin** snapped to a grid (for example 1/1024 m), the remainder
    carried by the view matrix, so `corner − origin` and `+ 256` are exact.
  - **(b) Only if the crack test shows it**: the acceptance test samples every pixel along the borders (with partial
    background detected, as the criterion says), so a wide crack would show there; otherwise a note for the plan.
    The planner review points out that slivers of about 3e-5 m are far below a sample's footprint, so a passing GPU
    test is weak evidence that none exists.
  - **Recommendation: (b)**: the error is below a pixel's footprint at every distance the ring draws, and the
    acceptance test is the measurement; (a) is a contained change in `render::viewpoint` if it is needed, with a
    `[check]` that `corner − origin` and `+ 256` are exact.
  - **Expert view**: (raised it) **in this milestone if the crack test shows the problem; otherwise a note in the
    plan**; the fix by construction is cheap.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: (b); the fix by construction is contained in `render::viewpoint` if the crack test asks for it.
  - **Owner's choice** (2026-12-24): the expert view: fixed in this milestone only if the crack test shows it; otherwise a note in the plan.
- **D14. What a cell that fails to load becomes** (answered 2026-12-24) (raised by the planner review). Milestone 5 turned a bad
  heightmap into flat ground at height 0, for a single cell with no neighbors. Inside a region that is a height
  jump at the cell's border: `may_enter` (`rol-sim`) judges only the destination triangle's gradient, so a flat cell
  at 0 m next to 30 m hills lets the character step 30 m up or down in one tick, against `DESIGN.md` section 3 ("a
  cliff is a wall both ways"), and the mesh shows a gap along that border.
  - **(a) Flat ground at height 0**, as today: no hole in the world, but a cliff the walking rule does not see and a
    visible gap.
  - **(b) No ground**: the cell is treated as not loaded (`None`), which composes with item 4's rule (the character
    stops at its edge, its goal cleared) and is drawn as missing (the background shows through); the error names the
    file. At the spawn, `Movement::standing` returns `None`, so the startup fails with that error, as a missing spawn
    cell should.
  - **(c) Retry, or keep the last good data** of that cell: covers a transient read failure; a bad file stays bad.
  - **Recommendation: (b)**: honest (a missing cell looks missing), consistent with the walking rule and with the
    server, which treats a missing cell as fatal (the expert review's note for milestone 12); bad cooked data is a
    bug to fix, not to hide.
  - **Expert view**: not asked (raised by the planner review after the expert review); its note for milestone 12
    says the server must treat a missing cell as a fatal error, never flat ground.
  - **Synthesis** (the agent working with the owner, 2026-12-24): the expert was not asked; its note for milestone 12 (a missing cell is a fatal error on the server, never flat ground) points to (b), which the owner's "follow the expert everywhere" is read as. Flat ground (a) would be a cliff the walking rule does not see.
  - **Owner's choice** (2026-12-24): (b), no ground, read from the expert's note for milestone 12 (the expert gave no view on this decision): a cell that fails to load is treated as not loaded and drawn as missing, with an error naming the file; a missing spawn cell fails the startup.

## Acceptance criteria

Each criterion is tagged with how it is verified (`docs/milestones/README.md`). The milestone is done when
`cargo xtask check` and `cargo xtask accept` pass and the owner ticked the `[owner]` items.

- Seen from the overview, where four cells meet at the origin, every pixel along the projected cell
  borders whose ground query hits (skipping the test objects' and the text's pixels, as milestone 5's tests do)
  shows terrain with no pull towards the background compared with its neighbors off the border, so a crack covering
  even one of the four MSAA samples is caught: no crack between cells.
  `[accept: acceptance_cells_meet_without_cracks]`
- After a scripted walk from the spawn to a point in a neighbor cell, seen from the character view, the capsule
  stands on the ground at the goal (the position read from the capture equals the simulation's goal and lies on the
  region's `height(x, z)`), and the pixels on its axis show its lit color.
  `[accept: acceptance_character_walks_across_a_cell_border]`
- Milestones 3 to 6's acceptance tests still pass (the ground query they read becomes the region's, by design; a
  test that depends on a particular hill is re-pointed by design only if the generator cannot keep it, item 5):
  `[accept: acceptance_axes_are_drawn]`, `[accept: acceptance_boxes_surround_the_cubes]`,
  `[accept: acceptance_debug_text_is_drawn]`, `[accept: acceptance_msaa_smooths_edges]`,
  `[accept: acceptance_far_view_renders_the_far_cube]`, `[accept: acceptance_capture_is_the_same_every_run]`,
  `[accept: acceptance_depth_cuts_at_the_ground]`, `[accept: acceptance_texture_is_upright]`,
  `[accept: acceptance_srgb_texture_is_decoded]`, `[accept: acceptance_mipmaps_smooth_the_distant_ground]`,
  `[accept: acceptance_terrain_matches_the_ground_query]`, `[accept: acceptance_terrain_shows_its_layers]`,
  `[accept: acceptance_terrain_is_lit_by_its_normals]`, `[accept: acceptance_character_stands_on_the_ground]`,
  `[accept: acceptance_chase_camera_sees_past_the_hill]`
- A cell encoded and decoded gives back the same heights (bit for bit) and splat texels; a file of another version,
  with a wrong magic, truncated, with sizes that do not match or with other coordinates is refused with a
  descriptive error; heights use one global step and an integer base per cell, a cell whose heights do not fit
  in 16 bits is refused by the encoder; the header carries signed coordinates, the base in steps, the step's
  exponent, the cell's minimum and maximum height and the source's stamp. `[check: rol-world cell format tests]`
- On a region of several cells, `height`, `gradient` and `normal` agree exactly with one heightmap holding the same
  samples (cornered at (0, 0), cells of indices ≥ 0, where local coordinates are exact), including on borders and at
  a corner shared by four cells, with the half-open tie rule; a point just below 0 (x = −0.5) is in cell −1; a point
  in a cell not loaded or outside the region has no ground; the two cells of a border give its samples
  the same normal, bit for bit. `[check: rol-world region query tests]`
- The region's raycast finds the same hits (within the raycast tests' tolerance) as one heightmap holding the same
  samples for many seeded rays, is
  watertight across borders (rays along a border line, through a corner shared by four cells, grazing the ground
  exactly on a border), keeps `[t_min, t_max]`, and passes over cells that are not loaded.
  `[check: rol-world region raycast tests]`
- The rings load the cells within the load radius, nearest first, keep cells until they are beyond the unload
  radius, never ask for a cell outside the region, and walking back and forth over a border does not unload and
  reload a cell. `[check: rol-world ring tests]`
- Walking across a border gives exactly the same states, bit for bit, as walking on one heightmap holding the same
  samples (cornered at (0, 0), as above); a tick that would end in a cell not loaded does not move the character and
  clears its goal; milestone 6's walking, slope and determinism tests still pass. `[check: rol-sim region tests]`
- The streaming logic, run without a GPU on a fake source of cells: requests nearest first and never twice,
  collects results without blocking, registers at most the upload cap per frame, unregisters dropped cells, discards
  a cell dropped while loading, registers in priority order (distance, then coordinates) whatever the order of
  arrival, keeps the 64 MiB budget, and turns a failed load or a panicking loader into no ground, with an error
  naming the file, without hanging a wait. `[check: streaming tests]`
- With the real loader threads and real cell files on a small region, a scripted path of the center across two or
  more cells loads the cells ahead, unloads the ones behind, and the ground queries answer at every point of the
  path. `[check: streaming end-to-end test]`
- In the verification mode a frame waits for every load in flight, and the window's frame never waits. `[check: capture streaming test]`
- A removed id cannot name another asset registered later (ids are never reused, D8 (b)); the memory accounting
  sums what was uploaded, by kind, and drops what was removed. `[check: asset id and registry tests]`
- The region's generated cells decode to the generator's samples; neighbors agree exactly on their shared edge
  samples, their splat map's edge texels and their border samples; the slope factor is one constant
  that keeps a 32 × 32 region under the generator's limit; the noise is continuous across x = 0 and z = 0 and at
  negative positions; the flat area around the origin is at height 0. `[check: region generator tests]`
- A cooked cell is written atomically (no reader ever sees half a file) and a cell cooked by another
  generator version is regenerated. `[check: cooked region tests]`
- The region manifest has a version number, round-trips, refuses bad bytes with descriptive errors,
  and a cell whose header disagrees with it is refused. `[check: region manifest tests]`
- If the crack test shows cracks and D13's render origin is added, `corner − origin` and `corner + 256 − origin` are exact for every cell of a 32 × 32 region and eyes
  anywhere over it. `[check: render origin test]`
- Every loaded cell is drawn once per frame at its corner, with the shared index buffer and its layer array.
  `[check: terrain instance tests]`
- The overlay shows the loaded and loading cells, the terrain cells' memory against the budget, the textures' and
  meshes' memory and the character's cell. `[check: overlay text test]`
- `C` toggles outlines over exactly the borders of the cells near the character, colored by their state.
  `[check: cell outline test]`
- `rol-world` still depends only on `glam`, `rol-sim` only on `rol-world` and `glam`, and the client's new code
  respects the layers (`app::streaming` in the application layer). `[check: cargo xtask arch]`
- `cargo xtask check` passes on macOS, Windows and Linux lints. `[check]`
- In the window, walking across the region for a few minutes, cells appear ahead and disappear behind (watched with
  `C` and the overlay), with no stutter when a cell arrives (the overlay's frame times show no spike) and no crack or
  lighting seam along the borders. `[owner]`
- Along a scripted walk across the region, the terrain cells' memory never goes over the budget. `[check: budget walk test]`
- The frame's GPU time with the full ring loaded is recorded in the pull request on the owner's machine and on the
  weakest machine of PLAN 1's targets (an integrated M1), or the gap is recorded if that machine is not at hand
  (expert review on D5). `[owner]`

## Tests

`cargo xtask check` (no GPU):

- `rol-world`, cell format: a round trip on a small cell and on a full 259 × 259 cell (with its border); every
  refusal (magic, version, truncated header or section, a section's length past the end, sample counts, coordinates)
  with its error's text naming what is wrong; an unknown section is skipped; the header's minimum and maximum height match the
  heights, and the base and step come back exact; the test cell's base and step
  decode height 0 exactly.
- `rol-world`, region queries: a 2 × 2 region built from one seeded heightmap cornered at (0, 0) cut into four cells
  of indices 0 and 1 (sharing edge samples; there `x − corner` is exact, while in cell −1 `x + 256` rounds, found
  by the expert review) answers `height` and `gradient` exactly as the uncut heightmap at seeded points, on the
  borders, on the shared corner and on the region's outer edges (closed on +x and +z, item 1, as the uncut
  heightmap is); `normal` too where the uncut heightmap's normal is
  central, and a shared edge's normal bit for bit the same in both cells; the half-open rule on borders; `floor` at
  x = −0.5; `None` for a removed cell and outside.
- `rol-world`, region raycast: seeded rays over the 2 × 2 region against the uncut heightmap's raycast, within the
  existing raycast tests' tolerance; rays along the borders, through the shared corner, grazing the ground on a
  border; a ray crossing a removed cell; `[t_min, t_max]` respected.
- `rol-world`, rings: the cells wanted around points near a corner, a border and the region's edge; nearest-first
  order; the hysteresis band (a center moving back and forth 10 m over a border unloads nothing); the count of cells
  for D5's radii.
- `rol-sim`: a seeded walk crossing borders over the 2 × 2 region and over the uncut heightmap gives the same states
  bit for bit at every tick; a walk into a removed cell stops with its goal cleared; milestone 6's tests run
  unchanged on one heightmap.
- Streaming (no GPU, a fake source returning cells after a delay the test controls): nearest-first requests,
  no duplicate request, `try_recv` only, the upload cap, unloading beyond the unload radius, discarding a cell
  dropped while in flight, registration in priority order whatever the order of arrival, the budget (D6), a failed
  load and a panicking loader becoming no ground with the file named and no hung wait; the startup path
  waits for and registers the whole spawn's ring regardless of the upload cap; in the verification mode a frame
  waits for every load in flight (D10); a scripted walk keeps the cells' memory under the budget.
- Streaming end to end (no GPU): the real loader threads read real cell files of a small region written into a
  scratch directory; a center moved along a scripted path across two or more cells loads and unloads cells, and
  the ground queries answer along the path.
- Asset registry: ids never reused (a removed id is refused or detected; a new registration never gets the id of a
  removed asset); the memory accounting by kind.
- Generator: every cell of the test region decodes to the generator's samples; neighbor cells' shared edges, splat
  edge texels and borders identical; the constant slope factor keeps a 32 × 32 region under the generator's limit;
  the noise continuous at negative positions (no cliff near x = −128); the flat area exact; a cooked
  cell is written atomically and a stale one (another generator stamp) is regenerated. The slope bound is checked
  analytically or on a sample of cells, not by generating 32 × 32 cells in every check (item 5).
- The region manifest: a round trip, its version, refusals with descriptive errors, and a cell whose header
  disagrees with it refused. If D13's render origin is added, its exactness over a 32 × 32 region.
- Scene: one `TerrainInstance` per loaded cell at its corner; the character's cell coordinate in the overlay; `C`'s
  outlines on a small region with one loaded and one loading cell.
- Command line and captures: `--walk-to` to a point in another cell; a capture is the same twice (bytes compared, no
  GPU needed for the streaming part).
- Architecture: the client's new module is in a layer; `rol-world` has no new dependency.

`cargo xtask accept` (GPU; each renders offscreen at a fixed frame and size, like milestones 3 to 6):

- `acceptance_cells_meet_without_cracks` (overview): along the projected borders `x = 0` and `z = 0`, limited to
  pixels whose ground query hits and skipping the test objects' and the text's pixels (milestone 5's
  `object_rectangles`), no pixel is pulled towards the background color (chosen unlike any terrain color) compared
  with its neighbors off the border, so a gap covering one of four MSAA samples (about 25% of the background
  blended in) fails the test, where the existing "distance < 0.01" check would miss it.
- `acceptance_character_walks_across_a_cell_border` (character view, `--walk-to` a point in a neighbor cell, enough
  frames to arrive): the final position equals the goal and lies on the region's ground; the capsule's axis shows its
  lit color.
- **Changed by design, only if needed**: milestone 5's terrain tests read the region's ground instead of one
  heightmap; milestone 6's hill test is re-pointed only if the generator cannot keep its hill (item 5).

**Existing tests changed by design** (CONVENTIONS 11; found by the planner review), rewritten for the region, D1, D2
and item 5, with the reason in the commit: in `app::generated_terrain`,
`committed_terrain_decodes_to_the_generator_samples`, `regenerate_terrain` and
`no_slope_is_steeper_than_the_limit` (the generator writes cells, not two PNG files); in `app::assets`,
`the_test_cell_loads_from_the_committed_files` and
`bad_heightmaps_give_errors_naming_the_file_and_the_cell_becomes_flat` (the cell reader replaces the PNG heightmap;
a bad cell becomes no ground, D14), and `every_asset_is_listed_with_its_source_and_license` (it skips the cooked
directory, which is outside `assets/` anyway); in `app::chase_tests`,
`the_chase_camera_keeps_out_of_the_test_cell_and_centered_on_the_character` and
`the_spawn_point_is_on_the_flat_area_of_the_test_cell` (the region's ground instead of the test cell's); in
`scene::camera`, `overview_sees_the_whole_cell` (it hard-codes the cell at ±128 m; the overview still looks at the
origin's area).

## New concepts

Streaming a world in a grid of cells (Unreal's *World Partition*): only what is near is in memory; cell coordinates
and half-open intervals (why a point on a border belongs to exactly one cell); hysteresis (two radii, so a border
does not load and unload a cell over and over); a versioned binary file format: a magic tag, a version, little-endian
numbers, tagged sections a reader can skip, and refusing bad data with descriptive errors; why heights use one
global step and an integer base per cell (identical edges, no cracks); seams between cells and why a normal needs
the neighbor's samples; threads, channels and why the frame thread never waits for them (`try_recv`); `Send` and
`Sync` in Rust; an upload cap per frame; ids that are never reused (why a stale id must not name another asset), and why reference-counted handles wait for
milestone 9 (wgpu already keeps GPU resources alive while the GPU uses them); a memory budget and eviction order;
cooked data against source data (what is generated and what is committed); determinism with threads in captures;
atomic file writes (a temporary file, then a rename); when a float subtraction is exact (Sterbenz's lemma) and why
the cell at −1 rounds; logical against real GPU memory and wgpu's deferred destruction; a thread's panic surfacing as
a disconnected channel.

## Notes for the plan

Questions for later milestones and notes for later specs, moved into `docs/PLAN.md` by this milestone's pull
request.

- **Note for milestone 8 (terrain LOD, fog)**: fog should hide the near ring's edge, where the world ends until the
  far ring exists; the middle and far rings build on this milestone's ring function; per-cell (or per-node) culling,
  with each cell's bounding box from its height range; if the LOD needs normals independent of the mesh's
  resolution, a cooked normal map per cell may replace D4's vertex normals; the shared index buffer is replaced by
  the LOD's patches. From the expert review: with CDLOD the heights go into a texture read by the vertex shader, so
  the per-cell vertex buffers (1.51 MiB) and the CPU-built mesh go away and a cell drops to about 0.4 MiB (heights
  259² × 2 B plus the 0.25 MiB splat map), which a budget in bytes absorbs; the ground queries' set of cells and
  the drawn set get different radii; the region manifest (D12) is the place for a height pyramid of the region.
  If D13 (b) found no crack, the camera-relative rounding on shared edges stays a known risk to re-check with the
  LOD's patches.
- **Note for milestone 9 (cooker)**: the cooker writes this milestone's cell format (adding sections for props and
  their LODs) and decides compression and GPU formats; mip streaming (D9) needs per-level storage; with D2 (b) the
  generator leaves the client's binary once the cooker writes the cells; the asset handles of D8 extend to meshes,
  materials and textures shared by props (reference-counted handles are built there (D8 (b)), with the
  requirements the expert review listed: deduplication by key, loading states, dependencies such as a material
  holding its textures); the loader pool's generic jobs load props too.
- **Note for milestone 12 (server)**: the server reads the same cell files (skipping the splat section); with
  every cell of an 8 km region in memory as `f32` heights, about 1 024 × 264 KB = 270 MB, or half keeping the 16-bit
  samples: decide whether the server loads the whole region or only the cells near players. On the server a
  missing or bad cell is a fatal error, never flat ground (expert review). A GM teleport waits for the destination's
  ring, as the client's startup does.
- **Note for milestone 20 (standalone maps)**: the startup path "ask for the ring and wait" becomes "wait for the
  ring behind a loading screen" for portals (expert review).
- **Note for milestone 24 (operations)**: cells are always read through a source of cells (the fake source of the
  streaming tests is that seam), so loose files can become packages without touching the streamer (roseonline-like's
  lesson about tens of thousands of loose files; expert review).
- **Note for milestone 13 (authoritative movement)**: the client's prediction needs the cells under its character
  loaded, as here; a cell missing on the client is "no ground" for `rol-sim`, while the server has it, so the client
  must never predict into a cell it has not loaded.
- **Note for milestone 19 (editor)**: editing a cell rewrites its file, its neighbors' border samples (D4 (a)) and
  their duplicated edges; the generator that makes the test region is the seed of the rule-based generation. A cell
  spans at most 256 m of height at the 1/256 m step (16 bits); mountains taller than that within one cell need a
  larger step, which is in the header, so changing it is only re-cooking (Unreal's default spans 512 m at about
  7.8 mm per step; expert review).
