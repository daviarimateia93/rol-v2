# Milestone 17: Effects

Status: Draft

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

1. **Effect authoring and impact.** Add an original melee impact and a ground indicator preview. Use
   versioned, validated definitions with logical effect keys and bounded emitters, with the exact data
   boundary decided below. Describe where a new compatible effect is authored and how it is previewed.
   `scene` owns effect playback, world placement and presentation priorities. `app` extracts a typed
   melee contact with attacker, defender and tick when it consumes the due strike. That signal requests
   the effect once on the damage presentation frame. The authored marker synchronizes the animation
   with that contact. Resolve the agreed anchor after placing the actors for the frame. Provide a
   documented local preview command for the impact and indicator through the same presentation path
   and keep the existing network messages.
2. **GPU particles with a budget.** Draw camera-facing particles, with age, position and appearance
   evaluated on the GPU. The client sends bounded plain emitter or spawn records through `RenderFrame`.
   The selection follows the plan's priority of own player, target, party when available, then other
   actors. Give a visible effect bounded quality choices and report selected, downgraded and dropped
   work with deterministic tie breaks. Record the GPU's buffers and draws. Use camera-relative positions,
   the existing depth convention and explicit transparent blending. Select a particle path and practical
   capacity below. An over-budget crowd keeps playing while prioritizing the relevant effects.
3. **Linear HDR and bloom.** Introduce a linear high-dynamic-range scene target in `render`. Resolve
   multisampled scene color before sampling it in post-processing, preserve the color-space boundary
   with the window and captures, and keep screen-space glyphs and UI at their existing display colors.
   Tone mapping fits the scene into the display range. Add adjustable bloom with a launch option for
   verification and measure the scene, bloom and composition at GPU pass boundaries. When particles share
   the scene pass, use paired runs to estimate their incremental cost. Count UI with composition when they
   share a pass. Select a tone curve, exposure policy and bloom chain below. Check the chosen format against
   pinned wgpu 31.0.1 and the project's Metal, Vulkan and DX12 paths. Review the existing visuals, including the sky, shadowed faces, foliage
   and impostors, under the selected settings.
4. **Ground AoE indicator.** Add a world-space preview that follows uneven terrain, including cell or
   LOD boundaries. Use the existing selection ring as the baseline and preserve its interactions.
   Choose the rendering mechanism below. Have the owner compare filled and outlined styles and observe
   how the boundary reads while the camera moves. Its preview dimensions are developer fixture data.
5. **Stress and verification.** Preserve the existing views and add reproducible near and far combined
   workloads at the densest site. Each uses the 200-character scene and a documented crowd fixture with
   fixed cameras, seeds, placement and start times. At a recorded sample frame, 50 simultaneous particle
   effects are active and in view before budgeting. Verify the decal in a separate fixed capture.
   Compare the same crowd frame sequence in HDR with effects off, with particles, and with particles
   and bloom.
   Record actual visibility, requested and drawn effects by kind, the projected sprite area estimate,
   CPU time, draws, dispatches where used, new texture and buffer bytes and valid GPU timing samples
   by pass. Compare HDR composition with the recorded milestone 16 baseline and review the 16.6 ms
   budget on the M1 Pro when available. Record the adapter and results even when it returns few valid
   frame timestamps.

## Out of scope

- Cast commands, gameplay area-of-effect shapes and radii, hit rules, weapon effects from equipment,
  inventory and skill tables (milestone 18). M17 previews use the existing melee result and visual
  fixtures. Compact network effects with skill ID, origin and target belong with the real casting path.
- Audio and sound asset dispatch (milestone 19), gameplay party state, particle collisions, GPU simulation
  of gameplay, and a visual effect editor. The project keeps its current dependencies.
- Real HDR display output or platform-specific color management. HDR here is the scene working range.
- Dynamic time of day, a physically based atmosphere or a general local-lighting overhaul. Review bent
  foliage normals, leaf translucency and shadow strength with the new lighting. Any material or lighting
  expansion that ends up needed is decided explicitly in D8.
- Mesh and animation LOD changes to make the benchmark faster. Comparison uses the same characters and
  reports their real counts.

## Decisions needed before starting

- **D1. Authored effect data and logical keys** [open]. Choose (a) a small versioned client-side RON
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
  - **Owner's choice**: pending.
- **D2. Impact origin and fallback** [open]. Choose whether a hit effect starts (a) near the visible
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
  - **Owner's choice**: pending.
- **D3. First GPU particle path and blending** [open]. Choose (a) procedural vertex expansion that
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
  - **Owner's choice**: pending.
- **D4. Effects budget and overload behavior** [open]. Choose per-view emitter and particle caps, what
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
    when the M1 Pro measurement shows a need or the owner chooses it up front.
  - **Owner's choice**: pending.
- **D5. HDR, tone curve and exposure** [open]. Choose linear scene format and whether to start with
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
  - **Owner's choice**: pending.
- **D6. Bloom scale and threshold** [open]. Choose (a) a threshold and soft knee with a short sequence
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
  - **Owner's choice**: pending.
- **D7. Terrain decal mechanism and visual language** [open]. Choose (a) a bounded world-space terrain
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
  - **Owner's choice**: pending.
- **D8. Lighting review and image baseline** [open]. Choose (a) adjust exposure and retune the existing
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
  - **Owner's choice**: pending.

## Acceptance criteria

- The project loads the two original effects through one versioned format. Invalid keys, references,
  non-finite timings, negative lifetimes and oversized counts name the source and field. Changing
  only an effect definition changes the extracted emitter records through the same preview setup. [check: rol-client effect_definitions_validate_and_select_by_key]
- A scripted resolved impact emits one effect request on the damage presentation frame. Cover timely and
  late arrivals, two contacts in one update, each missing participant and the agreed anchor fallback or
  omission. The old health, death and loot assertions still pass. [check: rol-client a_melee_contact_presents_one_effect_per_hit]
- A fixed request stream below and above the budgets produces a stable selection, enforces caps, and
  preserves own-player and target priority. Counters expose requested, selected, reduced and dropped
  work. [check: rol-client effect_selection_enforces_priority_and_budget]
- A GPU fixture observes known particles at two fixed times. Ground or opaque geometry occludes the
  correct ones. A camera change re-evaluates visibility with the same particle age. Restarting the fixture
  clears the previous particles. [accept: acceptance_gpu_particles_follow_time_and_depth]
- Known samples below and above display white reach the agreed output curve. Bloom spreads light near a
  bright sample, is bounded, and disappears when disabled. The HUD and glyph coverage stay consistent
  across toggles and resize. [accept: acceptance_hdr_bloom_preserves_display_overlays]
- Probes at projected world positions find the chosen appearance on flat and sloped terrain at a
  cell or LOD transition. The probes cover each visible layer of the approved style, including fill
  when it is selected. A nearby character or prop retains its material and the existing selection ring
  still lies under the selected target. [accept: acceptance_aoe_decal_follows_rendered_terrain]
- At the documented fixture frame, both stress cameras place 50 active, pre-budget effects in view
  with 200 characters. The setup test verifies the visibility and deterministic inputs at that frame.
  The report includes budgets, effects submitted or cut, pass costs, buffer and texture bytes and valid
  GPU sample counts even when measurements are unavailable. [check: rol-client the_effect_stress_scene_records_combined_work]
- Pass `cargo xtask check`, including the earlier non-GPU regression tests. [check]
- Run `cargo xtask stress` and attach the report. Compare the available timing and memory series with
  milestone 16, including the M1 Pro at both zooms when available, and review which pass dominates. [owner]
- Review the impact under the chase camera in the local encounter, including with a conditioned observer.
  Inspect shadows, foliage, highlights and UI with bloom on and off. Move the camera over a sloped
  indicator and judge its readability and the priority of effects in the crowded preview. [owner]

## Tests

- `cargo xtask check`: versioned data, validation, marker delivery and fallbacks, budget and quality
  selection, particle record layout, shader validation, resize and reset state, stress setup and report.
- `cargo xtask accept`: projected-pixel probes for particle motion and depth, HDR transfer and bloom,
  display overlays and terrain decals. Keep the earlier GPU mesh, foliage, shadow, skinning and combat
  assertions. Document numeric reference changes justified by the approved tone or color change.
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
