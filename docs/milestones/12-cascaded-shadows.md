# Milestone 12: Cascaded shadows

Status: Done (2026-12-28, PR #26)

## Goal

The world gets shadows. Walking across the test region, the owner sees the character, the cubes, the rocks, the trees
and the bushes cast shadows on the terrain and on each other, the hills cast shadows on the valleys behind them where
the sun is low enough for it (D8: with today's sun, 58.6° up, no slope of the test region is steep enough), and the
leaves cast dappled shadows cut by their alpha, not solid blobs. Close to the character the shadows are sharp;
farther away they come from coarser **cascades** of the same sun, and they end softly where the trees become
impostors instead of stopping at a line. The shadows hold still while the camera turns and the character walks (no
crawling edges), show no stripes on sunlit ground (acne) and touch the objects that cast them (no floating). `K` tints
the ground by cascade, `--no-shadows` turns them off, and the stress scene measures what they cost.

## Scope

This spec is written against milestone 11 as built (pull request #24, branch `m11-alpha-tested-foliage-impostors`, not
merged when this draft was written: its code and its `docs/PLAN.md`, where this milestone's roadmap entry and the notes
of milestones 8 to 11 live, were read from that branch at `f30788e`, then checked again at `1c5a694`, the head after
its review: the capture's `impostor_reach` override is gone, the manifest checks an impostor distance is within the
kind's draw distance, impostors cover their samples in an order of their own per copy, and
`acceptance_impostor_matches_its_tree` has tighter limits at 50 m; nothing this spec builds on changed otherwise).
What exists:

- **Lighting** (`render::renderer::Lighting`, the scene's values in `scene::Scene`): one sun, `direction_to_sun`
  (0.5, 1, 0.35) normalized, about **58.6° above the horizon** (a 5 m tree casts a shadow about 3 m long), a warm sun
  color (1, 0.95, 0.85), and hemisphere ambient (sky (0.22, 0.26, 0.34), ground bounce (0.10, 0.08, 0.06)). Every
  surface is lit by `lit()` (Lambert sun plus hemisphere ambient), duplicated in `terrain.wgsl` and `mesh.wgsl`, then
  fogged by `fogged()` in `common.wgsl`, which every 3D shader is prepended with. Nothing casts a shadow: a face
  turned from the sun gets the ambient only. The terrain's generator keeps every triangle under 48° (`MAX_SLOPE`, tan
  48° = 1.11, in `rol-assets::terrain`; the region's relief is about 77 m), so a ray toward a sun 58.6° up (rising
  1.64 m per meter) never meets the ground again: **with today's sun the terrain cannot shadow itself** (expert
  review; D8).
- **One render pass** (`render::renderer::Renderer::render`): 4x MSAA, `Depth32Float`, reversed-Z with an infinite far
  plane, the multisampled targets transient (`StoreOp::Discard`); the terrain first, then the meshes by pipeline
  (opaque, faded, masked: `DrawPipeline::ORDER`), the far props, the impostors, the sky, lines and text. Positions are
  **relative to the render origin** (the eye snapped to the meter, milestone 8); the per-frame `Globals` (group 0)
  hold the view-projection matrix from there. The GPU timer measures **this pass alone**, by pass-level timestamps (the
  only kind the M1 Pro supports).
- **The terrain** (`scene::lod`, CDLOD): selected every frame on the CPU from a `Frustum` (five planes of a
  perspective view, `Frustum::of_view`) and a **LOD center** (the character) that are separate inputs, "so a shadow
  pass (milestone 12) can select with its own frustum and the same center" (its documentation). The vertex shader
  morphs each vertex by its distance to `draw.lod_center` and is `@invariant`, so the same node with the same center
  gives the same bits in any pipeline.
- **Props** (`scene::props::select_props`, run by `app::far_props::PropSelection`): culled by cell, then by prop,
  against the main view's frustum; each prop's level is the coarsest whose error, seen from the eye, stays under a
  pixel of a 720-line image (a pure function of the view); trees and rocks are drawn from their cells within 600 m and
  handed over to the region's far props beyond it (out to 3 km for trees, 1.5 km for rocks, records copied on the GPU,
  `scene::far_props`); the bushes end at 150 m, **fading** over their last 10% (135 to 150 m) through
  `@builtin(sample_mask)`; a tree becomes its **impostor** from 200 m, **cross-fading** over 180 to 200 m (the mesh
  covering a share of each pixel's samples, the impostor the complement). Masked materials (the leaf cards, a cutoff
  of 0.5, double-sided) draw with `fs_masked`, whose coverage mask has no meaning without MSAA.
- **The main scene** around the origin: the test cubes on a flat area at height 0 (one of them spinning), the leaf card
  built in code (milestone 11's step 1) at (-1, 0, 4.5), the character's capsule; the overview's camera is 450 m from
  the origin (about 235 m above it, its nearest visible ground about 240 m away), the main view zooms out to 300 m, the
  chase camera from 2 to 30 m.
- **The stress scene** (`cargo xtask stress`, milestones 10 and 11): five fixed views in the release profile at 1920 x
  1080 (the densest spot near and far, a summit, the overview, under a tree's crown), CPU and GPU times, draws and
  triangles by kind, GPU memory by kind (`render::MemoryUsage`). Milestone 11's medians of GPU on the owner's notebook
  (Apple M1 Pro): 0.27 / 0.56 / 0.74 / 0.99 / 0.65 ms, and 0.26 to 0.59 ms of CPU.

The notes this milestone starts from (its roadmap entry): masked materials use **`discard` at their cutoff** in the
shadow pass (milestone 11, D1 (b): no MSAA there, so no sample mask), back faces of double-sided ones included; the
terrain in the shadow pass uses **the same selection (the same center and ranges) with the light's frustum**, or the
geometry casting shadows differs from the drawn one (milestone 8's expert review); the shadow pass **reuses the props'
level of detail chosen for the main view** (milestone 9's expert review); whether impostors cast their frame's shadow
or the mesh casts it within the impostor distance, and whether far props cast beyond the cascades' reach (milestones 10
and 11); **align the last cascade's reach with the impostor distance**, and if the cascades end before about 200 m,
impostors neither cast nor receive shadows (milestone 11's expert review). These are D1 and D5 below.

Where the code goes (CONVENTIONS 4 and 7.1): the cascades' math (the splits, each cascade's light projection fitted
and snapped, the CPU twins of the shader's lookup) in **`render`** (a new `render::shadow`, next to `Viewpoint`, which
owns the main view's projection); the shadow maps, the depth-only pipelines and the shadow passes in **`render`**; the
lookup in **`common.wgsl`**, shared by `terrain.wgsl` and `mesh.wgsl`; an orthographic frustum for culling next to
`Frustum` in **`scene::lod`**; the casters' selection (the terrain per cascade, the props by D5) in **`scene`**; the
shadows' settings as scene data next to `Fog` in **`scene`** (`Scene::shadows`: the reach (by default the impostor
distance, D1) and its fade, the cascades, their resolution, the split, the filter's kernel (its size and weights: the
shadows' softness, D3) and the bias amounts (D4): what the world looks like is the scene's choice, never a default
inside `render` (CONVENTIONS 7.1, rule 1; planner review); the seed of a quality setting, as R0 and the fog are); the
wiring, `K` and the options (`--no-shadows`, `--cascade-tint`, `--sun-elevation`, `--shadow-reach`,
`--impostor-distance`) in **`app`**; the overlay's line in **`debug::stats`**. No new crate, **no new dependency**, no
cooked format changes (`--impostor-distance` overrides the manifest's value when the client starts, the manifest and
the cooked impostors unchanged). **No new glossary term**, but one name to keep apart (planner review):
`caster` is already the glossary's "whoever performs a skill" (CONVENTIONS 5.12 and 14), and skill casters will live in
the client next to shadows from milestone 18, so the code says **`shadow_caster`** (`ShadowCaster...`), never a bare
`caster`; cascade, shadow map and receiver are rendering terms, not game vocabulary.

1. **Shadow maps and the shadow passes**: a `texture_depth_2d_array` of one layer per cascade (D2's count, size and
   format), cleared and drawn every frame by one depth-only pass per cascade **before the main pass**, single-sampled,
   stored (not transient: the main pass reads them); one orthographic projection per cascade, looking along the sun,
   its box fitted and snapped by D2 and extended toward the sun by D4. The casters draw with depth-only pipelines: the
   terrain (its vertex function, with its LOD center), opaque meshes (no fragment stage), masked meshes (a fragment
   stage that **discards** below the material's cutoff, the texture's alpha times the base color factor's), as D5
   lists; the masked casters last in each shadow pass, as in the main pass (a `discard` hinders hidden surface removal
   on a tile-based GPU; expert review). Which faces are culled: the terrain none (an open heightfield); double-sided
   materials none; single-sided masked materials their back faces, as the main pass, where their back faces write
   nothing; closed opaque meshes their back faces, as the main view (D4 (1)); an opaque double-sided material (none in today's content: it
   draws through the masked pipeline with a cutoff of -1 since milestone 11) casts through a depth-only pipeline with
   no fragment stage and no culling, not a `discard` that never fires (planner review). The shadow passes bind **a group 0 of their own**
   per cascade (the cascade's matrix, without the shadow maps): a layer that is both an attachment and a sampled
   texture in one pass conflicts in wgpu's usage tracking (expert review). The bias of D4: a small slope-scaled depth
   bias, clamped where the adapter reports `DEPTH_BIAS_CLAMP` (0 elsewhere), the constant part at zero or minimal,
   **one set of values for every cascade** (one depth-only pipeline per kind of caster, not per cascade), split per
   cascade only if a test or the owner's walk shows acne in one. Counted as GPU memory of its own kind.
2. **Receiving shadows**: the terrain and every mesh (opaque, faded and masked, near and far within the reach) multiply
   **the sun's term only** by a shadow factor (the ambient stays: a shadowed point looks as a face turned from the sun
   does today, D7 (a); a shadow strength, D7 (c), scene data next to `Lighting` defaulting to 1, is added only if the
   owner asks for it during the walk), computed in `common.wgsl` from the position relative to the render origin:
   the cascade chosen **by box** (D3 (2): the finest cascade whose box, less the filter's margin, holds the point),
   the lookup filtered by **Castaño's 5 x 5 kernel in 9 bilinear comparison taps** (D3 (b)), offset along the normal
   by D4 (by the cascade's texel and the kernel's radius), the transitions blended over a band at the box's edge
   (D3 (ii)), the normal offset interpolated across it, and **faded out toward the reach** by D1, **by the point's
   distance from the eye** (radial, the same measure as the props' impostor distance: faded by
   depth in the view, a point at the screen's edge 200 m away would sit at a depth of about 160 m, still shadowed by
   trees that have become impostors, and turning the camera would move the shadows near the reach; expert review).
   The lookup is skipped where the surface faces away from the sun (it gets the ambient only anyway), and two cascades
   are read only inside the transition band (expert review); under those branches the lookup uses
   `textureSampleCompareLevel` (no derivatives, so allowed in non-uniform control flow). A double-sided material's back
   face offsets its lookup along its reversed normal, the one it is lit by (expert and planner reviews). The cascades' matrices are built relative to the
   render origin, their snapping done in the light's space of the world (D2 (i)), so the shadows keep milestone 8's
   precision kilometers from the origin. The sky, the lines and the text receive nothing.
3. **The casters' selection** (D5, the roadmap's notes): the terrain selected **per cascade** by `TerrainLod::select`
   with the cascade's frustum (orthographic, extended toward the sun by D4) and **the main view's LOD center**, so a
   node the main view and a cascade both select is the same node with the same morph (one geometry casting and
   drawn); the props by D5's rule, each at **the level the main view's rule gives it from the eye** (never a level of
   the shadow pass's own): every prop of the loaded cells within the reach whose box is inside the casters' volume
   (D5 (b)), the fading bushes casting fully until their end (D5 (1)); impostors and far props never cast (D1 (b)); the
   selection a pure function of the view and the loaded data, its buffers reused (CONVENTIONS 9): one walk over the
   cells with two outputs (drawn in the main view; a mask of the cascades it casts into) rather than two walks, and
   ranges of instances per cascade (expert review). The terrain casts (D8 (a2)).
4. **The reach** (D1 (b) with (α), (i) and (y), and the owner's addition): the last cascade ends at the reach; beyond
   it nothing casts or receives (surfaces keep the Lambert shading they have today); the shadows fade out over the last
   10% before it (the props' `FADE_SHARE`), so with today's 200 m they end over the trees' cross-fade (180 to 200 m).
   **The reach follows the impostor distance**: by default it is the smallest impostor distance of a kind with an
   impostor; the scene or `--shadow-reach <m>` may set a smaller one, and a larger one is clamped to that distance and
   logged as a warning naming the kind (y). **`--impostor-distance <m>`** replaces, when the client starts and without
   a re-cook, the manifest's impostor distance of every kind that has one (only the tree today); it is refused with an
   error naming the kind when beyond the kind's draw distance (the cooker's own check, `check_impostor_distances`) or
   not positive, and the cross-fade, the far props' choice of the impostor and the reach all follow it. The defaults
   stay 200 m. Both options work in the window and in captures: the window's first options (it takes none today,
   `app::cli`).
5. **Seeing it**: `K` (and `--cascade-tint` for captures) tints the receivers by the cascade they read (one color per
   cascade, the blend band visible), as `L` tints by level; `--no-shadows` turns shadows off and records no shadow pass
   (captures, the stress scene's comparison run); **`--sun-elevation <degrees>`** (D8, in the window and in captures)
   sets the sun's elevation above the horizon, today's azimuth kept (above 0° and at most 90°; today's sun is 58.6°),
   so the owner compares elevations without editing code; the overlay shows the shadow maps' memory and the casters
   drawn per cascade (draws and triangles, **the terrain's apart from the props'**, D8), and its GPU time includes the
   shadow passes, with their own time apart (planner review); the acceptance tests put the reach near the camera with
   `--shadow-reach` and lower the sun with `--sun-elevation`, and a test-only override (as milestone 10's `far_reach`)
   puts the transition between two cascades near the camera.
6. **The stress scene**: the GPU time covers the shadow passes too, and the report gives the shadow passes' time
   apart (four pass-level timestamps, as the M1 Pro allows: the start of the first shadow pass, the end of the last,
   the start and the end of the main pass; on a tile-based GPU passes overlap, so the parts need not add up to the
   whole, which the report says; expert review), the casters' draws and triangles as their own kind (the terrain's
   apart from the props', D8) and the shadow maps in the memory; run with shadows and once with `--no-shadows`, which **skips the passes**, not only the lookup,
   so the comparison measures their real cost; compared with milestone 11's last run, the view under a crown (where
   the leaf cards' overdraw multiplies the lookup's taps) with and without shadows; the views keep their positions (the
   overview, whose nearest visible ground is about 240 m away, shows no shadows with the 200 m reach, yet its passes
   still draw whatever casters fall inside the cascades' boxes: planner review). The props' budget test gets the
   casters' budgets.
7. **Every view keeps working**: the character, main, overview and far views, `--walk-to`, `--no-props` and captures
   stay deterministic (the spinning cube's shadow moves with it, frame by frame as it does). Milestones 3 to 11's
   acceptance tests keep their views; where shadows change a probed pixel, the test is either rewritten by design with
   the reason in the commit (CONVENTIONS 11) or, when its subject is not lighting, captured with `--no-shadows`, as
   milestone 9 captured the bare terrain with `--no-props` (for example `acceptance_terrain_is_lit_by_its_normals`
   compares Lambert shading with its CPU twin: it probes unshadowed points or runs without shadows;
   `acceptance_impostor_matches_its_tree` compares the bake with the mesh at 50 m, where the mesh's crown shadows
   itself and the impostor does not: it runs without shadows, its subject being the bake). The implementer lists the
   tests changed.
8. **Recording**: the pull request records the decisions in `docs/PLAN.md` (the shadows' technique, the cascades, the
   reach and what is beyond it, the filtering, the bias, the casters and their selection, impostors and shadows, the
   darkness, golden images), updates PLAN 2's "Stylized visuals" row and the terrain row's "the same selection serves
   milestone 12's shadows", the golden images' trigger in PLAN 3's automated tests (its rules) and in CONVENTIONS 11
   ("only in stable milestones (terrain, shadows)") with D6's answer, changed together as CONVENTIONS 15 asks (expert
   review), the sun's elevation if the owner's walk changes it (D8), the shadow strength if D7 (c) was added, PLAN 7's
   keys and options (`K`, `--no-shadows`, `--cascade-tint`, `--sun-elevation`, `--shadow-reach`,
   `--impostor-distance`, the window's first options), the stress numbers, and moves this spec's notes into the later
   milestones' entries.

**Build order**, each step seen working (in the window or a capture):

1. **One shadow map** over a fixed box around the character: the terrain and opaque meshes cast, every receiver reads
   it with one filtered tap and D4's bias; seen on the main scene's cubes and on the terrain around the spawn, with
   `--sun-elevation` to lower the sun.
2. **The cascades** (D2) with their fit and snapping, the terrain selected per cascade, the props' casters (D5), the
   masked `discard` (the leaf card's dappled shadow), the filter and the transitions (D3), `K`.
3. **The reach** (D1): the fade, the bushes' end and the trees' switch to impostors inside it, `--shadow-reach`,
   `--impostor-distance`, `--no-shadows`.
4. **The stress scene** with and without shadows, the tests, and the owner's walk.

## Out of scope

- **Shadows beyond the reach**: distant mountains keep their Lambert shading only. A precomputed shadow of the far
  terrain for a fixed sun (from the horizon map, cooked or computed at load) is "Research and polish" (D1's
  sub-choice), as is a moving sun (day and night).
- **Impostors casting or receiving shadows** (D1 (b)); impostors with a baked occlusion term (D1 (γ)): "Research and
  polish", with impostors for bushes (whose distance would pull the reach down with it, D1).
- **Caching cascades** (drawing a far cascade every other frame, or only when the view moved enough): the sun is fixed,
  so it is possible; only if the stress scene shows the shadow passes costing (a note for "Research and polish").
- **Contact shadows, screen-space shadows, ambient occlusion** (SSAO or baked): later, with the art style or HDR
  (milestones 16 and 17).
- **Shadows of other lights** (point and spot lights come with effects, milestone 17); **cloud shadows** ("Research
  and polish", with the weather); translucent shadows (alpha-blended effects, milestone 17).
- **GPU culling of casters** and indirect draws (PLAN 4's "Research and polish", milestone 10's D12 (a) trigger).
- **Graphics quality settings** as a menu or a saved configuration file ("Research and polish"'s quality levels): the
  shadows' settings are scene data (`Scene::shadows`), the seed of one; the reach, the impostor distance and the sun's
  elevation are command-line options when the client starts, not settings changed while it runs.
- **Golden images** (D6 (b)): once the look settles, after milestones 16 and 17.
- Milestones 7 to 11's pull request follow-ups stay follow-ups.

## Decisions needed before starting

Each decision lists the options with the facts behind them, this draft's recommendation, then the expert view and
the owner's choice. Facts checked on 2026-12-28 against milestone 11's branch (`origin/m11-alpha-tested-foliage-impostors`
at `f30788e`, pull request #24), the plan on that branch, and the sources of `wgpu-types`, `wgpu-hal` and `naga`
31.0.1 in the lock. Screen sizes use milestone 9's rule: with the 45° vertical field of view a 1080-line image shows
about 1 304 pixels per meter one meter away, so 13 pixels per meter at 100 m and 6.5 at 200 m. Cascade sizes below
assume a 16:9 view, a near plane of 0.1 m and a **bounding sphere** around each slice of the view (D2 (i)); a slice
from 45.2 m to 200 m needs a sphere 338 m across (the far end's rectangle alone sets it), so 2 048 texels give 16.5 cm
per texel there. The expert review (`game-architect`, 2026-12-28) recomputed every split, sphere and texel size,
checked wgpu-hal, wgpu-types, wgpu-core and naga 31.0.1, Microsoft's "Depth Bias" and "Cascaded Shadow Maps" articles
and Castaño's "Shadow Mapping Summary"; it corrected the facts marked so, raised D8 and D3's cascade selection, and the
items marked "expert review" in the scope. The recommendations are this draft's own, written before the review and not
rewritten after it. The planner review (2026-12-28) checked the draft against PR #24's later head (`1c5a694`), raised
D1's guard on the reach and D4's culling of closed casters, and the items marked "planner review".

- **D1. The reach, and impostors and far props in the shadows** (answered 2026-12-28) (the roadmap's notes from milestones 10 and
  11). How far from the eye shadows are cast and received sets what the last cascade covers, whether the fading
  bushes, the trees' cross-fade, the impostors and the far props ever take part, and the texel size of the last
  cascade (for its sphere, about 1.69 m of width, 0.85 m of radius, per meter of reach (corrected by the expert
  review): 12 cm per texel at 2 048 for 150 m, 16.5 cm for 200 m, 50 cm for 600 m). Beyond the reach nothing casts or receives; inside a band before it the shadow factor
  fades to 1, so shadows end softly.
  - **(a) 150 m**: inside the bushes' end (135 to 150 m: their fade and the shadows' overlap) and before the trees'
    cross-fade (180 to 200 m); no impostor and no far prop ever takes part; the sharpest last cascade. Trees between
    150 and 200 m are meshes without shadows: the crown's self-shadow is gone 30 to 50 m before the switch to the
    impostor, which has none either.
  - **(b) 200 m, the impostor distance** (milestone 11's expert note): the shadows fade out **over the trees'
    cross-fade band** (180 to 200 m), so a tree's shadows (on the ground and on its own crown) are gone exactly where
    it has become its impostor, which neither casts nor receives; the mesh half of the cross-fade casts fully (its
    shadow fading by the receivers' factor). Far props (beyond 600 m) never take part. The reach is its own scene
    value, and a test checks it is not beyond the smallest impostor distance of a kind with an impostor (a kind's
    impostor distance moved below the reach would otherwise draw shadowless impostors next to shadowed meshes).
  - **(c) Beyond 200 m, for example the ring's 600 m** with four cascades: impostors cast the shadow of **the frame
    seen from the sun** (a quad facing the sun, the frame chosen by the sun's direction, which the hemi-octahedral
    map covers: the sun is 58.6° up) and receive (their flat quad facing the camera would shadow itself unless a
    baked depth goes into the normal atlas's free fourth channel: a re-cook); far props still never take part (the
    hand-over is at 600 m); 50 cm texels in the last cascade at 2 048, and every tree within 600 m drawn into it.
  - **The crown's self-shadow at the switch** (sub-choice for (a) and (b)): **(α)** the fade alone: with (b) the
    crown's self-shadow thins over the 20 m of the cross-fade; **(β)** a longer fade (for example from 140 m), so it
    thins over 60 m; **(γ)** bake a sun-independent occlusion term into the impostor (the cooked impostor's channels
    change: a re-cook), so impostors look shaded inside their crowns too.
  - **Beyond the reach** (sub-choice): **(i)** nothing (Lambert only, as today); **(ii)** a shadow of the far terrain
    for the fixed sun, computed from the horizon map at 8 m (cooked or at load), sampled by the far terrain: hills 2
    km away shading the valleys behind them; a feature of its own, and an empty image with today's sun (D8): only a
    sun below about 45° gives it anything to show (expert review).
  - **How the rule "reach not beyond the smallest impostor distance" holds** (sub-choice for (b), raised by the planner
    review: impostor distances are manifest data that content will change, milestone 28): **(x)** a test on today's
    content only, which catches a conflict only when run on that content; **(y)** checked when the manifest is loaded:
    a reach beyond the smallest impostor distance of a kind with an impostor is logged as a warning naming the kind
    and clamped to that distance; **(z)** the reach derived from the manifest (the smallest impostor distance), not a
    scene value of its own. Drafter's recommendation (written after the planner raised it): **(y)**: the reach stays
    the scene's look, and content that breaks the rule is named at load instead of drawing shadowless impostors next
    to shadowed meshes; the test of (x) checks the clamp.
  - Facts for all: the overview (450 m from the origin) and the main view zoomed out to 300 m show no shadows with (a)
    or (b); the character stands at a depth about the chase camera's zoom (2 to 30 m), so with D2 (a) and selection by
    depth it is in the second cascade beyond 17.6 m (corrected by the expert review; D3's selection by box keeps it in
    the first).
  - **Recommendation: (b) with (α) and (i)**: the plan's "shadows in few cascades" and milestone 11's alignment note;
    trees change representation exactly where their shadows end, so nothing is shadowed on one side of the switch and
    not on the other; impostors and far props stay out of the shadow pass, which keeps the passes' cost bounded by the
    loaded cells near the eye. (ii) is a good idea for BotW's distant relief, but a feature of its own: a note for
    "Research and polish".
  - **Expert view** (`game-architect`, 2026-12-28): **keep (b) with (α) and (i)**, with two corrections. (b) is right:
    impostors neither cast nor receive and the switch coincides with the shadows' end, so nothing is shadowed on one
    side of it and not on the other; the passes' cost stays bounded by the loaded cells near the eye; the ~150 m area
    of interest fits inside, so every character and monster seen on the network casts. (c) costs a re-cook (baked depth
    in the impostor), 50 cm texels and every tree within 600 m in the passes: too much for the gain; (a) drops the
    crown's self-shadow 30 to 50 m before the switch for no reason. Correction 1: the fade's measure must be written in
    the spec: the **radial distance from the eye, the props' own**; by depth in the view, a point 200 m away at the
    screen's edge (depth about 160 m) would still be fully shadowed by neighbors that are meshes next to trees already
    impostors, and turning the camera would move the shadows near the reach (applied in scope item 2). Correction 2:
    (ii) has value only with a sun below about 45°; with 58.6° it is empty: right as a "Research and polish" note, tied
    to the sun's elevation. The test "reach not beyond the smallest impostor distance" is a good alarm: impostors for
    bushes (perhaps at 80 m) or other kinds will trip it, and the choice returns to (c), impostors that cast and
    receive. `acceptance_impostor_matches_its_tree` running without shadows hides the real difference: the mesh's
    self-shadowed crown is darker inside than the impostor (unlit albedo and normals, no occlusion), so with (α) trees
    lighten between 180 and 200 m; that belongs in the owner's walk, and (γ) is the remedy if it shows, later.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow both: (b) with (α), (i), and (y)** for the
    guard. (b) is where milestone 11 left the owner: its expert note asked for exactly this alignment, and the switch to
    impostors becomes the one place where trees change, instead of two. On the guard, (y) over (z): the reach is a look
    and the seed of a quality setting, as R0 and the fog are, so it stays scene data; (z) would let a content change
    (bushes with impostors at 80 m, milestone 28) shrink every shadow without a word, where (y) names the kind in the log
    and the test of (x) checks the clamp. The trees lightening between 180 and 200 m is the owner's to judge in the walk
    (already a criterion); (γ) waits until it is seen.
  - **Owner's choice** (2026-12-28): the synthesis: (b) with (α), (i) and (y), **and both distances adjustable when
    the client starts** (the owner's addition): `--shadow-reach <m>` and `--impostor-distance <m>`, in the window and in
    captures. `--impostor-distance` replaces, at run time and without a re-cook, the manifest's impostor distance of
    every kind that has one, refused naming the kind when beyond its draw distance (the cooker's own check); **the reach
    follows the impostor distance** by default (the smallest impostor distance of a kind with an impostor, so one value
    moves both and the switch stays where the shadows end), an explicit `--shadow-reach` may lower it, and a reach
    beyond the smallest impostor distance is clamped and logged naming the kind ((y)). The defaults stay 200 m. Reason:
    the owner wants to judge these distances in the window without editing code, and the alignment that made (b) right
    should survive a change of either.

- **D2. The cascades: count, resolution, split and fit** (answered 2026-12-28). Each cascade is a layer of the shadow map array,
  covering a slice of the view by depth. Memory: a 2 048 x 2 048 `Depth32Float` layer is 16 MiB, a 1 024 one 4 MiB
  (Apple Silicon's memory is shared with the CPU; the terrain cells' budget is 64 MiB). Texel sizes for a 200 m reach
  (D1 (b)) with the practical split (each split a blend of the logarithmic and the uniform split, weight λ = 0.75):
  - **(a) 3 cascades of 2 048**, 48 MiB: splits at about 17.6, 45.2 and 200 m; texels of about 1.5, 3.7 and 16.5 cm.
    At 100 to 200 m the last cascade's texel is 1 to 2 pixels on 1080 lines.
  - **(b) 4 cascades of 2 048**, 64 MiB: splits at about 13, 28, 60 and 200 m; texels of about 1.1, 2.3, 4.9 and 16.5
    cm: sharper in the middle distance, one more pass.
  - **(c) 4 cascades of 1 024**, 16 MiB: texels of about 2.2, 4.7, 9.9 and 33 cm: the last cascade's texel is about
    4.3 pixels at 100 m and 2 at 200 m (corrected by the expert review), a leaf card's shadow a blur there.
  - **(d) 3 cascades of 1 024**, 12 MiB: about 2.9, 7.5 and 33 cm.
  - **The fit** (sub-choice): **(i) stable**: each cascade's box bounds the **sphere** around its slice of the view
    (whose size does not change as the camera turns) and its position is **snapped to whole texels** in the light's
    space, so turning or moving the camera never moves the shadow map's grid against the world and edges do not crawl
    (the texel sizes above); **(ii) tight**: each cascade's box bounds its slice's corners in the light's space every
    frame, about 1.5 to 2 times smaller texels, but the grid moves and rescales with the camera, so shadow edges
    crawl and flicker as the chase camera turns.
  - The format: **`Depth32Float`** (as the main pass). Corrected by the expert review: D4 (i)'s boxes are stretched
    toward the sun by about 100 to 120 m (the region's relief of about 77 m plus a tree, over sin 58.6°), not kilometers,
    so each cascade's depth range is about 130 m (the first) to 460 m (the last); `Depth16Unorm` would then step by
    about 2 to 7 mm, acceptable with a normal offset, for half the memory and bandwidth. `Depth32Float` keeps under a
    millimeter even for kilometers of depth (2^-24 x 8 000 m), so mountains of milestone 28 and a low sun need no new
    bias; changing the format later is a constant and the bias.
  - With the sphere fit, the texel per pixel ratio is worst **at the start** of each cascade, in proportion to the
    ratio of its far split to the previous one: with (a) about 4.8 pixels per texel just beyond 45 m and 2.8 just
    beyond 17.6 m, with (b) 3.6 at most; the band from 45 to 70 m, mid-screen for the chase camera, is where (a)'s
    shadows are blurriest (expert review). For the grid not to breathe, the sphere's radius is computed analytically
    (from the near and far splits, the field of view and the aspect), rounded up to a whole number of texels, and the
    box keeps a margin of half the filter's kernel (expert review).
  - **Recommendation: (a) with (i)**, `Depth32Float`: three cascades cover a 200 m reach with texels at about a pixel
    on a 1080-line screen at their far end; the chase camera turns all the time, so stability matters more than the
    sharper texels of (ii). The count, size and λ are the scene's data, so (b) or (c) are a value away if the stress
    scene or the eye asks.
  - **Expert view** (`game-architect`, 2026-12-28): **keep (a) with (i) and `Depth32Float` as starting values**, with
    the facts corrected (applied above: the stretch toward the sun is about 100 to 120 m, not kilometers, so
    `Depth16Unorm` would step by 2 to 7 mm, not 12 cm; `Depth32Float` is still the choice, for kilometer mountains in
    milestone 28 and a low sun without rethinking the bias, but for that reason). Every split, sphere and texel size of
    the options was recomputed and is correct. The weakness the draft did not state: with the sphere fit the texel per
    pixel ratio is worst at the start of each cascade (4.8 pixels per texel just beyond 45 m with (a), 3.6 at most with
    (b)), so the band from 45 to 70 m, mid-screen for the chase camera, is where (a) is blurriest; not a reason for a
    fourth cascade now (The Witness used four stable partitions, Castaño's article checked), since D3's selection by
    box recovers much of it for free; λ, the count and the resolution are data, the stress scene and the eye decide.
    With (b) the first split at 13 m passes at the character's feet at the default 12 m zoom, a point against (b). For
    stability the spec must say: the sphere's radius computed analytically and rounded up to whole texels (else it
    wobbles in its last bits and the grid breathes), and the box padded by half the PCF kernel (Microsoft's "padding
    for PCF kernels") (applied above).
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow both: (a) with (i), `Depth32Float`**, with
    the expert's two stability rules (the sphere's radius analytic and rounded up to whole texels, the box padded by half
    the kernel). The 48 MiB are the largest single GPU allocation so far (the cells' budget is 64 MiB, the horizon map
    12 MiB), which the owner should know; on the owner's notebook, the one performance reference since 2026-12-28, it
    fits, and the stress report shows it as its own kind. The count, resolution and λ being scene data, (b), (c) or (d)
    stay a value away if the walk shows the 45 to 70 m band blurry or the memory ever matters.
  - **Owner's choice** (2026-12-28): the synthesis: (a) with (i), `Depth32Float`, the sphere's radius analytic and
    rounded up to whole texels, the box padded by half the kernel. Reason: stable shadows for a camera that always
    turns; the count, resolution and λ stay scene data.

- **D3. Filtering and the transitions between cascades** (answered 2026-12-28). A shadow map answers "lit or not" per texel; read
  as is, its edges are staircases the size of a texel. A comparison sampler (`compare` set, linear filtering) on a
  `texture_depth_2d_array` makes one `textureSampleCompareLevel` compare the 4 nearest texels and blend the results
  (hardware 2 x 2 PCF, WebGPU core, no feature).
  - **(a) One hardware tap**: 2 x 2 PCF, edges about a texel soft; the cheapest; staircases still visible near the
    camera when a texel covers several pixels.
  - **(b) A fixed PCF kernel**, for example 3 x 3 hardware taps (a footprint of about 4 x 4 texels) or a weighted
    kernel of 9 to 16 taps (Castaño's "optimized PCF", used in The Witness): soft edges of a few texels, smooth
    staircases; 9 to 16 taps per pixel on every lit surface. The penumbra is fixed in texels, so it widens from cascade
    to cascade (1.5 cm texels near, 16.5 cm far with D2 (a)).
  - **(c) Percentage-closer soft shadows (PCSS)**: a blocker search, then a kernel sized by the distance between the
    caster and the receiver: contact-hardening shadows (sharp at a tree's foot, soft at its crown's shadow); two to
    three times (b)'s taps.
  - **(d) Filterable shadow maps** (variance, exponential or moment shadow maps): the maps stored as color moments,
    blurred and mipmapped; soft and cheap to read, but light leaks where casters overlap (a forest), and the maps cost
    two to four times the memory.
  - **The transition between two cascades** (sub-choice): **(i)** a hard switch at the split: the shadow's softness
    and its texels change along a line; **(ii)** a blend band (for example the last 10% of each cascade's depth), both
    cascades read and mixed: twice the taps inside the band; **(iii)** a dither between them by pixel: no extra taps,
    a noise the MSAA does not smooth (one fragment per pixel).
  - **Which cascade a point reads** (sub-choice raised by the expert review): **(1) by interval**: the cascade whose
    slice of the view holds the point's depth; **(2) by box** ("map-based selection" in Microsoft's "Cascaded Shadow
    Maps"): the finest cascade whose box, less the filter's margin, holds the point: with the sphere fit each box covers
    well beyond its slice, so finer texels reach farther for free and the first cascade holds the character at the
    default zoom with room to spare; one box test per cascade in the shader, the transition band at the box's edge in
    the light's space. Drafter's recommendation (written after the review raised it): **(2)**, for those reasons.
  - **Recommendation: (b) with (ii)**: soft edges that suit a stylized look (DESIGN 14), at a fixed and measurable cost;
    (c) and (d) are a later refinement if the stress scene leaves room and the art style asks for it.
  - **Expert view** (`game-architect`, 2026-12-28): **keep (b) with (ii), reframed in two points**. A good start for
    (b): Castaño's 5 x 5 kernel in **9 bilinear comparison taps** (a 6 x 6 texel footprint, checked in his article),
    its size and weights as data. (c) and (d) later, agreed: (d)'s light leaks where casters overlap are exactly a
    forest. Reject (iii): one fragment per pixel with MSAA, as the draft says. Reframing 1: the choice of cascade is
    missing; selection by box uses the cascades more efficiently (Microsoft's article) and is the expert's preference
    (now the sub-choice above). Reframing 2: cost rules to write down: skip the lookup where N·L ≤ 0, branch to read
    two cascades only inside the band (applied in scope item 2), and measure the view under a crown, where the cards'
    overdraw (0.32 to 0.65 ms) multiplies the 9 taps, with and without shadows (applied in scope item 6).
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow the expert: (b) as Castaño's 5 x 5 kernel in
    9 bilinear comparison taps (its size and weights scene data), with (ii) and (2)**, and its cost rules (no lookup
    where N·L ≤ 0, two cascades read only inside the band). (2) is what lets D2's three cascades hold the character in
    the first one at every chase zoom, and it costs a few box tests per pixel. For an owner who is learning, (b) is also
    the step where the idea is seen directly: build step 1's single hardware tap, then the kernel, side by side with
    `K`.
  - **Owner's choice** (2026-12-28): the synthesis: (b) as Castaño's 5 x 5 kernel in 9 bilinear comparison taps (size
    and weights scene data), (ii) and (2), with the cost rules. Reason: soft edges at a fixed, measured cost, and finer
    cascades reaching farther for free.

- **D4. Acne, detached shadows and casters outside a cascade's box** (answered 2026-12-28). A surface compared with its own depth in
  the shadow map shadows itself in stripes (**acne**: the texel's depth is one value over a tilted surface); pushing
  the comparison away fixes it but too far detaches a shadow from its caster (**peter-panning**). And a caster
  between the sun and a cascade's box (a hill toward the sun, a tree just outside the box) must still be drawn.
  - **Bias**: **(a)** the rasterizer's depth bias only (`DepthBiasState`: a constant and a slope-scaled part, pipeline
    state in wgpu 31, which has no `set_depth_bias` on a render pass; corrected by the expert review: the slope-scaled
    part is measured in depth per texel, so it **scales with each cascade's texel by itself**, while the constant part
    does not, and on a `Depth32Float` target its unit is 2^(exponent of the primitive's largest depth - 23), varying by
    a factor of 2 per octave of depth; a pipeline per cascade gives each its own values cheaply); **(b)** a **normal offset** only: the
    receiver's lookup moved along its normal by about a texel of the cascade it reads (scaled per cascade, no pipeline
    state; grazing surfaces need it most); **(c)** both, each small. A non-zero **clamp** on the depth bias needs
    `DownlevelFlags::DEPTH_BIAS_CLAMP` (wgpu-core 31.0.1 refuses it otherwise; default on Metal and DX12, Vulkan's
    `depthBiasClamp`), so a clamp is used only where the adapter reports the flag, 0 otherwise (CONVENTIONS 7; planner
    review).
  - **Which faces closed opaque casters cull** (sub-choice raised by the planner review): **(1)** back faces, as the
    main view: the shadow map holds the surfaces the sun sees, so the bias must cover the lit faces' acne; **(2)** front
    faces: the shadow map holds the faces turned away from the sun, so acne moves to faces already dark, but it fails on
    open meshes, and where a closed mesh rests on the ground (the test cubes stand on the flat area at height 0) its
    bottom face lies at exactly the ground's depth, so light leaks or acne show along the contact line, a few
    centimeters from the base, where the "no detached shadow" probe sits. Drafter's recommendation (written after the
    planner raised it): **(1)**: it works for every mesh, matches the drawn geometry, and D4's bias is what fixes acne.
  - **Casters in front of the box**: **(i)** each cascade's box is stretched toward the sun to the region's highest
    ground (the horizon map's maximum) **plus the tallest caster** (the prop kinds' bounds: a tree on the summit stands
    above the highest ground; expert review), so every caster is inside it; no feature needed, and `Depth32Float` keeps
    under a millimeter of precision over that range (D2); the terrain's selection for that cascade then reaches toward
    the sun too, at the coarse levels its distance from the LOD center gives; **(ii)** "pancaking": the box stays
    tight and casters in front of it are clamped onto its near plane by **unclipped depth**
    (`PrimitiveState::unclipped_depth`, feature `DEPTH_CLIP_CONTROL`): in wgpu-hal 31.0.1 Metal reports it on every
    macOS device, DX12 always, Vulkan where `depthClamp` is (nearly every desktop GPU); requiring it would refuse an
    adapter without it, as `TEXTURE_COMPRESSION_BC` does (CONVENTIONS 7: an optional GPU feature only after checking
    the adapter supports it).
  - **Recommendation: (c) with (i)**: the usual pair, each part small, tested on flat sunlit ground and at the foot of
    a cube; (i) needs no new required feature, and the terrain selected toward the sun is what lets a hill shadow the
    valley behind it (with a sun low enough for that, D8: with today's sun no hill can, corrected by the expert
    review).
  - **Expert view** (`game-architect`, 2026-12-28): **reframe the bias, keep (i) for the casters with a correction**.
    (a)'s premise was half wrong: the slope-scaled part scales with each cascade's texel by itself, the constant part
    does not, and on `Depth32Float` its unit varies with the depth's exponent (Microsoft's "Depth Bias" formula; Vulkan
    and Metal follow the same rule); a pipeline per cascade costs little if per-cascade values are wanted, since wgpu
    31.0.1 has no dynamic `set_depth_bias`. Its recommendation: **a small slope scale with a clamp** (the clamp needs
    the `DEPTH_BIAS_CLAMP` downlevel flag, default on Metal and DX12, a feature on Vulkan), **plus a normal offset on the
    receiver scaled by the cascade's texel and by the kernel's radius, interpolated across the transition band**
    (Castaño reports seams between cascades without it), the rasterizer's constant at zero or minimal; the offset along
    the normal already reversed on the back face of double-sided cards. Keep (i): no feature, no clipping trap, but the
    box must reach the highest ground **plus the tallest caster** (applied above). (ii)'s facts checked in wgpu-hal
    31.0.1 (Metal on every macOS, DX12 always, Vulkan with `depthClamp`); it is the cheap way out if the stretch ever
    grows too large.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow the expert's reframing of (c), with (i) and
    (1)**: a small slope-scaled depth bias with a clamp where the adapter reports `DEPTH_BIAS_CLAMP` (0 elsewhere), the
    constant part at zero or minimal, and a normal offset on the receiver scaled by the cascade's texel and the kernel's
    radius, interpolated across the transition band and reversed on a double-sided back face; the box stretched to the
    highest ground plus the tallest caster. Where I add to both: since the slope part scales with each cascade's texel
    by itself, start with **one set of bias values for every cascade** (one depth-only pipeline per kind of caster, not
    per cascade), and split them per cascade only if a test or the walk shows acne in one. On the culling, where the
    expert left the choice open, follow the drafter's (1): the test cubes rest on the flat ground, so culling front
    faces would put the leak exactly where `acceptance_objects_cast_shadows_on_the_ground` probes the cube's base.
  - **Owner's choice** (2026-12-28): the synthesis: the expert's reframing of (c) (a small slope-scaled bias clamped
    where `DEPTH_BIAS_CLAMP` is reported, the constant at zero or minimal, a normal offset scaled by the cascade's texel
    and the kernel's radius, interpolated across the band, reversed on a back face), one set of bias values for every
    cascade until a test or the walk asks otherwise, (i) with the tallest caster, and (1). Reason: each part small, no
    new required feature, and the cubes' contact with the ground kept tight.

- **D5. Which props cast, and how they are selected** (answered 2026-12-28) (milestone 9's note: the shadow pass reuses the props'
  levels chosen for the main view). The main view's selection keeps only the props in its frustum; a tree just off
  the screen (behind the chase camera, or past the screen's side) still casts a shadow into view. With today's high
  sun a tree's shadow reaches about 3 m beyond its foot (plus its crown's radius), farther with a lower sun.
  - **(a) The main view's draws as they are**: every mesh copy the main pass draws casts (within the reach), and
    nothing else; no selection of its own and no CPU cost; shadows of off-screen props are missing, so a shadow pops
    in at the screen's edge as the camera turns (a few meters of ground along the edges with today's sun).
  - **(b) A caster selection** run next to the main view's: every prop of the loaded cells within the reach whose box
    is inside the casters' volume (the cascades' boxes stretched toward the sun, D4 (i)) casts, **at the level the main
    view's rule gives it from the eye** (milestone 9's rule, the same function: an on-screen prop casts with exactly
    the mesh it is drawn with, an off-screen one with the level it would have on screen); one list for all cascades,
    each draw culled per cascade on the CPU; costs a second pass over the loaded cells' props (about 220 per cell,
    culled by cell first), measured by the stress scene's CPU time.
  - **(c) A selection per cascade with levels of its own** (coarser in the far cascades): fewer triangles, but a prop
    casts with another mesh than the one drawn, so it shadows itself in stripes where the two differ (the notes rule it
    out).
  - **Fading copies** (sub-choice; the bushes' end at 135 to 150 m, inside the reach with D1 (b)): **(1)** they cast
    fully until their end, so a bush's shadow (about 1.4 m wide, 9 pixels at 150 m on 1080 lines) disappears at once
    while the bush itself dissolves; **(2)** they cast through a dithered `discard` following their fade (the same
    16-level 2 x 2 pattern as `fade_mask`, in the shadow map's texels), so the shadow thins with the bush, the filter
    softening the pattern.
  - **Recommendation: (b) with (1)**: shadows popping at the screen's edges are seen every time the camera turns,
    while the second pass is cheap and keeps the notes' rule (the level from the main view); a bush's shadow vanishing
    at 150 m is small, and (2) is the remedy if it shows.
  - **Expert view** (`game-architect`, 2026-12-28): **keep (b) with (1)**. Shadows appearing at the screen's edge at
    every turn of the camera are the most visible artifact of the three; the level from the main view's rule is what
    avoids striped self-shadowing ((c) is ruled out by the notes); the cost is small (a few cells after the cell cull,
    about 1 000 to 2 000 sphere tests). Worth writing down (applied in scope items 1 and 3): one walk over the cells with
    two outputs (drawn in the main view; a mask of cascades as a caster) rather than two walks; ranges of instances per
    cascade in reused buffers; the masked casters last in each shadow pass, as in the main pass; the casters' culling
    mode (none for the terrain and masked materials; back faces as in the main view, or front faces, for closed meshes).
    (1) is right for the bushes: with a high sun a 1.4 m shadow lies mostly under the bush itself.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow both: (b) with (1)**, with the expert's
    shape (one walk over the cells with two outputs, instance ranges per cascade in reused buffers). The chase camera
    turns all the time, so (a)'s popping at the edges would be the artifact seen most; (b)'s cost is measured by the
    stress scene's CPU time, and (2) is the remedy only if a bush's shadow is seen vanishing in the walk (with D8's
    sun, should the owner lower it, the shadows grow longer and that becomes likelier).
  - **Owner's choice** (2026-12-28): the synthesis: (b) with (1), one walk over the cells with two outputs and instance
    ranges per cascade. Reason: no shadow popping at the screen's edges as the camera turns.

- **D6. Golden images** (answered 2026-12-28) (PLAN 3's automated tests: "golden images only for stable renderer milestones
  (terrain, shadows)"; CONVENTIONS 11; PLAN 5's open question "renderer tests in CI without a GPU" waits for them).
  Every GPU test so far probes pixels at projected world points; a golden image compares a whole capture with a
  reference image within a tolerance.
  - **(a) Golden images now, on a synthetic scene**: the main scene's cubes, the leaf card and the character on the
    flat area at the origin (no region content, which milestone 28 will change), one or two small captures (for
    example 512 x 288) stored compressed (as PNG through `rol-assets`, which the client's tests already use as a
    dev-dependency, or as BMP, about 0.4 MiB each), compared per pixel with a tolerance and a share of pixels allowed
    to differ, rewritten by an ignored test as `regenerate_textures` is; valid only on the GPU that made them, so run
    by `cargo xtask accept` on the owner's notebook.
  - **(b) Not yet**: probes only, as milestones 3 to 11, until the look settles: the art style (before milestone 16)
    and HDR with tonemapping (milestone 17) would rewrite every golden image, and each rewrite adds binary files to a
    public repository's history; the open question is recorded with its trigger.
  - **Recommendation: (b)**: the probes below check what shadows must do (cast, cut, hold still, end, meet), and a
    golden image now would be rewritten twice within six milestones.
  - **Expert view** (`game-architect`, 2026-12-28): **keep (b)**: the look changes with the art style (before
    milestone 16) and HDR (17), each rewrite puts binaries into a public repository's history, and the probes cover
    what shadows must do. Missing from the draft: with (b), CONVENTIONS 11's "only in stable milestones (terrain,
    shadows)" and PLAN 3's rule name shadows too, and must get the new trigger, changed together as CONVENTIONS 15 asks
    (applied in scope item 8).
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow both: (b)**, the trigger rewritten in
    CONVENTIONS 11 and PLAN 3 together (golden images once the look settles, after milestones 16 and 17, on a synthetic
    scene). The probes already state what shadows must do, and the public repository should not carry binaries that
    two milestones would replace.
  - **Owner's choice** (2026-12-28): the synthesis: (b), the trigger rewritten in CONVENTIONS 11 and PLAN 3 together.
    Reason: the look will change with the art style and HDR, and the probes state what shadows must do.

- **D7. How dark a shadow is** (answered 2026-12-28) (an art choice: DESIGN 14, "stylized, colorful"; the palette is open). With
  item 2, a shadowed point keeps the ambient light only: on flat ground today's values give about 20% (red) to 32%
  (blue) of the sunlit brightness, a dark blue-gray shade.
  - **(a) Today's lighting unchanged**: a shadow looks as a face turned from the sun looks today; nothing else changes
    (every acceptance test's expected sunlit colors hold).
  - **(b) More ambient light** (for example 1.5 times): lighter shadows, but every lit color changes too, and with it
    the expected colors of the lighting tests (rewritten by design).
  - **(c) A shadow strength** (scene data next to the lighting, for example 0.75): a shadowed point keeps a share of
    the sun (25% here), lighter shadows without changing anything unshadowed or faces turned from the sun.
  - **Recommendation: (a)**, then the owner judges in the window ([owner] check below) and retunes with (c) if the
    shadows look too heavy for a stylized world.
  - **Expert view** (`game-architect`, 2026-12-28): **keep (a), and judge it in the window together with the sun's
    elevation (D8)**. The draft's numbers check out (20% to 32% of the sunlit brightness on flat ground): dark for a
    "stylized, colorful" style. But lowering the sun changes the lit side too (N·L on flat ground falls from 0.854 to
    0.64 at 40°), so the two are seen together. If shadows must be lighter, (c) is the knob engines use, as scene data;
    caveat: a cast shadow keeping 25% of the sun is lighter than the object's own face turned from the sun (0%), which
    usually passes in a stylized look. The real retuning (ambient and sky) belongs to milestones 16 and 17.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow both: (a)**, judged in the window together
    with D8. Where I add to both: so that judging does not need a new spec, the answer can already allow **(c) inside
    this milestone if the owner asks for it during the walk**: a shadow strength as scene data next to `Lighting`,
    default 1 (today's darkness, so no test changes at the default), one multiply in `common.wgsl` and its CPU twin.
    Without that clause, "retune with (c)" would be a scope change found at the very end of the milestone.
  - **Owner's choice** (2026-12-28): the synthesis: (a), judged in the window with D8; (c), a shadow strength as scene
    data defaulting to 1, may be added in this milestone if the owner asks for it during the walk. Reason: the darkness
    is an art choice the owner makes by looking, not on paper.

- **D8. The sun's elevation, and the terrain as a caster** (answered 2026-12-28) (raised by the expert review; an art choice, DESIGN
  14). With today's sun 58.6° up the terrain can never shadow itself (the generator's slopes stay under tan 48° =
  1.11, even the CDLOD's coarse triangles under 1.57, while the ray toward the sun rises 1.64 m per meter): the
  Goal's hills shading valleys, `acceptance_terrain_shadows_itself` as first written and D1 (ii) have nothing to show,
  and drawing the terrain into the shadow passes costs three more CDLOD selections and their triangles for no visible
  effect, and risks acne on the ground.
  - **(a) Keep the sun at 58.6°**: **(a1)** the terrain out of the casters for now (three selections and their
    triangles saved, no acne on the ground), back with a lower sun or day and night; **(a2)** the terrain casting
    anyway, as the plan designs it, and tested with a **test-only low sun** (for example 20° up).
  - **(b) A lower sun, about 30° to 40°**: hills shade valleys where the relief rises faster than the sun (at 35°, a
    rise above 0.70: long rocky slopes only); longer shadows (a 5 m tree's about 7 m), more casters off the screen, a
    longer stretch toward the sun, a darker lit ground (N·L on flat ground 0.64 at 40°); the sky's glow around the sun
    and the fog's color follow `direction_to_sun` too (`common.wgsl`), so the sky and the fog change, and their tests
    (`acceptance_sky_is_drawn`, `acceptance_fog_fades_distant_terrain`) are among those reading the scene's sun
    (planner review); the sun is scene data, the
    lighting tests use the scene's sun through their CPU twins, and impostors bake albedo and normals, so no re-cook.
  - The acceptance test `acceptance_terrain_shadows_itself` uses a test-only low sun in every case, so it does not
    depend on the art choice (expert review).
  - **Drafter's recommendation** (written after the review raised it): **(a2)**: the terrain casting is the plan's
    design and day and night will need it, the test with a low sun proves it works, and the owner chooses the
    elevation in the window together with D7 (an [owner] check), a value away.
  - **Expert view** (`game-architect`, 2026-12-28): to be decided in this milestone. Its leaning: **keep the terrain as
    a caster** (the plan's design; day and night will need it), **write `acceptance_terrain_shadows_itself` with a
    test-only low sun** (for example 20°) so the test does not depend on the art choice, and let **the owner choose the
    elevation in the window, together with D7**; changing the sun is cheap (scene data, the lighting tests read the
    scene's sun through their CPU twins, impostors bake albedo and normals: no re-cook).
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow both: (a2)**, the terrain casting and
    `acceptance_terrain_shadows_itself` under a test-only low sun, with two additions so the choice stays the owner's in
    practice. First, the sun's elevation becomes something the owner can change **in the window** (for example
    `--sun-elevation <degrees>`, keeping today's azimuth, as `--cascade-tint` sits next to `K`): the [owner] check asks
    the owner to approve or retune the elevation, and comparing 58.6° with 35° should not mean editing code. Second,
    the overlay and the stress report give **the terrain's casters apart from the props'**, so the cost of a caster that
    shows nothing at 58.6° is a number: if it is large, (a1) is one switch later. If the owner lowers the sun, the box's
    stretch grows (about 82 m of relief and tree over sin 35°, 143 m, instead of 96 m) and the tests reading the scene's
    sun (`acceptance_sky_is_drawn`, `acceptance_fog_fades_distant_terrain`, the lighting twins) are checked again, by
    design.
  - **Owner's choice** (2026-12-28): the synthesis: (a2), with `--sun-elevation <degrees>` in the window and in
    captures (today's azimuth kept) and the terrain's casters counted apart from the props' in the overlay and the
    stress report. Reason: the terrain casting is the plan's design and day and night will need it; the owner chooses
    the elevation by looking at it, and the cost of a caster that shows nothing at 58.6° is a number.

## Acceptance criteria

Each criterion is tagged with how it is verified (`docs/milestones/README.md`). The milestone is done when
`cargo xtask check` and `cargo xtask accept` pass and the owner ticked the `[owner]` items. Thresholds marked "for
example" are fixed by the implementer with the measurement, before the test is written.

The cascades and the casters (no GPU):

- The cascades (D2): the splits follow the settings (count, reach, λ); each cascade's box contains its slice of the
  view (with (i), the slice's bounding sphere, its radius computed analytically and rounded up to whole texels, padded
  by half the filter's kernel), stretched toward the sun to the region's highest ground plus the tallest caster (D4
  (i)); with (i), moving the eye by less than a texel and turning the camera leave each cascade's texel grid where it was against
  the world (its origin moves by whole texels, its size not at all), also 4 km from the origin; the matrices relative
  to the render origin give the same light-space position as the world's, within a stated tolerance.
  `[check: cascade tests]`
- The casters (D5, D1, D8): per cascade, the terrain is selected with the cascade's frustum and the main view's LOD
  center, and a node selected by both the main view and a cascade has the same origin, level and morph; an off-screen
  prop whose box is in the casters' volume casts (D5 (b)), each prop at the level the main view's rule gives it from
  the eye, a fading bush casting until its end (D5 (1)); impostors and far props never cast (D1 (b)); masked materials
  cast through the masked depth pipeline, culling the faces scope item 1 says; the selection is a pure function of the
  view and the loaded data. `[check: shadow caster tests]`
- The reach and the impostor distance (D1 and the owner's addition): by default the reach is the smallest impostor
  distance of a kind with an impostor, and it moves with `--impostor-distance`; a smaller reach (the scene's or
  `--shadow-reach`) is kept; a larger one is clamped to that distance and logged naming the kind;
  `--impostor-distance` replaces the impostor distance of every kind that has one, and the cross-fade and the far
  props' choice of the impostor follow it; a value beyond a kind's draw distance, or not positive, is refused naming
  the kind; without either option both stay 200 m. `[check: shadow reach tests]`
- The lookup's CPU twins (the GPU's agreement is the next section's `acceptance_cascade_tint_matches_the_cpu_choice`;
  planner review): the cascade chosen for a point is the finest whose box, less the filter's margin, holds it (D3 (2)); the
  transition band's weights (D3) go from one cascade to the next continuously; the filter's weights sum to 1; the
  normal offset is scaled by the cascade's texel and follows the reversed normal on a double-sided back face (D4); the
  fade at the reach goes by the point's radial distance from the eye (1 before the band, 0 at the reach, continuous
  between, the same for a point whatever the camera's direction). `[check: shadow lookup tests]`

Shadows on screen (GPU):

- A test cube on the flat area: ground points inside its shadow (found from the sun's direction) show the shadowed
  color the CPU's lighting twin gives (ambient only with D7 (a)), within a stated tolerance; points just outside it
  show the sunlit color; a point a few centimeters from the cube's base on the shadow's side is shadowed (no detached
  shadow). `[accept: acceptance_objects_cast_shadows_on_the_ground]`
- Surfaces that both cast and receive show no acne where the sun reaches them: every probe on a test cube's sunlit
  faces (one of them turned so the sun meets it at a grazing angle, N·L about 0.2) and on the leaf card's sunlit
  texels shows the sunlit color the CPU's lighting twin gives; the terrain casting (D8 (a2)), probes on sunlit open
  ground (the flat area, and a slope the sun meets at a grazing angle, found from the cooked data) too (planner
  review: open ground drawn into no shadow map cannot show acne). `[accept: acceptance_sunlit_surfaces_show_no_acne]`
- The terrain shadows itself, under a low sun set by `--sun-elevation` (for example 20° up; D8: today's sun is too
  high for any slope of the region): ground points found from the cooked data, facing the sun but whose ray toward the
  sun hits the terrain (`rol-world`'s raycast), are shadowed; points nearby whose ray is free are lit.
  `[accept: acceptance_terrain_shadows_itself]`
- The leaf card's shadow on the flat ground is cut by its alpha: ground points where the ray toward the sun passes
  through transparent texels are lit, through opaque texels shadowed (the masked `discard`), each probe at least the
  filter's footprint plus the normal offset away from an alpha edge (about 9 cm in the first cascade with D3 (b);
  planner review). `[accept: acceptance_foliage_casts_cut_shadows]`
- Two captures with the camera moved by a few centimeters and turned by about a degree: at fixed world points **in the
  soft edge of a cube's shadow** (where the filtered value is between 0 and 1, the only places a sub-texel shift
  shows), the color is the same in both within a tight tolerance, the stable fit of D2 (i); a test-only "no snapping"
  setting makes the same probes differ, which shows the test can fail (planner review).
  `[accept: acceptance_shadows_hold_still_as_the_camera_moves]`
- A shadow crossing the transition between two cascades (by D3's selection; put near the camera by a test-only
  override) is shadowed on both sides of it and in the transition band, with no lit gap.
  `[accept: acceptance_cascades_meet_without_seams]`
- Captured with `--cascade-tint`, the tint at projected world points (inside each cascade, and inside a transition
  band) is the cascade, or the blend of two, that the CPU twin chooses for that point (planner review: the GPU's
  lookup checked against its twin). `[accept: acceptance_cascade_tint_matches_the_cpu_choice]`
- With the reach put near the camera by `--shadow-reach`, a cube's shadow inside the fade's start is drawn, beyond
  the reach it is not, and between the two it is partial. `[accept: acceptance_shadows_fade_at_their_reach]`

Everything:

- Every new and changed shader validates with naga, and every new or changed uniform matches its WGSL layout.
  `[check: shader and layout tests]`
- `K` and `--cascade-tint` set the cascade tint in the frame's data; with `--no-shadows` no shadow pass and no shadow
  draw is recorded (planner review: the stress comparison relies on it); the overlay shows the shadow maps' memory, the
  casters drawn per cascade (the terrain's apart from the props') and a GPU time that includes the shadow passes.
  `[check: shadow overlay and key tests]`
- The command line: `--sun-elevation`, `--shadow-reach` and `--impostor-distance` are accepted in the window and in
  captures, each with its value checked (an elevation above 0° and at most 90°, distances positive; a bad or repeated
  value refused naming the option), and `--sun-elevation` keeps today's azimuth. `[check: command line tests]`
- In the stress views, the casters' triangles and draws (counted on the CPU, per cascade) stay under the budgets the
  pull request states. `[check: shadow caster budget test]`
- The stress report gives the GPU time with the shadow passes, the shadow passes' time apart, the casters' draws and
  triangles as their own kind (the terrain's apart from the props') and the shadow maps' memory, in every view. `[accept: acceptance_stress_scene_reports_its_numbers]`
- Milestones 3 to 11's acceptance tests still pass, rewritten by design or captured with `--no-shadows` only where item
  7 says: `[accept: acceptance_axes_are_drawn]`, `[accept: acceptance_boxes_surround_the_cubes]`,
  `[accept: acceptance_debug_text_is_drawn]`, `[accept: acceptance_msaa_smooths_edges]`,
  `[accept: acceptance_far_view_renders_the_far_cube]`, `[accept: acceptance_capture_is_the_same_every_run]`,
  `[accept: acceptance_depth_cuts_at_the_ground]`, `[accept: acceptance_texture_is_upright]`,
  `[accept: acceptance_srgb_texture_is_decoded]`, `[accept: acceptance_mipmaps_smooth_the_distant_ground]`,
  `[accept: acceptance_terrain_matches_the_ground_query]`, `[accept: acceptance_terrain_shows_its_layers]`,
  `[accept: acceptance_terrain_is_lit_by_its_normals]`, `[accept: acceptance_character_stands_on_the_ground]`,
  `[accept: acceptance_chase_camera_sees_past_the_hill]`, `[accept: acceptance_cells_meet_without_cracks]`,
  `[accept: acceptance_character_walks_across_a_cell_border]`, `[accept: acceptance_terrain_reaches_the_horizon]`,
  `[accept: acceptance_lod_levels_meet_without_cracks]`, `[accept: acceptance_sky_is_drawn]`,
  `[accept: acceptance_fog_fades_distant_terrain]`, `[accept: acceptance_props_stand_where_placed]`,
  `[accept: acceptance_prop_levels_switch_unnoticed]`, `[accept: acceptance_props_are_tinted_by_level]`,
  `[accept: acceptance_props_show_their_textures]`, `[accept: acceptance_props_reach_beyond_the_ring]`,
  `[accept: acceptance_trees_do_not_pop_at_the_ring_edge]`, `[accept: acceptance_far_props_fade_at_their_end]`,
  `[accept: acceptance_foliage_is_cut_by_its_alpha]`, `[accept: acceptance_foliage_keeps_its_coverage_far_away]`,
  `[accept: acceptance_double_sided_foliage_shows_its_back_face]`, `[accept: acceptance_impostor_matches_its_tree]`,
  `[accept: acceptance_cross_fade_leaves_no_holes]`
- `cargo xtask check` passes on macOS, Windows and Linux lints. `[check]`
- The stress numbers with shadows and with `--no-shadows`, on the owner's notebook (Apple M1 Pro, the performance
  reference), compared with milestone 11's last run. `[owner]`
- In the window, walking across the region and turning the camera: objects, trees and bushes (and hills, with a sun
  low enough, D8) cast shadows that
  touch their casters, show no acne and do not crawl; the leaves' shadows are dappled; the cascades' transitions are
  not noticed (watched with `K`); shadows end softly toward the reach and trees switch to impostors there without
  catching the eye, nor visibly lightening between 180 and 200 m as their crowns' self-shadow fades (D1, expert
  review); the shadows' darkness and softness and the sun's elevation (with `--sun-elevation`) are approved or retuned
  together (D7, D8; a shadow strength, D7 (c), added if the owner asks); the reach and the impostor distance tried with
  their options.
  `[owner]`

## Tests

`cargo xtask check` (no GPU):

- Cascades (`render::shadow`): the splits, each box containing its slice (or sphere), the stretch toward the sun, the
  texel snapping under small moves and turns (near the origin and 4 km away), the matrices relative to the render
  origin.
- Culling (`scene::lod`): the orthographic frustum's planes; a box inside, outside and across each of its six planes.
- Casters (`scene::lod`, `scene::props`, the session's selection): the terrain per cascade with the main view's center
  (shared nodes identical), the props by D5 (b) (off-screen casters, levels from the main view's rule), impostors and
  far props never casting, the fading copies casting until their end (D5 (1)), masked materials through the masked
  pipeline and the faces each kind culls, purity.
- The reach and the impostor distance (D1): the reach following the smallest impostor distance, kept when smaller,
  clamped and logged when larger; `--impostor-distance` replacing every kind's impostor distance, the cross-fade and
  the far props' choice following it, refused beyond a kind's draw distance.
- The lookup's CPU twins: cascade selection, the transition's weights, the filter's weights, the normal offset (the
  reversed normal on a back face), the fade at the reach.
- Shaders and layouts: naga validation of the depth-only entries (terrain, opaque and masked meshes) and of the receivers' changes; the layouts of the new or changed uniforms (the globals with the cascades).
- Overlay and keys: the shadow line and its GPU time (the terrain's casters apart from the props'), `K`'s tint,
  `--no-shadows` recording no shadow pass, `--cascade-tint`.
- Command line (`app::cli`): `--sun-elevation`, `--shadow-reach` and `--impostor-distance` accepted in the window and
  in captures, their values checked, bad and repeated values refused naming the option.
- The casters' budget test in the stress views.

`cargo xtask accept` (GPU; each renders offscreen at a fixed frame and size, like milestones 3 to 11):

- `acceptance_objects_cast_shadows_on_the_ground`.
- `acceptance_sunlit_surfaces_show_no_acne`.
- `acceptance_terrain_shadows_itself`.
- `acceptance_foliage_casts_cut_shadows`.
- `acceptance_shadows_hold_still_as_the_camera_moves`.
- `acceptance_cascades_meet_without_seams`.
- `acceptance_cascade_tint_matches_the_cpu_choice`.
- `acceptance_shadows_fade_at_their_reach`.

**Existing tests changed by design** (CONVENTIONS 11), with the reason in the commit: the acceptance tests whose probes
shadows change (item 7; the implementer lists the real ones), `acceptance_stress_scene_reports_its_numbers` (the
shadow passes' time, the casters, the shadow maps' memory), the globals' layout test, the props' budget test if the
casters join it, the command line's tests (the window takes options for the first time).

## New concepts

**Shadow mapping**: rendering the scene's depth as the sun sees it, then asking for each visible point whether
something nearer to the sun covers it; **orthographic projection** for a directional light; depth-only passes (no
fragment stage) and rendering into the layers of a texture array; why the shadow maps are stored while the main pass's
targets are transient on a tile-based GPU. **Cascaded shadow maps**: splitting the view by depth so near shadows get
small texels and far ones large; the uniform, logarithmic and practical splits; choosing a point's cascade **by
interval** (its depth) or **by box** (the finest cascade holding it). **Fitting a cascade**: a sphere around the view's
slice versus its tight box, and **snapping to texels** so shadows hold still (stabilization); the texel to pixel ratio
across a cascade, worst at its start; doing it in the world's light space with camera-relative matrices. **Shadow
acne and peter-panning**: depth bias (constant and slope-scaled, and why only the slope part scales with a cascade's
texel), the **normal offset**, culling back or front faces in the shadow pass; casters in front of a cascade's box
(stretching the box toward the sun, or pancaking with unclipped depth). **Filtering**: comparison samplers and
hardware 2 x 2 PCF, PCF kernels, PCSS and filterable shadow maps (variance, moments) and their light leaks; blending
two cascades across a band; why the lookup uses `textureSampleCompareLevel` inside branches (non-uniform control flow
and derivatives). **Casters and receivers**: selecting casters with the light's frustum while keeping the main view's
level of detail (why a different mesh in the shadow pass shadows itself), off-screen casters, alpha-tested shadows with
`discard`, and why sample masks mean nothing in a single-sampled depth pass; why a texture cannot be an attachment and
sampled in the same pass (wgpu's usage tracking). **The reach**: fading shadows out by the radial distance rather than
the view's depth, and why it lines up with the impostors. Why a sun 58.6° up cannot make slopes under 48° shadow
themselves. Measuring several passes with pass-level timestamps, which may overlap on a tile-based GPU.

## Notes for the plan

- **Research and polish**: a precomputed shadow of the far terrain for the fixed sun, from the horizon map (D1 (ii)),
  for distant relief beyond the reach; caching the far cascades (the sun is fixed) if the stress scene shows the shadow
  passes costing; PCSS or filterable shadow maps (D3 (c), (d)) if the art style asks for contact-hardening or softer
  shadows; a sun that moves (day and night) would make the cascades' caching and any baked shadow depend on the time,
  and turns the light's grid, which the stable fit no longer holds still: the usual remedy is moving the sun in steps
  (expert review); D1 (ii)'s far terrain shadow has something to show only with a sun below about 45°.
- **Graphics quality levels** ("Research and polish"): `--shadow-reach`, `--impostor-distance` and `--sun-elevation`
  (the owner's addition to D1, and D8) are the seeds of saved settings; `--impostor-distance` sets every kind with an
  impostor alike, so a per-kind value (or a scale) comes when content has several such kinds (milestone 28).
- **Note for milestone 16 (character and art style)**: the shadows' darkness and softness (D7, D3) and the sun's
  elevation (D8) are art choices to revisit with the style; the skinned character casts through the same depth
  pipelines; with three cascades, skinning in their vertex stage runs four times a frame (the stress scene asks for 200
  characters), so skinning once per frame in a compute pass, reused by the main and the shadow passes, is the
  alternative to weigh (expert review).
- **Note for milestone 17 (effects, HDR)**: under HDR and tonemapping the shadowed and sunlit levels are retuned; point
  and spot lights' shadows (if any) are effects' own; alpha-blended effects do not cast.
- **Open question (PLAN 5)** (D6 (b)): golden images, when the look settles (after milestones 16 and 17), on a
  synthetic scene; the renderer tests in CI without a GPU wait for them.
