# Milestone 5: terrain of one cell

Status: Done (2026-12-18, PR #12)

## Goal

The flat 20 m test slab becomes real ground: one **cell** of terrain, hills built from a heightmap, lit by
normals computed from its heights and painted by blending a few texture layers (for example grass on flat land,
rock on steep slopes) according to a splat map. The test objects of milestones 2 to 4 still stand on a flat area
at the origin. The owner can look over the whole cell, and wherever the mouse points, a marker sits exactly on
the ground and the overlay shows the point's coordinates and height: the `height(x, z)` query and a ray from the
mouse to the ground, which live in the new `rol-world` crate and which the character (milestone 6), the server
(milestone 12) and the chase camera will all use.

## Scope

Where the code goes: the heights and their queries in the new crate **`rol-world`** (CONVENTIONS 4: map data and
queries, depending on no project crate, never on the renderer); in `rol-client`, turning a heightmap into a mesh
and describing the terrain in `scene` (presentation, no wgpu), the overview view and the longer zoom in
`scene::camera`, the terrain pipeline, its shader, the texture array and unprojection in `render`, loading the
files, the generator of the test cell (`app::generated_terrain`, next to milestone 4's `app::generated_textures`)
and the per-frame mouse ray and marker in `app` (CONVENTIONS 7.1).

1. **The `rol-world` crate** (D4): a new workspace member with `[lints] workspace = true`, already guarded by
   `cargo xtask arch` (its rule in `crates/xtask/src/architecture.rs` starts applying when the crate exists). It
   holds a **`Heightmap`**: a square grid of height samples with a spacing in meters and the world position of
   its corner (D1, D2), built from samples handed to it (it reads no files, D4), with a descriptive error when the
   sample count does not match the size (CONVENTIONS 10). It also turns 16-bit samples into meters,
   `base + sample × step` (D2), in a pure constructor: knowledge of the world's format, so the client, the cooker
   and the server (milestone 12) share one formula ("`rol-world` interprets bytes, it never opens files", D4). Plain data and pure functions, no IO, no global state,
   deterministic (CONVENTIONS 6). Later milestones grow it into the `Cell` of the glossary (props, navmesh,
   zones); this milestone only has heights. The samples are in rows: the first sample is the cell's corner, a row
   runs along +x and the rows follow each other along +z; an image (heightmap or splat map) maps the same way,
   its columns along +x and its rows, top to bottom, along +z (so a rule tested on the image lands where the
   test expects it on the ground). The milestone's pull request adds "heightmap" to the glossary (CONVENTIONS 1),
   since the server will use the type too. `rol-world` uses `glam` for vectors (D4), so the same pull request
   amends its row of CONVENTIONS 4 ("may depend on: —" reads as no dependency at all, since the `rol-protocol` row
   names `serde`) in the same commit (CONVENTIONS 15), and adds `png` and `rol-assets` to the `rol-world` rule of
   `crates/xtask/src/architecture.rs`, so that the check enforces what the scope says (no file decoding, no
   cooker). A heightmap that is not square, smaller than 2 × 2 samples, or whose sample count does not match its
   size is refused with a descriptive error.
2. **`height(x, z)`**: the height of the ground at a world point, or `None` outside the heightmap. It returns the
   height of the **triangle the mesh draws** there, not a bilinear blend of the four samples around it: a quad
   split into two triangles is not the same surface as a bilinear patch, and a character standing on the query
   must not float above or sink into what is drawn. Every grid square is split along the same diagonal, and the
   mesh (item 5) uses the same rule; a test checks that both agree.
3. **`normal(x, z)`**: the surface normal from the heights. At a sample it is computed by **central
   differences** (the slope along x and z from the samples on either side), the normal the mesh's vertex there
   gets; at the edge of the cell, where a neighbor sample is missing, the difference is one-sided (D1 says how
   later cells will share their edges). Between samples it is what the GPU shows: the three vertex normals of the
   triangle containing the point, interpolated by the point's position in it (barycentric) and normalized, as
   the rasterizer and the fragment shader's `normalize` do, so the lighting test can predict the pixel. (The
   flat normal of the triangle itself, which matches `height(x, z)`, is what gameplay may want for walkable
   slopes; milestone 6 can add it.)
4. **A ray against the ground** (D11): `raycast(origin, direction, t_min, t_max)` (the interval lets milestone 7's
   region-level raycast drive each cell's, at no cost now) returns the first point where a ray
   meets the terrain (position, distance and normal), or `None`. It is exact, not a fixed-step march: it walks
   the grid squares the ray crosses, in order (a 2D *DDA*, the same walk as a line drawn on a grid), and
   intersects each square's two triangles, so it never skips a thin ridge. It is **watertight** (raised by the
   expert review): instead of a generic ray-triangle test, which can let a ray slip through exactly along an edge
   or the diagonal, inside each triangle the ray crosses it looks for the change of sign of "the ray's height
   minus the triangle's plane" between where the ray enters and leaves the triangle; since `height(x, z)` is
   continuous, no ray can pass through. A ray starting outside the cell enters it first; vertical and grazing
   rays work. The ray is first clipped to the cell's range of heights, so a ray passing above the terrain ends at
   once. The server will use the same query for line of sight (milestone 14).
5. **The terrain mesh** (D5): `scene::terrain` turns a `Heightmap` into plain render data: one vertex per sample
   (position relative to the cell's corner, and the normal of item 3) and two triangles per grid square,
   counter-clockwise seen from above, with **32-bit indices** (a 257 × 257 grid has 66 049 vertices, more than the
   65 536 a 16-bit index can name; milestone 2's `MeshData` stays 16-bit). The terrain has its own vertex type
   (no UV: item 7 computes it), with a layout test against its shader.
6. **Layers and splat map** (D6): the terrain is painted with **four layers**, test patterns generated by code
   like milestone 4's textures (milestone 4, D4: not the game's art), all the same size and format (256 × 256,
   sRGB, with mipmaps), uploaded as one **texture array** (`texture_2d_array`): one texture with several layers
   of equal size, sampled by layer index. Layer 0 is milestone 4's ground pattern (`textures/ground.png`), so the
   ground under the test objects keeps the colors milestone 3's and 4's checks were tuned for. A **splat map**
   (RGBA, one channel per layer, D6) says how much of each layer covers each point of the cell. It has **one texel
   per height sample, 257 × 257, aligned with them**: texel i sits on sample i, so the generator evaluates its rules
   where the heights and normals are (D7), and two neighbor cells (milestone 7) will meet continuously, their edge
   texels duplicated like their edge heights (D1). The shader samples it at `(local / spacing + 0.5) / 257`, the
   center of the texel of the sample at that position. It is a data texture, not a color, so it is uploaded
   **linear** (`Rgba8Unorm`, milestone 4's `Rgba8Linear`, its first use), with a **single level** through a path of
   its own: milestone 4's `TextureData::from_rgba8` refuses sides that are not powers of two and builds mipmaps,
   and the splat map needs neither (at the distances this milestone shows, several pixels still cover each texel;
   distant terrain is milestone 8's). It is sampled with **clamp-to-edge** addressing: the shared sampler repeats (milestone 4, D6), which would
   blend the cell's last texels with its first ones at the edges. That is a second sampler next to PLAN 2's "one
   sampler" (clamping the coordinates in the shader would avoid it, but the hardware's clamp is exact at the
   texel edge and free); the pull request records it in PLAN 2. The terrain shader blends the layers linearly
   by the splat weights (normalized so they sum to 1; weights that sum to 0, a badly painted map, give everything
   to layer 0 instead of dividing by zero).
7. **The terrain shader** (`crates/client/shaders/terrain.wgsl`, its own pipeline, as milestone 4 asked: the
   props' `Material` is not stretched to cover it): texture coordinates come from the **cell-local position**
   seen from above (`u` along +x, `v` along +z, not mirrored seen from above), divided by each layer's repeat
   length in meters, not from vertex UVs. Cell-local and not world: 8 km from the origin an `f32` world
   coordinate keeps only about 0.5 mm, an eighth of a texel of a texture repeating every meter, so textures
   would swim as the camera moves; across cells (milestone 7) the tiling stays seamless as long as the cell size
   is a multiple of every layer's repeat length. This refines milestone 4's note ("UVs from world position"); the
   pull request records it in PLAN 2. Projection only from above (planar) unless D8 chooses triplanar.
   The lighting is the mesh shader's (Lambert sun plus hemisphere ambient), from the same globals. Bind groups
   follow milestone 4's order: group 0 per frame (shared with the mesh and line pipelines, so the `M` mipmap
   toggle applies to the terrain too), group 1 the terrain's textures (layer array, splat map, its clamping
   sampler and a small uniform with the layers' repeat lengths, in 16-byte blocks), group 2 the cell (its
   camera-relative model matrix, as objects have: camera-relative rendering keeps working 8 km away). Every new
   struct sent to the GPU has its layout test. The texturing (splat and layers) is kept in shader functions that
   take only the cell-local position and the normal, so milestone 8 can replace the vertex stage alone.
8. **Registration and drawing**: as with materials, the scene describes the terrain as plain data (asset keys of
   the heightmap, the splat map and the four layers, the layers' repeat lengths, the heightmap's base and step,
   the cell's corner), `app` loads the files before the first frame (CONVENTIONS 9) in the one place used by the
   window and the capture mode, and registers the terrain with the renderer, which returns an opaque id. The
   `RenderFrame` gains the terrains to draw, a slice of (id, corner in world space) holding one cell for now, so
   milestone 7's many cells do not change the API (raised by the expert review). The registered terrain holds
   only what is uploaded (mesh, layers, splat map); where it is drawn is the frame's data, extracted from the
   scene every frame, as objects' matrices are. The renderer never reads the scene. The statistics overlay counts its draw call and triangles.
9. **Files and fallbacks**: the heightmap is a **16-bit grayscale PNG** (`render::texture::decode_png` already
   keeps 16 bits), turned into meters as `base + sample × step`, with the base and step given by the scene (D2).
   The step is a power of two (for the test cell, for example, 1/256 m, about 4 mm, over a 256 m range) and the
   base a multiple of it (for example -64 m), so every height, 0 included, is exactly representable in `f32`; a
   linear map of 0..65535 onto a range such as -64..192 m would put height 0 at sample 16 383.75, and the flat
   area could never be exactly 0 (a factual error of the first draft, found by the expert review). It is not a
   texture, so its sides need not be powers of two (257 × 257, D1). Bad data stays visible and never crashes
   (milestone 4, item 8): a heightmap that fails to load logs an error with the file name and the reason and the
   cell is flat at height 0; a splat map that fails gives the whole cell to layer 0; a layer that fails becomes
   the fallback checkerboard **resized to the layers' size** (a texture array needs layers of equal size, and the
   fallback is 64 × 64), or 256 × 256 if no layer loaded. A layer of another size or format than the others is an
   error of the same kind, with its own message.
10. **The first heightmap and splat map** (D3, D7): generated by deterministic code in the repository and committed
    as PNG under `assets/terrain/`, like milestone 4's textures: an `#[ignore]`d test rewrites them when the
    generator changes, a normal test checks that the committed files **decode** to the generator's samples, and
    `assets/README.md` lists them with source and license. The heightmap has gentle hills and a few steep slopes
    (so the layers and the lighting have something to show) around a **flat area at height 0** under the test
    objects (D9), large enough for the milestone 3 and 4 checks (the test grid of
    `acceptance_mipmaps_smooth_the_distant_ground` spans ±8.5 m; the flat area spans at least ±12 m, blending
    into the hills beyond it). So the terrain acceptance tests have something to check, the generator guarantees
    (and a test asserts) a minimum number of samples where layer 0 and the rock layer each have at least 95% of
    the weight, and of single-layer slopes facing towards and away from the sun. Every layer stays about as bright
    as milestone 3's ground: the main view sees hills behind the cubes' debug boxes (the pillar box's top edge
    projects onto ground about 25 m away, beyond the flat area), and the box test's tolerance depends on that
    brightness (milestone 4's pull request).
11. **The test scene on the terrain** (D9): the terrain replaces the 20 m slab; the cell is placed so the origin
    is its center (corner at (-128, 0, -128) with D1's recommendation) and the test objects keep their positions.
    The ground was object 0 of `Scene::objects` and of the material table; both lose it, and the slab's debug box
    goes with it. The far-origin view (8 km away) is unchanged: there is no terrain there.
12. **Looking around the cell** (D10, D12): the owner can see the whole cell, and the acceptance tests can capture
    a known view of its slopes. The main view's zoom reaches about 300 m, far enough to see the whole cell around
    the origin, and the `F` key cycles through a third view, a fixed **overview** of the cell from above at an
    angle, used by the terrain acceptance tests and the verification mode (an `--overview` flag, in the same style
    as the existing `--far`). There is no movement over the ground (`W`, `A`, `S`, `D` were cut by D12): moving
    over the ground is milestone 6's, with click to walk and the chase camera; while orbiting, the camera may go
    through a hill (keeping it above the ground is that chase camera's job too).
13. **The mouse ray** (item 4): `render::Viewpoint` gains the inverse of its projection: the ray from the eye
    through a pixel (*unprojection*), so that projecting any point of that ray lands back on the pixel (a test
    checks the round trip). With reversed-Z and an infinite far plane, depth 0 is infinitely far and cannot be
    unprojected (w = 0): the ray goes from the eye through the pixel's point on the near plane (depth 1), in
    camera-relative space. Every frame the window casts the ray through the mouse cursor against the terrain;
    the hit is drawn as a debug marker (a small cross a few centimeters above the ground, since straight lines
    over uneven ground would sink under the mesh between vertices, and a short vertical line, with milestone 3's
    debug lines, depth-tested) and the overlay shows "ground: x, y, z" (or "ground: none" when the cursor points
    at the sky, or when there is no cursor, as in captures, which stay deterministic). Developer text, plain
    English (CONVENTIONS 7). No clicking yet: walking to the clicked point is milestone 6.
14. **A backdrop for the debug text** (raised by the planner review: milestone 3's follow-up, repeated by milestone
    4): the overlay had none because the top-left corner showed the background; now the main view shows hills
    there (its top edge looks about 3.5° below the horizon and meets the ground about 100 m away, inside the
    cell). A dark opaque rectangle is drawn behind the text, before it, in the text pipeline (no blending needed).
15. **A first measurement** (raised by the expert review): the pull request records the GPU time shown in the
    window's overlay in the overview, with mipmaps on (16× anisotropic filtering) and off (`M`) (captures hide
    measured times), and the terrain's GPU memory computed from its sizes (mesh, layers, splat map), not measured
    (texture memory in the overlay stays milestone 7's, milestone 4's D9): the first real numbers for D6, D8 and
    milestone 7's memory budget.

## Out of scope

- Several cells, the cell grid and where cells sit in a region, a versioned cell file format, loading on a thread
  pool and unloading: milestone 7. The cell's corner is a value given by the scene; D4 keeps file formats out.
- Seams between cells (shared edge samples, normals and splat weights across a border): milestone 7, with notes
  from D1 and D6.
- Terrain LOD (CDLOD or clipmaps), skirts, culling, sky and fog, distant terrain color: milestone 8.
- Walking, collision against the terrain and the `rol-sim` crate: milestone 6. `rol-world` only answers queries.
- Shadows (milestone 11); water and dense grass ("Research and polish"); decals (milestones 14 and 16); normal
  maps and detail textures (PLAN 5's question, before milestone 9); height-based layer blending (polish, once the
  art style is chosen, before milestone 15).
- Procedural generation of real terrain and biomes, painting the splat map, an editor: milestone 19. The
  generated cell here is a test cell, like milestone 4's textures are test patterns.
- GPU-compressed formats for the layers and the splat map: the cooker, milestone 9.
- A golden image of the terrain: the plan reserves golden images for stable renderer milestones; the terrain's
  look is not stable until milestone 8 (LOD, fog) and the art style.
- Clicking on the ground to act: milestone 6 (walking) and milestone 14 (targeting).
- Moving the camera over the ground with keys (`W`, `A`, `S`, `D`, cut by D12): milestone 6's click to walk and
  chase camera.

## Decisions needed before starting

Each decision lists the options with the facts behind them and the drafter's recommendation, then the views of
the later agents (the expert view and the synthesis) and the owner's choice. The owner answered on 2026-12-18 by
following the synthesis on every decision; the scope, criteria and tests are written for those answers. Versions and wgpu facts checked on 2026-12-16 (wgpu-types 31.0.1 source,
crates.io index).

- **D1. Cell size, sample spacing and edges** (answered 2026-12-18) (PLAN 5, due at milestone 5; the plan's starting point is
  256 m with 1 sample per meter). A cell of N meters at 1 m spacing needs N + 1 samples per side, because the
  last row of one cell and the first of the next are the same line on the ground.
  - Size: **256 m** (32 × 32 = 1 024 cells in the 8 × 8 km region); **128 m** (4 096 cells, finer streaming, four
    times as many files and registrations); **512 m**
    (256 cells, coarse streaming: a player near a corner keeps 4 large cells loaded). For reference, the official
    documentation of Unreal 5.9 gives its World Partition a default runtime grid of 128 m cells loaded within
    256 m.
  - Spacing: **1 m** (257 × 257 = 66 049 samples per 256 m cell: 258 KiB in `f32`, 129 KiB in 16 bits; the region
    in `f32` would be about 258 MiB if all of it were loaded, which only the server might do); **0.5 m** (four
    times that: sharper banks and paths, 1 GiB for a region in `f32`); **2 m** (a quarter: blunt detail a
    character can feel when walking).
  - Edges: **(a) N + 1 samples, edges duplicated** in both neighbors: heights match exactly across a border, but
    a cell alone cannot compute central-difference normals on its edge (the sample beyond it is in the neighbor),
    so lighting can show a seam once cells sit side by side, unless milestone 7 reads the neighbor's samples;
    **(b) N + 3 samples, a one-sample border** overlapping each neighbor: every normal of the cell is computed
    from its own data, at the cost of storing the border twice (about 1.6% more for 256 m).
  - **Recommendation: 256 m at 1 m spacing, with (a) edges duplicated** (257 × 257): the plan's leaning, the
    smallest change from one cell to many, and milestone 7, which defines the cell format, decides how normals
    cross borders (border samples or reading the neighbor) with real neighbors to test against. The cell size
    must be a multiple of every layer's repeat length (scope item 7).
  - **Expert view** (`game-architect` review, 2026-12-16): **keep** 256 m, 1 m, (a). 257 × 257 (2^n + 1) is the
    classic terrain grid layout: it halves exactly (257, 129, 65, 33...), which milestone 8's LOD (CDLOD or
    geomipmapping) and a height pyramid for the horizon will need; (b) N + 3 breaks that at the edges. 128 m
    quadruples files and registrations with no gain for the terrain: in milestone 8 CDLOD has its own quadtree,
    and terrain draw calls stop depending on the cell size. The Unreal figure is real but applies to actors, not
    to its Landscape. Two notes. (1) At milestone 5 edges (a) are harmless (normals on the CPU, one cell), but
    milestone 8 really decides the edge: if CDLOD computes normals in the shader from a height texture per cell,
    the edge needs the neighbor's sample, and reading another cell's texture in a shader is hard; that is why
    engines use a one-sample border, option (b), or a **normal map generated by the cooker**, which sees the whole
    region. Add that option to the note for milestone 7 and say the choice depends on milestone 8. (2) The first
    draft tied the cell size to the area of interest; it should not: with 256 m cells an AoI made of 3 × 3 cells
    covers 768 × 768 m, about 8 times the area of the 150 m circle, so about 8 times more replicated entities,
    which threatens the ~10 KB/s per player target. The server's AoI should have its own granularity (a 32 to 64 m
    grid, or a distance filter after finding the cell), which frees D1 from any pressure from the network (an open
    question in "Notes for the plan"; the sentence was removed from the options).
  - **Synthesis** (the agent working with the owner, 2026-12-18): follow the drafter and the expert, who agree: 256 m, 1 m spacing, edges duplicated (257 × 257). The grid that halves exactly is what milestone 8 needs, and the edge question is truly milestone 7's and 8's, with real neighbors to test against. Agreed also on keeping the area of interest out of this decision (the note for milestone 13).
  - **Owner's choice** (2026-12-18): the synthesis (256 m, 1 m spacing, 257 × 257 with duplicated edges).
- **D2. How heights are stored in `rol-world`** (answered 2026-12-18). The heightmap file holds 16-bit samples (scope item 9);
  the question is what `rol-world` keeps in memory, which shapes `height(x, z)` and, later, the cell format.
  - **(a) `f32` meters**: simple and exact queries, any source fits; 4 bytes per sample (258 KiB per cell). The
    16-bit file becomes meters as `base + sample × step` (scope item 9; for the test cell, for example, a step of
    1/256 m, about 4 mm, from a base of -64 m), every value exactly representable in `f32`.
  - **(b) 16-bit samples plus one vertical range per region**: half the memory (129 KiB per cell), bit for bit the
    file's samples (integers are the same on every platform; CONVENTIONS 6), the format the cooked cells would
    probably use. Choosing the region's range is a world design question (how high mountains go, how deep valleys
    and lakes are; DESIGN 3 is open): 65 536 steps of 1/32 m cover 2 048 m at 3 cm per step, steps of 1/64 m
    cover 1 024 m at 1.6 cm.
  - **Recommendation: (a) `f32` now.** It costs nothing at one cell, keeps the queries plain, and leaves the
    compact on-disk and in-memory encoding, and the region's vertical range, to milestone 7's cell format, when
    memory is measured with many cells.
  - **Expert view**: **keep (a) `f32` in memory, but change the mapping**, which was a factual error of the first
    draft: mapping 0..65535 linearly onto a range such as -64..192 m puts height 0 at sample 16 383.75, so the
    spec's own test "the flat area is exactly 0" could not hold, and no height would be an exact `f32`. Use
    `height = base + sample × step` with the step a power of two (1/256 m for the test cell: about 3.9 mm over
    about 256 m) and the base a multiple of the step (-64 m: sample 16 384 gives exactly 0). Every height is then
    exact in `f32` (16 integer bits plus 8 fractional bits fit in the 24-bit mantissa), so the advantages of (b)
    disappear: the `f32` holds the file's values bit for bit and the conversion is identical on ARM and x86. Only
    memory is left (258 against 129 KiB per cell), which is milestone 7's question, as the drafter says. Note for
    milestone 7: the cell format must use **one global step with an integer base per cell**, never a (min, max)
    range per cell remapped; with different ranges per cell, the duplicated edge samples (D1 (a)) decode to
    different heights in the two cells and open cracks. (The scope now uses base and step.)
  - **Synthesis** (the agent working with the owner, 2026-12-18): follow the expert: `f32` in memory, with `base + sample × step`, a power-of-two step and a base that is a multiple of it. It fixes a real error of the first draft (the flat area could not be exactly 0) at no cost, and leaves the compact encoding to milestone 7.
  - **Owner's choice** (2026-12-18): the synthesis (the expert's version: `f32` in memory, `base + sample × step` with a power-of-two step).
- **D3. Where the first heightmap comes from** (answered 2026-12-18) (PLAN 5, due at milestone 5; leaning: procedural generation
  with no dependency, or exported from an external tool).
  - **(a) Our own generator, written as a 16-bit PNG** (scope item 10): a few dozen lines of seeded noise (value
    noise summed over several octaves, "fBm"), shaped around a flat area at the origin. No dependency, the owner
    learns how procedural terrain works, deterministic as CONVENTIONS 6 requires of procedural generation. To
    produce the same samples on every platform, it uses integer hashing and only `+`, `-`, `*`, `/` and `sqrt`
    on floats (IEEE 754 rounds those correctly, so they give the same result everywhere, and Rust never fuses a
    multiply and an add on its own; `sin` or `powf` may differ in the last bit between platforms and would break
    the test that the committed file decodes to the generator's samples). This does not go against CONVENTIONS 6
    ("do not try to get bit-for-bit equality across platforms"): the generation runs offline, its output is
    16-bit integers, and the test compares the committed files.
  - **(b) A noise crate**: `noise` 0.9.0 (Apache-2.0/MIT, March 2024; needs `num-traits ^0.2`, already 0.2.19 in
    our lock, `rand ^0.8` without default features, so `rand_core 0.6`, and `rand_xorshift ^0.3`; `image ^0.25`
    only with its `images` feature) or `fastnoise-lite` 1.1.1 (MIT, March 2024; only an optional `num-traits`).
    More noise types (Perlin, simplex, cellular); a new dependency, and neither was checked for identical results
    across platforms.
  - **(c) Exported from an external terrain tool** (Gaea, World Machine, World Creator and the like, all able to
    export 16-bit PNG): realistic erosion and good-looking hills, but third-party software, a manual step that is
    not reproducible from the repository, and each tool's license terms for exported content to record
    (CONVENTIONS 8).
  - **(d) Painted by the owner** in an image editor with 16-bit support: original, slow to make look natural.
  - **Recommendation: (a).** It continues milestone 4's generated assets, needs nothing new, and the file path
    it exercises (a 16-bit PNG) is the one a tool export would use, so (c) stays possible at any time. The real
    world's terrain comes from milestone 19's rules.
  - **Expert view**: **keep (a).** No dependency, milestone 4's pattern, and the same file path a tool export
    would use; milestone 4 already has `hash` and `value_noise` in `app/generated_textures.rs` to reuse. Correction
    to the first draft: basic IEEE 754 operations are not "exact" but *correctly rounded*, hence identical
    everywhere, and `sqrt` is correctly rounded too; Rust does not fuse multiply and add into FMA by itself, so the
    guarantee holds on x86_64 and aarch64; the spec should say why this does not contradict CONVENTIONS 6 (offline
    generation, 16-bit output, the test compares committed files). (Both corrected in the option above.) Optional:
    gradient (Perlin) noise gives less "blocky" hills than value noise at the same cost and with only basic
    operations, since its smoothing curve is a polynomial; for a test cell value noise is enough.
  - **Synthesis** (the agent working with the owner, 2026-12-18): follow both: (a), our own generator, reusing milestone 4's `hash` and `value_noise`. The owner is learning by building, and a few dozen lines of fBm teach how procedural terrain works with no new dependency. Gradient noise (the expert's optional note) is not needed for a test cell; it can come with milestone 19's real generation.
  - **Owner's choice** (2026-12-18): the synthesis ((a), our own seeded generator, reusing milestone 4's noise).
- **D4. What `rol-world` holds and depends on at this milestone** (answered 2026-12-18). CONVENTIONS 4: `rol-world` depends on no
  project crate and is used by the client, the cooker, the simulation and the server.
  - **(a) In-memory types and queries only**: `Heightmap` is built from samples; the client decodes the PNG (in
    `app`, with milestone 4's `decode_png`) and hands the samples over. `rol-world` reads no file, so it needs no
    `png` (which the server would otherwise carry) and defines no file format before milestone 7. It uses `glam`
    0.34 for vectors (rays, normals, positions): already the project's math crate (PLAN 2), pure Rust, used by the
    client and later by `rol-sim` and the server; not a new dependency of the project, but a new edge in the
    graph, so it is named here.
  - **(b) `rol-world` reads the 16-bit PNG itself**: one place to load heights for every user, but `png` enters
    the crate the server depends on, for a format that milestone 7's cell format replaces.
  - **(c) A versioned binary cell format now** (version number and loading test, CONVENTIONS 8): ahead of
    milestone 7, which defines it with what streaming needs (several cells, levels, a thread pool).
  - And for the API: `glam` types, or plain `f32` and arrays (no dependency at all, more conversions at the
    edges).
  - **Recommendation: (a) with `glam`.**
  - **Expert view**: **keep (a) with `glam`, with a small reframing.** Agrees that the crate reads no files and
    that `png` stays out of the crate the server depends on. `glam` 0.34.3 is already in the project and has only
    optional dependencies (its `Cargo.toml` checked); should query results ever need to match across platforms,
    it has `libm` and `scalar-math` features, not needed today (CONVENTIONS 6). **Reframing**: turning "16-bit
    samples plus base and step" into heights is knowledge of the world's format and belongs **in `rol-world`**
    (a pure constructor, no IO), not in `app`, so the client, the cooker and the server (milestone 12) use the
    same formula without duplicating it. A principle worth recording for milestone 7: "`rol-world` interprets
    bytes, it never opens files". Detail: the criterion "`rol-world` depends on no project crate" is only partly
    guaranteed by `cargo xtask arch`: its rule does not list `rol-assets` (although Cargo already prevents the
    cycle) and does not forbid `png`; not serious.
  - **Synthesis** (the agent working with the owner, 2026-12-18): follow the expert's reframing: (a) with `glam`, and the conversion from 16-bit samples to meters inside `rol-world` (a pure constructor), so the client, the cooker and the server share one formula. This is the reason `rol-world` is a crate of its own, which the owner asked about: the server will need the same heights without the client.
  - **Owner's choice** (2026-12-18): the synthesis (the expert's version: (a) with `glam`, the conversion from samples to meters in `rol-world`).
- **D5. How the terrain becomes triangles** (answered 2026-12-18). The roadmap says "heightmap to mesh, normals from heights";
  milestone 8 then replaces the geometry with a continuous LOD (CDLOD or clipmaps).
  - **(a) One mesh per cell, built on the CPU** (scope item 5): positions carry the heights; 32-bit indices
    (`IndexFormat::Uint32` is core in wgpu 31 on every backend); about 1.5 MiB of vertices (24 bytes each) and
    1.5 MiB of indices for 131 072 triangles. Testable without a GPU (vertex heights equal the query, winding,
    normals), the simplest to explain.
  - **(b) The same mesh split into patches** of 64 × 64 squares (65 × 65 vertices, 16-bit indices, 16 per cell),
    each with its bounding box: ready for frustum culling and per-patch LOD, the units CDLOD works in; more code
    now, for culling that the project does not have yet.
  - **(c) A flat grid moved on the GPU**: one small grid mesh shared by everything, heights read from a texture in
    the vertex shader (as CDLOD and clipmaps do). Previews milestone 8, but the heights must reach the shader as a
    texture: `R16Unorm` needs the native-only feature `TEXTURE_FORMAT_16BIT_NORM` (wgpu 31 always reports it on
    DX12 and Metal, and on Vulkan when the device supports the format, so an adapter check, CONVENTIONS 7),
    `R16Uint` or `R32Float` read with `textureLoad` need no
    feature; normals come from the same texture in the shader. Harder to test without a GPU.
  - **Recommendation: (a).** It is what the roadmap names, it keeps every piece testable on the CPU, and the
    geometry is replaced in milestone 8 whatever is chosen now; what survives is `rol-world` and the shader's
    texturing, which do not depend on this choice.
  - **Expert view**: **keep (a).** Testable without a GPU, what the roadmap asks, and milestone 8 replaces the
    geometry anyway. The numbers check out (66 049 × 24 B ≈ 1.5 MiB of vertices, 393 216 × 4 B = 1.5 MiB of
    indices); 32-bit indices work on every backend, and without `FULL_DRAW_INDEX_UINT32` the limit is 2^24 − 1,
    far above 66 049. What keeps milestone 8's swap cheap: (1) keep the shader's texturing (splat and layers) in
    functions that take only the cell-local position and the normal, so milestone 8 replaces only the vertex
    stage; (2) record which diagonal was chosen, since milestone 8's GPU mesh must use the same one. (Both are
    now in the scope.) Note for milestone 7: the topology is the same for every cell, so one index buffer serves
    them all.
  - **Synthesis** (the agent working with the owner, 2026-12-18): follow both: (a), one CPU mesh per cell. Everything testable without a GPU, and milestone 8 replaces the geometry anyway; the two notes that keep that swap cheap (texturing in functions of position and normal, the diagonal recorded) are already in the scope.
  - **Owner's choice** (2026-12-18): the synthesis ((a), one CPU mesh per cell).
- **D6. The layers and the splat map's layout** (answered 2026-12-18).
  - **(a) Four layers, one RGBA8 splat map with a weight per channel** (scope item 6), 256 × 256 for the 256 m
    cell (one texel per meter; a power of two, as milestone 4's textures require). Simple, the classic splat map,
    and one texture fetch for all weights; more than four layers needs a second splat map. The texels are
    centered between height samples, and at the cell's edge the splat map is clamped, so two neighbor cells
    (milestone 7) will meet with half a texel of mismatch unless their edge texels agree; a note for milestone 7.
  - **(b) A layer index map**: each texel names one or two layers out of many (up to 256 in a texture array,
    wgpu's default `max_texture_array_layers`) and a blend factor. Scales to many materials per region, as large
    open-world engines do; harder blending (neighboring texels name different layers, so the shader blends four
    fetches), more to explain.
  - **(c) Three layers in RGB**, the fourth implied by what is left: one channel less, a less obvious format.
  - And the layer textures' size: **256 × 256** (like milestone 4's; about 1.3 MiB for four layers with mipmaps
    as RGBA8) or 512 × 512 (four times as much, sharper close up).
  - **Recommendation: (a) with 256 × 256 layers.** Four layers are enough for a test cell; milestone 19, which
    paints real biomes, can move to (b) with a measured need. Every layer multiplies the texture samples per
    pixel (16× anisotropic filtering included, milestone 4, D6), which matters on the weakest machine: four
    layers keep that small.
  - **Expert view**: **keep four RGBA8 layers of 256 × 256; reframe the splat map's grid.** The question D6 misses
    is where the splat texels sit. At 256 × 256 their centers fall *between* the height samples, and the spec
    itself admits a discontinuity at cell borders in milestone 7. The alternative is **257 × 257 aligned with the
    samples**: texel i at sample i, texture coordinate `(local + 0.5) / 257`, edges duplicated like the heights of
    D1 (a), so neighbor cells meet continuously by construction; it also fits D7, since slope rules are computed
    at each sample, where the normal exists. Costs: milestone 4's path (`TextureData::from_rgba8`) refuses sides
    that are not powers of two, so the splat map needs its own path, without mipmaps (fine until milestone 8: at
    300 m there are still several pixels per texel, and milestone 8 already plans an offline distant color); and
    it cannot become BC, since wgpu requires compressed sides to be multiples of 4 (checked), so it would be
    padded to 260 or stay uncompressed, only 256 KiB per cell. **Recommends 257 × 257**; 256 × 256 is acceptable
    if the owner prefers milestone 4's path, provided milestone 7 gets an explicit note that it must solve the
    seam. Missing detail: four weights summing to 0 (a badly painted map) make the shader divide by zero; a
    `max(sum, ε)` or giving everything to layer 0 is enough (now in the scope).
  - **Synthesis** (the agent working with the owner, 2026-12-18): follow the expert: four RGBA8 layers of 256 × 256, and the splat map **257 × 257 aligned with the height samples** instead of 256 × 256. It removes, by construction, a seam milestone 7 would otherwise have to undo, it matches D7 (rules evaluated at each sample, where the normal exists) and D1's duplicated edges, and its extra cost is small: a data texture uploaded with its single level, without milestone 4's power-of-two and mipmap path. Departs from the drafter, whose scope item 6 must then be rewritten for 257 × 257.
  - **Owner's choice** (2026-12-18): the synthesis (the expert's version: four 256 × 256 layers and a 257 × 257 splat map aligned with the samples; scope item 6 rewritten).
- **D7. Where the splat weights come from** (answered 2026-12-18).
  - **(a) Rules applied by the generator**, written as a PNG next to the heightmap (scope item 10): for example
    rock where the slope is steep, dirt on moderate slopes, a fourth layer in the lowest areas, grass elsewhere,
    with soft transitions; the flat area at the origin is all layer 0. The weights are data the renderer only
    reads, the same path a painted map would take.
  - **(b) The same rules computed in the client at load**, with no splat file: one asset less, but the rendering
    path for a painted map (milestone 19) is not exercised, and the rules live in the client instead of with the
    generator.
  - **(c) Painted by the owner** in an image editor.
  - **(d) No splat map: the shader blends by slope and height**: no texture at all, but no way to paint later and
    not what the plan describes (PLAN 3: "texturing by blending layers painted in a splat map").
  - **Recommendation: (a).** The plan's world is born from rules (PLAN 3, "Map"), and this keeps the rules
    offline and the client a reader of data.
  - **Expert view**: **keep (a).** It is the "data read by the client" path milestone 19 will use. The rules
    should be evaluated at each sample (see D6).
  - **Synthesis** (the agent working with the owner, 2026-12-18): follow both: (a), rules in the generator written as a PNG, evaluated at each sample (D6). The client stays a reader of data, the path a painted map will take in milestone 19.
  - **Owner's choice** (2026-12-18): the synthesis ((a), rules in the generator, evaluated at each sample).
- **D8. Triplanar texturing on slopes** (answered 2026-12-18) (milestone 4's note: "perhaps triplanar on slopes"). Projecting
  textures only from above stretches them on slopes: by 1.4 times at 45°, 2 times at 60°, and into streaks on
  near-vertical cliffs. Triplanar mapping projects each layer from the three axes and blends by the normal, with no
  stretching, at three times the texture samples.
  - **(a) Planar only**, and the test cell's slopes kept below about 50° by the generator: four samples per
    pixel for the layers.
  - **(b) Triplanar only for the rock layer**, the one on steep slopes: six samples per pixel.
  - **(c) Triplanar for every layer**: twelve samples per pixel, each with up to 16× anisotropic filtering, on the
    integrated M1 the plan names as the weakest machine.
  - **Recommendation: (a)** for this milestone, with triplanar left for when the art style and real cliffs arrive
    and the stress scene can measure its cost.
  - **Expert view**: **keep (a), planar only.** The generator's slope limit is a parameter of the test cell, not
    a design number; the maximum walkable slope is design, absent from `DESIGN.md`, and milestone 6 should ask the
    owner. A fact for when the cost is optimized: in WGSL, `textureSample` inside a non-uniform `if` (for example
    "sample the layer only if its weight is above 0") is a validation **error** in naga 31
    (`derivative_uniformity` has Error severity by default); that optimization needs `textureSampleGrad` or
    `textureSampleLevel`. Biplanar mapping (two projections) is a cheaper alternative to triplanar to consider
    later.
  - **Synthesis** (the agent working with the owner, 2026-12-18): follow both: (a), planar only. Triplanar triples the texture samples on the weakest machine before anything measures it; this milestone's measurement (scope item 15) gives the first numbers to decide it later. The maximum walkable slope is a design question for milestone 6.
  - **Owner's choice** (2026-12-18): the synthesis ((a), planar only).
- **D9. Does the terrain replace the test ground?** (answered 2026-12-18) Milestones 3 and 4's acceptance tests read the 20 m
  slab: `acceptance_depth_cuts_at_the_ground` (the buried cube is cut at y = 0), `acceptance_mipmaps_smooth_the_distant_ground`
  (a grid on the ground at y = 0), `ground_palette_keeps_the_color_checks_meaningful` (the ground's palette and
  its brightness, which `acceptance_boxes_surround_the_cubes` depends on through the MSAA-blended pixels of its
  debug lines, milestone 4's pull request), and the box test expects at least 4 boxes in view, one of them the
  slab's.
  - **(a) Replace it, with a flat area at height 0 around the origin**, painted with layer 0 = milestone 4's
    ground texture (scope items 6, 10, 11): the scene becomes terrain with test objects on it; the depth and
    mipmap tests keep their points and colors, now on the terrain; the palette test covers every layer; the box
    test expects the 3 cubes in view instead of 4 boxes. Rewrites by design, listed under Tests, none weaker.
  - **(b) Keep the slab and its tests as they are, and put the terrain beside it** (or under it, slightly lower):
    no test of milestones 3 and 4 changes, but a slab floating on hills, and the box test still meets the terrain
    behind its lines wherever the background used to be.
  - **(c) Two scenes**: the test bench (slab and cubes) and a terrain view, switched by a key: no interference
    between them, two scenes to maintain.
  - **Recommendation: (a)**, as milestone 4's pull request expected: the scene the owner sees is the world, and
    the test objects keep standing where they were.
  - **Expert view**: **keep (a).** The scene becomes the world, and the rewritten tests are justified without
    getting weaker. Checked: the point grid of `acceptance_mipmaps_smooth_the_distant_ground` spans -8.5 to +8.5 m,
    so a ±12 m flat area is enough; the MSAA test uses the far view, where there is no terrain, and does not
    change. Agrees that `occluded` should ask the terrain's raycast too.
  - **Synthesis** (the agent working with the owner, 2026-12-18): follow both: (a), the terrain replaces the slab, with a flat area at height 0 under the test objects. The owner sees the world, not a test bench, and the rewritten tests keep checking everything that still exists.
  - **Owner's choice** (2026-12-18): the synthesis ((a), the terrain replaces the slab).
- **D10. How the owner and the tests look at the cell** (answered 2026-12-18). Today the orbit camera circles (0, 1, 0) at most
  30 m away, which shows a small part of a 256 m cell.
  - **(a) Move and zoom**: `W`, `A`, `S`, `D` move the camera's target over the ground, its height following
    `height(x, z)`; the zoom reaches about 300 m.
  - **(b) A fixed overview** of the cell, a third view in the `F` cycle (and `--overview` in the
    verification mode): a known camera for the acceptance tests and a quick look for the owner.
  - **(c) Both.**
  - **(d) A free-flying debug camera** (move in any direction, no target): flexible, but another controller, and
    not how the game's camera works (milestone 6's chase camera orbits a target too).
  - **Recommendation: (c)**: (a) is the visible use of `height(x, z)` and lets the owner explore; (b) gives the
    tests a fixed view of slopes and layers, a few lines with the existing orbit camera. These are developer
    controls; the game's controls (click to walk, the chase camera) are milestone 6's.
  - **Expert view**: **keep (c)**, with three small additions: (1) the `W`, `A`, `S`, `D` target must stay
    **inside the cell**, since `height` returns `None` outside it, and the draft did not say what happens; (2) the
    movement speed should be proportional to the zoom distance, or at 300 m it is far too slow; (3) do not stop
    the camera from entering a hill: that is milestone 6's chase camera (PLAN 2), and doing it now duplicates
    work; accept that the debug camera goes through the ground. (All three now in scope item 12.) `F` cycling
    through three views and `--view overview` next to `--far` are fine. (The planner review then asked for one
    flag style: `--overview`, like `--far`.)
  - **Synthesis** (the agent working with the owner, 2026-12-18): (b) plus the longer zoom, without `W`, `A`, `S`, `D`: see D12. The overview is what the acceptance tests need; the main view's zoom reaching about 300 m already shows the whole cell around the origin, and the mouse marker is the visible use of the ground queries. Moving over the ground is milestone 6's job (click to walk, the chase camera, which also follows `height(x, z)`).
  - **Owner's choice** (2026-12-18): the synthesis ((b) with a longer zoom, no `W`, `A`, `S`, `D`; scope item 12 rewritten).
- **D11. How exact the ground raycast must be now** (answered 2026-12-18) (raised by the planner review: the first draft settled
  it in the scope). The roadmap asks for "a ray from the mouse to the ground"; the same query will serve milestone
  6's chase camera if it needs it, milestone 7's region-level raycast and the server's line of sight (milestone
  14).
  - **(a) Exact and watertight** (scope item 4): a 2D DDA over the grid squares and a sign test per triangle,
    cross-checked by a seeded brute-force test. About a hundred pure, testable lines; one answer per ray, so tests
    check exact points and distances.
  - **(b) A fixed-step march plus binary refinement** once the ray goes below the ground: enough to pick the
    ground under the mouse, but it can skip a ridge thinner than the step, and its precision and every test
    tolerance depend on the step.
  - **(c) (b) now, (a) when the server needs line of sight**: the smallest start, the same work twice later.
  - **Recommendation: (a).** `rol-world` is shared with the server, and an exact query is easier to test than a
    tuned step.
  - **Expert view** (asked after the planner review): **keep (a).** The cost is small (the DDA and the sign test
    are about a hundred pure lines, and (b) is not much shorter, since it also needs the refinement and a tuned
    step). The spec's own tests depend on exactness: `acceptance_terrain_matches_the_ground_query` compares the
    GPU image with the raycast pixel by pixel, and with a march thin ridges and grazing rays would disagree with
    the step, needing hand-tuned tolerances; `occluded` in the box test now asks the terrain; and the `[owner]`
    check "behind a ridge, the marker lands on the near slope" tests exactly the case (b) gets wrong. (a) has a
    unique answer, so tests are simple; (b)'s depends on the step, and every tolerance becomes a decision to
    defend. (c) does the work twice, and milestones 6, 7 and 14 would inherit the approximate version until
    someone remembers to swap it. Line of sight is the same function limited to a segment, hence the [t_min,
    t_max] interval (now in the signature). A trivial optimization worth including: clip the ray to the cell's
    height range before walking the grid, so a ray above the terrain ends at once (now in scope item 4).
  - **Synthesis** (the agent working with the owner, 2026-12-18): follow both: (a), exact and watertight. `rol-world` is shared with the server, the spec's own acceptance tests compare the GPU image with the raycast pixel by pixel, and a stepped march would turn every tolerance into a decision to defend.
  - **Owner's choice** (2026-12-18): the synthesis ((a), exact and watertight).
- **D12. Trimming the scope** (answered 2026-12-18) (raised by the planner review). With fifteen scope items (a new crate, a
  second pipeline and shader, a texture array, two generated files, the raycast, unprojection, camera movement,
  an overview, the mouse marker, a text backdrop, a measurement, three new and five rewritten acceptance tests)
  the milestone is at or above one pull request (milestone 4 had twelve items and about 2 900 added lines).
  Beyond the roadmap entry are the `W`, `A`, `S`, `D` movement, the overview, the watertight raycast (D11), the
  text backdrop and the measurement.
  - **(a) Keep the whole scope.**
  - **(b) Drop `W`, `A`, `S`, `D`** (D10 (b) only): the zoom and the overview already show the whole cell, and the
    mouse marker is already the visible use of the height and ray queries; moving over the ground is what
    milestone 6 really does (click to walk, the chase camera).
  - **(c) Move layer blending and the splat map to milestone 6**: the cell is lit with a single planar layer and
    the milestone still ends in something visible; a real reduction, but the roadmap names "texture blending"
    here, and the splat map is the first use of a data texture (`Rgba8Unorm`).
  - **Recommendation: (a)**, with (b) as the trim if the owner wants a smaller milestone: the overview is needed by
    the three new acceptance tests, the measurement costs minutes, and the text backdrop is a few lines that keep
    the overlay readable.
  - **Expert view** (asked after the planner review): agrees the scope is at the limit of one pull request, but
    the three candidates the planner named are the cheapest items, so cutting them barely helps. **Keep** the GPU
    measurement (minutes of work, the first real data for D6, D8 and milestone 7's memory budget) and the
    overview (the three new acceptance tests need a fixed, known camera; a few lines with the existing orbit
    camera). **`W`, `A`, `S`, `D` is the legitimate cut**, if the owner wants one, for the reasons in (b). The
    real weight is elsewhere: `rol-world` (heights, normals, raycast), the texture array with the splat map and
    the shader, the terrain generator, and rewriting milestones 3 and 4's tests. A real cut would be (c); the
    expert does not recommend it, since the roadmap names texture blending here and the splat map exercises the
    first data texture, but it is the option that exists for a clearly smaller milestone. Its recommendation:
    keep the scope, and offer only `W`, `A`, `S`, `D` as an optional cut.
  - **Synthesis** (the agent working with the owner, 2026-12-18): **(b), drop `W`, `A`, `S`, `D`**, departing from the drafter's and the expert's recommendation (keep everything) but taking the cut both name as the legitimate one. The milestone is at the limit of one pull request (fifteen items, a new crate, a second pipeline, five rewritten acceptance tests), and on milestone 4 the owner chose to keep the milestone focused (its D9). This cut removes code that milestone 6 replaces (its chase camera and click to walk move over the ground with the real controls), one `[owner]` check and the camera target tests, while keeping everything the roadmap names and everything the acceptance tests need (the overview, the measurement, the text backdrop). Not (c): the roadmap names texture blending here, and the splat map is the first data texture.
  - **Owner's choice** (2026-12-18): the synthesis ((b), drop `W`, `A`, `S`, `D`: a smaller milestone, and moving over the ground is milestone 6's).

## Acceptance criteria

Each criterion is tagged with how it is verified (`docs/milestones/README.md`). The milestone is done when
`cargo xtask check` and `cargo xtask accept` pass and the owner ticked the `[owner]` items.

- Seen from the overview, the terrain covers the image exactly where the ground query says there is ground: for a
  grid of pixels, the ray through the pixel (`rol-world`'s raycast) hits the terrain where the pixel shows the
  terrain, and misses it where the pixel shows the background (pixels on a silhouette are skipped).
  `[accept: acceptance_terrain_matches_the_ground_query]`
- Where the splat map gives one layer almost all the weight, the terrain shows that layer: the pixel has the hue
  of the layer's average color, lit with the normal of `normal(x, z)`.
  `[accept: acceptance_terrain_shows_its_layers]`
- Slopes are lit by their normals: on points of one layer, the brightness of slopes facing the sun and slopes
  facing away matches the mesh shader's lighting computed with `normal(x, z)`, within a tolerance.
  `[accept: acceptance_terrain_is_lit_by_its_normals]`
- The test objects stand on the flat area as before: the buried cube is cut at y = 0 by the terrain, and the
  distant ground of the main view is smooth with mipmaps and noisy without.
  `[accept: acceptance_depth_cuts_at_the_ground]`, `[accept: acceptance_mipmaps_smooth_the_distant_ground]`
  (rewritten by design, see Tests)
- Milestone 3's and 4's other acceptance tests still pass: the axes, the boxes around the cubes (the 3 cubes in
  view, by design), the debug text, MSAA, the far view, the capture is the same every run, the texture is
  upright and decoded from sRGB. `[accept: acceptance_axes_are_drawn]`,
  `[accept: acceptance_boxes_surround_the_cubes]`, `[accept: acceptance_debug_text_is_drawn]`,
  `[accept: acceptance_msaa_smooths_edges]`, `[accept: acceptance_far_view_renders_the_far_cube]`,
  `[accept: acceptance_capture_is_the_same_every_run]`, `[accept: acceptance_texture_is_upright]`,
  `[accept: acceptance_srgb_texture_is_decoded]`
- `height(x, z)` returns the sample's height at every sample, the plane of the drawn triangle between samples,
  and `None` outside the cell. `[check: rol-world height tests]`
- `normal(x, z)` is exact on planes and tilted ground, one-sided on the cell's edge, and between samples the
  normalized barycentric blend of its triangle's vertex normals. `[check: rol-world normal tests]`
- The raycast finds the first hit (not a later one behind a ridge), at the right point and distance, for rays
  from above, at a grazing angle, vertical, starting outside the cell, and returns `None` for rays that miss; it
  agrees with a fine brute-force march on random heightmaps, rays through vertices and along the diagonal
  included (no ray slips through). `[check: rol-world raycast tests]`
- 16-bit samples become `base + sample × step` meters, and the flat area decodes to exactly 0.
  `[check: heights-from-samples tests]`
- A heightmap with the wrong number of samples, not square or smaller than 2 × 2, or a heightmap file that cannot
  be read, gives a descriptive error; in the client the cell is then flat, with the error in the log; a splat map
  that cannot be read gives the whole cell to layer 0. `[check: heightmap error tests]`
- The terrain mesh has one vertex per sample at the query's height, two counter-clockwise triangles per square
  split along the query's diagonal, 32-bit indices and the normals of `normal(x, z)`.
  `[check: terrain mesh tests]`
- The terrain's vertex, uniforms and bind groups match their WGSL twins, and `terrain.wgsl` passes the naga
  validation. `[check: layout and shader tests]`
- The layer array refuses layers of different sizes or formats with a descriptive error; a layer that fails to
  load becomes the fallback pattern at the layers' size; the splat map is uploaded linear, 257 × 257 with a single
  level, the texture coordinate of each sample at the center of its texel; weights summing to 0 give everything to
  layer 0.
  `[check: terrain texture tests]`
- The ray through a pixel, projected back, lands on that pixel, for the center and the corners of the image.
  `[check: unprojection tests]`
- The generator is deterministic, keeps the flat area at height 0 over at least ±12 m, keeps the slopes under its
  limit (D8), and its splat map has one texel per sample (257 × 257) whose weights sum to 255 and follow its rules; the committed heightmap and splat map decode
  to the generator's samples. `[check: generated terrain tests]`
- Every layer of the terrain keeps milestone 3's color checks meaningful: no texel is "mostly" one channel or near
  the box or text color, and every layer's average stays about as bright as milestone 3's ground.
  `[check: ground palette test]`
- `F` cycles through the three views, `--overview` selects the overview, the overview sees the whole cell and the
  main view's zoom reaches about 300 m. `[check: camera view tests]`
- The overlay shows the ground point under the cursor, or "none". `[check: overlay text test]`
- Every new file in `assets/` is listed in `assets/README.md` with its source and license.
  `[check: asset list test]`
- `rol-world` depends on none of the crates its rule in `crates/xtask/src/architecture.rs` forbids (wgpu, winit,
  the client, the protocol, the simulation, the server crates and, added by this milestone, `rol-assets` and
  `png`). `[check: cargo xtask arch]`
- `cargo xtask check` passes on macOS, Windows and Linux lints. `[check]`
- In the window, the terrain looks like hills: lit slopes, layers blending smoothly into each other, no visible
  seams or cracks in the mesh, and textures that do not swim as the camera moves. `[owner]`
- The marker follows the mouse over the hills and sits on the ground, also behind a ridge (it lands on the near
  slope, not the far one). `[owner]`
- The debug text stays readable over the terrain. `[owner]`
- The pull request records the measurement of scope item 15 (GPU time with mipmaps on and off, terrain memory
  computed from its sizes), and the owner confirms the numbers are there. `[owner]`

## Tests

`cargo xtask check` (no GPU):

- `rol-world`, heights: a heightmap of known samples returns them at the sample points; inside a square, the
  height lies on the plane of the triangle containing the point (both triangles, and points on the diagonal);
  outside the cell, `None`; building from the wrong number of samples is an error naming both counts, and a grid
  that is not square or smaller than 2 × 2 is refused.
- `rol-world`, normals: a flat heightmap gives +Y; a plane tilted along x and z gives its exact normal; the
  normals at the edge use one-sided differences and still match a plane exactly; between samples, the normal is
  the normalized barycentric blend of the triangle's vertex normals.
- `rol-world`, raycast: against a flat and a tilted plane (exact point and distance); a ray hitting the near
  side of a ridge, not the far side; a vertical ray; a grazing ray; a ray starting outside the cell and entering
  it; rays that miss (above, pointing away, too short); the hit's normal equals `normal(x, z)` there; a seeded
  test compares the raycast with a fine brute-force march over random heightmaps for many rays, including rays
  exactly through vertices and along the diagonal.
- Heights from samples (`rol-world`, D4): `base + sample × step` gives exact `f32` meters, and the test cell's base
  and step give exactly 0 for the flat area's sample.
- Heightmap loading (client): a 16-bit gray PNG decodes to the samples the file holds; an 8-bit or
  color PNG, a missing file or bad bytes give an error naming the file; on error the cell is flat at height 0; a
  splat map that fails gives every texel to layer 0.
- Terrain mesh: (N + 1)² vertices and 2N² triangles; every vertex's height equals `height(x, z)` at its position;
  triangles are counter-clockwise seen from above and split along the query's diagonal (the center of every
  triangle has `height(x, z)` equal to the triangle's plane); normals equal `normal(x, z)`; indices are 32-bit.
- Layouts and shaders: the terrain vertex matches `terrain.wgsl` (`assert_vertex_inputs_match`); the terrain
  uniform and the cell's object uniform match their WGSL structs (`assert_layout_matches`); `terrain.wgsl` passes
  the shader validation test.
- Terrain textures: building the array from layers of equal size works and of different sizes or formats is
  refused with an error; the fallback for a failed layer has the layers' size; the splat map's format is linear,
  it is 257 × 257 with a single level, and the texture coordinate of sample i is the center of texel i;
  a CPU twin of the shader's weight normalization gives everything to layer 0 when the weights sum to 0.
- Unprojection: for the image center and its four corners, the ray from `Viewpoint` projects back to the same
  pixel (within a hundredth of a pixel), also 8 km from the origin.
- Generated terrain: the same seed gives the same samples; the flat area is exactly 0 over ±12 m; no slope above
  the limit; the splat map is 257 × 257 and its weights sum to 255 everywhere, the flat area is all layer 0 and steep squares favor the rock
  layer; at least a minimum number of samples give layer 0 and the rock layer 95% of the weight each, and of
  single-layer slopes face towards and away from the sun; the committed PNGs decode to the generator's output.
- Camera: `F` cycles main, overview, far; `--overview` is parsed like `--far` (and `--far` with `--overview` is
  refused); the overview camera sees the whole cell (its corners project inside the image); the main view's zoom
  reaches about 300 m.
- Overlay: `write_overlay` includes "ground: x, y, z" for a hit and "ground: none" for a miss or no cursor.
- Assets: the new files are listed in `assets/README.md`.
- **Changed by design**: `ground_palette_keeps_the_color_checks_meaningful` checks every texel of every layer
  (it checked the slab's one texture), and its brightness check (the box test depends on it, milestone 4's pull
  request) applies to every layer's average, since hills of every layer lie behind the boxes in the main view; the scene tests that counted the material table's textures
  (`textures_are_named_by_relative_keys_under_textures`) and named the ground object follow the slab leaving the
  objects and the table.

`cargo xtask accept` (GPU; each renders offscreen at a fixed frame and size, like milestones 3 and 4):

- `acceptance_terrain_matches_the_ground_query` (overview): on a grid of pixels, the ray through each pixel
  against `rol-world` decides "terrain" or "sky"; terrain pixels are not the background color and sky pixels
  are; pixels whose neighbors disagree (silhouettes) are skipped, and enough of both kinds must be found.
- `acceptance_terrain_shows_its_layers` (overview): at points where the splat map gives a layer at least 95% of
  the weight, visible from the camera (by raycast), the pixel has the hue of that layer's average color (it is
  mip-filtered at that distance), for at least layer 0 and the rock layer.
- `acceptance_terrain_is_lit_by_its_normals` (overview): on points of one layer, the pixel matches the layer's
  average lit with `normal(x, z)` by the mesh shader's formula, for slopes facing the sun and slopes facing away,
  within a tolerance.
- **Changed by design**: `acceptance_depth_cuts_at_the_ground` and `acceptance_mipmaps_smooth_the_distant_ground`
  keep their points and checks; the ground they read is now the terrain's flat area with layer 0 (milestone 4's
  ground texture, repeating every meter), so the expected average is layer 0's instead of the slab material's.
  `acceptance_boxes_surround_the_cubes` keeps its tolerance and checks every cube in view, expecting 3 instead of
  4 boxes (the slab and its box are gone): not weaker, since every box that exists is still checked. Its
  occlusion test (`occluded`) also asks the terrain (raycast) whether a hill hides a point, keeping its 2 cm
  tolerance, since many checked points (the axes, the mipmap grid) lie on the ground itself.

## New concepts

Heightmaps (a grid of heights) and why they are 16-bit grayscale images; why 257 = 2^8 + 1 samples (a grid that
halves exactly, for LOD); grid meshes from a heightmap: vertices,
two triangles per square, the diagonal, and why the ground query must follow the same triangles as the mesh;
32-bit index buffers and the 65 536-vertex limit of 16-bit ones; normals from heights by central differences, and
why a cell's edges need its neighbors' samples; terrain texturing by layers and splat maps (blending weights);
texture arrays (`texture_2d_array`) and why their layers must match; data textures sampled linear, not sRGB;
clamp-to-edge and repeat addressing; texture coordinates from the position (planar projection), stretching on
slopes and triplanar mapping (if D8 chooses it); why coordinates relative to the cell keep precision far from
the origin; procedural noise (value noise, octaves, fBm) and seeds; why floating-point results can differ between
platforms and which operations are correctly rounded, hence identical, everywhere; why a power-of-two step
makes every 16-bit height an exact `f32`; barycentric interpolation of normals; a watertight ray against a
height field; ray casting: unprojection (from a pixel to a ray through the
inverse of the projection), mouse picking, and walking a grid with a DDA; data texels aligned with the samples
(257 × 257) rather than between them, and why it avoids seams; the `rol-world` crate and why the map's queries live
apart from the renderer (shared later with the simulation and the server).

## Notes for the plan

Questions for later milestones and notes for later specs, moved into `docs/PLAN.md` by this milestone's pull
request.

- **Open question for milestone 13 (raised by the expert review): the granularity of the area of interest.** With
  256 m cells, an AoI made of the 3 × 3 cells around a player covers 768 × 768 m, about 8 times the area of the
  ~150 m circle, so about 8 times more replicated entities, which threatens the ~10 KB/s per player target. It
  reopens recorded text: PLAN 2 ("Authoritative server, AoI by cells"), PLAN 3 ("the same cell serves the server
  (AoI)") and the glossary's "area of interest" ("the nearby cells whose events a player receives"). Leaning:
  the AoI has its own granularity (a 32 to 64 m grid, or a distance filter after finding the cell), so PLAN 3's
  "the same cell serves the server (AoI)" becomes "the same grid of cells for content; the AoI uses a finer grid
  or a distance filter".
- **Note for milestone 7 (streaming cells)**: where cells sit in a region (is the region's origin a corner or its
  center; this milestone places one cell centered on the origin by hand; integer cell coordinates, corner = index
  × 256 m), how cells share their edges for normals (border samples, reading the neighbor, or a normal map
  generated by the cooker, which sees the whole region; the choice depends on milestone 8, D1), how splat maps
  meet across a border (D6: the 257 × 257 splat maps duplicate their edge texels like the heights, so neighbor cells
  meet continuously when both agree on their shared edge), and the compact height encoding
  (D2): one global step with an integer base per cell, never a (min, max) range per cell, which would decode the
  duplicated edge samples to different heights and open cracks. Also: `height` on a half-open interval between
  cells (today the single cell is closed); one index buffer shared by every cell (same topology); a region-level
  raycast driving each cell's (so the cell's function should accept a [t_min, t_max] interval); and the principle
  "`rol-world` interprets bytes, it never opens files" (D4's expert view).
- **Note for milestone 8 (terrain LOD)**: the CPU mesh of this milestone is replaced by the continuous LOD; the
  `rol-world` queries and the terrain shader's texturing stay, and the GPU mesh uses the same diagonal as
  `rol-world`. The cell's edge layout depends on how normals are computed there (a one-sample border or a
  cooker-made normal map, D1); a coarse heightmap of the whole region for the horizon (with 2^n + 1 the reduction
  is exact); texture coordinates then need "one origin per draw, a multiple of every repeat length" (today the
  cell's corner). Triplanar (D8), if left out here, is reconsidered with the art style and the stress scene
  (biplanar is a cheaper alternative); skipping a layer's sample when its weight is 0 needs `textureSampleGrad` or
  `textureSampleLevel`, since `textureSample` in non-uniform control flow is a naga error.
- **Note for milestone 6 (walking)**: ask the owner the maximum walkable slope (design, absent from `DESIGN.md`)
  and choose between the triangle's flat normal and the smoothed normal for gameplay.
- **Note for milestone 14 (combat)**: line of sight can use `rol-world`'s raycast.
- **Note for milestone 19 (editor and generation)**: the test generator of this milestone (noise and splat rules)
  is the seed of the rule-based generation; a layer index map (D6, (b)) if four layers per cell are not enough.
