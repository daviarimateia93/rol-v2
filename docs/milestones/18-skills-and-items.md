# Milestone 18: Skills and items

Status: Draft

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

1. **One playable skill.** Add one provisionally available skill with a wind-up and cooldown, using
   the targeting and gameplay profile chosen in D1. Add stable skill and item definition IDs in
   versioned authored tables. `rol-data` validates their gameplay fields and references and includes
   them in the gameplay tables hash. The infrastructure translates definitions to domain values at
   startup. The domain owns skill availability, start, cancellation, resolution and the cooldown
   clock. Keep one pending cast per player and define its interaction with movement, auto-attacks,
   pickup, equipment, death, teleport and leaving in D2. Use named denials and domain events. `Space`
   coordinates across actors and shares the existing damage, death, contribution and respawn
   lifecycle when a skill hits. The player owns their cast state and the domain resolves in a
   deterministic order when several effects are due.
2. **Authoritative presentation.** Extend `rol-protocol` and bump its version. The infrastructure
   maps validated intents and domain outcomes to compact gameplay messages over the current TCP
   connection. `app::online` consumes them on the presentation clock. `scene` maps skill ID and
   phase to logical effect keys, places the ground cue when the selected profile uses one, and
   plays the burst or marker once per execution. Keep a skill's damage presentation distinct from
   the melee contact so it cannot cause a second melee burst. D3 settles command ordering, audience
   and late delivery. D7 and D10 settle the clip and effect data contracts. The terrain frame
   currently accepts one area marking. D11 defines how it is used and what remote observers see.
   `render` receives plain frame data via the existing render path.
3. **One equipment family and a small inventory.** Reuse the waystaff as the first equipment
   definition. Extend the existing reserved ground-drop flow with one item source settled in D4.
   Give each result an instance ID distinct from its item definition and its ground-drop ID.
   Keep that ID across the ground, the player's inventory and the equipped hand. The scope is
   the carry, equip, replace and unequip lifecycle in D5, with atomic success and stable denials.
   `Player` protects inventory and equipment through domain operations. `Space` orchestrates
   transfer from the ground, including reservation, pickup range and expiry. Report the actual
   transfer outcome, including a denial reached after approach. Keep coins and an item individually
   selectable if both drop together, and record successful item creation and transfers through the
   server adapter. D6 defines
   identity and owner versus observer replication. The client maps shared definitions to icon,
   ground mesh and held appearance, including the correct visible item when an actor enters view.
4. **A visible interface.** Provide one skill action with pending, casting and cooldown feedback and
   a small view for carrying, equipping and removing the item. The choice of interaction and
   toolkit stays open in D8. `ui` owns localized views and view models. `app` routes input and
   handles command results, and `scene` owns the world preview, attachment and playback. Mouse
   actions consumed by the interface must stay out of world input. The server remains authoritative
   over the UI state.
5. **Verification and measurement.** Cover skill resolution, cancellation, cooldown and item identity
   with deterministic tests and at least one real-socket encounter. Use the existing scripted link
   for the GPU tests and stress replay so they exercise the client's real presentation paths.
   Add paired checks for the cast cue and equipped/unequipped appearance. At both crowd zooms,
   compare a fixed timeline for 200 animated actors and 50 simultaneous cast effects before
   budgeting. Keep milestone 17's memory, visibility and per-pass timing measures and add the
   cast traffic and presentation measurements from D9.

## Out of scope

- Player classes and skill learning, levels and rank trees, status effects, PvP, full combat formulas
  and monster skill AI. This milestone uses one approved provisional skill profile.
- Client prediction of a cast approach and latency compensation for skill or ranged hits. Revisit
  them with approach or ranged rules that exercise them. Checking slope along the full walking
  step stays with future movement speed buffs.
- General equipment slots and armor, refining, gems, item stacks, durability wear, trading, shops,
  persistence, account login, cross-space inventory and economy services. Use a single equipment
  slot and process-lifetime state for the first playable slice. A future compatible item uses the
  same authored and runtime contracts after the corresponding rules are decided.
- Audio dispatch (milestone 19), editor integration (milestone 20), full inventory or skill-book
  tooling, a new art pipeline and general renderer work. Remote nameplates belong with the wider
  interface unless the owner explicitly chooses them in D8.

## Decisions needed before starting

- **D1. Skill profile and target geometry** [open]. Choose one original fixture among (a) a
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
  - **Owner's choice**: pending.
- **D2. Cast lifecycle and conflict rules** [open]. Decide when range and visibility are checked,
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
  - **Owner's choice**: pending.
- **D3. Cast message correlation, audience and latency** [open]. Choose (a) a private command result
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
  - **Owner's choice**: pending.
- **D4. Source and reservation for the first item** [open]. Choose which existing test encounter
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
  - **Owner's choice**: pending.
- **D5. Capacity and equip semantics** [open]. Choose a small fixed bag, a larger slot inventory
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
  - **Owner's choice**: pending.
- **D6. Instance identity and replication** [open]. Choose process-lifetime monotonic IDs or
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
  - **Owner's choice**: pending.
- **D7. Gameplay tables and visual references** [open]. Decide (a) keep visual references as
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
  - **Owner's choice**: pending.
- **D8. Skill input, inventory UI and typography** [open]. Decide what the first hotbar and bag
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
  - **Owner's choice**: pending.
- **D9. Crowd replay and traffic budget** [open]. Decide whether to reuse the fixed 200-character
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
  - **Owner's choice**: pending.

- **D10. Cast and basic attack clips and fallback** [open]. Choose a newly authored named cast clip,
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
  - **Owner's choice**: pending.
- **D11. Who gets the terrain warning** [open]. Raised in the expert review. Choose whether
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
  - **Owner's choice**: pending.

## Acceptance criteria

- The approved skill, item and loot definitions load and are covered by the gameplay tables hash.
  Invalid definitions, keys, slots, payload bounds and missing visual references are reported at
  startup with their source. A visual-only catalog edit stays outside the gameplay hash.
  [check: versioned gameplay tables and visual registry tests]
- A valid cast resolves on its exact tick, applies each eligible result once in stable order and
  enforces cooldown. Invalid targets or intents, movement, death, respawn, teleport and same-tick
  interruption follow the approved policy. Gameplay replay is deterministic.
  [check: rol-server casting_resolves_once_on_its_due_tick]
- The declared encounter drops an item that retains its identity through pickup, equip, replacement
  and unequip. Reservation, simultaneous pickup, full bag, stale ID, wrong ownership, death and
  expiry preserve the state prescribed by the approved rules. An item is in one place after any
  successful or denied operation and coins keep their previous behavior.
  [check: rol-server item_transfers_preserve_unique_ownership]
- Real sockets reproduce the accepted cast lifecycle and item appearance on two clients, including
  visibility entry with an equipped actor, owner-only state, named denials, and cancellation and late
  delivery. Test the wire representation and message-size bounds for the selected form.
  [check: rol-infrastructure skill_and_equipment_follow_authoritative_state]
- Explicit actions tagged for the same tick are processed in the approved order or receive an explicit
  refusal. Each valid request receives a correlated result, including admission refusals that keep
  the connection open. Walk acknowledgement keeps its existing behavior.
  [check: tick loop admission and action ordering tests]
- Scripted client tests advance the presentation clock to verify one shared cue per execution,
  individual damage feedback at the authoritative result time, and only the appropriate contact cue.
  Cover late, expired and cancelled phases, entry into scope at resolution, and cooldown display state.
  [check: client cast timeline and deduplication tests]
- Changing a cast or basic attack binding selects its configured clip and marker for a compatible rig,
  including the approved fallback, while the same server input trace resolves on the same ticks.
  [check: client binding and authoritative tick tests]
- A mouse gesture that begins in the inventory panel stays captured through release, including
  release outside the panel. The gesture produces no walk, target or camera action.
  [check: client inventory input routing tests]
- The scripted cast capture shows the approved ground cue, damage feedback and HUD cast and cooldown
  presentation at the expected frames. [accept: acceptance_skill_cues_follow_authoritative_timing]
- A scripted owner capture shows the inventory update, and a scripted observer capture shows the
  held mesh attached to the authored hand socket when equipped and absent after unequip.
  The real-socket test separately verifies item identity and which client receives each update. [accept: acceptance_equipment_updates_inventory_and_socket]
- The repeatable crowd fixture proves the configured 50 cast effects are in view before budgeting
  with 200 posed actors at both zooms. Reports include requested and drawn effects, valid GPU pass
  samples, clip work, payload bytes per client and message kind with length prefixes, peak tick
  traffic, and late or expired cues in the conditioned case. [check: combined cast stress fixture and report tests]
- Compare the release crowd and network runs with the earlier baselines. Compare frame CPU and
  valid GPU timings at both zooms with the 16.6 ms frame target on the M1 Pro. Record which timings
  the adapter can provide. Compare the approved network scenario with the approximately 10 KB/s per-client
  target, including length prefixes. Record any differences against the baselines and targets.
  [owner]
- Review a cast from both windows, the display of late cues, the item's placement and the clarity of
  the inventory and cooldown UI. [owner]

## Tests

- `cargo xtask check`: schema contracts, protocol round-trips and decoder fuzzing, exact outcomes
  and timed denials, ownership and audit events, deterministic simultaneous targets and pickups,
  cast timeline and clip selection, UI input routing and localized states, and real-socket
  acceptance/denial and visibility replication on the manual clock.
- `cargo xtask accept`: compare pixel probes for cast and cooldown presentation, damage and the
  item socket across the approved transitions. Supply explicit equipment appearance in the online
  fixture for `acceptance_skinned_combat_presents_authoritative_impact`. If shared fixture
  construction changes, also supply it in `acceptance_skinned_pose_and_socket_follow_animation`
  and `acceptance_animated_bounds_cover_pose_and_socket`. Preserve their socket and impact assertions.
- `cargo xtask stress`: retain the comparison views while adding the repeatable cast sequence in
  release. Record and label valid samples per pass and run the separate network trace.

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
