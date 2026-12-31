# Milestone 17: Effects

Status: Approved (2026-12-30)

## Goal

Open the game and see a brief, original effect at a resolved melee impact. Preview a ground area
indicator on flat and sloping terrain. Bright effects produce a controllable glow while the player,
monsters, terrain and interface remain readable. The stress scene shows the cost of the new rendering
stages with 200 animated characters and 50 simultaneous effect instances.

## Scope

The starting point is milestone 16 (PR #35, squash commit `6f9cdef`). `scene::animated_actors` samples
clip markers and delivers contact on the authoritative damage presentation frame, including late hits.
`app::online` owns the drawn combat event order. The renderer accepts plain frame data in
`render::RenderFrame`. Today it resolves its 4x multisampled color directly into a surface or capture
target and discards its main depth. The selection ring is a world-space overlay evaluated by the
terrain shader. The stress scene already has near and far views of 200 posed actors and records valid
GPU sample counts.

1. **Effect authoring and impact.** Add an original melee impact and a ground indicator preview to
   one versioned RON catalog with logical effect keys and bounded emitters. `app` reads the file at
   startup. A pure `scene` decoder validates it using the workspace's existing RON and Serde packages
   as direct `rol-client` dependencies. `scene` owns playback, placement and presentation priorities.
   `app` issues one typed contact with attacker, defender and tick when it presents a resolved strike,
   including a late one. The authored marker synchronizes the animation with the contact. After
   placing the actors, start the effect at an authored offset from the visible defender. Use the
   visible attacker's posed hand if the defender is absent. Omit the burst if neither anchor is
   available. Document how to author a compatible effect and provide a local preview command for
   both effects through the same presentation path. Keep the existing network messages and combat
   table hash.
2. **GPU particles with a budget.** Send plain emitter records through `RenderFrame`. The vertex
   shader derives camera-facing quads from emitter data, stable particle indices and age, in a shared
   additive batch after scene geometry and sky. Use camera-relative positions and reversed-Z depth
   testing with depth writes off. Start with per-view caps of 64 visible emitters and 4,096 live
   particles, plus a maximum projected sprite size. Apply the plan's priority of own player, target,
   party when available, then other actors, with deterministic ties. High uses the authored count,
   low uses fewer particles and off submits none. Preserve age across tier changes. Report expiry,
   culling, selection, downgrade and rejection separately, along with projected quad area after the
   size clamp and GPU buffer and draw counts. Review the measured area before adding an aggregate cap.
3. **Linear HDR and bloom.** In `render`, resolve a transient 4x `Rgba16Float` scene attachment to
   a filterable single-sampled target. Check required format capabilities with pinned wgpu 31.0.1 on
   the Metal, Vulkan and DX12 paths and report unsupported adapters at startup. Use a neutral tone
   curve with an adjustable fixed exposure. Output to an explicit sRGB window or capture target and
   draw screen-space UI and glyphs after the tone curve. Extract highlights with a soft threshold,
   filter with reused half- and quarter-resolution targets, and add the glow in linear light before
   tone mapping. A launch option skips the bloom stages and keeps the same composition. Measure
   scene, bloom and composition at GPU pass boundaries. Use paired runs for particles within the
   scene pass and count UI with composition when they share a pass. Compare fixed daylight,
   under-canopy and impact captures with the existing sun, ambient and shadow values first. Review
   the sky, shadows, foliage and impostors. Retune existing lighting values only if the captures
   show a need beyond exposure and bloom and the owner approves the adjustment.
4. **Ground AoE indicator.** Draw one preview decal in the terrain shader using the drawn terrain's
   world XZ after the LOD morph. Use a high-contrast outline with a subtle fill and a screen-space
   derivative to smooth the edge. Preserve terrain fog, occlusion and the selection ring over the
   indicator. Have the owner compare the outline alone with the outline and fill while moving the
   camera across sloping terrain and cell or LOD boundaries. The radius is developer fixture data.
5. **Stress and verification.** Preserve the existing views and add reproducible near and far combined
   workloads at the densest site. Each uses the 200-character scene and a documented crowd fixture with
   fixed cameras, seeds, placement and start times. At a recorded sample frame, 50 simultaneous particle
   effects are active and in view before budgeting. Verify the decal in a separate fixed capture.
   Compare the same crowd frame sequence in HDR with effects off, with particles, and with particles
   and bloom.
   Record actual visibility, requested and drawn effects by kind, the projected sprite area estimate,
   CPU time, draws, new texture and buffer bytes and valid GPU timing samples
   by pass. Compare HDR composition with the recorded milestone 16 baseline and review the 16.6 ms
   budget on the computer currently in use. Record the adapter and results even when it returns few valid
   frame timestamps.

## Out of scope

- Cast commands, gameplay area-of-effect shapes and radii, hit rules, weapon effects from equipment,
  inventory and skill tables (milestone 18). M17 previews use the existing melee result and visual
  fixtures. Compact network effects with skill ID, origin and target belong with the real casting path.
- Audio and sound asset dispatch (milestone 27), gameplay party state, particle collisions, GPU simulation
  of gameplay, a persistent compute particle pool, and a visual effect editor. The build uses only
  packages already in the workspace lockfile.
- Real HDR display output or platform-specific color management. HDR here is the scene working range.
- Dynamic time of day, a physically based atmosphere, new lighting or foliage shading models, projected
  decals on arbitrary receivers and whole-image baselines. Fixed captures and focused GPU probes support
  the lighting review. Revisit whole-image baselines after the owner approves the look.
- Mesh and animation LOD changes to make the benchmark faster. Comparison uses the same characters and
  reports their real counts.

## Decisions

- **D1. Authored effect data and logical keys** (answered 2026-12-30). Choose (a) a small versioned client-side RON
  catalog with named effects and a timed emitter list or (b) a versioned cooker input and a separate
  compact cooked representation. The project already uses RON for combat tables and a stamped cooker
  for GLB and texture assets. For (a), choose a pure presentation decoder inside `rol-client` with
  direct dependencies on the workspace's existing RON 0.12.3 and Serde 1.0.230 packages, or an isolated
  reader in `rol-data`. The latter expands that crate's current responsibility for combat tables and
  needs a recorded boundary change in the implementation PR. The server does not load the visual catalog
  and its keys do not enter the combat tables hash. Future skills can reference logical effect keys.
  - **Recommendation**: Choose (a), with the pure decoder in the presentation layer of `rol-client`.
    Validate once before the first frame. Limit the first fields to time, lifetime, count, placement
    and visual parameters needed by the examples. Keep file reading in `app` and let `scene` consume
    validated descriptions. Use existing texture keys when a sprite needs a texture. Consider a
    cooked binary or streaming only when content size calls for it.
  - **Expert view**: Choose a small versioned RON catalog, loaded by `app` using logical keys. `rol-data` already
    uses RON 0.12.3 and Serde and is a client dependency. An isolated pure decoder can reuse those
    crates without adding visual data to the gameplay tables hash. Existing BC7 cooking serves an
    optional sprite texture. A future cooked representation can keep the keys and descriptions.
  - **Synthesis**: Follow the drafter's client-side decoder and the expert's logical keys. A versioned
    RON catalog is easy to edit while tuning the first effects. `app` reads it at startup and `scene`
    decodes and validates it using the already locked RON and Serde packages as direct client dependencies.
    Keep `rol-data` focused on gameplay tables so visual edits can ship independently of the combat hash.
  - **Owner's choice**: Accepted the synthesis. Keep a versioned, editable client RON catalog with
    startup loading in `app` and validation in `scene`. Reuse the locked crates and keep visual
    tuning independent of combat tables and their hash.
- **D2. Impact origin and fallback** (answered 2026-12-30). Choose whether a hit effect starts (a) near the visible
  defender at an agreed height, (b) at the attacker's posed contact point such as the hand socket, or
  (c) at a contact point authored relative to the target with a fallback to the attacker's presentation.
  A strike contains actor IDs and a tick, and an observer may see either one. The clip's `impact` has a
  time and the current hand socket has a transform. The milestone 16 damage number has a visible-actor
  fallback. Decide which cases should still show an effect when a combatant leaves view or a hit arrives late.
  - **Recommendation**: Start with (a), anchor to the drawn defender when present and use a visible
    attacker contact anchor when the defender is absent. Emit once when the resolved contact is presented,
    even if pose playback jumped to the marker. Suppress a world-space effect when it has no known visible
    anchor. Keep event and anchor data reusable by a future cast effect.
  - **Expert view**: Emit from one typed signal carrying attacker, defender and tick when `app::online` consumes
    the due strike. The current animation contact holds only attacker and tick, and marker crossings
    are logged. The marker synchronizes the animation with the resolved hit. After actor placement,
    prefer the defender's drawn position, then the visible attacker's posed hand, then omit the effect
    if both anchors are gone. A historical damage-number position need not become a spawn point.
    Verify concurrent contacts and missing participants.
  - **Synthesis**: Use the drafter's defender-first origin with the expert's typed contact signal and
    posed-hand fallback. Resolve the anchor from the actors placed for that frame. The strike still
    produces one request when displayed late, and the scene omits the burst when it has neither anchor.
  - **Owner's choice**: Accepted the synthesis. One typed contact aligns the burst with displayed
    damage even on a late hit. Place it by the visible defender, then the visible attacker's posed
    hand, and omit it when neither provides a known anchor.
- **D3. First GPU particle path and blending** (answered 2026-12-30). Choose (a) procedural vertex expansion that
  evaluates particle age and trajectories from bounded emitter records, (b) a persistent compute-updated
  particle pool rendered as instanced quads, or (c) both if two approved effects need them. A simple
  burst can derive position from spawn time, seed and initial velocity. A stateful pool needs reset and
  subdivision rules and more GPU buffers, and makes evolving behaviors possible. Choose additive sparks
  alone or a separate premultiplied-alpha option for effects that obscure the background.
  - **Recommendation**: Start with (a) and additive sparks with depth testing and no depth writes.
    Keep the emitter data independent of the chosen GPU algorithm. Introduce persistent state or a second
    blend path when an approved example or measurement justifies it. Verify zero CPU per-particle updates.
  - **Expert view**: Choose analytic trajectories in the vertex shader, with a shared instanced batch and stable
    indices and seeds. Draw additive sparks in the HDR scene pass after opaque and masked geometry
    and the sky. Test reverse-Z depth and leave depth writes off. This keeps multisampled depth transient
    and gives future stateful simulation the same emitter inputs.
  - **Synthesis**: Follow both views. A short spark burst can be evaluated from its emitter record,
    particle index and age in the vertex shader. Draw camera-facing quads in a shared additive batch
    after the scene geometry and sky, testing existing depth without writing depth. Keep renderer inputs
    useful to a future stateful simulation when an effect needs it.
  - **Owner's choice**: Accepted the synthesis. Evaluate additive, depth-tested sparks in the
    vertex shader from bounded emitter records. A short burst needs no persistent simulation state.
- **D4. Effects budget and overload behavior** (answered 2026-12-30). Choose per-view emitter and particle caps, what
  the high, low and off quality tiers change, and whether to cap projected sprite coverage up front or
  only report it in the first benchmark. The plan prioritizes own player, target, party and then other
  actors, and identifies transparent overdraw as a risk. Equal particle counts can shade very different
  numbers of pixels. The first report must test 50 simultaneous visual effects at both zooms.
  - **Recommendation**: Cap emitters, live particles and the maximum projected quad size. Start with
    a provisional cap of 64 visible emitters and 4,096 visible particles for the stress fixtures, to be
    accepted or revised as renderer settings. Keep a deterministic high, low and off selection with an
    explicit tie break within each priority group. Report coverage proxies and downgrade or drop the
    least relevant work. Do not add new party data.
  - **Expert view**: Budget emitter and particle counts and report a conservative estimate of the aggregate
    projected quad area after culling and the size clamp. Counts and per-quad limits alone cannot
    explain the cost of many overlapping quads. Treat 64 and 4,096 as initial benchmark settings.
    Keep priority and ties deterministic, retain emitter age across quality changes, and expose
    expiry, culling and quality changes separately in the measurements. Adopt an aggregate area cap
    when measurements on the current machine show a need or the owner chooses it up front.
  - **Synthesis**: Start with the drafter's caps of 64 visible emitters and 4,096 live particles, plus
    a per-sprite size clamp. High uses the full authored count, low reduces that count and off submits
    none. Keep age across tier changes and use stable ordering within each priority. Follow the expert
    on reporting total projected area before deciding whether it needs its own cap. The near and far
    stress views show how much the same crowd's screen coverage changes with zoom.
  - **Owner's choice**: Accepted the synthesis. Start with caps of 64 emitters and 4,096 particles,
    a projected sprite size clamp, deterministic tiers and preserved age. Measure aggregate area at
    both zooms to see whether it needs a separate limit.
- **D5. HDR, tone curve and exposure** (answered 2026-12-30). Choose linear scene format and whether to start with
  (a) fixed exposure and a neutral photographic tone mapper, (b) fixed exposure with an ACES-style
  fitted curve, or (c) an automatic exposure adaptation. Check resolve and sampling support at 4x and
  decide how unsupported hardware is reported. The pinned `wgpu-types` 31.0.1 lists 4x MSAA and
  resolve for `Rgba16Float` in its guaranteed format table. At 1920 × 1080 its 8 bytes per sample
  give about 15.8 MiB for the resolved image and 63.3 MiB for the 4x attachment before transient
  allocation savings. Bright values must survive scene rendering, and HUD colors should have a
  predictable display conversion.
  - **Recommendation**: Test `Rgba16Float` as the linear scene format, keep the existing 4x MSAA and
    sRGB display or capture target, and use (a) with an explicit, adjustable fixed exposure. Apply display
    conversion once and compose UI after tone mapping. Choose tone curve and baseline exposure after
    looking at side-by-side captures of the current world and characters.
  - **Expert view**: Keep `Rgba16Float` with a 4x transient attachment and a filterable single-sample resolve.
    Evaluate neutral fixed exposure first. The sizes above are logical payloads and physical
    allocation depends on the backend. Pick a supported sRGB surface format or view explicitly.
    The current default surface picks the first advertised format. Tone-map in linear RGB and
    encode sRGB once with the display attachment. Compose text in SDR after the curve. Check
    glyph coverage because today's text is drawn at 4x with an always-passing depth test and
    composition may draw at 1x without depth.
  - **Synthesis**: Follow both views on neutral tone mapping with adjustable fixed exposure and
    `Rgba16Float` at 4x MSAA with a single-sampled resolve. Check format capabilities and fail startup
    with a diagnostic if the required path is unavailable. Choose an sRGB output explicitly and draw
    the HUD after the tone curve. Use paired captures to choose exposure and probe glyph coverage.
  - **Owner's choice**: Accepted the synthesis. Use 4x `Rgba16Float` with a single-sample resolve,
    explicit sRGB output and neutral tone mapping with fixed adjustable exposure. Paired captures
    guide tuning, and UI after the curve preserves its display colors.
- **D6. Bloom scale and threshold** (answered 2026-12-30). Choose (a) a threshold and soft knee with a short sequence
  of smaller buffers, (b) a single lower-resolution blurred highlight buffer, or (c) a thresholdless
  downsample and upsample that gives bright and moderate regions a share of the glow. Decide how much
  glow on the sky, foliage and bright props is acceptable.
  - **Recommendation**: Choose (a), with a half-resolution start, fixed bounded levels and a bloom-off
    verification option. Tune highlight threshold and intensity from the same reference views as exposure.
    Reuse targets on a stable window size. Measure bandwidth and pass cost before extending the chain.
  - **Expert view**: Use soft knee with a strictly bounded initial chain, for example half and quarter resolution.
    Extract and add glow in linear HDR before the tone curve. Bloom-off skips the chain and keeps the
    same composition. The M1 Pro timing path records pass boundaries. Use paired runs for draws that
    share a pass and avoid adding a depth pass or carrying a parallel SDR renderer for timing.
  - **Synthesis**: Use the drafter's soft threshold with the expert's initial half- and quarter-size
    chain. Reuse those targets and skip both stages when bloom is disabled. Add the glow before tone
    mapping. Tune threshold and strength against the impact and daylight captures so sparks gain a
    halo while terrain and foliage stay readable.
  - **Owner's choice**: Accepted the synthesis. Use a soft threshold with half- and quarter-resolution
    stages. Adding the glow before tone mapping makes bright sparks read clearly. Skipping both
    stages allows paired captures with the same composition.
- **D7. Terrain decal mechanism and visual language** (answered 2026-12-30). Choose (a) a bounded world-space terrain
  overlay using the same draw path as the selection ring, (b) projected decals reconstructed from a
  stored depth texture, or (c) a conforming mesh drawn over the terrain. Today's depth is transient and
  4x multisampled. A depth-reading projector changes the depth path and has to define what surfaces can
  receive the decal. The first visible result is terrain-only. Choose a restrained fill, a boundary ring
  or both for the preview.
  - **Recommendation**: Choose (a) for the first terrain decal with a high-contrast boundary and a subtle
    fill. Keep bounds and transitions in world units. Test that it follows the rendered terrain across
    slopes and LOD transitions and leaves props, characters and the existing selection ring intact.
    Revisit depth projection when effects need arbitrary receivers.
  - **Expert view**: Evaluate the decal analytically on the terrain's interpolated world XZ after the LOD morph.
    Use a screen-space derivative for the edge and the existing fog and occlusion. Composite the
    selection ring over the indicator and start with a small explicit decal cap before expanding the
    terrain shader's per-pixel work. Leave other receivers and depth projection for a later need.
    Keep radius as fixture data because AoE rules are open in DESIGN.
  - **Synthesis**: Follow the drafter's outlined indicator with a light fill and the expert's terrain
    shader path after the LOD morph. Start with one preview decal, preserve fog and the selection
    ring's priority, and compare outlined and filled styles on a slope. Keep its radius in the developer
    fixture since combat areas are still an open design decision.
  - **Owner's choice**: Accepted the synthesis. Use one terrain-only preview decal with an outline
    and light fill. Evaluating it on the drawn terrain follows the slope without a new depth pass.
    Keep the radius in the developer fixture while gameplay area rules are open.
- **D8. Lighting review and image baseline** (answered 2026-12-30). Choose (a) adjust exposure and retune the existing
  sun, ambient and shadow strength against fixed HDR captures, or (b) keep the current lighting values
  and tune only the post-processing parameters based on those views. The plan defers whole-image
  references until art and HDR settle. The first effects can be emissive without lighting nearby geometry.
  - **Recommendation**: Choose (a) if the daylight, under-canopy and impact comparisons show a need
    beyond exposure. Keep tolerant probes and record foliage, atmosphere and local-light follow-ups
    when the captures justify them.
  - **Expert view**: Retune current sun and ambient lighting in fixed views and keep the tolerant probes for
    foliage masks, impostors and selection. Add whole-image references as a small follow-up after
    the owner approves the look. Use captures to justify any future foliage, atmosphere or local
    lighting work.
  - **Synthesis**: Start with the current sun, ambient and shadow values in the paired captures. Follow
    the drafter's conditional retuning so the owner can approve adjustments if exposure and bloom
    leave relevant details unreadable. Follow the expert on keeping the focused GPU probes and
    revisiting whole-image references once the owner has approved the look.
  - **Owner's choice**: Accepted the synthesis. Keep current lighting for the first comparisons and
    approve any retuning only if the captures show a need beyond exposure and bloom. Focused GPU
    probes cover regressions while the look is still being tuned.

## Acceptance criteria

- The project loads the two original effects through one versioned format. Invalid keys, references,
  non-finite timings, negative lifetimes and oversized counts name the source and field. Changing
  only an effect definition changes the extracted emitter records through the same preview setup. [check: rol-client effect_definitions_validate_and_select_by_key]
- A scripted resolved impact emits one effect request on the damage presentation frame. Cover timely and
  late arrivals, two contacts in one update, each missing participant, the defender anchor, the posed
  hand fallback and omission when neither anchor is available. The old health, death and loot
  assertions still pass. [check: rol-client a_melee_contact_presents_one_effect_per_hit]
- A fixed request stream below and above the budgets produces a stable selection, enforces caps, and
  preserves own-player and target priority. Switching tiers preserves emitter age. Counters expose
  requested, selected, reduced and dropped work. [check: rol-client effect_selection_enforces_priority_and_budget]
- A GPU fixture observes known particles at two fixed times. Ground or opaque geometry occludes the
  correct ones. A camera change re-evaluates visibility with the same particle age. Restarting the fixture
  clears the previous particles. [accept: acceptance_gpu_particles_follow_time_and_depth]
- Known samples below and above display white reach the neutral output curve at a fixed test exposure.
  Bloom spreads light near a bright sample, is bounded, and disappears when disabled. The HUD and
  glyph coverage stay consistent across toggles and resize. [accept: acceptance_hdr_bloom_preserves_display_overlays]
- Probes at projected world positions find the outline and light fill on flat and sloped terrain at a
  cell or LOD transition. A nearby character or prop retains its material and the existing selection ring
  still lies under the selected target. [accept: acceptance_aoe_decal_follows_rendered_terrain]
- At the documented fixture frame, both stress cameras place 50 active, pre-budget effects in view
  with 200 characters. The setup test verifies the visibility and deterministic inputs at that frame.
  The report includes budgets, effects submitted or cut, pass costs, buffer and texture bytes and valid
  GPU sample counts even when measurements are unavailable. [check: rol-client the_effect_stress_scene_records_combined_work]
- Pass `cargo xtask check`, including the earlier non-GPU regression tests. [check]
- Run `cargo xtask stress` on the computer currently in use and attach the report. Review which pass
  dominates at both zooms and compare timing and memory with milestone 16 on matching hardware. [owner]
- Review the impact under the chase camera in the local encounter, including with a conditioned observer.
  Inspect shadows, foliage, highlights and UI with bloom on and off. Move the camera over a sloped
  indicator and judge its readability and the priority of effects in the crowded preview. [owner]

## Tests

- `cargo xtask check`: versioned data, validation, marker delivery and fallbacks, budget and quality
  selection, particle record layout, shader validation, resize and reset state, stress setup and report.
- `cargo xtask accept`: run the complete GPU suite. Add projected-pixel probes for particle motion and
  depth, HDR transfer and bloom, display overlays and terrain decals. Keep the earlier GPU mesh, foliage,
  shadow, skinning and combat assertions. Document numeric reference changes justified by the approved
  tone or color change.
- `cargo xtask stress`: original comparisons plus the 200-character and 50-effect views with the agreed
  toggles and per-pass metrics.

## New concepts

- **HDR scene range and tone mapping**: keep linear light values above display white, then map them to
  the window's color range. Exposure selects the scene level that appears as a familiar midtone.
- **Resolve and post-processing**: combine MSAA samples, then read the resolved image in full-screen
  passes. Compose screen-space text after the lighting and glow.
- **Bloom**: spread part of a highlight into nearby pixels with small filtered buffers.
- **Emitter, billboard and overdraw**: describe a set of particles compactly, expand each particle
  into a camera-facing quad, and measure how much overlapping transparent geometry repeatedly shades.
- **Budget and effect LOD**: keep visual work bounded and give nearby or more relevant effects their
  detail first. Report what fell back to the cheaper tier.
- **Ground decal**: place a visual marking in world space so it stays fixed on the ground as the camera
  and terrain LOD change.

## Notes for the plan

- Milestone 18 can map a skill ID to a validated effect key and trigger a timeline from a compact event.
  A skill hitting many targets needs a single shared area cue plus whatever individual results the
  gameplay contract specifies.
- Milestone 19 can connect the existing authored marker and effect timeline to sound.
- If the approved art calls for whole-image references, document their synthetic scene and comparison policy.
- Revisit wider particle simulation, clustered local lighting, arbitrary decal receivers or atmosphere
  only when the approved visuals or the measured cost give them a concrete reason.
