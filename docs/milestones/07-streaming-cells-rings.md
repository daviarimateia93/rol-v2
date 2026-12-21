# Milestone 7: streaming cells in rings

Status: Draft

## Goal

The world stops being one cell. The owner walks the character across a **region** of terrain made of many 256 m
cells, and never sees a loading screen or a stall: the cells around the character are read from disk and prepared
on **loader threads**, appear before the character gets near them, and the ones left far behind are **unloaded**,
so memory stays inside a fixed **budget** shown in the overlay. Neighbor cells meet without cracks or seams in the
lighting, and the character, the chase camera and the mouse cross cell borders as if the ground were one piece.
Each cell is a file in a **versioned cell format** that `rol-world` reads (the server will read the same files in
milestone 12), and the GPU data of a cell is reached through **handles** that free it when it is no longer used. A
debug key outlines the cells and their state, so the rings can be watched as they move.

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
   edges today). A region has an extent in cells (D2 decides the test region's). Where the region's origin sits is
   D1.
2. **The cell format** (D3; roadmap: "versioned cell format"; CONVENTIONS 8: "every file format has a version
   number and a loading test"): one file per cell, encoded and decoded by pure functions of `rol-world` (it
   interprets bytes and never opens files: milestone 5, D4), with a header naming the format, its version and the
   cell's coordinates, then the cell's heights and its splat map. Heights use the **compact encoding** milestone 5
   left for this milestone (its note on D2): one **global step** (1/256 m, the test cell's) and an **integer base
   per cell**, both exact, never a (min, max) range per cell, which would decode the duplicated edge samples to
   different heights and open cracks. Bad bytes (wrong magic, unknown version, truncated data, sizes that do not
   match, coordinates other than the file's) are a `Result` with a descriptive error, never a panic (CONVENTIONS 10).
   The heights' edge layout depends on D4 (a one-sample border or not).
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
   interval and skips cells that are not loaded. Normals on a cell's edge come from D4. Its name follows the
   glossary (`Region` is "a large, continuous overworld map"; the pull request adds any new term to CONVENTIONS 14).
4. **Walking on the region** (`rol-sim`; milestone 6's note): `ground_at` and the steps take the region's ground
   instead of one `&Heightmap` (a concrete type or a small trait both implement, the implementer's choice, so the
   existing tests on one heightmap keep working). The rule does not change: a tick that would end where there is no
   ground (outside the region, or in a cell not loaded) does not move the character and clears its goal. The
   client never lets that happen near the character (item 8 loads its cells before the first frame and the rings
   keep them loaded).
5. **The test region's content** (D2; milestone 5, D3: generated by our own seeded code): the test cell's generator
   becomes the test region's: its noise is evaluated at **world** sample positions, so the hills continue across
   borders and the duplicated edge samples, the border samples of D4 (a) and the splat map's duplicated edge texels
   (milestone 5's note) come out identical in both neighbors; anything the generator does to the whole cell today
   (`hill_heights` lowers every hill by one factor until the steepest triangle is under 48°) uses **one factor for
   the whole region**, never one per cell, or neighbors would disagree on their shared edge. The flat area at height
   0 around the origin and the hills of milestones 5 and 6 stay where they are if the generator can reproduce them
   (the chase camera's acceptance test walks to one of them); if not, the tests that depend on a particular hill are
   re-pointed by design. Where the cells' files live and whether they are committed is D2. Every asset file stays
   listed in `assets/README.md` (the test that enforces it is milestone 4's).
6. **Rings** (D5; PLAN 3: "only what is near is loaded"): a pure function in `rol-world` that, from a center point,
   the radii of D5 and the cells loaded now, says which cells to load (nearest first) and which to unload. A cell is
   loaded within the load radius and unloaded only beyond a larger unload radius (**hysteresis**), so walking back
   and forth over one border does not load and unload the same cell every few seconds. The center is D5's. Only the
   near ring exists in this milestone: the middle ring (mesh LOD and HLOD) and the far one (low-resolution terrain)
   need milestones 8 and 10.
7. **Loading on threads** (D7; roadmap: "loading in a thread pool"; CONVENTIONS 9: "once frames are running, no
   frame waits for disk or network"): `app::streaming` sends each wanted cell to a small pool of **loader threads**,
   which read its file, decode it (`rol-world`), and build its mesh vertices (`scene::terrain::terrain_mesh`, made
   per cell); the frame thread collects finished cells without ever waiting (a non-blocking receive), registers
   them with the renderer at most a few per frame (an **upload cap**, D7), and unregisters the cells the rings drop.
   A request for a cell already loading is not sent twice, and a cell dropped while loading is discarded when it
   arrives. A cell that fails to load (missing or bad file) becomes flat ground at height 0 with an error naming the
   file in the log, as milestone 5's heightmap does today, so the world never has a hole inside the region.
8. **Startup** (milestone 4, D7: blocking on disk is allowed before the first frame): `Session::new` loads the
   cells of the ring around the spawn point before the first frame, on the same path (asking the pool and waiting),
   so the character always starts on loaded ground; streaming then takes over.
9. **Cells in the renderer** (milestone 5's notes): a terrain registration is split into what cells **share** and
   what each cell **owns**. Shared: one **index buffer** for every cell (they all have the same triangles,
   `Heightmap::triangles`) and the **layer array** (one for all the cells using the same four layers, today all of
   them). Owned: the vertex buffer, the splat map and the cell's uniform. That leaves about 1.76 MiB of GPU memory per
   cell instead of 4.6 MiB (vertices 66 049 × 24 B = 1.51 MiB, splat map 257² × 4 B = 0.25 MiB; the 1.5 MiB index
   buffer and the 1.3 MiB layer array once). The renderer learns to **remove** a cell's data and to account for its
   GPU memory by kind (textures, meshes, terrain layers, terrain cells), computed from the sizes it uploads. How a
   removed id is kept from naming another cell's data is D8.
10. **Handles** (D8; roadmap: "asset handles"; PLAN 3: "assets accessed through reference-counted handles"): what a
    handle is in this milestone and which assets use one is D8. Render data stays plain (CONVENTIONS 7.1, rule 1):
    `RenderFrame` carries copyable ids, never handles.
11. **The memory budget** (D6; roadmap: "a memory budget"; milestone 4's note: "texture memory in the statistics
    overlay comes with this milestone's budget", its D9): the streamer keeps the terrain cells' GPU memory under a
    fixed budget as D6 decides, and the overlay shows, as developer text, the cells loaded and loading, the terrain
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
    as D10 decides. `--walk-to` keeps working across borders.
15. **Recording**: the pull request records the decisions in `docs/PLAN.md` (including the plan's "World and LOD"
    rows and section 3's "Threads and memory"), writes any convention D10 changes into CONVENTIONS 9 with the
    matching check (CONVENTIONS 15), adds the new domain terms to the glossary (CONVENTIONS 14), and updates
    `assets/README.md` for D2.

## Out of scope

- Terrain LOD, the middle and far rings, distance fog that hides the ring's edge, sky: milestone 8. Until then the
  world visibly ends where the loaded cells end.
- Culling cells outside the view: CDLOD culls per node in milestone 8; here every loaded cell is drawn, and the pull
  request measures the GPU time (CONVENTIONS 9: optimize with measurements).
- Streaming texture mip levels by distance (D9), GPU-compressed formats and compressed cooked data: milestone 9's
  cooker, unless D9 says otherwise.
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
`m06-walking-terrain`), the committed test cell's files and the crates.io index. Sizes in MiB are 2^20 bytes.

- **D1. Where cells sit in a region** [open] (milestone 5's note: "is the region's origin a corner or its center;
  integer cell coordinates, corner = index × 256 m; milestone 5 centered one cell on the origin by hand"). The
  target region is 8 × 8 km, 32 × 32 cells (PLAN 1). Positions are `f32` local to the region (PLAN 2): the spacing
  between representable values is 0.49 mm at 4 096 m and 0.98 mm at 8 192 m.
  - **(a) The region centered on the origin, cell (0, 0)'s corner at the origin**: cell `(i, k)` covers
    `[256 i, 256 (i + 1))` in x and `[256 k, 256 (k + 1))` in z, with signed indices (-16 to 15 for 8 km);
    coordinates stay within ±4 096 m (the best `f32` precision for the size); the rule is the usual one (World
    Partition and most grids: `floor(x / 256)`). The origin, the test objects and the spawn (9, 0, 13) then sit on
    the corner shared by four cells, so crossing a border is exercised from the first step; the test cell, centered
    on the origin today, is cut into four quarters of new cells (the generator works in world positions, item 5, so
    its hills can stay where they are).
  - **(b) The region's corner on the origin**: unsigned indices (0 to 31), coordinates 0 to 8 192 m, simpler indexing
    (no negatives), half the precision at the far edge; the test objects and the spawn sit at the region's corner,
    with nothing on two sides, unless they move (which changes milestones 3 to 6's acceptance tests).
  - **(c) The origin at the center of cell (0, 0)**: corner = 256 i − 128, so the test cell keeps exactly its place
    (its corner (-128, -128)); a region centered on the origin then has an odd number of cells per side (31 or 33,
    not 32), and every cell corner carries the half-cell offset.
  - **Recommendation: (a)**: the conventional grid, the best precision, signed indices that cost nothing in Rust,
    and the first border is crossed right at the spawn, where it is easiest to test.
  - **Expert view**: pending.
  - **Owner's choice**: pending.
- **D2. The test region: its size and where its cells come from** [open] (milestone 5, D3 generated the test cell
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
    and the first run or a clean checkout spending a few seconds generating.
  - **(c) Generated at run time on the loader threads, no files**: the Minecraft way; the format is then exercised
    only in tests, and the loading path the server and the cooker need is not.
  - **Recommendation: (b)**, with an **8 × 8 cell** (2 km) region for now (the size a constant, so the stress scene
    can grow it to 32 × 32 later): cooked data belongs out of the repository, the region can grow to the real size
    to measure streaming, and the files on disk are read exactly as committed ones would be. (a) is the simpler
    choice if the owner prefers committed files and accepts the history growth.
  - **Expert view**: pending.
  - **Owner's choice**: pending.
- **D3. The cell format** [open] (roadmap: "versioned cell format"; PLAN 2: `rol-world` interprets bytes and never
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
  - **Expert view**: pending.
  - **Owner's choice**: pending.
- **D4. How cells share their edges for normals** [open] (milestone 5's note: "border samples, reading the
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
  - **Expert view**: pending.
  - **Owner's choice**: pending.
- **D5. The rings: shape, radii and center** [open] (PLAN 3: "streaming rings: near, full cells"). Only the near ring
  exists here (item 6), and until milestone 8 it is also the view distance of the terrain. A cell counts as "within
  R" when its nearest point is within R meters of the center; the number of such cells is about
  `(256² + 4 × 256 R + π R²) / 256²`: about 14 cells at 384 m, 21 at 500 m, 28 at 600 m, 65 at 1 000 m. Each cell
  is 131 072 triangles, all drawn (no culling before milestone 8) and about 1.76 MiB of GPU memory (item 9). At
  5 m/s a cell is crossed in 51 s, so a 500 m radius gives the loader about 100 s of warning.
  - **The shape**: **(a) a circle in meters** (fewest cells for a given view distance) or **(b) a square of cells**
    (for example 5 × 5, loaded within 2 cells and kept within 3: up to 49 cells, 86 MiB).
  - **The radii**: load within L, unload beyond U > L (hysteresis). For example **L = 500 m and U = 600 m** (about
    21 to 28 cells, 37 to 49 MiB, 2.8 to 3.7 million triangles), or L = 384 m and U = 512 m (about 14 to 22 cells).
  - **The center**: **the character** (the game: the server's area of interest is a player's too), or the active
    camera (the developer views, such as the overview, would then stream what they look at).
  - **Recommendation: a circle, L = 500 m, U = 600 m, centered on the character**: about the "detailed objects up
    to ~500 m" of PLAN 1's targets, inside D6's budget, and the developer views keep looking at the origin, which the
    spawn's ring covers. The GPU time is measured in the pull request on the owner's machine; the radii are one
    constant each.
  - **Expert view**: pending.
  - **Owner's choice**: pending.
- **D6. The memory budget** [open] (roadmap: "a memory budget (cells that leave the rings are unloaded)"; PLAN 3: "a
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
  - **Recommendation: (a), 64 MiB**: the number is one constant, covers D5's recommendation with room (28 cells, 49
    MiB), and the mechanism is what later milestones extend to textures (mip streaming) and props.
  - **Expert view**: pending.
  - **Owner's choice**: pending.
- **D7. The loader threads and the upload to the GPU** [open] (roadmap: "a thread pool"; PLAN 3: "asset loading and
  decoding in a thread pool"; CONVENTIONS 12: a new dependency only after discussion). The work per cell is reading
  about 400 KB, decoding it and building 66 049 vertices with their normals: a few milliseconds of CPU, mostly
  waiting on the disk. The owner's machine has 10 cores. On native backends wgpu's `Device` and `Queue` can be used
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
    registry becomes shared between threads.
  - **Recommendation: (a) and (i)**: no dependency, the simplest model that keeps every frame free of waits, and the
    upload cap is a constant the pull request measures (the frame's CPU and GPU time with and without a cell
    arriving).
  - **Expert view**: pending.
  - **Owner's choice**: pending.
- **D8. What an asset handle is now** [open] (roadmap: "asset handles"; PLAN 3: "assets accessed through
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
  - **Expert view**: pending.
  - **Owner's choice**: pending.
- **D9. Streaming texture mip levels** [open] (PLAN 3: "a fixed GPU memory budget for textures and meshes, with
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
  - **Expert view**: pending.
  - **Owner's choice**: pending.
- **D10. Captures with loader threads** [open] (CONVENTIONS 2.3: captures are how an agent sees the result;
  milestone 3's `acceptance_capture_is_the_same_every_run` requires the same image every run; CONVENTIONS 9: no
  frame waits for disk once frames run). With threads, what is loaded at a given frame depends on timing.
  - **(a) In captures, each frame waits for the cells it asked for** before it is drawn (a capture is not real time,
    so the wait costs nothing visible); the window never waits. Same code path, deterministic images. CONVENTIONS 9
    gets the exception written ("the verification mode may wait"), with a test that the window's path never blocks.
  - **(b) Captures load synchronously on the frame thread** (no loader threads in captures): deterministic, but the
    threaded path is then never exercised by a capture or an acceptance test.
  - **(c) No special case**: captures race the loaders, and the repeatability test fails at random.
  - **Recommendation: (a)**.
  - **Expert view**: pending.
  - **Owner's choice**: pending.
- **D11. Trimming the scope** [open]. Fifteen scope items with a file format, region queries and a region raycast, a
  generator change, threads, handles, a budget and renderer changes put this milestone at least at milestone 5's and
  6's size, the upper end of one pull request.
  - **(a) Keep the whole scope.**
  - **(b) Handles as generational ids only** (D8 (b)).
  - **(c) Budget measured and shown, not enforced** (D6 (c)).
  - **(d) No cell outlines** (item 12): the overlay's counts only.
  - **Recommendation: (a)**: every item is named by the roadmap or by milestone 5's and 6's notes, except the cell
    outlines, which are small and make the rings visible for the `[owner]` checks. If the owner wants a smaller pull
    request, (b) is the trim worth making.
  - **Expert view**: pending.
  - **Owner's choice**: pending.

## Acceptance criteria

Each criterion is tagged with how it is verified (`docs/milestones/README.md`). The milestone is done when
`cargo xtask check` and `cargo xtask accept` pass and the owner ticked the `[owner]` items.

- Seen from the overview, where four cells meet at the origin (with D1 (a)), every pixel along the projected cell
  borders shows terrain, never the background: no crack between cells. `[accept: acceptance_cells_meet_without_cracks]`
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
  descriptive error; heights use one global step and an integer base per cell. `[check: rol-world cell format tests]`
- On a region of several cells, `height`, `gradient` and `normal` agree with one heightmap holding the same samples,
  including on borders and at a corner shared by four cells, with the half-open tie rule; a point in a cell not
  loaded or outside the region has no ground; with D4 (a) the two cells of a border give its samples the same
  normal. `[check: rol-world region query tests]`
- The region's raycast finds the same hits as one heightmap holding the same samples for many seeded rays, is
  watertight across borders (rays along a border line, through a corner shared by four cells, grazing the ground
  exactly on a border), keeps `[t_min, t_max]`, and passes over cells that are not loaded.
  `[check: rol-world region raycast tests]`
- The rings load the cells within the load radius, nearest first, keep cells until they are beyond the unload
  radius, never ask for a cell outside the region, and walking back and forth over a border does not unload and
  reload a cell. `[check: rol-world ring tests]`
- Walking across a border gives exactly the same states, bit for bit, as walking on one heightmap holding the same
  samples; a tick that would end in a cell not loaded does not move the character and clears its goal; milestone 6's
  walking, slope and determinism tests still pass. `[check: rol-sim region tests]`
- The streaming logic, run without a GPU on a fake source of cells: requests nearest first and never twice,
  collects results without blocking, registers at most the upload cap per frame, unregisters dropped cells, discards
  a cell dropped while loading, keeps the budget as D6 decides, and turns a failed load into flat ground with an
  error naming the file. `[check: streaming tests]`
- In the verification mode a frame waits for the cells it asked for, and the window's frame never waits (as D10
  decides). `[check: capture streaming test]`
- A removed id cannot name another asset registered later (as D8 decides); with D8 (a), a handle's last holder
  dropping it removes the asset once, and a shared layer array is removed only with its last cell; the memory
  accounting sums what was uploaded, by kind, and drops what was removed. `[check: asset handle and registry tests]`
- The region's generated cells decode to the generator's samples; neighbors agree exactly on their shared edge
  samples, their splat map's edge texels and (with D4 (a)) their border samples; the whole region uses one slope
  factor; the flat area around the origin is at height 0. `[check: region generator tests]`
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
- The terrain cells' memory in the overlay stays under the budget while walking. `[owner]`

## Tests

`cargo xtask check` (no GPU):

- `rol-world`, cell format: a round trip on a small cell and on a full 257 × 257 (259 × 259 with D4 (a)) cell; every
  refusal (magic, version, truncated header or section, a section's length past the end, sample counts, coordinates)
  with its error's text naming what is wrong; an unknown section is skipped if D3 (a); the test cell's base and step
  decode height 0 exactly.
- `rol-world`, region queries: a 2 × 2 region built from one seeded heightmap cut into four cells (sharing edge
  samples) answers `height` and `gradient` exactly as the uncut heightmap at seeded points, on the borders, on the
  shared corner and at the region's outer edge; `normal` too where the uncut heightmap's normal is central; the
  half-open rule on borders; `None` for a removed cell and outside.
- `rol-world`, region raycast: seeded rays over the 2 × 2 region against the uncut heightmap's raycast; rays along
  `x = 0`, along `z = 0`, through the shared corner, grazing the ground on a border; a ray crossing a removed cell;
  `[t_min, t_max]` respected.
- `rol-world`, rings: the cells wanted around points near a corner, a border and the region's edge; nearest-first
  order; the hysteresis band (a center moving back and forth 10 m over a border unloads nothing); the count of cells
  for D5's radii.
- `rol-sim`: a seeded walk crossing borders over the 2 × 2 region and over the uncut heightmap gives the same states
  bit for bit at every tick; a walk into a removed cell stops with its goal cleared; milestone 6's tests run
  unchanged on one heightmap.
- Streaming (no GPU, a fake source returning cells after a delay the test controls): nearest-first requests,
  no duplicate request, `try_recv` only, the upload cap, unloading beyond the unload radius, discarding a cell
  dropped while in flight, the budget (D6), a failed load becoming flat ground with the file named; the startup path
  waits for the spawn's ring; in the verification mode a frame waits for its cells (D10).
- Asset registry and handles: generational ids (a stale id is refused or detected; a reused slot gets a new
  generation); with D8 (a), handle counting (clones, drops, the last drop queues one removal) and the layer array
  outliving all but its last cell; the memory accounting by kind.
- Generator: every cell of the test region decodes to the generator's samples; neighbor cells' shared edges, splat
  edge texels and borders identical; one slope factor; the flat area exact; the region's steepest triangle still
  under the generator's limit.
- Scene: one `TerrainInstance` per loaded cell at its corner; the character's cell coordinate in the overlay; `C`'s
  outlines on a small region with one loaded and one loading cell.
- Command line and captures: `--walk-to` to a point in another cell; a capture is the same twice (bytes compared, no
  GPU needed for the streaming part).
- Architecture: the client's new module is in a layer; `rol-world` has no new dependency.

`cargo xtask accept` (GPU; each renders offscreen at a fixed frame and size, like milestones 3 to 6):

- `acceptance_cells_meet_without_cracks` (overview): the pixels along the projected borders `x = 0` and `z = 0` all
  show terrain; none shows the background.
- `acceptance_character_walks_across_a_cell_border` (character view, `--walk-to` a point in a neighbor cell, enough
  frames to arrive): the final position equals the goal and lies on the region's ground; the capsule's axis shows its
  lit color.
- **Changed by design, only if needed**: milestone 5's terrain tests read the region's ground instead of one
  heightmap; milestone 6's hill test is re-pointed only if the generator cannot keep its hill (item 5).

## New concepts

Streaming a world in a grid of cells (Unreal's *World Partition*): only what is near is in memory; cell coordinates
and half-open intervals (why a point on a border belongs to exactly one cell); hysteresis (two radii, so a border
does not load and unload a cell over and over); a versioned binary file format: a magic tag, a version, little-endian
numbers, tagged sections a reader can skip, and refusing bad data with descriptive errors; why heights use one
global step and an integer base per cell (identical edges, no cracks); seams between cells and why a normal needs
the neighbor's samples; threads, channels and why the frame thread never waits for them (`try_recv`); `Send` and
`Sync` in Rust; an upload cap per frame; generational ids (an index plus a generation, so a stale id is caught) and
reference counting (`Rc`/`Arc`, a handle freeing what nobody holds any more); a memory budget and eviction order;
cooked data against source data (what is generated and what is committed); determinism with threads in captures.

## Notes for the plan

Questions for later milestones and notes for later specs, moved into `docs/PLAN.md` by this milestone's pull
request.

- **Note for milestone 8 (terrain LOD, fog)**: fog should hide the near ring's edge, where the world ends until the
  far ring exists; the middle and far rings build on this milestone's ring function; per-cell (or per-node) culling,
  with each cell's bounding box from its height range; if the LOD needs normals independent of the mesh's
  resolution, a cooked normal map per cell may replace D4's vertex normals; the shared index buffer is replaced by
  the LOD's patches.
- **Note for milestone 9 (cooker)**: the cooker writes this milestone's cell format (adding sections for props and
  their LODs) and decides compression and GPU formats; mip streaming (D9) needs per-level storage; the asset handles
  of D8 extend to meshes, materials and textures shared by props.
- **Note for milestone 12 (server)**: the server reads the same cell files (skipping the splat section); with
  every cell of an 8 km region in memory as `f32` heights, about 1 024 × 264 KB = 270 MB, or half keeping the 16-bit
  samples: decide whether the server loads the whole region or only the cells near players.
- **Note for milestone 13 (authoritative movement)**: the client's prediction needs the cells under its character
  loaded, as here; a cell missing on the client is "no ground" for `rol-sim`, while the server has it, so the client
  must never predict into a cell it has not loaded.
- **Note for milestone 19 (editor)**: editing a cell rewrites its file, its neighbors' border samples (D4 (a)) and
  their duplicated edges; the generator that makes the test region is the seed of the rule-based generation.
