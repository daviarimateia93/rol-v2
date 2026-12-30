# Milestone 8: terrain LOD up to the horizon, sky and fog

Status: Done (2026-12-24, PR #18)

## Goal

The world stops ending 500 m away. Standing on the test region, the owner looks towards the horizon and sees
terrain all the way to the region's edge, drawn with a **continuous level of detail** (D1): full detail around the
character, coarser and coarser grids farther away, changing smoothly (no popping, no cracks between levels), with
far fewer triangles than milestone 7 draws for its ring alone. Beyond the cells streamed in at full resolution, the
terrain comes from a low-resolution map of the whole region, always in memory (D2), so the world never shows a
hole while cells load. Above the terrain there is a **sky** (D9) instead of a flat dark background, and **fog** (D10)
fades distant terrain into the sky's color at the horizon, the "atmospheric fog" of PLAN 1 that sells the size of the
world. A debug key (`L`) tints the terrain by level of detail, so the owner sees the rings of detail follow the
character, and the overlay shows how many triangles the terrain costs now.

## Scope

Where the code goes (CONVENTIONS 4 and 7.1): the low-resolution map of the region, its file format and its exact
relation to the cells' samples in **`rol-world`** (data and pure functions, no IO); the choice of which pieces of
terrain to draw at which level of detail (the **selection**, pure math over plain data) and the sky's and fog's
values in **`scene`** (`scene::terrain`, and the scene's data next to `Lighting`); the terrain pipeline, the sky
pipeline, the fog in the shaders and the GPU memory accounting in **`render`**; the cells' drawn data built on the
loader threads, the cooking of the new file and the `L` key in **`app`**; the overlay's lines in **`debug::stats`**.
This spec is written against milestone 7 as built (pull request #16, merged into `main`): the
terrain pipeline (`render::gpu_terrain`) draws one `TerrainInstance` per loaded cell with a vertex buffer per cell
(`TerrainCellData::vertices`, 66 049 vertices of 24 B, built on a loader thread by `scene::terrain::terrain_vertices`)
and one shared index buffer of 131 072 triangles (`TerrainGridId`, `grid_indices`); `terrain.wgsl` keeps the
texturing in `terrain_albedo(local_position, normal)` and the lighting in `lit`; cells are cooked by
`app::cooked::ensure_region` into `target/cooked/region/` (8 x 8 cells, the size one constant, `TEST_REGION`), each
with a 259 x 259 bordered heights section (`HGTS`, 16-bit samples, global step 1/256 m, an integer base per cell)
and a 257 x 257 splat map without mipmaps (`SPLT`); `app::streaming::Streamer` loads a ring of 500 / 600 m around the
character under a 64 MiB budget of logical bytes, keeping a cell's ground and its drawn data apart; the background
is `render::CLEAR_COLOR`, which several acceptance tests read as "no terrain here".

1. **Continuous terrain LOD** (D1; roadmap: "CDLOD or clipmaps"; PLAN 2: "Continuous terrain LOD up to the
   horizon"): the CPU mesh per cell and the shared index buffer are replaced by **one small grid mesh** (a patch)
   drawn many times, each time as a **node** of a quadtree over the region at some level of detail, its heights read
   in the vertex shader from a texture (D1 (a), CDLOD). The level of a node comes from its 3D distance to the
   **LOD center**, which is the character, the streaming center (D5 (b): both centers are one, chosen by `app` per
   camera mode): the finest level (1 m between vertices, the cells' own samples) near it, each next level twice as
   coarse and covering twice the distance (D4 (a)): 32 x 32 m leaves drawn with a patch of 32 x 32 quads (2 048
   triangles), level k drawn up to `R0 x 2^k` meters with **R0 = 120 m** (levels to 120, 240 and 480 m, a level 3 node
   being exactly a cell), R0 as data, not a hidden constant. Within the last third of each level's range the vertices
   **morph** continuously towards the next coarser grid (Strugar's variant: each odd vertex moves onto its even
   neighbor, with the same diagonal at every level, so a full morph reproduces exactly the coarser
   `Heightmap::triangles`; D1, expert view), so a level change never pops and two neighboring nodes of
   different levels meet without cracks (no T-junctions). Nodes outside the view are not drawn (**frustum culling**
   per node, with each node's box from the minimum and maximum heights it covers; PLAN 3: "by frustum on the CPU
   first"). The cell header's height range covers only the whole cell (up to 77 m of relief in the test region), too
   loose for nodes inside it: a small min/max pyramid per cell (8 x 8 + 4 x 4 + 2 x 2 + 1 = 85 ranges for 32 m
   leaves) is computed on the loader thread, and the horizon map's when it loads, with nothing added to the files
   (expert review). The selection starts from a grid of root nodes, not from a power-of-two region (`CellRect` takes
   any size; expert review), and takes the view's frustum and the LOD center apart, so milestone 12's shadow pass can
   reuse it with its own frustum (expert review). The selection runs every frame on the CPU in `scene::terrain`, without a GPU, and hands the renderer plain
   render data (one instance per node: which heights it reads, where it is, its level and its morph range), extracted
   into a reused buffer (CONVENTIONS 7.1, rule 1), with no allocation per frame in the selection (CONVENTIONS 9;
   planner review).
2. **The finest level is the ground the queries answer** (PLAN 2: "the surface is the drawn triangles"; milestone 5's
   note: "the GPU mesh must use the same diagonal as `rol-world`"): at the finest level and outside the morph band,
   a patch's triangles are exactly `Heightmap::triangles`' (the same diagonal), at exactly the cells' heights (the
   same `f32` values `rol-world` holds, uploaded as `R32Float` meters: D13 (b)), so the
   character and the chase camera's ray stand on what is drawn, as today. The finest level's range (D4) covers at
   least the chase camera's 30 m around the character. Farther away (from the start of level 0's morph band, 80 m
   with R0 = 120 m) the drawn surface is the coarser grid's, by design: the ground queries keep answering on the
   full-resolution cells, so the mouse marker, `C`'s outlines and `G`'s lines (depth-tested debug lines that follow
   the 1 m surface) may sink a little under or float over the drawn ground there, and a click on a far pixel aims at
   the 1 m surface under it (planner review; accepted by design, watched in the `[owner]` check).
3. **The far terrain, always loaded** (D2; milestone 5's note: "a coarse heightmap of the whole region for the
   horizon (with 2^n + 1 the reduction is exact)"; milestone 7's note: "the region manifest is the place for a height
   pyramid"): the whole region's heights at a low resolution (one sample every 8 m, D2 (a)), taken **exactly**
   from the cells' samples (every 8th sample, never averaged, so a coarse vertex sits exactly on the full-resolution
   surface and the coarse and fine levels meet without cracks), with the matching low-resolution splat (each texel
   the average over its 8 m, with mipmaps: D3 (a)), in a versioned file of its own next to the manifest (which stays
   the small file the server reads), read by `rol-world` (magic, version, extent, spacing, the heights as `i32` steps
   of the cells' global step (D14 (b): a horizon sample is its cell's base plus its sample, the same integer, so the
   region keeps no relief limit beyond the cells'), height range, source stamp, tagged sections, refusals with
   descriptive errors: milestone 7's conventions). On the GPU its heights are `R32Float` meters, the cells' layout
   (D13 (b)), and its normal texture is computed when it loads (D7 (b), item 5). The
   generator writes it next to the cells (`app::cooked::ensure_region`), directly from world positions (about a
   million samples for 8 km, without needing every cell cooked first; expert review), and a test checks that it
   equals the cells' samples decimated, on a sample of cells. It is loaded before the first frame, registered once
   and never unloaded. A node whose cell is not loaded at full resolution (beyond the ring, or still loading) is
   drawn from it at level 3, the finest level the horizon map allows: the world never shows a hole while cells
   stream in. "Neighbors differ by at most one level" then holds only where the data exists: next to a cell still
   loading, a level 3 node can sit beside level 0 to 2 nodes, and a crack (a T-junction) can show along that edge
   until the cell arrives (a frame or two at the ring's edge, where D4 keeps the ring wide enough; longer if a cell
   inside the ring is slow; planner review); accepted, and covered by a test. A cell that **failed** to load is drawn
   from the horizon map too, as any cell not loaded (D15 (a): the horizon map is real data, not invented ground), with
   the same crack along its edges, lasting while the failure does; the failure stays in the log naming its file (a
   third state for `C` stays milestone 7's follow-up), and PLAN 2's "drawn as missing" row and `app::streaming`'s module
   comment change with it. A missing or bad horizon map **fails the startup** with an error naming its file, as a
   missing spawn cell does (D15, expert view). The colors meet at the hand-over too: the cells' 1 m splat and the
   horizon map's 8 m averaged splat differ in sharpness, which may draw a line along level 2's last nodes; it is
   watched with `L` in the `[owner]` check, and if a line shows, fixed in this milestone (a mip bias on the cell's
   splat along level 2's morph band, or a crossfade; D2, expert view).
   Milestone 7's note that the ground set and the drawn set get different radii is not needed: the horizon map draws
   everything beyond the ring, and the ring serves both (planner review). Name for the glossary (CONVENTIONS 1 and
   14), approved by the owner (2026-12-24): **horizon map** (`HorizonMap`), "the whole region's heights and
   splat at a low resolution, always loaded, drawn where the full-resolution cells are not".
4. **Cells on the GPU as textures** (milestone 7's note: "the per-cell vertex buffers (1.51 MiB) and the CPU-built
   vertices go away and a cell drops to about 0.4 MiB"): a cell's drawn data becomes its **bordered heights as a
   texture** (259 x 259 `R32Float` meters, read with `textureLoad` in the vertex shader: D13 (b)), its splat map with
   its mipmaps (D3 (a)), its normal texture with its mipmaps (D7 (b), item 5) and its uniform: 268 324 + 264 196 +
   87 380 + 132 098 + 43 690 B, about 0.76 MiB instead of 1.76 MiB (32 cells about 24 MiB), built on the loader
   threads as today. Each cell keeps **one bind group** (its textures and uniform), the nodes of one cell drawn by one
   instanced draw and the horizon map's by another (D6 (a)), all through **one pipeline and one vertex function** for
   both sources (the same layout), each node an instance with explicit fields (its source, its corner in integer
   coordinates, its level, its morph range), the instances sorted by source, so milestone 10's texture array changes
   only the renderer (D6, expert view). `terrain_vertices` and the shared index buffer go away; the 64 MiB budget,
   the ring (500 / 600 m) and the registration by priority stay as they are (D4 (a)), with a test that the load radius
   covers level 2's range (4 x R0 = 480 m) plus a margin.
5. **Normals** (D3 of milestone 7 kept the one-sample border for this milestone; D7 (b)): a **normal texture** per
   cell, 257 x 257 `Rg8Snorm` (the horizontal components; the up component rebuilt in the shader, so a filtered
   normal stays unit length) with its mipmaps, built on the loader thread from the bordered heights: each texel the
   central differences `Heightmap::sample_normal` gives at its sample (the border's on a cell's edge, so an edge texel
   is identical in both cells), quantized; the horizon map gets its own, computed from its 8 m samples when it loads.
   The fragment shader reads it per pixel, so the lighting does not depend on the level of detail (far hills keep
   their shading) and stays continuous where the cells hand over to the horizon map. At level 0 the light changes
   slightly from today's (8-bit quantization and bilinear filtering instead of the barycentric blend of vertex
   normals), within the 15% of milestone 5's `acceptance_terrain_is_lit_by_its_normals`. No file format changes (the
   cooker may write these textures later: milestone 9).
6. **The far terrain's color** (D3; milestone 4's note: "the color of distant terrain is solved with a
   low-resolution color texture per cell, baked offline"; milestone 5's note: "the splat map has no mipmaps (fine up
   to milestone 5's 450 m overview); distant terrain needs them or the baked color"): the texturing stays
   `terrain_albedo` (planar, layers in the texture array, weights from a splat map), with texture coordinates from a
   position local to each node, whose corner is a multiple of every repeat length (milestone 5's note: "one origin
   per draw, a multiple of every repeat length"), so they keep their precision 4 km away. The splat maps get mipmaps
   (D3 (a)): the cells' built on the loader threads, with floor sizes (128, 64, ... 1) and the half-texel offset of a
   257 side accepted (invisible where those levels are used, beyond about 100 m), and the horizon map's 8 m averaged
   splat too (grazing angles need them; expert review). The splat sampler gets a linear mip filter (today `Nearest`)
   and 16x anisotropic filtering, which wgpu allows only with all three filters linear (expert review on D3); PLAN 2's
   row on the second sampler changes with it.
7. **No lasting cracks** (D8; milestone 7, D13 (b): "camera-relative rounding on shared edges stays a known
   risk to re-check with the LOD's patches"): every node is placed relative to the eye; the shared edges between
   nodes and between levels are where a rounding difference would open a crack. A **render origin** (D8 (a), as the
   expert reframed it): the eye snapped to the meter, so every node corner and patch vertex is an exact integer
   number of meters from the origin, the remainder (under 1 m) carried by the view matrix; a contained change in
   `render::viewpoint`, with a test over a 32 x 32 region. And a vertex shared by two nodes gets its position and its
   morph factor from identical inputs through the same code (the integer grid coordinate in the instance, the morph
   from the position before morphing, one vertex function for the cells and the horizon map; `@invariant` on the
   position if two pipelines draw the terrain; expert review). The only cracks left are those of item 3: the
   transient ones next to a cell still loading, and the lasting ones along a cell that failed to load (D15 (a)).
8. **The sky** (D9 (a); PLAN 2: "atmospheric sky and fog"; DESIGN 14: "stylized, colorful"): a **stylized
   gradient**, a zenith color, a horizon color and a color below the horizon blended by the view direction's height,
   plus a soft glow around the sun's direction; a function of the view direction only (it is infinitely far), drawn
   as one triangle covering the screen **after the opaque geometry**, testing depth equal to the cleared 0
   (reversed-Z) without writing depth, so only the pixels no geometry covers are shaded; its colors are scene data
   next to `Lighting` (the renderer has no default look: CONVENTIONS 7.1, rule 1), provisional, tuned with the owner
   together with `ambient_sky`; dithering only if banding shows. It replaces `CLEAR_COLOR` as what "no terrain here"
   looks like.
9. **Fog** (D10 (b) with (b2); milestone 7's note: "fog should hide the near ring's edge"): **exponential height
   fog**, a density `a x exp(-b x y)` integrated in closed form along the ray from the eye (valleys hazier than peaks,
   the sky above the horizon clear), with a series branch for nearly horizontal rays (WGSL has no `expm1`), plus a
   **distance term**, so the terrain is fully fogged before the region's edge whatever its height. The terrain and the
   meshes (the character, the test cubes) blend towards the fog's color, which is the sky's at the view direction with
   its elevation clamped to at least 0 (so fully fogged terrain equals the sky just above its silhouette, the sun's
   glow included), so the far terrain melts into the sky instead of ending on a line; the debug lines and the text are
   not fogged (developer tools). The fog's values (its densities and the distance term) are scene data, not
   constants (the seeds of graphics options), with a CPU twin for the tests; the mesh shader gets the eye's absolute
   height in `Globals`. The fog function is written once in WGSL and shared by the terrain and mesh shaders (WGSL has
   no `#include`: for example one source prepended to both, validated by the shader test).
10. **The test region grows to 32 x 32 cells** (8 km, D11 (a); milestone 7, D2: "the size a constant, so the stress
    scene can grow it to 32 x 32"; PLAN 1: "terrain up to the region's edge"), so the horizon is kilometers away and
    every level up to 6 is in view; about 408 MB under `target/cooked/`. In this milestone (expert and planner
    reviews): the up-to-date check stops decoding every cell's whole file at each start (`is_current` decodes each
    one: about 408 MB with 32 x 32 cells) and reads **only each cell's header** (D11 (i)): a missing or stale cell is
    still re-cooked, a damaged body fails when it loads (no ground, logged) until `target/cooked/` is deleted; the
    tests that cook the region memoize it once per test process (for example a `OnceLock`); the first cooking runs in
    parallel; the cooking time is measured and recorded in the pull request; the horizon map is generated straight
    from world positions, without depending on every cell being cooked first (item 3).
11. **Seeing the LOD**: a debug key (`L`, off by default, like `C` and `G`) tints the terrain by level of detail (one
    color per level, blended over the morph band, so the morph is visible too), carried as a debug setting of the
    frame like milestone 4's `mipmaps`. The overlay shows the terrain's nodes per level, its triangles (milestone 3's
    statistics already count draw calls and triangles) and the horizon map's memory as its own kind next to the
    cells'.
12. **Every view keeps working**: the character view (the game), the main view, the overview and the far view (the
    cube 8 km away: outside today's region, sky and fog only; with the 8 km region it lies beyond the region's +x edge by
    904 m and its -z edge by 2 149 m, about 2.3 km from the nearest corner, so terrain may enter its frame, far and
    fogged, to be checked by the implementer; expert and planner reviews); `--walk-to` and the captures stay deterministic (the
    selection depends only on the LOD center, the view and what is loaded, which captures already make
    deterministic: milestone 7, D10).
13. **Recording**: the pull request records the decisions in `docs/PLAN.md` (the "World and LOD" rows: CDLOD or
    clipmaps, the horizon map, the cells as textures with their normal textures, the render origin, the test region of
    32 x 32 cells and its header-only up-to-date check; the "Gameplay and presentation" rows: sky and fog; PLAN 5's
    "CDLOD or clipmaps" question closed, and its "normal maps and the material model" question updated with D7 (b) for
    the terrain), adds the glossary term of item 3, updates `docs/DESIGN.md` section 14 only if the owner fixes the
    look of the sky and fog there (D9, D10), and measures the frame's GPU time and the terrain's triangles against
    milestone 7's (2.4 million triangles for the spawn's ring). It also records the splat sampler's change (D3 (a))
    and that a failed cell is drawn from the horizon map (D15 (a)), replacing PLAN 2's "drawn as missing".
14. **The horizon map in the memory accounting**: counted as its own kind, outside the 64 MiB budget of the cells,
    as the layer array and the scene's textures are (milestone 7, D6: counted and shown, not limited); about 12 MiB
    for the 8 km region (1 025 x 1 025: heights 4.0 MiB, splat 4.0 + 1.3 MiB of mipmaps, normals 2.0 + 0.7 MiB;
    planner review).

The work is built in this order, each step seen in the window (D12 (a), the expert's order): the horizon map's
format and its generation (with the 32 x 32 region); the selection, the patch and the morph with `L`, still on the
old background; the render origin; the sky; the fog. **Stopping rule** (D12): if the LOD steps overrun, the agent
stops and asks the owner whether the sky and fog become a milestone of their own (accepting the renumbering of
milestones 9 to 24); it never splits the milestone on its own.

## Out of scope

- HDR, tonemapping and bloom (milestone 17); a physically based atmosphere and aerial perspective (needs HDR; a
  research item); clouds, a day and night cycle, weather, water (PLAN 4, "Research and polish"); shadows
  (milestone 12).
- Mesh LOD and HLOD of props, impostors (milestones 9, 10 and 11); GPU culling and indirect draws (milestone 10, PLAN 2:
  "after measuring").
- Ground queries beyond the full-resolution cells: clicking on far terrain does nothing (no ground there for the
  mouse ray, as today beyond the ring); the server's view of the region (milestone 13).
- Triplanar or biplanar mapping (milestone 5, D8: reconsidered with the art style and the stress scene); virtual
  texturing (research only, milestone 4's note); different layer sets per cell (milestone 28).
- The cooker writing the cells and the horizon map, compression and GPU formats (milestone 9); texture mip streaming
  (milestone 7, D9).
- Real mountains taller than a cell's 256 m span (milestone 28's note).
- Skipping a layer whose splat weight is 0 (`textureSampleGrad` or `textureSampleLevel`, milestone 5's note): an
  optimization for the stress scene, after measuring (CONVENTIONS 9).
- Milestone 7's pull request follow-ups stay follow-ups (planner review): the atomic rename over an open file on
  Windows (the horizon map adds one more file to it), the eviction that asks again for cells that do not fit, the
  ring's and streamer's small per-frame lists, failed cells not outlined by `C`.

## Decisions needed before starting

Each decision lists the options with the facts behind them and the drafter's recommendation, then the views of the
later agents and the owner's choice. Facts checked on 2026-12-24 against the code of pull request #16 (merged into
`main`) and the wgpu-types 31.0.1 sources; the expert review (`game-architect`, 2026-12-24)
checked the wgpu, wgpu-types and naga 31.0.1 sources, the CDLOD and geometry clipmaps papers and the numbers again,
and corrected the facts marked so. D13 and D14 were raised by the expert review, D15 by the planner review
(2026-12-24), which also corrected facts marked so; the drafter revised its recommendations on D4 and D7 after
the expert's corrections, saying so. Sizes in MiB are 2^20 bytes. "Level k" is the
level of detail whose vertices are 2^k m apart (level 0: the cells' 1 m samples).

- **D1. CDLOD or geometry clipmaps** (answered 2026-12-24) (PLAN 5: "CDLOD or clipmaps for the terrain, milestone 8, leaning: CDLOD
  (fits cells and per-node culling)").
  - **(a) CDLOD** (Strugar, "Continuous Distance-Dependent Level of Detail for Rendering Heightmaps", 2009): a
    quadtree over the region; each frame the CPU selects the nodes to draw, each one instance of the same patch mesh,
    at a level chosen by its **3D distance** to the center; vertices morph to the coarser grid in a band at the end of
    each range, which keeps neighbors crack-free without stitching meshes. Fits what exists: a node lies inside one
    cell up to the cell's size, so a loaded cell's texture is a node's data, and a node whose data is not loaded yet
    is simply not subdivided (item 3); per-node frustum culling comes from each node's height range; the triangle
    count follows the distance, not the view's height. Costs: the selection on the CPU each frame (a few hundred
    nodes), heights read in the vertex shader (`textureLoad` is allowed in every stage), one draw per group of nodes
    sharing a texture (D6).
  - **(b) Geometry clipmaps** (Losasso and Hoppe 2004; GPU version in GPU Gems 2, chapter 2): nested square rings of
    a fixed grid centered on the viewer, each level's heights in a texture updated toroidally (a strip of texels
    rewritten as the viewer moves). A constant vertex count and very little CPU work; the levels are chosen by **2D**
    distance under the viewer, and the finest levels are left empty when the viewer is high above the terrain ("it is
    quite common for the finer levels to have empty active regions", Losasso and Hoppe; corrected by the expert
    review: the first draft said a high camera spends its finest level below it); every level needs its heights from a pyramid of the whole region (or a stream feeding
    each level), which the cells do not give directly; culling is per block of the rings.
  - **Recommendation: (a) CDLOD**, the plan's leaning: it maps onto the cells and the streamer as built, culls per
    node with the boxes milestone 7 prepared (the header's height range), and behaves well for the overview and the
    main view.
  - **Expert view** (`game-architect` review, 2026-12-24): **keep (a) CDLOD**, with the fact about clipmaps corrected
    above. The real reasons for CDLOD here: with 32 m leaves and a 32 x 32 patch a level 3 node is 256 m, exactly a
    cell, so a node's data source is clean (the cell up to level 2, the horizon map from level 3); data not loaded
    simply means "do not subdivide"; culling is per node; the level follows the 3D distance, so a slope gets more
    detail than a plane at the same 2D distance, where a clipmap's resolution depends only on the 2D position; the
    same selection serves milestone 12's shadow cascades and can move to a compute shader in milestone 10; clipmaps
    would need a resident pyramid per level, updated toroidally from the cells. Implementation note: Strugar's
    `morphVertex` (checked in the paper's code) moves each odd vertex onto its even neighbor; worked out on a 2 x 2
    case, with the same diagonal (i, j) to (i + 1, j + 1) at every level a full morph reproduces exactly the coarse
    triangles of `Heightmap::triangles`, with exact heights at both ends (samples); it recommends that variant and a
    test covering it, and a selection starting from a grid of root nodes, never assuming a power-of-two region (now
    in scope item 1).
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: (a) CDLOD, with the expert's morph variant (each odd vertex moved onto its even neighbor, the same diagonal at every level, so a full morph reproduces the coarser `Heightmap::triangles` exactly) and its test. It reuses the cells, the streamer and the header's height ranges as built, and the same selection serves milestone 12's shadows.
  - **Owner's choice** (2026-12-24): the synthesis: (a) CDLOD, with the expert's morph variant (each odd vertex onto its even neighbor, the same diagonal at every level) and its test.
- **D2. Where the far terrain comes from** (answered 2026-12-24) (milestone 5's and 7's notes above; PLAN 1: "terrain up to the
  region's edge"). The cells at full resolution cost about 0.38 MiB each on the GPU (item 4): 32 x 32 cells are
  about 389 MiB, far over the 64 MiB budget.
  - **(a) A horizon map: the whole region at one sample every 8 m, in one file, always loaded**: for an 8 km region
    1 025 x 1 025 samples, 2.0 MiB of heights and 4.0 MiB of splat (16-bit samples and RGBA8); for today's 2 km region
    257 x 257, 0.13 + 0.25 MiB. Levels 0 to 2 read the loaded cells, levels 3 and up the horizon map. The samples are
    exact decimations of the cells' (every 8th sample, the same step and an integer base), so where level 2 morphs
    into level 3 both read identical heights: no crack between the cells and the far terrain. One extra file, written
    by the generator now and the cooker later; with the cells' 16-bit samples and step, the region must span at most
    256 m of height, as a cell does (milestone 28's note). Other spacings: 4 m (2 049^2: 8 + 16 MiB) or 16 m
    (513^2: 0.5 + 1 MiB). **The file**: its own (for example magic `ROLHRZN`), next to the manifest, which stays the
    small file the server reads; or a section added to the manifest (a version 2), which milestone 7's note named
    as the place for a pyramid.
  - **(b) Coarse levels inside each cell's file**, loaded by more rings (for example 65 x 65 samples within 2 km,
    17 x 17 beyond): the data streams as the cells do and scales to regions of any size, but a far node can then be
    no larger than a cell (more nodes and draws far away), every far ring is another streaming state, and the
    horizon shows holes until its cells arrive.
  - **(c) Every cell at full resolution**: no new data, possible only for today's 2 km region (64 cells, about
    24 MiB); not the "horizon" of an 8 km region.
  - **Recommendation: (a), 8 m, in a file of its own**: small enough to keep whole for the largest region, no holes
    while streaming, exact where it meets the cells, and the server never reads it. 8 m puts the hand-over between
    the cells and the horizon map at level 3, about where milestone 7's 500 m ring ends with D4's ranges.
  - **Expert view**: **reframe (a)**: a file of its own, 8 m, always loaded, and right to keep it out of the manifest
    the server reads. The problem: 16-bit samples with a single base limit the **whole region's** relief to 65 535 x
    1/256 m = 256 m, where today the limit is per cell (each cell has its base, so a region may have more relief);
    extending it to the whole region contradicts PLAN 1's distant mountains and paints the project into a corner for
    an 8 km region with mountains. A cheap alternative: the steps as `i32` on disk (1 025^2 x 4 B = 4 MiB at 8 km),
    still exact (a horizon sample is the cell's base plus its sample, the same integer), and `R32Float` meters on the
    GPU (4 MiB), since an `f32` holds every multiple of 1/256 exactly up to 65 536 m; a base per cell area also
    works but is more complex (an edge sample belongs to two cells) (now D13 and D14). Two more points: the
    generator should write the horizon map straight from world positions (about a million samples), without
    depending on all 1 024 cells being cooked (this matters for D11), and the test compares it with the cells
    decimated on a sample of cells (now in scope item 3); and the change of color and normal between a cell and the
    horizon map (level 2 to 3): the geometry meets exactly, but the cell's 1 m splat and the horizon map's averaged
    8 m splat differ in sharpness (an 8 m texel is about 13 pixels 512 m away), which may draw a line at the node's
    border: an owner check with `L` (now in the `[owner]` criterion), and if it shows, bias the cell splat's mip
    level to about 3 along level 2's morph band, or crossfade.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow the expert's reframing of (a): a horizon map at 8 m in a file of its own (outside the manifest the server reads), always loaded, generated straight from world positions, its heights encoded as D14 says. The hand-over between a cell's splat and the horizon map's is watched with `L` in the `[owner]` check; the mip bias or the crossfade only if a line shows, not built up front.
  - **Owner's choice** (2026-12-24): the synthesis: (a) as the expert reframed it: a horizon map at 8 m in a file of its own, always loaded, generated from world positions, its heights encoded as D14 says; the hand-over to the cells watched with `L`, and fixed in this milestone if a line shows.
- **D3. The terrain's color at a distance** (answered 2026-12-24) (milestone 4's note: a low-resolution color texture baked
  offline; milestone 5's note: the splat map has no mipmaps). Today a pixel samples the 257 x 257 splat map at full
  resolution and the four layers with mipmaps. Beyond about 450 m (milestone 5's overview), a pixel covers several
  splat texels and the splat map aliases (shimmers as the camera moves); 4 km away a pixel covers about 4 m (a 1 280
  pixel wide image, 72.7° across). Milestone 4's mip builder takes power-of-two sides only; a 257-wide chain
  (128, 64, ...) no longer puts texel centers on samples (half a texel off at level 1, about 0.5 m).
  - **(a) Splat mipmaps for the cells, built on the loader threads, and the horizon map's splat averaged over each
    8 m**: one shader path (splat weights and the layers' own mipmaps, which converge to each layer's average color),
    the half-texel offset accepted (invisible where those levels are used: beyond about 100 m); about 0.08 MiB more per
    cell. 8 m texels need no mipmaps up to 8 km seen head-on, but do at grazing angles (corrected by the expert
    review: see its view).
  - **(b) A color map baked from the splat and the layers' average colors**, for the horizon map (and, as milestone 4's
    note says, per cell): one texture read per pixel far away instead of five, but baking needs the layer textures at
    cooking time (the generator does not read them today) and a changed layer means re-baking; the cells' splat maps
    near the hand-over still alias without mipmaps.
  - **(c) No mipmaps; sample the splat map at the level the node's spacing suggests** (`textureSampleLevel`): cheaper
    to build, but a level change of the node would change the color abruptly.
  - **Recommendation: (a)**: the same shading everywhere, no baking step before milestone 9's cooker, and it fixes
    the aliasing milestone 5 left; (b) is the cooker's optimization once the stress scene measures the fragment cost.
  - **Expert view**: **keep (a), with corrections**. "8 m texels need no mipmaps up to 8 km" holds only seen head-on
    (corrected above): at grazing angles a pixel's footprint is very elongated; with the eye about 16.6 m up (the chase
    camera at 30 m and 30°), flat ground 2 km away has a footprint of about 2.3 m across and about 275 m along the
    view, so without mipmaps the horizon map's splat shimmers: it needs mipmaps too (+33%, about 1.3 MiB at 8 km). The
    splat sampler has `mipmap_filter: Nearest` and no anisotropy today (`gpu_terrain.rs`): for mipmaps to help it needs
    a linear mip filter, and `anisotropy_clamp` 16 is recommended too, which wgpu allows only with all three filters
    linear (checked in wgpu-core 31). The levels of a 257 side have floor sizes (128, 64, ... 1) and milestone 4's
    builder accepts only powers of two: accepting the half-texel offset is right. (b), the baked color, stays the
    cooker's optimization: agreed.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow the expert: (a) with its corrections: mipmaps for the cells' splat maps and for the horizon map's averaged splat, a linear mip filter and 16x anisotropy on the splat sampler (all three filters linear), the half-texel offset of a 257 side accepted. One shading path everywhere and milestone 5's aliasing fixed; the baked color stays the cooker's optimization.
  - **Owner's choice** (2026-12-24): the synthesis: (a) with the expert's corrections: mipmaps for the cells' and the horizon map's splat, a linear mip filter and 16x anisotropy on the splat sampler, the half-texel offset accepted.
- **D4. The levels of detail: patch, ranges and the full-resolution ring** (answered 2026-12-24). **The leaf and the patch**:
  either a node of 32 x 32 m at level 0 drawn with one patch of 32 x 32 quads (2 048 triangles), a level 3 node then
  being exactly a cell (the hand-over to the horizon map at 8 m), a min/max pyramid of 85 ranges per cell; or 64 m
  leaves with a 64 x 64 patch (8 192 triangles): a quarter of the nodes and draws, coarser culling (more triangles
  drawn off screen), and a level 2 node is a cell, so the hand-over at 8 m falls inside a level 3 node of 512 m that
  spans four cells (planner review: the first draft stated the 32 m leaf as a fact). The figures below are for 32 m
  leaves; a node at level k covers 32 x 2^k m with the same patch. Level k is drawn up to `R0 x 2^k` meters from the LOD center, morphing over the last
  third of its range (Strugar's usual band). Two neighbors differ by at most one level if each range grows by more
  than a node's diagonal, so R0 must exceed about 91 m with 32 m leaves. The triangles drawn, before frustum culling
  and in a full circle (fewer at the region's edge), are about `pi x R0^2 / 1 024` nodes for level 0 and
  `0.75 x pi x R0^2 / 1 024` per further level:
  - **(a) R0 = 128 m**: level 0 to 128 m, 1 to 256 m, 2 to 512 m, 3 to 1 km ... 6 to 8 km; about 50 + 38 per level
    nodes, about 0.57 million triangles for an 8 km horizon (a quarter to a third after culling); a quad spans about
    7 pixels at the end of its range at the center of a 720 pixel high image (about 14 on the owner's Retina screen;
    corrected by the expert review, the first draft said 8).
  - **(b) R0 = 256 m**: four times the nodes (about 2.2 million triangles before culling, near milestone 7's 2.4
    million), quads of about 4 pixels.
  - **The full-resolution ring**: levels 0 to 2 need the cells within 4 x R0 of the center: 512 m with (a), which
    milestone 7's ring (load 500 m, unload 600 m) does not quite cover: a node between 500 and 512 m whose cell is not
    loaded is drawn from the horizon map at level 3 next to level 2 nodes not fully morphed (about 0.93 at 500 m), a
    crack that lasts (corrected by the expert review: the first draft called it harmless). A load radius of at least
    4 x R0 plus a margin closes it (for example R0 = 120 m, or the ring at 520 / 620 m). With (b) the cells would be needed to 1 024 m (about 67
    cells on average within 1 024 m, about 80 with a 100 m hysteresis: 25 to 30 MiB). Either way, the ground queries keep the same ring.
  - **Recommendation: (a) with R0 = 120 m, the 32 m leaf and its 32 x 32 patch, and milestone 7's ring and budget
    unchanged** (revised after the expert review found the crack between 500 and 512 m with R0 = 128 m: level 2 then
    ends at 480 m, 20 m inside the load radius): about a quarter of today's triangles for a horizon 16 times farther,
    the ring and budget as measured, a test that the load radius covers 4 x R0 plus a margin, and R0 data the owner
    can raise (with the ring) if the detail drops too soon (the GPU time is an `[owner]` measurement).
  - **Expert view**: **keep (a)'s approach, changing the condition**. In CDLOD's `LODSelect` (checked) a node is
    subdivided when its box touches the sphere of the finer range, so a cell (a level 3 node) is split into level 2
    nodes, which read the cell, whenever its box is within 4 x R0 = 512 m: every cell within 512 m must be loaded.
    The ring loads to 500 m: between 500 and 512 m the cell may be missing, and the node drawn at level 3 next to
    level 2 nodes whose morph at 500 m is (500 - 341) / 171, about 0.93, not 1: a T-junction that lasts, which the
    draft accepted explicitly (corrected above), so "no cracks by construction" would be false. The rule to adopt:
    4 x R0 at most the load radius, with a margin: R0 = 120 m (levels to 120, 240 and 480 m, 20 m to spare), or the
    ring at 520 / 620 m; it prefers R0 as data (not a hidden constant: it will be a graphics option) and a test that
    the ring covers level 2's range plus a margin; the 3D distance is never less than the 2D one, so a 2D radius is
    enough. Transient cracks while a cell loads (one or two frames, at the edge) remain possible and acceptable, but
    the text must not promise "by construction". A quad at the end of its range covers about 6.8 pixels at the center
    of a 720 pixel high image, not 8 (72.7°/1 280 is the mean angle per pixel; corrected above); this does not change
    the choice. The node and triangle counts, and the 67 and about 80 cells within 1 024 m, check out.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both, who now agree: (a) with R0 = 120 m (levels to 120, 240 and 480 m), 32 m leaves and a 32 x 32 patch, milestone 7's ring (500 / 600 m) and budget unchanged; R0 as data, not a hidden constant, with a test that the load radius covers 4 x R0 plus a margin. The text promises no lasting crack where the data exists, only the transient ones of item 3.
  - **Owner's choice** (2026-12-24): the synthesis: (a) with R0 = 120 m (as data), 32 m leaves and a 32 x 32 patch, milestone 7's ring and budget unchanged, a test that the load radius covers 4 x R0 plus a margin.
- **D5. The center of the levels of detail** (answered 2026-12-24). Milestone 7's rings are centered on the character.
  - **(a) The camera's eye** (the usual choice: detail where the viewer is): in the character view the eye is at
    most 30 m from the character, so it barely differs from (b); in the developer views (main view up to 300 m,
    overview at 450 m) the ground around the character and the origin is drawn at level 2, so milestone 5's overview
    tests (silhouettes and normals compared with the 1 m ground query) see a 4 m grid and change by design.
  - **(b) The character, as the rings**: the same center as the streaming, so the full-resolution data is exactly
    where the finest levels are; the developer views see the rings of detail around the character from above (what
    `L` is for), and milestone 5's overview tests compare the image with the 1 m query near the origin, though not
    unchanged: their points (`single_layer_pixels`, within +-128 m of the origin, odd sample indices) reach up to
    about 190 m from the character at (9, 13), into level 0's morph band and level 1, where exactly those odd vertices
    morph away, so they are limited to level 0's unmorphed range or changed by design with D4 and D7 (planner
    review); in the game the screen error is up to 30 m off its ideal, irrelevant at these ranges.
  - **Recommendation: (b)**: it keeps the finest levels and the full-resolution cells on one center, keeps the
    earlier tests meaningful, and shows the LOD from the developer views; the camera can become the center once the
    camera and the character can be far apart (never, in the game's chase camera).
  - **Expert view**: **keep (b), reframing the question**: the real question is an invariant, **the LOD center is the
    streaming center**, both chosen by `app` per camera mode. With (a), an eye up to 30 m from the character would
    need 30 m more ring; the far view and the overview would ask for full resolution where nothing is loaded; once
    milestone 28's editor has a free camera, both centers move together. (b) also keeps milestone 5's tests
    meaningful: the drafter is right.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: (b) the character, with the expert's invariant written into the scope: the LOD center is the streaming center, both chosen by `app` per camera mode. It keeps the full-resolution data under the finest levels in every view and milestone 5's tests meaningful (their points limited to level 0's unmorphed range).
  - **Owner's choice** (2026-12-24): the synthesis: (b) the character; the LOD center is the streaming center, both chosen by `app` per camera mode.
- **D6. How the cells' heights are bound** (answered 2026-12-24) (PLAN 5: "how materials are bound for GPU-driven rendering,
  milestones 9 and 10: texture arrays work everywhere"). Up to 32 cells are loaded (milestone 7, D5).
  - **(a) A bind group per cell, as today** (its heights, splat map and uniform), the nodes of one cell drawn by one
    instanced draw, the horizon map's nodes by another: about one draw per visible loaded cell plus one, a few dozen;
    the smallest change from milestone 7.
  - **(b) A texture array of fixed slots** for the cells' heights and splat maps (for example 64 slots, D13's height
    format and RGBA8 layers, within the default limit of 256 layers), every node one instance of a single draw that names its
    slot: one draw for the whole terrain and the step towards GPU-driven rendering (milestone 10); the array's size
    is allocated up front and becomes the budget.
  - **Recommendation: (a)** now; (b) with milestone 10's indirect draws, when the draw count is measured to matter.
  - **Expert view**: **keep (a)**: a few dozen draws are irrelevant. Two additions, so milestone 10's switch is cheap:
    one pipeline and one vertex path for the cells and the horizon map (the same layout, possible with `R32Float` for
    both, D13), and an instance with explicit fields (source, corner in integer coordinates, level, morph range),
    sorted by source; a texture array or bindless binding then changes only the renderer. The default limit of 256
    layers is checked; the horizon map would never join the cells' array (another size).
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow the expert: (a) a bind group per cell, with its two additions: one pipeline and one vertex function for the cells and the horizon map (one layout, `R32Float` for both with D13 (b)), and an instance with explicit fields (source, integer corner, level, morph range) sorted by source, so milestone 10's texture array changes only the renderer.
  - **Owner's choice** (2026-12-24): the synthesis: (a) a bind group per cell, with one pipeline and one vertex function for the cells and the horizon map and an instance with explicit fields sorted by source.
- **D7. The terrain's normals at every level** (answered 2026-12-24) (milestone 7's note: "if the LOD needs normals independent of
  the mesh's resolution, a cooked normal map per cell may replace the vertex normals"; milestone 5's acceptance test
  `acceptance_terrain_is_lit_by_its_normals` compares the image with `normal(x, z)` within 15%).
  - **(a) Vertex normals computed in the vertex shader** from the height texture, by central differences at the
    node's spacing (morphed with the vertex): no extra data; at level 0 exactly today's normals (the border's on a
    cell's edge); farther away the lighting is as coarse as the grid (small hills lose their shading with distance,
    smoothly over the morph band). As written it cannot be computed on a cell's edge at levels 1 and 2: the
    differences need samples 2 and 4 m beyond the edge, and the border has 1 (corrected by the expert review).
  - **(a') The 1 m normal of the vertex's own sample** (raised by the expert review): central differences at 1 m,
    computable everywhere with the border, exactly today's normals at level 0; farther away each vertex carries the
    normal of its own 1 m spot (the horizon map's at 8 m), so the lighting changes between levels.
  - **(b) A normal texture per cell, built on the loader thread from the bordered heights** (257 x 257, for example
    RG8 signed, 0.13 MiB), and one for the horizon map, read per pixel: lighting independent of the level (far hills
    keep their shading), no file change; at level 0 bilinear filtering of the normals differs a little from the
    query's barycentric blend.
  - **(c) A normal map cooked into the cell format** (a new section): as (b), computed once by the generator, later
    the cooker; a format version and more cooking.
  - **Recommendation: (a')** (revised: the first draft recommended (a), which the expert review showed cannot be
    computed on cell edges at levels 1 and 2): no new data, exact at level 0, and the lighting change with distance is
    under the fog; (b) is the upgrade if the owner sees flat distant hills. D7's answer also feeds PLAN 5's "normal
    maps and the material model" question, due before milestone 9.
  - **Expert view**: **change to (b)**, a normal texture per cell with mipmaps, built on the loader thread. (a) as
    written cannot be computed on a cell's edge at levels 1 and 2 (corrected above). More importantly, lighting that
    changes with the level is the most visible LOD artifact, more than the geometry; with normals in a mipmapped
    texture the light is independent of the level and the hand-over from a cell to the horizon map is continuous. The
    geometry clipmaps paper does this and says why (an 8-bit normal map, "since one normal per vertex is too
    blurry"); the CDLOD demo's table lists "hm+nm+om", read as a normal map (an inference). Format: `Rg8Snorm` (core,
    filterable, checked): 257^2 x 2 B = 0.126 MiB, about 0.17 MiB with mipmaps, or `Rgba8Snorm` to renormalize xyz
    after filtering; the horizon map gets its own, computed when it loads; at level 0 bilinear filtering differs
    little from the barycentric blend, within the 15% of the lighting test; milestone 9 may move it to BC5. The
    smallest alternative, if the owner prefers simplicity: (a'), accepting the light change between levels.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow the expert: (b) a normal texture per cell with mipmaps (`Rg8Snorm`, the up component rebuilt in the shader), built on the loader thread from the bordered heights, and one for the horizon map computed when it loads. Departing from the drafter: (a') point-samples a 1 m normal at vertices 2 to 64 m apart, which aliases (distant hills flicker as the selection moves) and changes the light at every level and at the hand-over to the horizon map, the LOD artifact the owner would see most; (b) costs about 0.17 MiB per cell and no file change, and answers part of PLAN 5's normal map question. Its price: at level 0 the light changes slightly (8-bit quantization and bilinear filtering instead of the vertex blend), so scope item 5's "the lighting near the character does not change" becomes "within the 15% of milestone 5's lighting test".
  - **Owner's choice** (2026-12-24): the synthesis: (b) a normal texture per cell with mipmaps (`Rg8Snorm`, the up component rebuilt in the shader), built on the loader thread, and one for the horizon map; at level 0 the light may change within the 15% of milestone 5's lighting test.
- **D8. Cracks from camera-relative rounding** (answered 2026-12-24) (milestone 7, D13 (b): "a known risk to re-check with milestone
  8's patches"). A vertex on an edge shared by two nodes is `fl(corner_A - eye) + 32` in one and
  `fl(corner_A + 32 - eye)` in the other, which can differ by an ulp (0.24 mm between 2 and 4 km from the eye, 0.49 mm beyond; corrected by the expert review: the first draft said
  "from the origin"); CDLOD adds hundreds of
  such edges, between levels too, and they move every frame with the selection. Milestone 7's crack test found none
  between cells.
  - **(a) A render origin now**: the eye snapped to a grid of 1/1 024 m, `corner - origin` exact for every node corner
    of an 8 km region (multiples of 1/1 024 m below 2^14 m, more than the region's 11.6 km diagonal, need at most 24
    bits, an `f32`'s precision), the vertex's `+ local offset` exact as well, and the remainder (under 1 mm) carried by the view matrix: shared vertices become bit for bit identical,
    with a `[check]` test over the region. A contained change in `render::viewpoint`.
  - **(b) Only if the crack test shows it**, as milestone 7 decided.
  - **Recommendation: (a)**: with patches the edges multiply and change every frame, a capture samples one view, and
    the fix is small and testable without a GPU.
  - **Expert view**: **keep (a), reframing the detail**: 1/1 024 m is not needed; snapping the origin to the meter
    (or to the leaf's size) already makes `vertex - origin` an exact integer, and the remainder (under 1 m) gives
    errors of about 6e-8 m near the eye, negligible. What guarantees no cracks is something else: a shared vertex must
    get its position and morph factor from identical inputs through the same code (the integer grid coordinate in
    the instance, the morph from the position before morphing, one vertex function for the cells and the horizon
    map; `@invariant` on the position if there are two entry points or pipelines, which naga emits in HLSL, SPIR-V
    and MSL, MSL 2.1 or later) (now in scope item 7). Wording: the ulps are measured from the eye, not the origin
    (corrected above).
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow the expert: (a) reframed: the render origin snapped to the meter (node corners and patch offsets are then exact integers relative to it, the remainder under 1 m carried by the view matrix), and the real guarantee in scope item 7: a shared vertex gets its position and morph factor from identical inputs through the same code. Small, contained in `render::viewpoint`, testable without a GPU.
  - **Owner's choice** (2026-12-24): the synthesis: (a) as the expert reframed it: the render origin snapped to the meter, and shared vertices computed from identical inputs through the same code.
- **D9. The sky** (answered 2026-12-24) (PLAN 2: "atmospheric sky and fog", "forward rendering ... no global illumination"; DESIGN
  14: "stylized, colorful"; no HDR before milestone 17, so colors stay in 0..1).
  - **(a) A stylized gradient**: a horizon color, a zenith color and a color below the horizon, blended by the view
    direction's height, plus a soft glow (and optionally a disk) around the sun's direction; drawn as one triangle
    covering the screen at infinite depth (depth 0 with reversed-Z), behind everything. A few lines of WGSL, values as
    scene data; the look tuned with the owner (provisional, like milestone 6's feel numbers). The default sun is about
    59° high (`direction_to_sun` (0.5, 1, 0.35)) and the chase camera looks at most 20° up, so its glow is rarely in
    view.
  - **(b) An analytic physical sky** (Preetham 1999, or Hosek and Wilkie 2012): realistic colors from the sun's
    position and the air's turbidity, needed for a day and night cycle later; without tonemapping its range must be
    squeezed into 0..1 by hand, and its look is realistic rather than stylized.
  - **(c) A precomputed atmosphere** (Bruneton 2008, Hillaire 2020: lookup textures computed on the GPU, aerial
    perspective included): the reference of modern engines, several passes and textures; belongs with HDR.
  - **Recommendation: (a)**: matches the stylized look, costs nothing, no HDR needed; (c) can replace it with
    milestone 17's HDR if the owner wants a day and night cycle.
  - **Expert view**: **keep (a)**. Draw the sky after the opaque geometry, testing depth equal to the cleared 0
    (reversed-Z) without writing depth, so only empty samples are shaded (a small gain on the M1's tile-based GPU,
    not on the immediate-mode GPUs of Windows and Linux; its own knowledge, not verified). The fog uses the same
    function as the sky (D10); dithering only if banding shows; the sky's colors and `ambient_sky` tuned together.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: (a) a stylized gradient with a soft sun glow, drawn after the opaque geometry with a depth-equal test and no depth writes, its colors scene data tuned with the owner together with `ambient_sky`; dithering only if banding shows.
  - **Owner's choice** (2026-12-24): the synthesis: (a) a stylized gradient with a soft sun glow, drawn after the opaque geometry with a depth-equal test, tuned with the owner together with `ambient_sky`.
- **D10. The fog** (answered 2026-12-24) (milestone 7's note: "fog should hide the near ring's edge, where the world ends until the
  far ring exists"; with D2 the far terrain reaches the region's edge, which the fog then hides).
  - **(a) Distance fog**: `1 - exp(-density x distance)` towards the sky's horizon color; one parameter; valleys and
    peaks fade alike.
  - **(b) Exponential height fog** (as Unreal's "Exponential Height Fog"): the density falls with height,
    `a x exp(-b x y)`, integrated in closed form along the ray from the eye; valleys are hazier than peaks, and
    looking up the fog thins out, so the sky above the horizon stays clear; about ten lines of WGSL more than (a),
    with a CPU twin for the tests; the color the sky's horizon color, optionally warmer towards the sun.
  - **(c) Aerial perspective from a physical atmosphere**: only with D9 (c).
  - Either way the fog applies to the terrain and the meshes, not to debug lines or text, and its values are scene
    data tuned with the owner (for example the terrain at the region's edge fully fogged from the spawn).
  - **The region's edge** (raised by the expert review, made a sub-choice by the planner review): with (b) alone,
    high terrain at the region's edge can stay visible as a cut against the sky; **(b1)** (b) alone, the owner
    accepting the cut until regions get designed edges (PLAN 3: a pass), or **(b2)** (b) plus a distance term, so
    the terrain is fully fogged before the region's edge whatever its height (one more number).
  - **Recommendation: (b), with (b2)**: the look of BotW's distant hazy valleys that PLAN 1 points at, for little
    more than (a); the distance term keeps the test region's edge from cutting the sky until real edges exist; the
    parameters are three numbers.
  - **Expert view**: **keep (b), with three conditions**: the fog's color is `sky(the direction with its elevation
    clamped to at least 0)`, not a constant, so fully fogged terrain equals the sky just above its silhouette, the
    sun's glow included; stable for horizontal rays: WGSL has no `expm1`, so a series branch for small |b x dy| (the
    draft already asks for the test); and the region's edge: height fog alone may leave high terrain at the edge
    visible as a cut against the sky, so either a distance term is added or the owner accepts it (real regions will
    have designed edges, PLAN 3: a pass). The mesh shader needs the eye's absolute height in `Globals`. R0 (D4) and
    the fog's density as data, not constants, since they will be graphics options.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: (b) exponential height fog with (b2), a distance term so the region's edge is fully fogged whatever its height, and the expert's conditions: the fog's color is the sky at the view direction with its elevation clamped to at least 0, a series branch for nearly horizontal rays (with its test), the eye's absolute height in `Globals`, the densities as data.
  - **Owner's choice** (2026-12-24): the synthesis: (b) exponential height fog with (b2) a distance term, the fog's color the sky at the clamped direction, a series branch for horizontal rays, the densities as data.
- **D11. The test region's size** (answered 2026-12-24) (milestone 7, D2: "the size a constant"; PLAN 1: an 8 x 8 km region). Today
  8 x 8 cells (2 km): the region's edge is about 1 km from the spawn, so the "horizon" is 1 km away and only levels 0
  to 4 ever appear (the farthest corner is about 1.45 km from the spawn). Cooked size about 398 KB per cell; milestone 7 measured about 2 s for the heights alone of a
  32 x 32 region (the ignored slope sweep), and the generator's constant slope factor (0.7) already keeps a 32 x 32
  region under 48°. `cargo xtask check` cooks the test region too: `the_cooked_test_region_decodes_to_the_generator_samples`
  compares every cell with the generator.
  - **(a) 32 x 32 cells (8 km, PLAN 1's target)**: about 408 MB under `target/cooked/` (cloned instantly into each
    worktree on APFS, copied on other filesystems), every level up to 6 in view, the first run cooking for some
    seconds (to measure); the test comparing every cell samples some instead.
  - **(b) 16 x 16 cells (4 km)**: about 102 MB, levels up to 5, the edge about 2 km away.
  - **(c) 8 x 8 cells, as today**: nothing to cook; the horizon is the region's edge 1 km away, which the fog must
    then hide at 1 km (a dense haze).
  - **The up-to-date check with a larger region** (raised by the expert review; a trade-off found by the planner
    review): `is_current` decodes each cell's whole file, so milestone 7 re-cooks a damaged cell. **(i)** Check only
    each cell's header (48 bytes): fast, but a damaged body is no longer re-cooked: it fails when it loads (no
    ground, logged) until `target/cooked/` is deleted. **(ii)** A "region complete" stamp written after cooking,
    with the source's stamp: one file read at start, the same loss as (i). **(iii)** Keep decoding everything: about
    408 MB read at every start with 32 x 32 cells.
  - **Recommendation: (a), with (i)**: the horizon this milestone is about, measured at the size the game targets;
    the cost is disk in `target/` and a slower first run; the header check keeps a missing or stale cell re-cooked,
    and a damaged body is a cooking bug the load already reports.
  - **Expert view**: **keep (a), on conditions** to solve in this milestone. (1) The up-to-date check: `is_current`
    reads and decodes each cell's whole file (`app/cooked.rs`, lines 100 to 109), so with 1 024 cells every client
    start (`session.rs:141`) and each of the 13 calls of `ensure_region`, `cooked_ground` and `cooked_cell` in the
    tests (acceptance tests included) reads about 408 MB; ways out: check only the header, or a "region complete"
    stamp (a damaged body is already caught when the cell loads: no ground, logged), and the tests memoize with
    `OnceLock`. (2) The horizon map generated straight from world positions. (3) The first cooking in parallel; it
    also runs on every clean CI checkout on the three systems. (4) The far view's framing: the cube at
    (5000, 2, -6245) is beyond the +x edge of a region of +-4 096 m, so terrain may enter it and "sky and fog only"
    may no longer hold (now in scope item 12; corrected by the planner review: the expert said 0.9 km beyond the +x
    edge, but it is also 2 149 m beyond the -z edge, about 2.3 km from the nearest corner). Not verified: the real cooking and decoding time of
    32 x 32 cells (estimated, not run, to avoid writing to `target/`).
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: (a) 32 x 32 cells, with (i) the header-only up-to-date check. The horizon is what this milestone is about and 8 km is PLAN 1's target, which the stress scene needs anyway; on APFS the 408 MB in `target/cooked/` are cloned into each worktree without copying. (i) rather than (ii) because it still re-cooks a single missing or stale cell; a damaged body is a cooking bug the load already logs. The expert's conditions are in scope item 10 (memoized tests, a parallel first cooking, its time measured).
  - **Owner's choice** (2026-12-24): the synthesis: (a) 32 x 32 cells (8 km) with (i) the header-only up-to-date check, and the expert's conditions (memoized tests, a parallel first cooking, its time measured).
- **D12. Trimming the scope** (answered 2026-12-24). Fourteen scope items: a new LOD pipeline (selection, patch, morph, heights in
  textures), a new file format and its generator, the cells' drawn data changed, a render origin, a sky pipeline,
  fog in two shaders, a larger region; about milestone 7's size.
  - **(a) Keep the whole scope.**
  - **(b) Split in two milestones (or pull requests)**: **terrain LOD up to the horizon** (items 1 to 7, 10 to 12)
    and **sky and fog** (items 8 and 9). The spec checker takes whole milestone numbers only, so two milestones mean
    renumbering milestones 9 to 24 and every note naming them (corrected by the expert review: the first draft named
    them 8a and 8b); two pull requests of one milestone would need a change to CONVENTIONS 13 ("one task = one branch
    = one pull request") and to a spec's `Done (<date>, PR #<number>)` status (planner review). 8a alone shows the horizon against the dark background, its far edge
    abrupt; 8b is small.
  - **(c) Trims inside one milestone**: D7 (a) and D6 (a) are already the smallest; D11 (c) keeps the region and
    drops its cooking cost; the `L` tint (item 11) could become an outline of nodes with debug lines.
  - **Recommendation: (a)**: the fog is what makes the LOD's far end look like a horizon, and the sky and fog are
    small next to the LOD; the recommendations above already pick the smallest options.
  - **Expert view**: **keep (a)**. Splitting costs more than it looks: `crates/xtask/src/specs.rs` requires
    `NN-slug.md` and whole numbers in the roadmap, so "8a / 8b" does not exist, and two milestones mean renumbering
    milestones 9 to 24 and every note that names them (corrected above). Instead, order the work inside the
    milestone, each step seen in the window: (1) the format and the horizon map; (2) the selection, the patch and the
    morph with `L`, still on the old background; (3) the render origin; (4) the sky; (5) the fog. A stopping rule: if
    the LOD overruns, the sky and fog become a milestone of their own, accepting the renumbering.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: (a) the whole scope, built in the expert's visible order (horizon map, LOD with `L`, render origin, sky, fog), with its stopping rule made explicit: if the LOD steps overrun, the agent stops and asks the owner whether the sky and fog become a milestone of their own (accepting the renumbering); it never splits on its own. The sky and fog are what make the LOD's far end read as a horizon, so delivering them together is worth the size.
  - **Owner's choice** (2026-12-24): the synthesis: (a) the whole scope, built in the expert's visible order; if the LOD steps overrun, the agent stops and asks the owner whether the sky and fog become a milestone of their own.
- **D13. The heights' format on the GPU** (answered 2026-12-24) (raised by the expert review; scope items 2 and 4). The cells hold
  their heights in memory as `f32` meters (`Heightmap`), decoded from 16-bit samples as `(base + sample) x step`.
  - **(a) `R16Uint`, the file's samples**: 259^2 x 2 B = 0.13 MiB per cell; the vertex shader decodes
    `(base + sample) x step` from the cell's uniform, exact in `f32` as in `rol-world`; the horizon map in the same
    encoding only with D14 (a). (`R16Unorm` would need the optional `TEXTURE_FORMAT_16BIT_NORM` feature, checked in
    wgpu-types 31.0.1.)
  - **(b) `R32Float` meters**, the very values `rol-world`'s `Heightmap` holds: no decoding in WGSL, no integer
    texture, one layout for the cells and the horizon map whatever its encoding on disk (D14); 259^2 x 4 B = 0.26 MiB
    per cell, a cell about 0.51 MiB, 32 cells about 16 MiB, well under the 64 MiB budget. No feature needed; not
    filterable without `FLOAT32_FILTERABLE`, which `textureLoad` does not need (checked).
  - **Recommendation: (b)**: the GPU reads exactly what the queries read, which is what "the surface is the drawn
    triangles" asks, the shader is simpler and one vertex path serves both sources (D6's expert view), for 0.13 MiB
    per cell the budget absorbs.
  - **Expert view**: (raised it) **`R32Float`**, for those reasons: exactly the queries' values, one layout for the
    cells and the horizon map, no integer textures or decoding; +0.13 MiB per cell, about 32 x 0.75 MiB in all with
    its other textures, well under 64 MiB.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: (b) `R32Float` meters: the GPU reads exactly the values the queries read, one layout for the cells and the horizon map, no decoding in WGSL; 0.13 MiB more per cell is well inside the 64 MiB budget.
  - **Owner's choice** (2026-12-24): the synthesis: (b) `R32Float` meters.
- **D14. The horizon map's relief limit** (answered 2026-12-24) (raised by the expert review; D2). A cell spans at most 256 m of
  height (16-bit samples at 1/256 m above its own base); the region as a whole may span more, since each cell has
  its own base.
  - **(a) 16-bit samples above one base for the whole region** (as the first draft had it): 2.0 MiB of heights at
    8 km on disk; the whole region then spans at most 256 m of height, a new limit the cells do not have.
  - **(b) The steps as `i32` on disk**: 4.0 MiB at 8 km; exact (a horizon sample is its cell's base plus its sample,
    the same integer number of steps); no limit beyond the cells'. On the GPU as D13 says.
  - **(c) A base per cell-sized area of the horizon map, 16-bit samples**: 2.0 MiB and no region-wide limit, but a
    sample on a cell's edge belongs to two areas, which complicates the format and the shader.
  - **Recommendation: (b)**: 2 MiB more on disk for no new limit and the simplest exact encoding; the relief limit
    stays the cells' (milestone 28's note).
  - **Expert view**: (raised it) **`i32` steps on disk** (with `R32Float` meters on the GPU): a single 16-bit base
    turns the per-cell limit into a region-wide one, against PLAN 1's distant mountains; a base per cell area works
    but is more complex.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow both: (b) `i32` steps on disk: exact by construction (a cell's base plus its sample, the same integer), no relief limit beyond the cells', 2 MiB more on disk at 8 km.
  - **Owner's choice** (2026-12-24): the synthesis: (b) the steps as `i32` on disk.
- **D15. What a cell that failed to load is drawn as** (answered 2026-12-24) (raised by the planner review; milestone 7, D14 (b): "a
  cell that fails to load is no ground ... drawn as missing", recorded in PLAN 2). With the horizon map, a cell not
  loaded at full resolution is drawn from it (item 3).
  - **(a) From the horizon map, as any cell not loaded**: no hole in the world and no special case in the selection;
    but the cell looks like ground the character cannot walk onto (it stops at its edge, D14 of milestone 7), and
    milestone 7's "drawn as missing" changes.
  - **(b) As missing, as milestone 7 decided**: the selection leaves out the nodes over a failed cell (a hole showing
    the sky, the error logged naming the file): honest, bad cooked data is a bug to fix, not to hide; one more case
    in the selection.
  - **Recommendation: (b)**: it keeps milestone 7's reasoning (a missing cell looks missing, consistent with the
    walking rule and the server) for one test and a few lines.
  - **Expert view** (`game-architect`, 2026-12-24, asked after the planner raised it): **change to (a)**. Milestone 7
    rejected *invented* ground (flat at 0, a cliff the walking rule cannot see). The horizon map is real data,
    written from world positions and exact at every 8th sample, so drawing it hides nothing false. (b) does not
    remove "drawn, but no ground": cells still loading or over the budget are drawn from the horizon map too, and
    the character stops at their edge. `Failed` is forgotten when the cell leaves the ring (`drop_cell`), so with
    (b) the hole appears only as the character approaches. Once the server has the cell (milestone 13), remote
    characters would walk over a hole. (a) costs a lasting crack along that cell's edges (item 7 must say so); the
    failure stays visible in the log and, if wanted, through `C` (a third state in `CellShown`, milestone 7's
    follow-up). Also found: the spec does not say what happens if the horizon map itself is missing or bad (item
    3); the natural answer is to fail the startup with an error naming its file, as a missing spawn cell does
    (one line and a test). Whatever D15's answer, PLAN 2's "drawn as missing" row and `app::streaming`'s module
    comment change with it.
  - **Synthesis** (the agent working with the owner, 2026-12-24): follow the expert: (a) drawn from the horizon map, as any cell not loaded, plus its finding: a missing or bad horizon map fails the startup with an error naming its file, as a missing spawn cell does. Departing from the drafter: the horizon map is real data, not the invented flat ground milestone 7 rejected, and (b) would not remove "drawn but no ground" (cells loading or over the budget already look like that) while adding a case to the selection and a hole that shows only as the character comes near. The failure stays in the log; the lasting crack along a failed cell's edges is accepted and said in scope item 7; a third state for `C` stays milestone 7's follow-up. PLAN 2's "drawn as missing" row and `app::streaming`'s module comment change with it.
  - **Owner's choice** (2026-12-24): the synthesis: (a) drawn from the horizon map, as any cell not loaded; a missing or bad horizon map fails the startup with an error naming its file.

## Acceptance criteria

Each criterion is tagged with how it is verified (`docs/milestones/README.md`). The milestone is done when
`cargo xtask check` and `cargo xtask accept` pass and the owner ticked the `[owner]` items. Thresholds marked
"for example" are fixed by the implementer with the measurement, before the test is written.

- Seen from the character view looking towards the horizon (the chase camera's pitch a little above level), the
  pixels whose ray hits the terrain (the loaded cells, or the horizon map beyond them, asked on the CPU) between
  1 km and a distance fixed independently of D11, where the fog twin's factor is below a threshold (for example
  0.8), and a stated margin (for example 4 pixels) away from any silhouette (the CPU ray reads the 8 m horizon map,
  the drawn far levels are coarser), show fogged terrain, not the sky: their color matches the CPU twin of the fog
  applied to the terrain's color within a tolerance, and differs from the sky's color at that pixel. `[accept: acceptance_terrain_reaches_the_horizon]`
- From a view that looks across several levels of detail (for example the main view zoomed out, with `L` off), no
  terrain pixel away from the horizon's silhouette is pulled towards the sky's color compared with its neighbors, as
  milestone 7's crack test does for cell borders: no crack between nodes or levels. `[accept: acceptance_lod_levels_meet_without_cracks]`
- Above the terrain the image shows the sky: pixels whose ray hits nothing match the CPU twin of the sky at their
  direction, and the sky is visibly different near the horizon and higher up. `[accept: acceptance_sky_is_drawn]`
- Terrain pixels near the character keep their unfogged lit color within a tolerance, and farther pixels move towards
  the fog's color as the CPU twin of the fog says. `[accept: acceptance_fog_fades_distant_terrain]`
- Milestones 3 to 7's acceptance tests still pass, rewritten by design only where the sky replaces `CLEAR_COLOR` as
  the "background" (its CPU twin at the pixel's direction), where pixels beyond the loaded cells now show the horizon
  map's terrain instead of the background, and where the fog changes an expected color (its CPU twin applied):
  `[accept: acceptance_axes_are_drawn]`, `[accept: acceptance_boxes_surround_the_cubes]`,
  `[accept: acceptance_debug_text_is_drawn]`, `[accept: acceptance_msaa_smooths_edges]`,
  `[accept: acceptance_far_view_renders_the_far_cube]`, `[accept: acceptance_capture_is_the_same_every_run]`,
  `[accept: acceptance_depth_cuts_at_the_ground]`, `[accept: acceptance_texture_is_upright]`,
  `[accept: acceptance_srgb_texture_is_decoded]`, `[accept: acceptance_mipmaps_smooth_the_distant_ground]`,
  `[accept: acceptance_terrain_matches_the_ground_query]`, `[accept: acceptance_terrain_shows_its_layers]`,
  `[accept: acceptance_terrain_is_lit_by_its_normals]`, `[accept: acceptance_character_stands_on_the_ground]`,
  `[accept: acceptance_chase_camera_sees_past_the_hill]`, `[accept: acceptance_cells_meet_without_cracks]`,
  `[accept: acceptance_character_walks_across_a_cell_border]`
- The selection, without a GPU: the selected nodes cover every visible part of the region exactly once (no gap, no
  overlap); a node's level follows its distance to the LOD center and D4's ranges; neighbors differ by at most one
  level where the data exists; the morph factor is 0 before the band and 1 at the range's end; nodes outside the
  frustum (by their height boxes) are not selected; a node whose cell is not loaded at full resolution is drawn from
  the horizon map at level 3, never left out (beside finer nodes, the transient crack of item 3, tested); a cell that
  failed to load is drawn from the horizon map like one not loaded (D15 (a)); level k reaches `R0 x 2^k` with R0 taken
  as data (120 m); the load radius covers level 2's range plus a margin (D4); the order is deterministic. `[check: terrain LOD selection tests]`
- At the finest level, the CPU twin of the vertex shader puts every patch vertex exactly on the cell's sample (its
  height bit for bit equal to `rol-world`'s, as the `f32` an `R32Float` texel holds: D13 (b)), the triangles follow `Heightmap::triangles`'
  diagonal, and a vertex fully morphed lies exactly on the coarser level's grid and surface; the vertices of an edge
  shared by two nodes of the same or neighboring levels are identical. `[check: terrain patch tests]`
- The terrain's normals (D7 (b)): a cell's normal texture's texels are `Heightmap::sample_normal` at their samples,
  quantized to `Rg8Snorm` (the border's central differences on an edge, so an edge texel is the same in both cells),
  the normal rebuilt from a texel (the CPU twin of the shader's) is within the quantization's bound of the exact one,
  its mip levels are built from the level below, and the horizon map's texels are the central differences of its
  8 m samples. `[check: terrain normal tests]`
- With the spawn's view, the terrain's selected nodes draw fewer triangles than milestone 7's ring (2.4 million), for
  example under a quarter of it. `[check: terrain triangle budget test]`
- The horizon map: its file has a version and round-trips, bad bytes are refused with descriptive errors, its `i32`
  steps (D14 (b)) equal the cells' base plus sample at every 8th position (D2 (a)) bit for bit, its splat is the
  average over each 8 m with its mipmaps (D3 (a)), the generator writes it from world positions with the cells and
  rewrites it when stale, and a missing or bad horizon map fails the startup with an error naming its file
  (D15). `[check: horizon map tests]`
- A cell's drawn data is its heights texture (`R32Float`), its splat map and its normal texture with their mipmaps,
  and its uniform, built on a loader thread; the memory accounting counts it (about 0.76 MiB) and the horizon map
  (about 12 MiB for the 8 km region) as its own kind. `[check: terrain cell data and registry tests]`
- The render origin is the eye snapped to the meter, and `corner - origin` and every patch vertex's offset from it
  are exact for every node of a 32 x 32 region and eyes anywhere over it (D8 (a)). `[check: render origin test]`
- The fog's CPU twin: 0 at the eye, growing with distance, towards 1 far away; the height fog's closed form matches
  a numerical integration of the density along rays, including horizontal ones (the series branch); with the distance
  term (D10 (b2)) the factor at the region's edge seen from the spawn is above a threshold (for example 0.99) whatever
  the terrain's height; the fog's color is the sky's twin at the direction with its elevation clamped to 0. The sky's
  CPU twin is continuous across the horizon. `[check: sky and fog tests]`
- Every new shader and shader change validates with naga, and every new uniform and instance struct matches its WGSL
  layout. `[check: shader and layout tests]`
- The sky's and fog's colors stay apart from the colors milestone 3's checks look for (the axes, the boxes, the
  text, the far cube), as milestone 5's ground palette test does for the terrain, so no debug color check passes on
  sky pixels. `[check: sky palette keeps the color checks meaningful]`
- `L` toggles the tint by level of detail; the overlay shows the nodes per level, the terrain's triangles and the
  horizon map's memory. `[check: LOD tint and overlay text tests]`
- `rol-world` still depends only on `glam`, and the client's new code respects the layers (the selection in `scene`,
  no wgpu there). `[check: cargo xtask arch]`
- `cargo xtask check` passes on macOS, Windows and Linux lints. `[check]`
- In the window, walking across the region and turning the camera towards the horizon: terrain reaches the
  horizon, fading into the sky; levels of detail change without popping or cracks (watched with `L`); no line of
  color or light where the cells hand over to the horizon map (expert review on D2); distant terrain does not
  shimmer as the camera moves (D3); the mouse marker and the debug lines beyond about 80 m stay close to the drawn
  ground (item 2); no hole while cells stream in; the sky and fog look right for a stylized world (the provisional values approved or retuned).
  `[owner]`
- The frame's GPU time and the terrain's triangles in the character view are recorded in the pull request on the
  owner's machine, against milestone 7's, and on the weakest machine of PLAN 1's targets (an integrated M1), or the
  gap recorded if that machine is not at hand. `[owner]`

## Tests

`cargo xtask check` (no GPU):

- `rol-world`, horizon map: a round trip; every refusal (magic, version, truncated, sizes, a height range or extent
  that disagrees with the manifest) with its error naming what is wrong; an unknown section skipped; decimating a
  region's cells by 8 gives the horizon map's samples bit for bit, on borders and corners shared by four cells.
- Scene, selection: a flat and a hilly region, LOD centers at the origin, on a cell border and at the region's edge;
  coverage exactly once over the visible area; the level by distance and D4's ranges; at most one level between
  neighbors where the data exists, and the level 3 fall-back beside a cell still loading; a failed cell drawn from the
  horizon map (D15 (a)); the
  load radius covering level 2's range plus a margin; the morph band; frustum culling by height boxes (a node behind the camera, a hill's node inside the view
  while its base is not); the fall-back to the horizon map for a cell not loaded; determinism (the same inputs give
  the same nodes in the same order); the triangle count at the spawn under the budget.
- Scene, patch: the CPU twin of the vertex shader's position at levels 0 to 3: on the cell's samples at level 0
  (bit for bit), the diagonal of `Heightmap::triangles`, full morph on the coarser grid, shared edges identical;
  between level 2 (a cell) and level 3 (the horizon map), identical heights where they meet (D2 (a)).
- Cells on the GPU: the drawn data built on the loader thread (`R32Float` heights, the splat map and the normal
  texture with their mipmaps, its uniform); its bytes; the CPU vertices and `grid_indices` removed (their tests rewritten by
  design, below).
- Render origin (D8 (a)): exactness over a 32 x 32 region.
- Sky and fog: the CPU twins (continuity, limits, the closed form against numerical integration, its series branch
  for nearly horizontal rays); the sky and fog palette kept apart from milestone 3's debug colors (a sibling of
  `ground_palette_keeps_the_color_checks_meaningful`).
- Normals (D7 (b)): the normal texture's texels against `Heightmap::sample_normal` quantized, cell edges identical
  in both cells, the shader's rebuilt normal within the quantization's bound, the mip chain, the horizon map's
  normals.
- Cooking (D11 (a), (i)): the up-to-date check reads only each cell's header (a missing or stale cell is re-cooked,
  a body is never decoded); the region is cooked once per test process; the cooking time recorded in the pull
  request.
- Shaders: naga validation of the new and changed shaders (terrain, sky, mesh with fog, the shared fog source);
  layouts of every new uniform and instance struct (`assert_layout_matches`, `assert_vertex_inputs_match`).
- Overlay and keys: `L`'s tint flag reaches the frame; the overlay's new lines.
- Generator and cooking: the horizon map generated from world positions equals the cells decimated; it is written
  atomically and regenerated when stale; a missing or bad horizon map fails the startup naming its file; the test
  that compared every cell with the generator samples a fixed set of cells instead (rewritten by design).

`cargo xtask accept` (GPU; each renders offscreen at a fixed frame and size, like milestones 3 to 7):

- `acceptance_terrain_reaches_the_horizon` (character view, pitch a little above level).
- `acceptance_lod_levels_meet_without_cracks` (a view across several levels).
- `acceptance_sky_is_drawn`.
- `acceptance_fog_fades_distant_terrain`.

**Existing tests changed by design** (CONVENTIONS 11), with the reason in the commit: every acceptance test that
reads `CLEAR_COLOR` as the background (`background()` becomes the sky's CPU twin at the pixel's direction);
`acceptance_terrain_matches_the_ground_query` (beyond the loaded cells the image shows the horizon map's terrain:
"terrain" is a hit on the cells or on the horizon map); the expected colors of `acceptance_terrain_shows_its_layers`,
`acceptance_terrain_is_lit_by_its_normals` and `acceptance_cells_meet_without_cracks` (the fog's twin applied; their
points limited to level 0's unmorphed range around the LOD center (within 80 m of the character), or their
tolerance reasoned anew with D4 and D7 (b): the lighting test's normals now come from the normal texture, within its
15%); the expected colors of every test comparing a mesh's color, since
the fog applies to meshes too: `acceptance_texture_is_upright`, `acceptance_srgb_texture_is_decoded`,
`acceptance_depth_cuts_at_the_ground`, `acceptance_character_stands_on_the_ground` and the other character tests (the
fog twin applied in the tests' shared `lit` helper); `acceptance_msaa_smooths_edges`, whose `area_colors` assumes one
color per face and a flat background, which fog and a gradient sky break; `scene::camera`'s `overview_sees_the_area_around_the_origin_and_beyond_the_ring`
(beyond the ring the overview sees the horizon map, not the background); in `scene::terrain`,
`mesh_has_one_vertex_per_sample_and_two_triangles_per_square`, `vertices_sit_at_the_query_height_with_the_query_normal`
and `triangles_are_counter_clockwise_and_follow_the_query_diagonal` (the CPU mesh is replaced by the patch, whose
tests take their place); in `render::terrain`, `a_full_cell_owns_about_1_76_mib` (a cell owns about 0.76 MiB: D3, D7, D13); in
`app::cooked`, `the_cooked_test_region_decodes_to_the_generator_samples` (a sample of cells of the 32 x 32 region).
Milestone 7's `a_failed_load_or_a_panicking_loader_becomes_no_ground_naming_the_file` stays as it is: a failed cell
is still no ground; only how it is drawn changes (D15 (a)), which the selection tests cover.

## New concepts

Level of detail (LOD) and why the far terrain needs fewer triangles; a quadtree and selecting its nodes each frame;
CDLOD and geometry clipmaps, and why distance in 3D or in 2D matters; one patch mesh drawn many times (instancing);
reading heights in the vertex shader (vertex texture fetch, `textureLoad`, an `R32Float` texture and why it is read
without a sampler); geomorphing (morphing vertices so a level change never pops) and T-junctions
(why two grids of different density crack and how morphing closes them); frustum culling with bounding boxes;
screen-space error (how many pixels a triangle covers); decimating heights versus averaging colors (exact samples
for geometry, filtered ones for color); mipmaps of a data texture and aliasing far away; camera-relative rounding and
a render origin (exact float arithmetic by construction); drawing the sky with one triangle at infinite depth; fog:
Beer-Lambert extinction, exponential height fog and its closed-form integral along a ray; sharing WGSL code between
shaders; why a physically based sky waits for HDR and tonemapping. Also: bounds by hierarchy (a min/max pyramid per
cell); `@invariant` and why identical math can round differently in two pipelines; normal textures and signed
normalized formats (`Rg8Snorm`, rebuilding the up component); why lighting that changes with the level of detail is
the most visible LOD artifact; cancellation in the fog's closed form and the series
branch that avoids it; a sampler's mip filter and anisotropy on a data texture; drawing the sky after the opaque
geometry with a depth-equal test; always-resident low-resolution data against streamed data.

## Notes for the plan

Questions for later milestones and notes for later specs, moved into `docs/PLAN.md` by this milestone's pull
request.

- **Note for milestone 9 (cooker)**: the cooker writes the horizon map with the cells (D2), and its color for the far
  terrain (D3 (b), a baked color map) if the stress scene finds the far fragments expensive; the terrain's normal
  textures (built on the loader threads in milestone 8, D7 (b)) may be cooked instead (D7 (c)), possibly as BC5;
  PLAN 5's "normal maps and the material model" question keeps the props' part. From the expert review: heights are never block-compressed: BC4 is
  lossy and would break both "the ground is the drawn triangle" and the crack-free decimation; PLAN 5's "BC4 for
  masks and heights" becomes "BC4 for masks".
- **Note for milestone 10 (GPU culling, HLOD)**: the terrain's nodes are the first candidates for GPU culling and
  indirect draws; a texture array of cell slots (D6 (b)) makes the whole terrain one draw.
- **Note for milestone 17 (HDR, bloom)**: a physically based sky and aerial perspective (D9 (c), D10 (c)) need HDR
  and tonemapping; the sky's and fog's colors, and the ambient light, may then come from one atmosphere model.
- **Note for milestone 28 (editor)**: editing a cell rewrites the horizon map's samples over it (every 8th sample)
  and its averaged splat; mountains taller than 256 m need a larger step in the cells and the horizon map alike.
- **Note for milestone 12 (shadows), from the expert review**: the terrain in the shadow pass uses the same
  selection (the same center and ranges) with the light's frustum, or the geometry casting shadows differs from the
  drawn one (acne); the selection already takes the frustum and the center apart.
- **Note for milestones 14 and 16 (remote characters), from the expert review**: level 0's morph starts at about
  80 m and the area of interest reaches about 150 m: monsters and players stand on the 1 m query while the ground is
  drawn morphing, a few centimeters off (about a pixel there); raise R0 or adjust the drawn position with the
  morph's CPU twin if it shows.
- **Note for graphics options (PLAN 4, research), from the expert review**: R0 and the fog's density are data, the
  seeds of quality settings.
- **Note for milestone 32 (second region)**: a region's edge seen from afar is designed (a pass, PLAN 3), not only
  fogged.
- **Note for later (picking far away)**: the mouse ray has no ground beyond the loaded cells; a raycast against the
  horizon map (a `Heightmap` with 8 m spacing answers it as it is) could let a click far away walk towards it.
