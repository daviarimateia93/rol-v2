# Milestone 18: Skills and items

Status: Approved (2026-12-30)

## Goal

Join an encounter, cast one original skill, see its wind-up, effect and cooldown, then pick up an
equipment item and equip or remove it. The item keeps its identity through those moves. A second
client sees the skill and the equipped appearance while the owner sees inventory and cooldown state.

## Scope

This starts from milestones 15–17 on main. Protocol 5 carries walks, combat results and coin drops.
`rol-server` owns the 50 ms tick and the melee approach. `rol-data` validates versioned combat tables
whose hash the peers compare at login. The client has a localized health and target HUD, an authored
hand socket and one rigid waystaff, which today's character path loads as a shared presentation
choice. Milestone 17 supplies the effect catalog, budgeted bursts and a terrain indicator. Its
owner checks remain tracked by its own spec.

1. **One playable skill.** Add the provisional ground burst in D1. A player can choose a fixed
   ground point within 8 m horizontally. After 12 ticks (600 ms), the burst deals 12 damage to up to
   eight living, vulnerable monsters whose centers are within the inclusive 2.5 m horizontal
   radius, ordered by distance then ID. It requires neither equipment nor a resource payment.
   `Player` owns one pending cast and its cooldown. A valid start stops movement and clears the
   old approach. Validate ground and reach at start and resolution. Apply due commands, movement
   and existing melee in that order. Resolve remaining due casts in caster ID order. Use named denials and domain events for
   the interruptions and restrictions in D2. Valid resolution, including an empty cast, starts a
   50-tick (2.5 s) cooldown that survives respawn. `Space` coordinates the hits using the existing
   damage, death, contribution and respawn lifecycle.
2. **Authoritative messages and visuals.** Bump the `rol-protocol` version and keep TCP. The
   infrastructure keeps walk coalescing and acknowledges walks as before. A bounded, ordered queue
   of explicit actions preserves their relative order with the surviving walk, with stable order
   across connections. An action request ID correlates its private result, including a refusal at
   admission. An execution ID joins ticked public start, cancel and completion messages sent to the
   caster and observers of the caster. Include active cast timing when the caster first enters view.
   Keep individual damage results on their existing combat audience. `app::online` consumes messages
   on the caster's server clock or the remote actor's presentation clock. `scene` uses the execution
   ID to show the current phase or a still-relevant completion once, with skill damage separate from
   basic-attack contact. Keep one terrain decal with the D11 priority and put remote cues in the
   existing world-space effects budget. `render` receives plain frame data.
3. **Authored definitions and bindings.** Add stable skill and item definition IDs to versioned
   RON tables. `rol-data` validates gameplay fields and references and includes them in the gameplay
   tables hash. The infrastructure translates the shared data to domain values at startup. Client
   catalogs map skill phases to effect keys and equipment references to icon, ground mesh and held
   appearance. The cast and the waystaff and empty-hand attack styles have independent bindings to
   the shipped `Attack` clip and `impact` marker. Use the attack role as the basic-attack fallback.
   A rig without the cast binding keeps its normal pose while the world cue follows server timing.
4. **Loot and equipment.** The retaliating monster (kind 1) has its own table with the existing
   coin roll and one guaranteed waystaff. Give the drops distinguishable visuals and positions on
   valid ground. `Space` orchestrates the existing contributor reservation, 60 s expiry and 2 m
   pickup reach and reports the actual transfer result after any approach. A full bag leaves the
   reserved item on the ground. `Player` protects eight non-stacking bag slots and a separate main
   hand. Equip and unequip use an instance ID. A replacement swaps into the vacated slot, and an
   unequip requires free space. The waystaff has no stat bonus. Space-lifetime monotonic instance IDs
   survive transfers between the ground, bag and hand. The owner receives a bounded, revisioned
   inventory and equipment snapshot on join and every successful change. Observers receive only
   the equipped visual ID as item data, including when the actor enters view. Log creation,
   transfers, expiry and departure disposals through the server adapter.
5. **Interface.** In the bilingual glyph HUD, `1` enters aim mode, a ground click confirms and
   `Esc` cancels. `B` opens the bag and hand panel with clickable equip and unequip actions. Show pending,
   casting, cooldown and localized denials. `ui` owns the views and view models, `app` routes input
   and handles server results, and `scene` owns the world preview, attachment and playback. A gesture
   that begins in the panel stays captured through release.
6. **Verification and measurement.** Test skill and item lifecycles deterministically and with a
   real-socket encounter. Use the scripted link for GPU acceptance and paired stress runs through
   the production presentation paths. At both crowd zooms, replay 200 animated actors and 50
   simultaneous in-view casts before budgeting. Keep milestone 17's memory, visibility and per-pass
   timing measures on the M1 Pro. Separately run the D9 socket trace with 100 players and 100 monsters
   in view for 20 s, directly and at 150 ms round trip, 20 ms jitter and 2% loss.

## Out of scope

- Player classes and skill learning, levels and rank trees, resource meters, status effects, PvP,
  full combat formulas and monster skill AI.
- A cast approach, terrain line-of-sight rules, predicted cast results and latency compensation for
  skill or ranged hits. Checking slope along the full walking step stays with future movement speed
  buffs.
- General equipment slots and armor, refining, gems, item stacks, durability wear, trading, shops,
  persistence, account login, cross-space inventory and economy services. Use a single equipment
  slot and space-lifetime item identity for the first playable slice. A future compatible item uses the
  same authored and runtime contracts after the corresponding rules are decided.
- Audio dispatch (milestone 19), editor integration (milestone 20), full inventory or skill-book
  tooling, a new UI toolkit or scalable font stack, and remote nameplates.
- A new art pipeline, general renderer work, a new clip format and multiple simultaneous terrain
  decals.

## Decisions

- **D1. Skill profile and target geometry** (answered 2026-12-30). Choose one original fixture among (a) a
  ground-targeted area burst that cues the epicenter, (b) a point-blank burst centered on the caster
  or (c) a single-monster strike. Set the range, cast time, cooldown, damage, eligible actors, area
  boundary and target cap if applicable. Decide whether the fixture needs a weapon or resource
  cost. DESIGN commits to casting and cooldown, while area combat, costs and damage formulas are open.
  The existing terrain indicator and spatial index make an area fixture possible.
  - **Recommendation**: Choose (a), monster-only, with a fixed ground point. Try 8 m horizontal
    caster range, 2.5 m inclusive horizontal radius to monster centers, a 600 ms wind-up (12 ticks),
    a 2.5 s cooldown (50 ticks), 12 damage and up to eight eligible monsters ordered by distance then
    ID. Add no resource meter or equipment requirement for this fixture. Keep the values authored,
    provisional and reviewed by the owner. The approved skill should exercise a shared ground cue
    and separate hit results.
  - **Expert view**: Keep a single ground-area fixture. The existing spatial index supplies candidates.
    Filter living, vulnerable monsters before applying the target cap, then order by distance and
    ID and resolve exactly once from their current positions. The proposed numbers remain the
    owner's provisional choice.
  - **Synthesis**: Keep the drafter's ground burst and provisional values (8 m horizontal reach,
    2.5 m inclusive horizontal radius to monster centers, 12 ticks to cast, 50 ticks of cooldown,
    12 damage, up to eight monsters, no resource cost or weapon requirement). Apply the expert's
    eligibility filter before the cap and sort by distance then ID. One fixed epicenter exercises
    the existing terrain cue, the spatial index and multiple hits from a single cast.
  - **Owner's choice**: Accepted the synthesis. Use the proposed ground burst and values. One
    fixed epicenter exercises the ground cue, spatial selection and multiple results on a single
    cast. Filter living, vulnerable monsters before the distance and ID sort and target cap.
- **D2. Cast lifecycle and conflict rules** (answered 2026-12-30). Decide when range and visibility are checked,
  whether an out-of-range attempt starts an approach, which actions interrupt a wind-up, and whether
  a cooldown starts at authorization or resolution. Choose what happens on an empty ground cast,
  a late target disappearance, leaving the space, a command arriving on the completion tick, and
  lethal damage on that same tick. Decide how the new lifecycle orders with movement and combat and
  whether an existing cooldown survives respawn. Dead players cannot act under DESIGN. The player
  currently has a server-managed attack or pickup approach and a separate melee strike interval.
  - **Recommendation**: Start only from a valid ground point in range and with terrain line of sight,
    without a new approach or rewind. Check ground, reach and visibility at start and resolution
    using current authoritative positions and heights. A valid start stops the walk and clears the
    old approach. Cancel on a legal new walk, explicit cancel, death, teleport or leaving. Refuse equip,
    pickup and new attack/cast intents during the wind-up. Apply due commands in stable order
    before resolving the cast at that tick. Start cooldown once at valid resolution, even if
    the area is empty, and leave it unchanged on cancellation or denial. Preserve the cooldown's
    end tick across respawn. Leave melee cadence separate and make the exact terrain visibility
    probe part of the approved rule.
  - **Expert view**: Define the order of commands, movement and combat within the same tick, including
    whether lethal damage cancels a due cast or actor ordering resolves it first. Leaving also
    cancels. Keep the proposed interruption rules and cooldown at resolution. Prefer a first skill
    with range and ground checks only unless terrain visibility is central to the owner. The
    ground raycast reads terrain only, so a visibility rule needs explicit probe endpoints and a
    choice of checking the epicenter, each victim or both.
  - **Synthesis**: Follow the expert on ground and reach at start and resolution, with terrain
    visibility deferred. Keep the drafter's interruption rules and no cast approach. Apply due
    commands, advance movement, resolve existing melee, then resolve due casts by caster ID.
    A legal walk, explicit cancellation, teleport, departure or lethal melee on that tick takes
    precedence over resolution. Refuse pickup, equipment changes and fresh attack or cast intents
    during the wind-up. Resolve against current eligible monsters even if the area is empty, and
    start cooldown only at valid resolution. Keep the cooldown end tick through respawn.
  - **Owner's choice**: Accepted the synthesis. Use ground and reach checks with no approach or
    terrain visibility probe. A valid start stops the walk and clears the prior approach. Apply
    due commands, movement, melee and due casts in that order. Cancel on a legal walk, explicit
    cancellation, death, teleport or departure. Refuse equip, unequip, pickup, attack and new cast
    intents while casting. A valid completion starts cooldown even on an empty area. Refusals and
    cancellations leave the cooldown unchanged, and the end tick survives respawn. The fixed tick
    order makes same-tick interruption predictable.
- **D3. Cast message correlation, audience and latency** (answered 2026-12-30). Choose (a) a private command result
  with ticked public start, cancel and completion cues or (b) a private result and one
  completion-only public cue. Decide whether the audience is the caster's current view, the
  affected area, or both, and how an observer arriving mid-cast learns the remaining phase.
  The current acknowledgement is cumulative for walks. `tick_loop::hold` stores one waiting
  intent per connection per tick and can replace an earlier intent silently. Choose a bounded,
  ordered action sequence or explicit refusal when another action already occupies the tick.
  A request ID alone cannot prevent replacement.
  - **Recommendation**: Choose (a) with a connection-scoped request ID and a server execution ID.
    Retain the existing tagged tick window. Give explicit actions a bounded sequence distinct
    from cumulative walk acknowledgements, with deterministic ordering and an explicit private
    result even for admission failure. Publish
    a single cue per execution phase to the caster and observers of the caster or epicenter.
    Continue to route each damage/health result to the corresponding combat audience. Send only
    active phase and timing to a late entrant in scope. Use mirror time for others and an
    authoritative cast clock for the caster. A late start can skip the elapsed wind-up, a late
    completion can show the effect once, and a cancelled or expired execution ends its cue.
    A transient local aim preview can appear immediately. The client waits for the server before
    showing damage or starting its cooldown.
  - **Expert view**: Keep the three phases on TCP. Separate cast results from walk acknowledgements
    and use a bounded, ordered queue for action intents so none is silently replaced. Preserve
    walk prediction. Start with the caster's existing interest audience and a snapshot of the
    active phase on appearance. Expand to the epicenter only if edge cases justify the extra
    subscription, cancellation and deduplication work. Expire cues by server time and keep late
    results inside their display window unique.
  - **Synthesis**: Keep the drafter's three public phases and the expert's caster audience. Preserve
    coalesced walks and use a bounded, ordered queue for explicit actions with one private result
    per request, including admission refusals that keep the connection open. Apply the surviving
    walk and explicit actions in their relative order within each connection, with a stable order
    across connections. Send active cast timing when the caster enters view. A separate execution ID
    joins those messages with live phases, so a late observer can resume a wind-up or see a still
    relevant completion once. Use the existing audience for each damage result. Immediate local
    aiming is visual feedback. Accepted cast and cooldown timing come from the server.
  - **Owner's choice**: Accepted the synthesis. Keep the tagged tick window, bounded ordered
    explicit actions and cumulative walk acknowledgements. Correlate the private result by request
    ID and public phases by execution ID. Reuse the caster's existing audience and send an active
    phase on entry. Skip elapsed wind-up and play a late completion at most once while its cue is
    still relevant. Use the existing combat audience for damage. This exercises late delivery
    through the current interest model and avoids losing an explicit action to walk coalescing.
- **D4. Source and reservation for the first item** (answered 2026-12-30). Choose which existing test encounter
  drops the item, whether the drop is guaranteed or rolled, and whether the milestone 15 reservation,
  60 s lifetime and 2 m pickup rule carry over. Preserve the existing coin drop as a separate
  result. A developer-seeded drop can supplement the encounter in tests. DESIGN requires a declared
  source and atomic, audited transfers. Both existing monster kinds reference the same coin table,
  and the client selects the nearest drop along the cursor ray.
  - **Recommendation**: Add one guaranteed waystaff result to an explicitly chosen existing test
    monster's provisional table. Keep its current coin drop as a separate result and reuse the
    reservation, pickup range and expiry for the item. If inventory is full, refuse the pickup
    with a reason and leave the same reserved item on the ground until its normal expiry. Give
    the chosen kind its own table reference, and use distinguishable visuals and a stable offset
    if its item and coins appear together.
  - **Expert view**: Keep the declared, reserved source. Give the emitting kind a separate table
    reference and distinguish coins and the staff both visually and spatially. Test denial at the
    actual transfer after approach. An acknowledgement of approach alone does not establish that
    the item was collected.
  - **Synthesis**: Follow both views and propose the existing retaliating monster (kind 1) as the
    guaranteed source. Its lack of proactive pursuit makes the first cast and pickup easier to
    observe. Use a separate table with the current coin roll and one staff. Place the two results
    at distinguishable positions on valid ground. Reuse contributor reservation, 60 s expiry and
    2 m pickup range. If the bag is full at transfer time, report the denial and leave the same
    reserved instance on the ground.
  - **Owner's choice**: Accepted the synthesis. Give kind 1 its own table with one guaranteed
    waystaff and the current coin roll. Reuse the highest-contributor reservation, 60 s expiry and
    2 m pickup range, and report a full bag at the actual transfer. The retaliating encounter lets
    the player choose when to engage, and separate visuals and positions make each drop clickable.
- **D5. Capacity and equip semantics** (answered 2026-12-30). Choose a small fixed bag, a larger slot inventory
  or weight-based storage for this fixture. Decide the first slot, whether equipped items occupy
  bag space, and replacement and unequip behavior when the bag is full. A definition can describe
  many instances but cannot stand in for an instance in an equip request. The existing rule
  against acting while dead also applies to pickup, equip and unequip.
  - **Recommendation**: Use an eight-slot non-stacking bag and a separate main-hand slot. Equip
    and unequip by instance ID and check ownership and slot compatibility. Replace the existing
    hand item atomically into the bag slot vacated by the new one, even with a full bag. A plain
    unequip needs a free slot. Give the fixture no stat bonuses so the milestone isolates the
    lifecycle and visible socket. Leave invalid and stale requests without state changes.
  - **Expert view**: Keep a small bag and independent hand slot. Have one player operation swap into
    the vacated slot and cover stale requests and simultaneous attempts. Keeping those operations
    keyed by instance leaves room for future item stats and stacks.
  - **Synthesis**: Keep the drafter's eight non-stacking bag slots, separate main hand and staff
    without a stat bonus. Follow the expert's single player operation for an atomic exchange: the
    previous staff goes directly into the new staff's vacated slot, even in a full bag. Unequip by
    instance requires free space. Test competing and stale requests to prove each instance stays in
    exactly one place and refusals leave both locations intact.
  - **Owner's choice**: Accepted the synthesis. Use eight non-stacking slots, a separate main
    hand and a staff without a stat bonus. Validate ownership and slot compatibility by instance.
    Equip atomically into the hand and put the previous instance in the vacated slot. Require a
    free slot for unequip. This makes the identity and appearance changes observable with a small
    inventory and keeps invalid or stale operations free of partial changes.
- **D6. Instance identity and replication** (answered 2026-12-30). Choose process-lifetime monotonic IDs or
  IDs intended to survive reconnects and transfers, and decide private inventory snapshot versus
  changes per operation. Current sessions have no account or durable character identity. Public
  appearances already describe visible actors, while coins are private. Decide which ownership
  and removal events enter the audit and when ephemeral possessions are discarded.
  - **Recommendation**: Allocate opaque monotonic item instance IDs within the running space,
    never reuse them during its lifetime, and keep the ID when transferring the item between
    ground, bag and hand. Session state is ephemeral until the persistence milestone. Use bounded
    owner-only initial inventory and equipment state plus an authoritative update on each successful
    operation, preferably a compact full replacement for this small bag if it fits the codec
    limits. Send only appearance IDs and the affected actor and tick to observers, including
    initial visibility. Record successful source and transfer events with the instance ID and
    endpoints for a future durable economy ledger.
  - **Expert view**: Keep space-lifetime IDs, a small private state snapshot with a revision or
    tick, and a public appearance in actor presence. Verify the largest welcome and queue use,
    discard ephemeral possessions on exit, and record creation and ownership moves. The owner
    can choose whether to record expiry and departure as well. Durable allocation belongs with
    transfer and persistence.
  - **Synthesis**: Follow both views on space-lifetime monotonic IDs. Use a bounded full owner
    snapshot with a per-player revision on join and after each successful change, and check the
    largest encoded snapshot against the message and queue limits. Observer updates and appearance
    on entry carry only the public visual ID. Discard session possessions on departure. Record
    creation, ground and equipment moves, expiry and departure disposals with the instance ID and
    endpoints, so each instance can be traced from creation through removal in the adapter logs.
  - **Owner's choice**: Accepted the synthesis. Allocate monotonic IDs for the lifetime of the
    `Space`. Send a full, bounded owner snapshot with a per-player revision and publish the equipped
    visual ID when appearance changes or becomes visible. Discard possessions on departure. Log
    creation, transfer, expiry and departure disposals with instance IDs and endpoints so a staff
    can be traced through its entire lifetime.
- **D7. Gameplay tables and visual references** (answered 2026-12-30). Decide (a) keep visual references as
  opaque IDs in shared gameplay data with a separate client catalog, or (b) compile the registries
  into a new runtime asset contract now. The gameplay tables hash currently covers the entire
  contents of loaded tables, and milestone 17's catalog currently selects specific melee and
  preview definitions at startup. The character clip contract is a separate choice in D10.
  - **Recommendation**: Use existing versioned RON for item and skill rows, stable numeric IDs,
    localization keys and opaque slot, icon and appearance IDs. Keep effect key and asset path
    resolution in the client. Wire a generic skill/phase-to-effect mapping and a small
    client appearance mapping for the existing waystaff and hand socket. Reuse one appearance
    registry for the ground mesh, hand mesh and icon. The server tick decides the result, and
    the selected client marker aligns its display.
  - **Expert view**: Keep RON rules and a separate client catalog joined by stable opaque IDs.
    Since the current hash covers complete files, editing even an icon ID stored in a shared
    table changes compatibility. Keep its association with a path, style or effect key in the
    client catalog. The minimum optional clip contract is covered by D10.
  - **Synthesis**: Keep the existing versioned RON and stable numeric definitions, as both views
    recommend. Shared rows carry the gameplay fields and opaque references. The client catalogs
    resolve skill phases, icons and appearances to visual assets, with one registry for the staff
    on the ground, in hand and in the UI. Validate both sides at startup. This keeps a retuned
    effect or changed asset path outside the gameplay hash and uses the existing cooker formats.
  - **Owner's choice**: Accepted the synthesis. Keep versioned RON rows and stable opaque IDs in
    the shared data and resolve visual assets in client catalogs. Validate the catalogs and tables
    at startup. An effect or asset path can change without changing the gameplay hash.
- **D8. Skill input, inventory UI and typography** (answered 2026-12-30). Decide what the first hotbar and bag
  need to display and whether to use the existing localized glyph HUD or adopt a toolkit/font
  stack now. The official crates.io index mirror lists `egui-wgpu` 0.38.1 with egui/epaint 0.38.1,
  wgpu ^30.0, optional winit ^0.30.13 and Rust 1.95. The project uses wgpu 31.0.1, winit 0.30.13 and
  Rust 1.100.1. The wgpu major remains the mismatch. The inventory can be demonstrated using
  the existing UI path. A scalable font would add font loading, coverage, licensing and atlas work.
  A toolkit or font stack would require a compatible version chain and owner approval before
  adding dependencies.
  - **Recommendation**: Keep the current HUD and bilingual glyph path. Start with one provisional
    shortcut and obvious aim confirmation/cancellation, a cast and cooldown indicator, and a
    small bag/hand panel with clickable equip and unequip and localized denial feedback. Reuse
    the current click routing so an interaction in the panel does not send a walk. Revisit a
    toolkit, scalable fonts and nameplates when the interface needs their capabilities.
  - **Expert view**: The bilingual HUD can cover this slice. Test hit routing and mouse capture so
    a drag that starts in the panel also stays out of the world controls. Revisit toolkits and
    fonts with the editor or a larger inventory.
  - **Synthesis**: Follow both views and reuse the bilingual glyph HUD. Propose `1` to aim, a ground
    click to confirm, `Esc` to cancel, and `B` for the small bag and hand panel. Show pending,
    casting, cooldown and localized denials. Capture panel gestures through release and test that
    clicks and drags cannot reach world targeting, walking or the camera. The existing renderer and
    fonts cover this encounter without a new dependency.
  - **Owner's choice**: Accepted the synthesis. Use the bilingual glyph HUD, `1` and ground click
    for aiming and confirmation, `Esc` for cancellation and `B` for the bag and hand panel. Show
    pending, casting, cooldown and localized denials. Keep inventory gestures captured until
    release. The existing UI path covers this interaction and allows it to be tested without adding
    a dependency.
- **D9. Crowd replay and traffic budget** (answered 2026-12-30). Decide whether to reuse the fixed 200-character
  fixture with 50 script-driven casts, or demand 50 negotiating network inputs inside the renderer
  benchmark. Pick the standalone network sampling scenario and findings to track. Milestone 17
  already records GPU samples at both zooms, and the plan's roughly 10 KB/s target counts protocol
  payload per client in a crowded area.
  - **Recommendation**: Exercise production client consumption using a fixed scripted link with
    50 unique cast executions visible before budgeting across the same 200 actors at both zooms.
    Keep the prior control runs available. Separately measure the real-socket scenario with a fixed
    trace, audience, duration, tick schedule and declared load. Report bytes per client by skill
    phases, damage and inventory/appearance so the estimate can be compared with the plan's
    budget. Include one conditioned case at the project's existing 150 ms RTT, 20 ms jitter and
    2% loss to report late cues and check that gameplay outcomes match the same inputs.
  - **Expert view**: Keep the GPU replay separate from real sockets and measure the two zooms on
    the M1 Pro. Pass timestamps depend on adapter capabilities, and the client requests them
    only when reported. Count effects before and after budgeting, valid samples, bytes with
    prefixes, peak tick traffic and any predicted, late or expired visual cues. The TCP
    conditioner's loss delays the stream, and comparison at matching application ticks checks
    gameplay outcomes.
  - **Synthesis**: Follow both views and reuse the 200-actor scripted replay with 50 in-view casts
    before budgeting at both zooms. Keep matched control runs and label valid GPU samples on the
    M1 Pro. For the separate socket measurement, extend the milestone 15 crowd scenario with 100
    players and 100 monsters in view over 20 s. Use a fixed schedule of cast and item actions, and
    report length-prefixed bytes by kind per client, peak bytes per tick, and late or expired cues
    at 150 ms RTT, 20 ms jitter and 2% loss. Compare gameplay with matching applied command ticks,
    and measure cue lateness from the original trace. This keeps GPU comparisons repeatable and
    checks the roughly 10 KB/s target using real messages.
  - **Owner's choice**: Accepted the synthesis. Use the scripted 200-actor replay with 50 visible
    casts before budgeting at both zooms, with matched controls on M1 Pro. Separately measure a
    20 s real-socket trace with 100 players and 100 monsters, repeating it under conditioning.
    Compare results at matching applied ticks and measure cue lateness from the original trace.
    The two runs isolate rendering cost and measure traffic from real messages.

- **D10. Cast and basic attack clips and fallback** (answered 2026-12-30). Choose a newly authored named cast clip,
  or map the first skill to an existing compatible clip and marker. Choose the fallback for a rig
  without the binding and the minimum basic attack clip and impact marker mappings for the waystaff
  and an empty hand. The cooker already imports named clips and their markers alongside the four
  required roles. The existing `ROLCHAR` v1 preserves those names.
  - **Recommendation**: Allow one authored cast binding in the client catalog with a named
    resolution marker and a validated fallback to a compatible existing clip. Bind the basic attack
    to a named clip and impact marker by weapon style, with entries for the waystaff and empty hand.
    Reuse compatible assets where possible and preserve the current attack role as the rig fallback.
  - **Expert view**: Map the first skill and weapon style to one named clip in the client catalog
    and validate its marker. The cooker already supports this without changing the four role slots.
    Reusing a shipped clip and marker with an explicit visual fallback is the smallest art option.
    Defer a general weapon-style compiler.
  - **Synthesis**: Follow the expert's reuse path. For the first cast and both basic attack styles,
    start with bindings to the shipped `Attack` clip and `impact` marker. Keep the cast and the two
    weapon-style entries independent so an authored clip can replace any one later. Use the rig's
    attack role as the basic attack fallback. If the cast binding is unavailable for a rig, keep
    its normal pose and show the world cue on the server's timeline. This demonstrates the binding
    and marker contract with the existing character format and assets.
  - **Owner's choice**: Accepted the synthesis. Bind the cast and both basic attack styles
    independently to `Attack` and `impact`. Fall back to the rig's attack role for basic attack.
    Use the normal pose and timed world cue when a cast binding is unavailable. The independent
    bindings let authored clips replace the reused clip later without changing `ROLCHAR`.
- **D11. Who gets the terrain warning** (answered 2026-12-30). Raised in the expert review. Choose whether
  the current single terrain marking is reserved for the local player's aim or accepted cast, with
  remote cues in world space, or whether distinct, simultaneous terrain decals are needed for
  remote casts. The renderer's terrain frame holds one optional decal. A multi-decal option changes
  per-pixel work and requires a bounded selection and performance test.
  - **Recommendation**: Reserve the existing marking for the local aim or accepted cast. Give
    it explicit priority over the developer cue, preserve the selection ring, and use the budgeted
    world-space effects for concurrent remote casts.
  - **Expert view**: Keep the single decal for local aim or warning with explicit priority.
    The existing emitter path can show the 50 concurrent cast effects in world space. If
    simultaneous remote terrain warnings are essential, budget their count and shader cost
    explicitly before adding support.
  - **Synthesis**: Follow both views. Give the single terrain decal to the local accepted cast
    first, then local aim, then the developer preview, while keeping the target selection ring.
    Draw remote wind-up and completion cues through the existing world-space effect budget. This
    exposes concurrency in the crowd test with the current terrain render path.
  - **Owner's choice**: Accepted the synthesis. Give the single terrain decal to the local accepted
    cast, then local aim, then the developer preview, and keep the selection ring. Present remote
    cues through the current world-space effects budget so the crowd replay exercises concurrent
    casts with the existing terrain path.

## Acceptance criteria

- The approved skill, item and loot definitions load and are covered by the gameplay tables hash.
  Invalid definitions, keys, slots, payload bounds and missing visual references are reported at
  startup with their source. A visual-only catalog edit stays outside the gameplay hash.
  [check: versioned gameplay tables and visual registry tests]
- A valid cast resolves 12 ticks after start. It uses current monster positions, includes centers
  on the 2.5 m boundary and applies one result per eligible monster, up to eight in distance and ID
  order. Dead or immune monsters never consume the cap. A valid empty cast starts the 50-tick
  cooldown. A replay of the same commands produces the same ordered results.
  [check: rol-server casting_resolves_once_on_its_due_tick]
- Ground and reach are checked at start and resolution. A legal walk or lethal melee at the due
  tick cancels the cast before it can hit. Explicit cancellation, earlier death, teleport and
  departure also cancel, and disallowed intents during wind-up return named denials. Cancellation
  leaves the cooldown unchanged, and an existing cooldown end tick survives respawn.
  [check: rol-server cast interruption and cooldown lifecycle tests]
- The retaliating encounter drops a guaranteed waystaff with its own ID and a separate coin roll.
  The item retains that ID through pickup, equip, replacement and unequip. With a full bag,
  replacement succeeds into the vacated slot, while pickup and unequip are refused. Test the actual
  transfer after approach, reservation, expiry, simultaneous requests, stale ID, wrong ownership
  and death. Each live instance is in one place after any success or denial, and the adapter records
  creation, transfers and removals under the same ID.
  [check: rol-server item_transfers_preserve_unique_ownership]
- Two clients over real sockets see the cast phases and public equipped appearance, including
  entry during a wind-up or with an equipped actor. Exercise cancellation and late delivery.
  Only the owner receives the revisioned bag and hand snapshot and private request results. Check
  the largest full snapshot against the message and outgoing queue limits, and round-trip the wire
  types for phases, action results, inventory and appearance.
  [check: rol-infrastructure skill_and_equipment_follow_authoritative_state]
- Explicit actions due on the same tick preserve their order with the surviving coalesced walk and
  have stable order across connections. Test a full action queue, admission outside the allowed
  tick window, and a denial at execution. Each request that leaves the connection open receives its
  correlated result. Walk acknowledgement keeps its existing behavior.
  [check: tick loop admission and action ordering tests]
- Scripted client tests advance the presentation clock to verify one shared cue per execution,
  individual damage feedback at the authoritative result time, and only the appropriate contact cue.
  Cover late, expired and cancelled phases, entry into scope at resolution, and cooldown display state.
  [check: client cast timeline and deduplication tests]
- The cast, waystaff attack and empty-hand attack select their configured clip and marker independently
  on a compatible rig. The attack role and the timed world cue cover the corresponding missing
  bindings. Changing a binding leaves the server resolution ticks for the same input trace intact.
  [check: client binding and authoritative tick tests]
- `1`, a ground click, `Esc` and `B` exercise aim, confirmation, cancellation and the bag panel.
  Show pending, casting, cooldown and localized denials from the UI state. A gesture that begins
  in the panel stays captured through release outside it and produces no walk, target or camera
  action. [check: client skill and inventory input routing and localized state tests]
- The scripted cast capture shows the local ground cue, damage feedback and HUD cast and cooldown
  at the expected frames. Test that the local accepted cast takes decal priority over aim and
  developer preview, that the selection ring remains, and that remote cues use the world-space
  effects path. [accept: acceptance_skill_cues_follow_authoritative_timing]
- A scripted owner capture shows the inventory update, and a scripted observer capture shows the
  held mesh attached to the authored hand socket when equipped and absent after unequip.
  The real-socket test separately verifies item identity and which client receives each update. [accept: acceptance_equipment_updates_inventory_and_socket]
- The scripted crowd has 50 in-view cast effects before budgeting with 200 posed actors at both
  zooms. The report includes requested and drawn effects, valid GPU pass samples, clip work and
  memory. The 20 s socket trace reports length-prefixed bytes by message kind per client, peak tick
  traffic and late or expired cues under 150 ms round trip, 20 ms jitter and 2% loss. Direct and
  conditioned traces produce the same gameplay results at matching applied command ticks.
  [check: combined cast stress fixture and report tests]
- Compare the release crowd and network runs with the earlier baselines. Compare frame CPU and
  valid GPU timings at both zooms with the 16.6 ms frame target on the M1 Pro. Record which timings
  the adapter can provide. Compare the approved network scenario with the approximately 10 KB/s per-client
  target, including length prefixes. Record any differences against the baselines and targets.
  [owner]
- Review a cast from both windows, the display of late cues, the item's placement and the clarity of
  the inventory and cooldown UI. [owner]

## Tests

- `cargo xtask check`: schema contracts and visual lookup validation, protocol round-trips, bounds
  and decoder fuzzing, exact tick and event assertions for cast ordering, empty completion and
  cancellation, and ownership and audit assertions for the item lifecycle. Cover matching repeated
  traces, simultaneous targets and pickups, cast timeline and clip selection, and UI input routing
  and localized states. Use the manual clock for real-socket acceptance, denials, late phases,
  inventory privacy and appearance on entry.
- `cargo xtask accept`: compare pixel probes for cast and cooldown presentation, damage and the
  item socket across the approved transitions. Supply explicit equipment appearance in the online
  fixture for `acceptance_skinned_combat_presents_authoritative_impact`. If shared fixture
  construction changes, also supply it in `acceptance_skinned_pose_and_socket_follow_animation`
  and `acceptance_animated_bounds_cover_pose_and_socket`. Preserve their socket and impact assertions.
- `cargo xtask stress`: retain the matched control views and add the repeatable cast sequence at
  both zooms in release. Record effects requested and drawn, memory, clip work and valid samples
  per pass. Run the independent real-socket trace over 400 ticks and report cast and item traffic
  and cue lateness for both connection conditions.

## New concepts

- **Cast lifecycle and cooldown clock**. A request, authorized wind-up, cancellation or resolution,
  and readiness are distinct. Server ticks determine when each transition can happen.
- **Execution identity and presentation cue**. One authoritative cast can notify multiple observers
  and yield multiple hits. Its identity joins the start, completion and cancellation without
  duplicating the shared visual.
- **Definition, instance and ground-drop identity**. A definition says what a kind of item is.
  An instance identifies one owned object. The ground drop identifies its presence in the world.
- **Atomic inventory move**. The item's owner and location change together. A failed replacement
  preserves both previous locations and IDs.
- **Private state and public appearance**. The owner receives inventory and action results, and
  nearby observers receive the presentation data needed to draw the actor.
- **Weapon role and authored marker**. Client data selects a compatible clip and its cue time.
  The server decides the skill result independently of the animation.

## Notes for the plan

- Milestone 19 can consume the cast phases and authored markers for sound with the same execution identity.
- Persistence and cross-space transfer in milestones 21 and 22 will need an explicit durable identity policy
  and persistent audit records.
- Revisit target filters, weapon restrictions, stats, resources, learning trees and wider equipment rules
  when their design is approved. The provisional fixture does not define the full game economy.
