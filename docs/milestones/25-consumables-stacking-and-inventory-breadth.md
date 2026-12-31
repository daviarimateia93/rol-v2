# Milestone 25: Consumables, stacking and inventory breadth

Status: Approved (2026-12-31)

## Goal

Open the bag, see equipment and counted stacks, and collect enough loot to see matching
items merge. Compare instant recovery, food that recovers resources over time, and a
temporary effect. Keep arrows and launcher shells loaded at the same time. Switch the
weapon, compare two grades of ammunition, and replenish an empty slot from encounter loot.
A second player can see the authorized outcomes while each player manages their own bag.

## Scope

D1–D6 record the owner-approved scope and fixture. The milestone follows the roadmap and builds on the
[inventory](18-skills-and-items.md), [equipment profiles](20-equipment-stats-and-weapon-types.md),
[timed effects](23-active-skills-and-statuses.md) and [projectiles](24-ranged-combat-and-projectiles.md).

1. **Inventory and acquisition.** Keep equipment instances and their identities. Add
   stackable materials, consumables and ammunition. Give each stack one validated item
   definition and a positive, bounded quantity. A bag shares a slot budget across kinds.
   Apply stack placement, pickup and slot transfers in full or refuse them with the bag,
   loot and revision intact. Preserve the existing reservation, reach, expiry, coin and
   guaranteed weapon rules. Put the new fixture loot in versioned data using the existing
   monsters and ground drops. On a stack pickup, record the source monster and drop,
   recipient, definition, quantity and tick as one domain event. `rol-infrastructure`
   writes it through the current inventory audit log path. Refusals emit no transfer
   event. Register the new game terms in the conventions glossary with their rules.
2. **Consumables.** Use typed, versioned definitions for instant restoration, periodic
   recovery and timed modifiers. Author self-use, level requirement, resource, amount,
   duration, pulse interval, effect reference and item cooldown as applicable to the
   selected behavior. Adding another definition using a supported behavior requires data
   and presentation keys. A new behavior needs a domain rule and its own tests. Validate
   inventory ownership, life, eligibility, the cooldown policy and the whole outcome
   before spending one unit. Reuse the health, mana and timed-effect paths. Keep use
   deadlines independent of active-skill cooldowns, effect expiry and pulse cadence.
   Publish health and effects to their existing audiences, mana and the item-use receipt
   privately, with no skill execution id for direct item effects. D6 defines the boundary
   between the opening encounter and the full catalog.
3. **Ammunition.** Maintain one loaded stack per supported ammunition category, separate
   from the weapon. Author each ranged weapon's required category and each ammunition
   definition's category, quality and stack cap. The bag, loaded slots and effective
   hand stats share one owner revision. Coordinate release in `Space` and commit the
   round and strike deadline within the player operation. Capture the effective attack
   with its ammo contribution before spending the round, including the last shot. Keep
   the captured attack through later changes and preserve the M24 arrival rules.
4. **Data, wire and presentation.** Extend the versioned definitions and handshake hash in
   `rol-data`. The `item` and `skill` contexts hold pure rules, `Player` owns inventory,
   resources and deadlines, and `Space` coordinates pickups, releases and outcomes. Keep
   wire translation in `rol-infrastructure` and version the `rol-protocol` changes. Bound
   the largest inventory snapshot against the existing message budget. Identify a stack
   action by its slot and definition as displayed when the gesture starts. Correlate
   private denials to the action.
   Keep bag contents, readiness and loaded quantity private. Send health and active effects
   through their existing visible audiences. `app` dispatches input, `ui` presents localized
   inventory and readiness, and `scene` presents existing world cues. Use original content.
5. **Verification.** Test domain and codec behavior, a real-socket encounter and the existing
   opt-in two-client offscreen review path. Compare direct and conditioned payload rates
   with the milestone 24 ranged trace, keeping the shot workload comparable. Run the
   current-machine release stress scene with the inventory closed and with a populated
   panel, and record valid samples.

## Out of scope

- Equipment wear, refining, gem sockets, additional armor or off-hand equipment (milestone 26
  and later equipment scopes).
- Cross-space inventory transfers (milestone 29), durable storage and persistent economy audit
  (milestone 30), NPC shops and item trading (milestone 31). Crafting, firearms and their
  bullet slot, multi-hit ammo use and ammo-specific flight visuals need their own scope.
  D6 proposes follow-up work for the rest of the original consumable catalog. Bag expansion
  and rarity rules remain future decisions if D1 adopts the fixed fixture.
- Player-created ground drops, manual splitting and reordering, configurable shortcuts, a general
  window toolkit and a scalable font if D5 adopts the existing panel.

## Reference behavior verified during drafting

The local `roseonline-like` at `b807897dc`, its `vfs_irose` and `vfs_narose` tables and
the local `rose-offline` iROSE implementation are mechanics references. The extracted
tables show data fields, categories and links. Behavior claims belong to the stated
implementation. Numbers and content proposed for rol-v2 are original fixture choices.

- Java `PlayerInventory` has type-specific stack limits and a separate
  capacity preflight (`canAdd`). Its lower-level `addStackable` can mutate an existing
  stack before discovering it needs an unavailable slot. The proposed rol-v2 operation
  gives callers one all-or-nothing transfer.
- `LIST_USEITEM` has 449 iROSE and 2,161 naROSE 667 rows with a positive item class and
  an `LUSE` key. This counts declarations, including specialized content. The naROSE
  extract has 53 medicine and 75 food declarations. Of the foods, 74 point to a status
  row. Medicine rows show both grouped and individual cooldown declarations, and food
  rows have blank or zero cooldown values. The Java import reviews instant HP, MP and
  stamina, and periodic HP and MP food. `PlayerConsumables` uses individual deadlines
  and consumes even when instant restoration applies zero. The reference documents its
  food pulse timing as project policy. In `rose-offline`, `use_item_system.rs` also
  dispatches effects through skills, warp, skill learning and vehicle fuel. Its use
  path leaves server-side item cooldown enforcement open. These sources establish the
  behavior families and the distinction between fields and execution.
- In `rose-offline`, `components/equipment.rs` keeps independent Arrow, Bullet and Throw
  stacks. `command_system.rs` selects Arrow for bow and crossbow, Bullet for firearms
  and dual guns, and Throw for launcher shells. The equipment system loads a selected
  bag stack, tops up the same definition to 999, swaps a different definition and
  keeps the slots when the hand changes. The command checks that enough rounds exist
  for the attack motion's hit count and spends them on the accepted attack, even on a
  miss. `ability_values.rs` adds ammunition quality directly and in the scaled weapon
  term. The Java reference simplifies the equipment to one loaded slot and attempts
  to return incompatible rounds on a hand change.
- The local iROSE and naROSE 667 `LIST_NATURAL` tables distinguish arrows, bullets and
  shells, with quality and effect references. The naROSE projectile evidence in the
  reference project's `docs/reference/` confirms category selection for client skill
  presentation. That evidence establishes presentation behavior. The slot transfer,
  spending and attack rules above come from the iROSE implementation.

## Decisions recorded from the owner

- **D1. Bag capacity, stack caps and rarity** (answered 2026-12-31). The existing eight-slot bag now
  serves five weapons. A fixed common bag can grow to fit the new categories. Keeping
  eight slots raises the cost of carrying multiple weapons. Separate category tabs or
  unlockable capacity need a larger interface and progression design. Should the fixture
  expose rarity or cover item type and quantity first? A bag of duplicate guaranteed
  weapons cannot free a slot through normal equipment changes. Choose whether to accept
  that limit or provide a way to discard an entry during the encounter.
  - **Drafter's recommendation**. Use 16 shared slots with no growth rule and one slot
    per equipment instance. Use authored caps by definition, with 10 for the initial
    consumables and 50 for the initial general material. Set ammunition caps in D3.
    Fill matching stacks, then free slots, in ascending slot order.
    When the entire incoming quantity cannot fit, refuse the pickup. A full bag with a
    9/10 matching stack can take one unit and refuses a two-unit drop. Defer rarity.
    Offer confirmed discard of one bag entry. Recheck the equipment instance or the
    stack definition and displayed quantity on confirmation, and record the removal.
    This frees a slot with a bounded operation and creates no ground item.
  - **Expert view**. Reframe. `PlayerInventory` has configured type caps, but the
    reference's `PlayerCollectRequest` refuses every pickup when full and its lower-level
    insertion may mutate before returning false. Preflight and commit the transfer in one
    operation. A bag full of material and duplicate weapons can strand the encounter.
    Offer a confirmed whole-entry discard from the bag with an in-memory removal event.
  - **Synthesis**. Use the fixed 16-slot fixture and the recommended caps. Keep confirmed
    discard because unique equipment continues to drop every time and each drop remains
    optional. A successful discard frees one slot, adds one revision and records the
    removed identity or quantity. Declining confirmation or a stale request spends nothing.
  - **Owner's choice**. Approve a 16-slot shared bag, the fixture caps and confirmed discard. This keeps the bag usable after collecting duplicate weapons.

- **D2. Consumable parameters and use rules** (answered 2026-12-31). Medicines and food need separate
  timing models, each reusable across the catalog. Decide which requirements and effect
  variants the first implementation executes. Resolve the full-resource, reapplication,
  cast and expiry rules for the opening items.
  - **Drafter's recommendation**. One typed effect per self-use definition: instant
    health or mana with an amount, recovery over time with a resource, amount per pulse,
    interval and duration, or an existing timed modifier with magnitude and duration.
    Author a minimum level if needed. Give each item no cooldown, a personal deadline
    keyed by its item definition, or a shared deadline keyed by a group. The used item's
    duration sets its deadline. Keep effect magnitude, expiry and pulse timing separate
    from cooldown. Refuse malformed timing and unsupported resources at load time.
  - **Expert view**. Reframe by behavior family. The 667 rows encode all three cooldown
    cases and almost all foods reference a status. Health and mana recovery can share
    one typed behavior while holding one active recovery per resource. Put cooldown and
    eligibility in `Player`, validation in `rol-data`, and the pulse phase and reporting
    in `Space`. Preserve the current expiry convention and run resource pulses after
    due casts. Validate refresh and the first and last legal pulse explicitly. Reuse
    the existing status path for the first modifier.
  - **Synthesis**. Author two instant medicines sharing a cooldown group, two foods with
    separate health and mana recovery and no item cooldown, and one individual-cooldown
    haste tonic with a minimum level. A medicine at full resource gives a named refusal.
    Food may start at full resource for use before a fight. It pulses first after one
    interval, only before its exclusive expiry, and caps each pulse at missing resource.
    Health and mana food can coexist. Deny a second food for the same resource while
    its recovery is active. Order pulses after due casts and before natural mana recovery.
    Keep the haste tonic in the same effect slot as Wind Step. Initially match its 10%
    and three seconds, so refreshing from either source follows the existing effect rule.
    Require a living player outside a cast, including the command phase of a cast's due
    tick. Death clears both kinds of effects. Item cooldowns survive respawn and become
    ready on their deadline. Treat balance numbers as fixture choices under D4.
  - **Owner's choice**. Approve self-use, instant and periodic recovery, the haste tonic and the three cooldown policies. These cover the first behavior families with reusable authoring rules.

- **D3. Ammunition category slots, quality and release** (answered 2026-12-31). Use the separate
  category slots from iROSE as the starting point. The existing weapons cover arrows
  and shells. Decide the cap, quality contribution and release policy for rol-v2's
  existing single-projectile attacks. Decide whether ammo also supplies its own visual.
  - **Drafter's recommendation**. Bow and crossbow share arrows. The launcher uses
    shells. Equip through the selected bag slot. Top up the same definition to its
    cap, leaving excess in the bag. Swap a different definition within the same
    category using the freed bag slot. An unload fits the whole stack or is refused.
    Keep the category slots loaded across hand changes. Allow preload and unloading
    while alive, including while casting. Use an authored cap of 999 for the fixture.
    Add a direct contribution from quality and a second contribution scaled by a
    weapon-appropriate attribute. Start with two arrow grades to demonstrate the
    parameter. Keep the weapon's current projectile appearance for the fixture.
  - **Expert view**. Change from the single-slot proposal. iROSE uses independent
    slots, supports live changes of ammunition independently of the current hand, and
    adds quality both directly and in the scaled attack formula. Use two category slots
    for the current weapon roster and add bullets with firearms. Validate category on
    the server. Keep reload and swap atomic. A per-ammo projectile override with a
    weapon fallback is a separable decision. Retain one round per accepted release for
    the one-shot M24 path. Its later miss, obstruction or cancellation cannot undo spend.
  - **Synthesis**. Use independent arrow and shell slots. A definition's cap applies in
    the bag and equipped slot, with 999 for the fixture ammunition. Category and
    quantity are validated before release. Keep terrain denial first when both checks
    would block. The last round empties its slot. On the next eligible attempt, empty
    ammunition stops the attack and reports once to the owner. Load before that attempt
    to continue, or order another attack after the stop. Keep the current strike deadline
    and casts through ammo transfers. Preserve the existing weapon appearance and defer
    ammo-specific projectile effects.
    - **Quality formula.** Let `Q` be the loaded compatible ammunition's
      authored quality. Add `Q + floor(Q × Dexterity / 20)` for bow and crossbow, and
      `Q + floor(Q × Concentration / 10)` for launcher, to the effective M24 attack
      including its separately rounded Focused Strike. Use current attributes and
      integer rounding. Quality zero contributes zero. Changes in loaded quality or a relevant
      attribute update reported hand attack. Capture the composed attack at release
      before debiting the round. A swap, attribute purchase or empty slot after release
      cannot alter the captured attack.
    - **Worked entry values.** Quality-2 arrows add 2 with Strength's Dexterity 9
      and 3 with Mobility's Dexterity 11. Their bow attacks become 17 and 19, and
      crossbow attacks 19 and 21. Quality-1 shells add 1 at Concentration 9 and 2 at
      Concentration 11. Both launchers reach 22 on entry through different contributions.
    - **Fixture bound.** With level 5, eight attribute points and rank 2
      Focused Strike, the maximum bow, crossbow and launcher attacks with D4 ammunition
      are 24, 26 and 29 for Strength and 26, 28 and 28 for Mobility. Keep current
      melee and pre-ammunition limits. Validate reachable compatible combinations at
      startup. Refuse data if any reachable combined attack exceeds 29 for this fixture.
      Keep the composed value exact for accepted data.
  - **Owner's choice**. Approve the distinct ammo slots, the combined quality formula and the release and transfer rules. This preserves the ranged encounter while making ammunition choice affect future shots.

- **D4. Renewable sources and encounter quantities** (answered 2026-12-31). The current two opening
  monsters and three ranged prototypes offer renewable drops. A starter gift helps the
  first shot. Shops would require a price and money sink before the shopping milestone.
  Choose the sources and counts, including a path to restock from empty.
  - **Drafter's recommendation**. Give each opening monster the medicine and food for
    one resource. Put the material and tonic on ranged prototypes. Each ranged kind
    drops ammunition for its weapon. Give each simultaneous drop a distinct,
    deterministic position and verify that each can be selected with the mouse in the
    encounter. Fight with a melee hand or existing skills to resupply from zero. Use no
    starter grant, shop or GM item grant.
  - **Expert view**. Change. The reference's `PlayerCollectRequest` collects a single
    reserved drop. Keeping separate drops preserves that transaction shape. Rol-v2
    picks the nearest hit and currently chooses a single offset for equipment, so
    simultaneous stacks need distinct selectable positions. A bundle adds new choices
    about partial collection and capacity.
  - **Synthesis**. The following quantities are guaranteed, separately reserved drops
    alongside each kind's current coin and weapon drops. Place simultaneous drops at
    distinct valid points in consistent order. Use melee or skills to resupply from zero.
    The medicines share a four-second cooldown. The foods have no item cooldown and
    use a five-second duration and one-second cadence, yielding four pulses each.
    - Opening retaliating monster: two health medicines restoring up to 20 each, and
      one food granting up to 4 health per pulse. Both definitions cap at 10 per stack.
    - Opening aggressive monster: two mana medicines restoring up to 8 each, and one
      food granting up to 2 mana per pulse. Both definitions cap at 10 per stack.
    - Bow kind: 24 standard arrows of quality 0, and three units of general material.
      The arrow definition caps at 999 and the material caps at 50.
    - Crossbow kind: 24 higher-grade arrows of quality 2, capped at 999 per stack.
    - Launcher kind: 24 shells of quality 1, capped at 999 per stack, and one haste
      tonic capped at 10 with a ten-second item cooldown and minimum level 2.
  - **Owner's choice**. Approve the authored renewable rewards and quantities, including access to ammunition through melee or skills when a slot is empty.

- **D5. Inventory presentation and item input** (answered 2026-12-31). Extend the localized `B` panel
  and current hit testing, or introduce the window toolkit and scalable font discussed
  in the roadmap, with new dependencies and integration work. Click-to-use is directly
  testable. A shortcut would need selection or binding semantics.
  - **Drafter's recommendation**. Use the existing renderer and font. Present the
    proposed 16 slots compactly alongside the hand and ammo rows. Label item kinds,
    quantities, cooldown and the current hand's compatible rounds. Keep clickable rows
    for equip, load, unload and self-use with clear labels. Show the named private refusals
    in English and Brazilian Portuguese. Reuse the existing active-effect and health cues
    for the visible result. Defer shortcuts, window tooling and font dependencies.
  - **Expert view**. Keep. The reference exposes Use, Equip and Drop via inventory actions
    and supports consumable bindings on its quick bar. Rol-v2's localized panel can expose
    the first actions with shared draw and hit geometry. Capture the displayed action target
    at press to avoid acting on a changed entry. Show ammo readiness with the bag closed.
  - **Synthesis**. Use the localized `B` panel and current input path, with the ammo
    indicator on the main HUD while wielding a ranged hand. Show both loaded slots and
    the current compatible ammunition in the bag. Show the hand's attack with ammunition
    when loaded and label the weapon as out of ammo when its category is empty. Show
    strength, duration or pulse interval
    and cooldown where applicable to the item. Test hit boundaries and layout at the
    playthrough sizes. Provide a distinct discard action and confirmation within the panel.
  - **Owner's choice**. Approve the localized inventory panel and ammunition HUD. Keep the fixture on the existing input, text and rendering path.

- **D6. Full catalog coverage and milestone boundary** (answered 2026-12-31). A catalog can cover a
  family by adding definitions after its behavior exists. The reference's complete item
  table also spans behavior that calls other systems. Choose between delivering the
  first encounter with a reusable model and expanding this milestone to cover more item
  families now.
  - **Drafter's recommendation**. In 25, prove the D2 behavior families with original
    items. Document a family-by-family path for the original catalog. Instant medicines,
    food and compatible timed modifiers use data. Travel items depend on the map and
    transfer work in 29. Skill books and items that invoke skills depend on item-based
    learning and target rules. Stamina, vehicles, repair items, coupons and automatic
    consumption depend on their own game rules. Author each family when its rules
    exist, then verify acquisition, use and feedback across the full original catalog.
  - **Expert view**. Keep the family-based cut. The iROSE use code dispatches restoration,
    skill invocation, learning, warp and fuel separately, with some families incomplete.
    Five fixture items can exercise the three effect behaviors and three cooldown forms.
    A scripting engine, arbitrary targets, effect lists and rows that refer to missing
    systems are unnecessary for this cut. Add a new typed operation when a future family
    has its approved rules.
  - **Synthesis**. Deliver the data model and five-item encounter in 25. Keep full catalog
    coverage as an explicit roadmap follow-up for the owner to schedule, based on a list
    of behavior families and their dependencies. Make the boundary testable by adding a
    second definition of the same food behavior and resource in test data, changing
    amounts and cadence and exercising it through the same use path. Treat unsupported
    behavior as a validation error rather than an inert item.
  - **Owner's choice**. Deliver the model and opening families in milestone 25. Expand
    the complete original catalog by behavior family as its supporting game rules become
    available. This keeps many new definitions as data and gives new behaviors their
    own scope and verification.

## Acceptance criteria

- [check: inventory_pickup_fills_matching_stacks_then_free_slots and inventory_pickup_is_atomic_when_capacity_is_insufficient]
  Repeated loot merges up to the cap in deterministic order. An incoming amount can
  occupy several slots, and a full bag can accept only a drop that entirely fits into
  matching stacks. Refusals leave quantities, item identities, drop and revision intact.
- [check: stack_loot_preserves_reservation_and_equipment_identity]
  The winner can pick up renewable loot through the normal flow. A second client cannot
  steal or duplicate it. Existing coins, equipment identities, reservation and expiry
  and the full-bag weapon replacement still work. Compare the complete pickup event and
  verify that a refused pickup emits no ownership transfer.
- [check: confirmed_discard_records_the_exact_removal_from_a_full_bag]
  A confirmed valid discard makes space in a full bag. A stale
  identity or quantity leaves the inventory unchanged and emits no removal. Verify the
  exact removal event on success. Discard creates no ground drop.
- [check: consumable_use_is_atomic_and_has_independent_cooldowns]
  A use spends one and applies the authored instant recovery, schedules periodic
  recovery or applies haste. One medicine blocks the other until the shared deadline's
  ready tick. The tonic's individual cooldown neither starts nor blocks that deadline.
  A tonic below level 2 and any other failed use leave the stack, effects, resources,
  deadline and cast unchanged. The active-skill and consumable cooldowns remain
  independent through the chosen death/respawn policy.
- [check: authored_food_pulses_until_expiry, food_channels_coexist_and_pulse_after_a_due_cast, death_clears_food_but_preserves_item_cooldowns and consumable_definitions_are_validated_and_hashed]
  Two food definitions for the same resource from test data use different amounts and
  cadences through the same rule. Health and mana recovery can coexist, respect their
  resource caps and stop at expiry or death. When the timers coincide, due casts run
  before food pulses and natural mana recovery follows them. Verify no extra pulse at
  expiry, acceptance of a new food on that tick, no reset of natural recovery, no overlap
  for the same resource, and validation errors for unsupported behavior, invalid effect
  references, zero intervals or unreachable timing.
- [check: ammunition_transfers_are_atomic, ranged_release_spends_one_round and ranged_approach_uses_edge_reach_and_reports_terrain_cover]
  Arrows and shells can be loaded together and remain loaded through swaps. Top-up
  leaves excess in the bag, replacement can use the vacated bag slot and an unload that
  does not fit changes neither slot nor revision. Load and unload preserve a running
  cast. A release spends one in the weapon's category, including the last round and later
  misses or cancellations. An obstructed release spends zero. A ready attempt with both
  terrain obstruction and empty ammo reports only the terrain denial. An empty category
  on a clear trajectory produces the chosen stop and denial behavior.
- [check: ranged_attack_captures_loaded_ammunition_quality and ammunition_quality_uses_the_attribute_at_release]
  Verify quality zero, both terms of the approved formula and the fixture bounds.
  Changing the loaded ammo definition or the relevant attribute updates the owner's effective attack with
  the inventory revision on the same tick and modifies the next eligible projectile.
  A launched projectile retains its original attack after a stat purchase, hand swap,
  ammo change or the last round is spent. The other category's loaded stack has no
  effect on the shot. Reject a compatible quality that exceeds the combined fixture
  bound during data validation.
- [check: inventory_messages_fit_the_wire_limit, stacked_inventory_and_consumable_results_over_tcp and projectile_protocol_round_trips_and_respects_viewers]
  New commands and replies round-trip and the largest encoded inventory snapshot stays
  under the existing 1,024-byte inventory test budget.
  Two clients see the same public outcomes. Inventory, cooldown and denial results go
  only to their owner. Replay the same authoritative inputs to get the same final state.
- [check: ranged_encounter_matches_direct_and_conditioned_authority]
  Reuse the 20-second, 100-client ranged traces at the existing direct and conditioned
  settings (150 ms round trip, 20 ms jitter and 2% loss). The test fixture provides
  zero-quality ammunition for each ranged hand and full bags. Bots load through the
  normal inventory action before the measured interval. Match authority across the two
  traces. Preserve the population, inputs and cadence of the milestone 24 workload,
  report counts beside its 1,539 launches and terminal results, and verify ammo never
  prevents a planned release during measurement.
  Assert a maximum average of 10,000 length-prefixed bytes per second per client.
- [check: inventory_input_matches_displayed_entries]
  Verify localized labels, hit boundaries, stale gestures and that a captured panel click
  never issues a world action. The action uses the entry displayed on press.
- [accept: acceptance_inventory_shows_stack_quantities_and_ammunition]
  Probe rendered pixels for stack quantities and the loaded slots from the private
  snapshot, including the current ranged ammo indicator with the bag closed. Verify
  the compact discard buttons render and a confirmed gesture retains the entry
  from its original snapshot without issuing a world command.
- [owner] Review the direct and conditioned two-client captures for pickup readability,
  bag controls, cooldown feedback, ammunition exhaustion and resupply. Inspect the
  release stress report for the existing busy scene with the populated bag open and closed.

## Tests

- `cargo xtask check`: validated item, drop, ammunition compatibility and timing data;
  deterministic domain, transfer and release cases; private event and wire coverage;
  maximum-width codec snapshot; client localization and hit testing; loopback TCP
  integration with two players. Existing deterministic checks and code paths continue
  to run. Update prior ranged fixtures to supply authored ammunition.
- `cargo xtask accept`: render the populated bag at a fixed size and compare expected
  regions using tolerant pixel checks. Check localized content and click routing in
  ordinary tests. No shader changes are expected under the proposed panel approach.
- Opt-in playthrough using the production server and the existing direct and conditioned
  client setup. Assert mouse selection and successful pickup of each drop from one kill.
  Capture the bag, instant and periodic consumable use, a denied use, both category slots
  across a weapon swap, a quality change, an empty slot and resumed fire. Compare existing
  fixed stress views on the current machine.

## New concepts

- Stack and stack cap in the `item` rules: several interchangeable units can share a slot
  up to an authored limit. Equipment retains its unique instance id.
- All-or-nothing pickup and slot transfer in the inventory: validate placement for the
  whole quantity before applying changes, so a retry cannot duplicate a drop or lose rounds.
- Consumable cooldown group on the player: different item definitions can share one
  readiness deadline while active skills and timed effect expiry keep their own deadlines.
- Periodic recovery in the effect rules: a timed effect schedules bounded additions to
  life or mana, independently of the owner's cooldown and natural regeneration.
- Ammunition category, quality and release spending: the inventory holds one loaded
  stack per category. The player spends a round and captures its quality contribution
  to attack when `space::projectiles` authorizes a release.

## Notes for the plan

- Record the original consumable catalog as a follow-up under D6.
  Define each remaining family's gameplay, acquisition and user feedback with the
  milestone that supplies its dependencies. Bring bullets in with firearms and consider
  ammo-specific presentation once the second grade can be compared in play.
- Retain durable item state, auditing and equipment degree for their existing roadmap
  milestones. Revisit rarity, bag growth and resupply economy after playtesting the fixture.
