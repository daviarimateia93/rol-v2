# Milestone 26: Equipment degree: durability, refining and gems

Status: Approved (2026-12-31)

## Goal

In the existing encounter, pick up a weapon, compare its condition and upgrades in the bag,
refine it and install a gem from encounter loot. Wear it down through combat, see what breaks,
and repair the same instance. Compare its effective stats and its behavior before and after repair.

## Scope

D1–D6 record the approved rules and fixture. The scope builds on
[equipment](20-equipment-stats-and-weapon-types.md), [eligibility](21-progression.md),
[passives](22-passive-skills.md), [timed modifiers](23-active-skills-and-statuses.md),
[projectiles](24-ranged-combat-and-projectiles.md) and [inventory](25-consumables-stacking-and-inventory-breadth.md).

1. **Item state.** Keep identity, remaining condition, refinement grade and installed gem on
   each weapon instance through its existing drop, pickup, bag and main-hand lifecycle.
   Load the equipment, wear, refinement, socket, gem and repair parameters described below in
   validated, versioned tables. Keep the values and rules in `rol-server::item`
   and existing combat contexts, inventory ownership and eligibility in `Player`, and coordination
   of attacks and drops in `Space`. Register new domain terms in the conventions glossary.
2. **Combat and stats.** Apply wear at the accepted basic attack boundary defined in D1.
   Capture the effective stats and presentation for the last usable attack before changing the
   item. For a ranged launch, commit ammo, wear and strike timing together, and retain the
   captured inputs through arrival. Derive the effective profile from eligible permanent stats,
   the usable hand and its upgrades, eligible passives, and then temporary modifiers. Route
   broken weapons through D2 for attacks, skill prerequisites, movement and presentation.
3. **Upgrade and repair.** Reuse the bag inventory and existing reserved drops. Validate the
   target instance, source and cost, player state and the proposed result before committing
   any mutation. Resolve any authorized refine roll on the server and commit its resulting grade,
   costs and effective stats together. Refusals preserve the item, supplies, wallet, derived stats
   and inventory revision. Record the player, instance, tick, attempted grade, outcome, previous
   and resulting values, and the exact spent resources as applicable on authorized refine, socket
   and repair operations. Translate these events to the existing inventory
   audit log through `rol-infrastructure`.
4. **Owner updates and UI.** Extend the versioned `rol-protocol` inventory and table handshake.
   Ordinary wear uses a bounded private update. Ranged ammo and durability changes share one
   revision and become visible together. A break or repair presents effective values, passive
   activation and the updated item together. A private result for a coin-funded action also pairs
   the committed wallet balance with the item. Reuse the localized `B` panel, request correlation
   and existing public attack, equipment and movement cues. `app` dispatches intents and `ui`
   displays server results. The renderer receives extracted draw data through its existing API.
5. **Verification.** Exercise the upgrade loop through real sockets and the opt-in two-client
   playthrough, with direct and conditioned links. Instrument the private update cost under
   comparable basic-attack load and record current-machine release stress samples with a populated
   bag open and closed. Reuse existing content, render paths and dependencies.

## Out of scope

- Armor, off-hand equipment, armor wear, a death penalty, advanced gem families and production item balance.
- Durable storage and persistent economy audits (milestone 30), NPC repair services, shops and trading
  (milestone 31). Socket creation, appraisal, gem removal, item destruction and protection
  items need their own rules.
- New weapons or monsters, upgrade-specific world effects and a general UI toolkit.

## Authored equipment parameters

- **Weapon definitions** select maximum condition, wear chance and loss amount, refining schedule,
  socket capacity in the supported 0–1 range and repair rate. Fixtures can share profiles. A lower
  chance is the authored resistance to wear. Remaining condition belongs to the instance and is
  the only value wear or repair changes.
- **Drop definitions** can give a weapon full condition or an inclusive starting-condition range
  within its maximum. A socket-capable weapon can drop with or without the empty socket under
  that source's authored chance. Seed condition and socket rolls from the drop's identity with
  separate purposes. Supplies, quantities and sources use the current drop tables. Grade starts
  at zero in this fixture.
- **Refining schedules** define contiguous grades starting at +0, with ordered rows for total bonuses, input
  definitions and quantities, any coin cost, success chance and grades lost on failure for each
  transition. Zero grades lost keeps the existing grade. The highest row is the cap for a weapon
  using that schedule. Subtract the lost grades from the source grade and reject schedules with a
  loss greater than that source grade. Authorized attempts charge the authored costs under D3.
  Express chance in basis points and succeed when a uniform integer from 0 through 9,999 is below
  the authored chance. Keep stat limits and ownership checks in code and
  validate the composed reachable profiles separately from the authored weapon values.
- **Gem definitions** carry an authored effect, allowed weapon families and stack cap. An instance
  can have an absent, empty or filled socket. The filled socket stores the gem definition. Support
  the stat targets used by the authorized fixture and apply the authored effect on the server.
- **Repair terms** give an item or shared profile an integer coin rate per unit of missing condition,
  expressed as a ratio. Round the final cost up. Use the same terms for the owner's quote and the
  authoritative commit. No change to code is required to give another weapon a different rate.
- `rol-data` rejects invalid chances, capacities, amounts, references and grade schedules before the
  server starts. Version all changed tables and include them in the existing compatibility hash.
  Rules for eligibility, deterministic rolls, atomic spending and coherent updates live in the domain.
  Allow another validated data set to exercise the same paths with different values.

## Reference behavior verified during drafting

- `roseonline-like/docs/plans/item-durability.md` distinguishes the static durability value used in
  stat formulas from runtime life. The Java project implements the former. The plan describes the
  iROSE weapon and armor wear rolls, partially worn drops, disabled equipment at zero life, and a
  wear-based NPC repair cost as remaining work in that project. `docs/reference/combat-units.md`
  identifies the static quality, durability and grade contributions in its implemented hit formula.
- The Java `server/.../player/equipment/PlayerEquippedItem.java` carries a grade and an optional gem
  socket and composes eligible equipment bonuses. `server/.../item/grade/ItemGradeBonuses.java`
  reads grade bonuses from configuration. These are stat and state models, separate from the rule
  for performing a refine attempt.
- The local iROSE implementation in `rose-assets/rose-offline` separates `durability` from
  remaining `life`. `ability_values.rs` gives a more durable weapon a lower wear chance, uses
  weapon durability and grade in hit, and uses intact armor durability and grades in avoid.
  `drop_table.rs` can vary initial durability, life and grade per drop and can generate sockets
  for eligible items. `command_system.rs` blocks basic attacks at zero life. Weapon wear follows
  an authorized attempt, and `skill_effect_system.rs` can wear the weapon for damaging skills.
  The NPC repair path in `game_server_system.rs` charges for full repair using a price dependent
  on the base item price, durability and remaining life. The owner receives the repaired item
  and the new money balance together.
- The local naROSE 667 normalized `LIST_GRADE` and `LIST_UPGRADE` declare separate grade bonuses
  and weapon/armor upgrade chances, with entries through +20 in that extract. `LIST_GEMITEM`
  declares effects and compatible slots. The files establish the authored data for that version.
  In the separate historical EVO 137 source, the Renewal path in
  `GS_USER.cpp::Proc_RENEWAL_CRAFT_UPGRADE_REQ` reads the target grade's chance by weapon or armor,
  charges inputs and can downgrade or destroy an item on failure, depending on the build and item.
  `Proc_CRAFT_GEMMING_REQ` consumes a gem for a valid empty socket. Socket creation by drill and
  extraction have separate rules and effects. That source establishes behavior for its own build.
  The live naROSE 667 failure and protection policies remain unverified.
- `PlayerEquipment::socketGem` and `unsocketGemToInventory` check socket and inventory state in
  the Java reference. The first rol-v2 fixture below proposes original values and an insertion-only
  socket operation. It uses the existing `ItemInstance` in `rol-server::item`, whose current fields
  hold identity and an authored equipment value.

## Decisions recorded from the owner

- **D1. Wear, initial condition and pacing** (answered 2026-12-31). Choose an original wear chance and dropped
  condition range for the encounter, or use the same parameters to configure guaranteed wear and
  full drops. Decide which combat events spend condition in this milestone.
  - **Drafter's recommendation**. Start with a maximum of 24 points, 50% chance to lose one point
    on an accepted basic attack and an initial condition sampled from 18–24 on encounter drops.
    A resolved melee attempt or an authorized ranged release is eligible, including a miss.
    A denial, a shot blocked before release, a skill, incoming damage and death spend none.
    Respawn preserves condition. The attack that spends the last point uses its captured stats.
  - **Expert view**. iROSE emits wear after checking ammunition and before resolving damage.
    It rolls the loss and initial drop life, and some damaging skills also wear the weapon.
    A deterministic playthrough fixture can make breakage visible. Capture the last attack's
    presentation on hit and miss, and test a lethal break and the last loaded round.
  - **Synthesis**. Prefer authored wear chances and variable initial condition to match the reference
    pattern. Use a separate deterministic roll purpose for wear so changing it preserves the combat
    contact and damage rolls. Use guaranteed loss and short condition in focused test data, and
    exercise the encounter's actual policy in the playthrough. The amounts and probabilities are
    proposed tuning. Extend wear to skill or armor events once their scope is chosen.
  - **Owner's choice**. Use the authored 24-point maximum, 18–24 starting condition and a 50% chance to lose one point on each accepted basic attack. Preserve condition on respawn.
- **D2. Broken main hand and stat composition** (answered 2026-12-31). Choose whether the weapon stays visible
  and blocks basic attacks, stays visible while the player fights unarmed, or is unequipped on break.
  Decide how weapon-specific effects and eligibility see it.
  - **Drafter's recommendation**. Keep the broken instance and visual in the main hand. End the
    basic target and its attack-owned approach after the final attack, keep the strike deadline,
    and give localized feedback on a later basic attack request. Suppress the weapon's stats,
    upgrades and family-dependent passives. Keep their learned ranks and retain all four current
    active skills, which have no weapon prerequisite. Swapping and unequipping follow the current
    rules. Equipping a broken bag item is denied until it is repaired. After repair, a fresh attack
    request can reuse the weapon at the existing strike deadline. For a usable eligible hand, add
    grade and gem effects to the permanent profile before weapon-scoped passives and temporary
    effects. Preserve the existing timing of ammunition contributions and in-flight projectiles.
  - **Expert view**. Keep. iROSE stops broken attacks before the ammo gate and denies broken
    re-equips. Keep visual, usable stats and attack permission distinct. `Combat::equip_hand`
    currently updates attack, range and interval. Shared recomposition must also restore effective
    hit and scoped passives across equip, break, repair and progression changes.
  - **Synthesis**. Keep the broken weapon visible and disable basic attacks until repair, swap or
    unequip. Clear the attack-owned approach with the normal walk update while preserving ordinary
    movement and the absolute strike deadline. The four existing skills and the empty hand give
    the player ways to keep fighting. A lethal final strike still grants XP and can rebuild the
    profile with the broken hand. A launched shot keeps all captured values through break, repair or swap.
    Check level, class and permanent primary requirements independently of durability and upgrades.
    Preserve milestone 21's rule that a promotion is refused if the equipped item would become
    ineligible, including while it is broken. Repair reactivates only a hand that remains eligible.
    Positive condition gates usability without scaling stats. Keep the current contact equation
    and dodge rules. Grade and socket bonuses can feed effective attack and hit as authored in the
    selected schedule and gem. Consider separate resistance and quality contributions to accuracy
    alongside armor and equipment balance.
  - **Owner's choice**. A broken weapon stays visible, blocks basic attacks and contributes no weapon bonuses. Preserve existing equipment eligibility and the four weapon-independent active skills.
- **D3. Refining costs, grades and downgrade** (answered 2026-12-31). The owner chose to allow a failed refine to
  lower the grade. Confirm the encounter's grade schedule, chances, costs and loss per transition.
  - **Drafter's recommendation**. Start at +0 and cap the encounter schedule at +3. Author total
    attack bonuses of 0, 2, 4 and 6 and total hit bonuses of 0, 0, 1 and 2 for grades +0 through +3.
    Propose 100%, 85% and 65% success at destination grades +1, +2 and +3. Each authorized attempt
    consumes 1, 2 or 3 resin respectively, renewable from the Trail Bow encounter's loot. Propose
    one grade lost on a failed attempt at +2 or +3. A failed +2 attempt goes from +1 to +0, and a
    failed +3 attempt goes from +2 to +1. Condition, socket, gem and item identity survive either
    outcome. A grade at cap, insufficient resin, a broken weapon or an invalid request denies the
    operation. An owned item can be refined from the bag or main hand while alive and out of a cast.
    Author and validate the grade schedule.
    Keep the base hand validation of 13–24 attack. Lift the effective ceilings by the maximum
    +6 refinement bonus, from 28 to 34 before ammunition and from 29 to 35 with it. At level 5,
    a Strength origin with eight Strength purchases and Firm Grip rank 2 has 28 attack with a
    +0 waystaff and 34 with that waystaff at +3. Validate reachable profiles against the composed
    bounds during startup.
  - **Expert view**. Reframe. Java reads absolute grade bonuses. naROSE 667 authors chances
    independently of those bonuses, and the historical EVO renewal path applies distinct failure
    consequences. Grade loss can demonstrate risk while keeping the item and its socket investment.
    Validate the attack increase across reachable classes, primaries, passives, grades and ammo.
  - **Synthesis**. Author costs, chances, downgrade distances and total bonuses independently by
    destination grade. Keep the guaranteed first step and charge the declared cost on a roll.
    Rebuild the effective hand from the resulting grade after a failure so the player loses the
    actual attack and hit bonuses associated with the higher grade. Preserve the strike deadline
    and stats already captured by an in-flight shot. Spend resin in bag slot order and key seeded
    rolls by the server's ordered authorized attempts, including separate attempts on the same item
    in the same tick. Refusals spend nothing and do not advance the attempt order for the roll.
    Validate the upgraded ceilings so refining preserves subsequent legal progression.
  - **Owner's choice**. Approve +0 through +3, the proposed costs and bonuses, and 100%, 85%,
    and 65% success chances. Each paid failure at target +2 or +3 loses one grade while
    preserving the item and its other state. Author the loss per destination grade.
- **D4. Socket count, gem effect and source** (answered 2026-12-31). Decide whether to start with empty sockets
  declared on weapon definitions or add an operation to create them. Choose what the first gem
  modifies, its source, and whether installation can be reversed.
  - **Drafter's recommendation**. Author maximum capacity and the chance for an initial socket
    on an eligible drop. Propose guaranteed empty sockets on Waystaff and Field Crossbow drops,
    a 50% socket chance on Trail Bow drops and no sockets on Light Blade and Stone Launcher drops.
    The Field Crossbow encounter also guarantees one stackable original gem, capped at 10 per stack.
    Installing one unit grants an authored flat bonus, initially +2 hit. This gem is compatible with
    the Waystaff, Bow and Crossbow families. An incompatible gem, occupied or absent socket, or a
    broken weapon refuses the action. Installation uses the same ownership and player-state rules
    as refining. Defer creating sockets, removal and replacement.
  - **Expert view**. Keep. The Java and historical EVO requests resolve a typed gem, validate the
    socket and consume one gem. Extraction is a separate operation. iROSE rolls socket availability
    on some drops. The crossbow table currently has one supply and can hold a second within the
    existing limit. Verify the effect both at an unclamped contact boundary and in the readout.
  - **Synthesis**. Use a single empty socket on eligible weapons and a single renewable gem.
    Author the compatibility and verify it for the acquired weapons. On installation, consume
    one unit from the displayed gem stack and store its definition on the instance. Keep the
    socket occupied across swaps, break and repair. Show the gem name and the permanent choice in
    the confirmation. The gem's hit bonus combines with the separately authored grade bonus.
  - **Owner's choice**. Use zero or one socket per instance, with the proposed drop chances. The crossbow encounter supplies a stackable +2 hit gem compatible with waystaff, bow and crossbow. Insertion consumes one gem.
- **D5. Repair access and the coin sink** (answered 2026-12-31). Choose a player action in the bag for the first
  playable loop, a material-based field repair, or defer player repair to NPC services in milestone 31.
  - **Drafter's recommendation**. Offer a temporary repair action on an owned weapon in the bag or
    main hand while alive and out of a cast. Restore it to full for one coin per six missing points,
    rounded up with the initial shared profile. Author the rate per equipment profile and show the
    server's quote before confirmation. Repair preserves
    grade and gem, refuses full condition and insufficient coins, and can restore a broken instance.
    Coins come from the encounter's existing pickups. The future NPC can call the same domain rule.
  - **Expert view**. Keep with one coherent result. iROSE validates NPC access and sends the
    repaired item and balance together. Rol-v2's current `MoneyChanged` passes through the delayed
    combat queue, so use one private result for the updated wallet and item. Keep the access policy
    separable from repair. A fully broken fixture weapon costs four coins.
  - **Synthesis**. Use the bag to show the loop now. Validate the confirmed price at execution and
    apply the coin debit and full restoration as one operation. The playthrough earns the needed
    coins from legal pickups. A player who runs short can unequip, swap or use skills to earn more.
  - **Owner's choice**. Use the bag repair action with a configurable rate, initially one coin for every six missing points, rounded up. Restore all condition on the same instance.
- **D6. Inventory interaction and visibility** (answered 2026-12-31). Choose a detail area in the existing bag
  or a separate equipment panel. Decide how much information other players receive.
  - **Drafter's recommendation**. Extend the localized bag detail with current and maximum condition,
    broken status, grade, socket or gem, and the action costs. Show the equipped hand's effective
    stats from the authoritative snapshot. Show a selected bag item's state and authored upgrade
    bonuses. Show the refine success chance, cost and resulting grade on failure at confirmation. Reuse
    selection and confirmation patterns for spending. Send an instance identity and the relevant
    expected target and input state so a stale gesture cannot spend resources on a different item or at a different
    price. Keep the values and refusals private. Observers see the existing authorized attack and held
    visual cues without an extra private-state channel.
  - **Expert view**. Keep. The Java inventory enters through a slot selector and confirmation.
    The existing bag is sufficient for one main hand. Use only the expected fields that affect
    the action, so unrelated wear or XP does not invalidate it. Test ordered same-tick changes,
    a combined ammo and wear update, both localizations and observer privacy.
  - **Synthesis**. Keep the actions in the bag and check the target id plus relevant state, such
    as the expected grade, socket availability, source stack or repair quote. Permit operations
    while alive and out of a cast, including during an active basic attack. An accepted command
    in the command phase affects a later attempt in that tick. It preserves any existing strike
    deadline. One confirmation issues one request and consumes its panel gesture. A paid refine
    remains pending until the correlated result arrives. Another attempt requires a fresh
    confirmation even when a failed roll kept the same grade.
  - **Owner's choice**. Use the localized bag for private information and confirmation, with an authoritative result before another paid attempt. Keep the existing public cues.

## Acceptance criteria

- [check: equipment_instance_state_survives_inventory_moves] The initial values are authored, and
  the same id, condition, grade and socket survive pickup, equip, swap, unequip and legal respawn.
  Two items of the same definition can have different initial condition or socket state and remain
  independently mutable.
- [check: equipment_degree_tables_change_behavior_without_code_changes] Load two valid data sets
  with different condition, wear, drop ranges, refinement rows, gem effects and compatibility,
  and repair rates. Observe the changed outcomes through the same domain paths. Reject invalid
  chances, cost or supply references, grade schedules with loss below zero, unsupported socket
  capacity, out-of-range drop conditions and a zero repair denominator. Confirm that changing a
  parameter changes the compatibility hash.
- [check: accepted_attempts_spend_equipment_wear_once] Compare melee hit and miss, accepted
  ranged release, denial due to empty ammo or terrain, skill use, incoming damage and death.
  The last attack uses pre-break stats and presentation. Its projectile can still finish under the
  existing arrival rules. Test a lethal and missed final strike, and a last round that also
  breaks the ranged weapon. Verify guaranteed wear, zero chance and a seeded intermediate chance
  without perturbing the contact and damage outcomes. Later attacks obey the broken-hand policy.
- [check: equipment_degree_composes_with_eligibility_and_modifiers] Assert worked examples for an
  eligible hand with refinement and an installed gem, skill requirements and weapon-family passives,
  an active temporary modifier, ammo, a broken hand and repair. Check attack timing, movement effects,
  and the unarmed or unaffected values under the chosen rules. Check the +2 hit at a known
  contact boundary outside either clamp, with the grade's hit bonus checked separately. Validate
  both origins at their reachable maximum grades.
  A broken equipped weapon still prevents an incompatible promotion, and an eligible repaired
  weapon resumes contributing its existing upgrades and scoped passives.
- [check: item_upgrades_and_repair_are_atomic] Assert each authorized operation's exact inventory,
  wallet and audit event. Test a successful upgrade, a paid failure with an authored downgrade and
  a paid failure in test data where the row specifies zero loss. Assert +1 to +0 for a failed +2
  attempt and +2 to +1 for a failed +3 attempt. Verify the changed attack and hit on the next
  eligible attack, and preserve identity, condition, socket and gem. A previously launched
  projectile keeps its captured stats.
  Stale target or quote, bad input, cap, incompatible gem, occupied socket, dead or casting player
  and insufficient resources preserve state and emit no success event. Replay two authorized attempts
  on the same item in one tick and verify each uses its own ordered roll. A refusal between them
  leaves the next roll unchanged. Repair reactivates the existing upgrades on the same broken instance.
- [check: equipment_state_round_trips_with_one_owner_revision] Table and protocol versions are
  checked. Round-trip the largest supported inventory, upgrade intent, refused request, paid
  upgrade outcome and per-attack update.
  Keep the largest encoded inventory snapshot within the existing 1,024-byte test budget.
  Extend the decoder fuzz coverage. A single ranged update applies the wear and ammo change together,
  and stale or invalid updates leave the client state intact. A repair presents the correct wallet
  and item together even with a queued coin pickup. Test a command and wear in the same tick.
  Observers receive no private item state.
- [check: equipment_actions_follow_the_displayed_item_and_quote] Verify English and Brazilian
  Portuguese labels, equipped effective stats, selected item details and the displayed costs.
  A captured panel gesture issues one action or cancels, with no world action. A relevant change
  invalidates a confirmation, and an unrelated change between press and release permits it.
  A paid failure needs a fresh confirmation before any further spending, with the terms for the
  newly displayed grade.
- [accept: acceptance_refine_confirmation_and_downgrade_fit_in_the_bag] Render the quote and
  the paid failure at 768 × 480. Confirm through the displayed control and check the rendered
  update after the server outcome changes the grade.
- [check: equipment_degree_loop_over_tcp] Acquire the proposed supplies through reserved pickups, then
  refine, socket, wear to zero and repair over real sockets. Assert the owner's views and outcomes,
  the observer's public events and a same-seed replay.
- [check: equipment_wear_preserves_the_ranged_trace_budget] Reuse the milestone 25 20-second,
  100-client ranged workload and direct and conditioned links (150 ms round trip, 20 ms jitter
  and 2% loss). Give trace weapons enough initial condition to complete the interval with
  guaranteed wear, and leave them at grade zero with empty sockets. This exercises the private
  update on every accepted release while preserving the milestone 25 workload.
  Match authoritative outcomes, release and terminal counts and final owner inventory across
  the two links. Report those counts and the length-prefixed private update bytes and maxima
  per client beside milestone 25's 1,539 releases, 1,539 terminal results and 9,843 B/s.
  The maximum average stays within 10,000 B/s per client.
- [owner] Inspect both localized bag states and both clients' offscreen encounter captures.
  Judge whether the costs, chances, downgrade preview, failed refine, installed gem, broken state,
  denied attack and restored weapon are readable under the selected policies.
  Review the current-machine release stress report with an open and a closed bag.

## Tests

- **`cargo xtask check`**. Data schema validation, instance transfer and stat derivation, attacks and
  projectile lifecycle, atomic actions and exact audit events, protocol bounds and decoder coverage,
  localized view and command routing tests, and the real-socket encounter and deterministic replay above.
- **`cargo xtask accept`**. Run the existing suite for the shared renderer and inventory UI. The milestone
  reuses the existing GPU acceptance suite. Record two-client offscreen captures and an event transcript for
  the owner check, and the release stress report with hardware and valid samples.
- **Two-client evidence**. Run `tools/offline-rust.sh cargo xtask cook`,
  `tools/offline-rust.sh cargo build -p rol-infrastructure` and
  `tools/offline-rust.sh cargo test -p rol-client live_review_equipment_degree -- --ignored --nocapture`.
  The captures, server log and transcript are written to `target/live-review/equipment-degree-<pid>/`.
  The compact scripted failure and quote are written by the GPU test to
  `target/live-review/refinement-downgrade/`. The real-socket traffic trace goes to
  `target/end-to-end/ranged-traffic.txt`.

## New concepts

- **Wear resistance and remaining condition**. An authored chance controls how often combat spends the
  instance's remaining uses, and zero condition feeds the broken-hand rules.
- **Refinement schedule and gem socket**. Grade rows define total bonuses, attempt costs, chances and
  grade loss on failure. A socket
  stores one compatible gem, with its own authored contribution to effective stats.
- **Repair and atomic spending**. How the player exchanges supplies or coins for a change to one owned item.
- **One revision across an attack's inventory changes**. How the private view advances through wear, ammo and
  effective stats without showing part of the result.

## Notes for the plan

- Milestone 30 owns durable storage and persistent transaction auditing for equipment instance state.
- Milestone 31 owns NPC access and the production economy around repair. Revisit production wear, armor,
  gem catalog and grade risks when their gameplay and economy are designed.
