# Milestone 26: Equipment degree: durability, refining and gems

Status: Draft

## Goal

In the existing encounter, pick up a weapon, compare its condition and upgrades in the bag,
refine it and install a gem from encounter loot. Wear it down through combat, see what breaks,
and repair the same instance. Compare its effective stats and its behavior before and after repair.

## Scope

D1–D6 propose the rules and fixture for the owner's decision. The scope builds on
[equipment](20-equipment-stats-and-weapon-types.md), [eligibility](21-progression.md),
[passives](22-passive-skills.md), [timed modifiers](23-active-skills-and-statuses.md),
[projectiles](24-ranged-combat-and-projectiles.md) and [inventory](25-consumables-stacking-and-inventory-breadth.md).

1. **Item state.** Keep identity, current durability, refinement grade and installed gem on
   each weapon instance through its existing drop, pickup, bag and main-hand lifecycle.
   Store maximum durability, grade effects and costs, socket availability, gem effects and
   fixture sources in validated, versioned data. Keep the values and rules in `rol-server::item`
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
   any mutation. Spend the selected material, gem or coins and update the same item atomically.
   Refusals preserve the item, supplies, wallet, derived stats and inventory revision. Record
   the player, instance, tick, previous and resulting values, and the exact spent resource on
   accepted refine, socket and repair operations. Translate these events to the existing inventory
   audit log through `rol-infrastructure`.
4. **Owner updates and UI.** Extend the versioned `rol-protocol` inventory and table handshake.
   Ordinary wear uses a bounded private update. Ranged ammo and durability changes share one
   revision and become visible together. A break or repair presents effective values, passive
   activation and the updated item together. The private repair result also pairs the committed
   wallet balance with the repaired item. Reuse the localized `B` panel, request correlation
   and existing public attack, equipment and movement cues. `app` dispatches intents and `ui`
   displays server results. The renderer receives extracted draw data through its existing API.
5. **Verification.** Exercise the upgrade loop through real sockets and the opt-in two-client
   playthrough, with direct and conditioned links. Instrument the private update cost under
   comparable basic-attack load and record current-machine release stress samples with a populated
   bag open and closed. Reuse existing content, render paths and dependencies.

## Out of scope

- Armor, off-hand equipment, armor wear, a death penalty, advanced gem families and production item balance.
- Durable storage and persistent economy audits (milestone 30), NPC repair services, shops and trading
  (milestone 31). Any later craft, gem removal, or grade-risk system requires its own rules.
- New weapons or monsters, upgrade-specific world effects and a general UI toolkit.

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
- The local `rose-assets/rose-offline` implements weapon wear in `command_system.rs` and
  `item_life_system.rs`, initial drop life in `drop_table.rs`, additional skill wear in
  `skill_effect_system.rs`, and NPC repair in `game_server_system.rs` (`RepairItemUsingNpc`).
  The draft uses a smaller player-operated loop to make the state transitions observable.
- `PlayerEquipment::socketGem` and `unsocketGemToInventory` check socket and inventory state in
  the Java reference. The first rol-v2 fixture below proposes original values and an insertion-only
  socket operation. It uses the existing `ItemInstance` in `rol-server::item`, whose current fields
  hold identity and an authored equipment value.

## Decisions needed before starting

- **D1. Wear, initial condition and pacing** [open]. Choose deterministic wear per accepted basic
  attack or seeded chance as in the reference. Decide whether drops start full or worn and whether
  death affects condition.
  - **Drafter's recommendation**. Give the five existing weapons 24 durability points each in the
    fixture, authored per definition and full on drop. Spend one on each melee attempt that resolves
    or each ranged attack that releases, including misses. A denied or unreleased attack, a skill,
    receiving damage and death spend none. Respawn preserves the condition. The attack that spends
    the last point uses the stats from the start of that attempt. A test data set can shorten the
    scripted breakage segment while exercising the same rule.
  - **Expert view**. Keep. iROSE emits wear after checking ammunition and before resolving damage.
    It rolls the loss and initial drop life, and some damaging skills also wear the weapon.
    Deterministic basic-only wear and full drops make the first loop observable. Capture the
    last attack's presentation on hit and miss, and test a lethal break and the last loaded round.
  - **Synthesis**. Use full starting condition and one point per accepted basic attack. The player
    can predict remaining uses from the inventory display, and server replays can isolate breakage
    without changing the combat random stream. Exercise the shipped 24-point policy in the
    playthrough and use shorter test data for focused boundary cases.
  - **Owner's choice**. Pending.
- **D2. Broken main hand and stat composition** [open]. Choose whether the weapon stays visible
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
    Positive durability gates usability without scaling stats. Grade adds attack, the selected gem
    adds hit, and the existing hit formula and dodge inputs stay as authored.
  - **Owner's choice**. Pending.
- **D3. Refining costs, grades and risk** [open]. Choose guaranteed grades for this fixture or an
  attempt with a success chance, cost on failure, downgrade or destruction rules.
  - **Drafter's recommendation**. Start at +0, cap the fixture at +3 and add 2 attack per grade
    before passives. Each successful step consumes the destination grade in units of the existing
    resin, renewable from the Trail Bow encounter's loot. A grade at cap, insufficient resin, a
    broken weapon or an invalid request denies the operation. An owned item can be refined from
    the bag or main hand while alive and out of a cast. Author and validate the grade schedule.
    Keep the base hand validation of 13–24 attack. Lift the effective ceilings by the maximum
    +6 refinement bonus, from 28 to 34 before ammunition and from 29 to 35 with it. At level 5,
    a Strength origin with eight Strength purchases and Firm Grip rank 2 has 28 attack with a
    +0 waystaff and 34 with that waystaff at +3. Validate reachable profiles against the composed
    bounds during startup.
  - **Expert view**. Reframe. Java reads absolute grade bonuses from +0 to +9. The local iROSE
    protocol names an upgrade request, and its inspected server has no corresponding upgrade
    implementation. The guaranteed +0 to +3 proposal demonstrates progression with two Trail Bow
    kills supplying the six resin. The +2 per grade needs explicit adjusted attack bounds and
    startup validation across reachable classes, primaries, passives, grades and ammunition.
  - **Synthesis**. Use guaranteed grades, with +2 attack and 1, 2 or 3 resin charges. The player
    advances by one grade and the server spends the required resin from the bag in slot order.
    Preserve the base-hand bounds and validate the upgraded ceiling so a legal refine cannot
    prevent a later legal purchase. The previous 29 with ammunition can reach 35 at grade +3.
  - **Owner's choice**. Pending.
- **D4. Socket count, gem effect and source** [open]. Decide whether to start with empty sockets
  declared on weapon definitions or add an operation to create them. Choose what the first gem
  modifies, its source, and whether installation can be reversed.
  - **Drafter's recommendation**. Declare one socket on each fixture weapon and support definitions
    with zero. A guaranteed gem drop from the Field Crossbow encounter adds one stackable original
    gem, capped at 10 per stack. Installing one unit grants +2 hit while the weapon contributes
    stats. An occupied or absent socket or a broken weapon refuses the action. Installation follows
    the same ownership and player-state rules as refining. Defer removal and replacement.
  - **Expert view**. Keep. The Java request resolves a typed gem, checks inventory and the socket,
    and consumes a gem on success. It also supports removal. The crossbow table currently has one
    supply and can hold a second within the existing limit. Verify +2 hit with a boundary roll
    outside the contact clamp and by reading the effective number.
  - **Synthesis**. Use a single empty socket and a single renewable gem. On installation, consume
    one unit from the displayed gem stack and store its definition on the instance. Keep the
    socket occupied across swaps, break and repair. Show the gem name and the permanent choice in
    the confirmation. Refining raises attack, and the gem changes the separate contact input.
  - **Owner's choice**. Pending.
- **D5. Repair access and the coin sink** [open]. Choose a player action in the bag for the first
  playable loop, a material-based field repair, or defer player repair to NPC services in milestone 31.
  - **Drafter's recommendation**. Offer a temporary repair action on an owned weapon in the bag or
    main hand while alive and out of a cast. Restore it to full for one coin per six missing points,
    rounded up. Author the rate and show the server's quote before confirmation. Repair preserves
    grade and gem, refuses full condition and insufficient coins, and can restore a broken instance.
    Coins come from the encounter's existing pickups. The future NPC can call the same domain rule.
  - **Expert view**. Keep with one coherent result. iROSE validates NPC access and sends the
    repaired item and balance together. Rol-v2's current `MoneyChanged` passes through the delayed
    combat queue, so use one private result for the updated wallet and item. Keep the access policy
    separable from repair. A fully broken fixture weapon costs four coins.
  - **Synthesis**. Use the bag to show the loop now. Validate the confirmed price at execution and
    apply the coin debit and full restoration as one operation. The playthrough earns the needed
    coins from legal pickups. A player who runs short can unequip, swap or use skills to earn more.
  - **Owner's choice**. Pending.
- **D6. Inventory interaction and visibility** [open]. Choose a detail area in the existing bag
  or a separate equipment panel. Decide how much information other players receive.
  - **Drafter's recommendation**. Extend the localized bag detail with current and maximum condition,
    broken status, grade, socket or gem, and the action costs. Show the equipped hand's effective
    stats from the authoritative snapshot. Show a selected bag item's state and authored upgrade
    bonuses. Reuse selection and confirmation
    patterns for spending. Send an instance identity and the relevant expected target and input state
    on confirmation, so a stale gesture cannot spend resources on a different item or at a different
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
    deadline. One confirmation issues one request and consumes its panel gesture.
  - **Owner's choice**. Pending.

## Acceptance criteria

- [check: equipment_instance_state_survives_inventory_moves] The initial values are authored, and
  the same id, condition, grade and socket survive pickup, equip, swap, unequip and legal respawn.
  A second item of the same definition has its own state. Invalid durability, grade, effect,
  cost and supply references fail table loading.
- [check: accepted_attempts_spend_equipment_wear_once] Compare melee hit and miss, accepted
  ranged release, denial due to empty ammo or terrain, skill use, incoming damage and death.
  The last attack uses pre-break stats and presentation. Its projectile can still finish under the
  existing arrival rules. Test a lethal and missed final strike, and a last round that also
  breaks the ranged weapon. Later basic attacks obey the selected broken-hand policy.
- [check: equipment_degree_composes_with_eligibility_and_modifiers] Assert worked examples for an
  eligible hand with refinement and an installed gem, skill requirements and weapon-family passives,
  an active temporary modifier, ammo, a broken hand and repair. Check attack timing, movement effects,
  and the unarmed or unaffected values under the chosen rules. Check the +2 hit at a known
  contact boundary outside either clamp. Validate both origins at their reachable maximum grades.
  A broken equipped weapon still prevents an incompatible promotion, and an eligible repaired
  weapon resumes contributing its existing upgrades and scoped passives.
- [check: item_upgrades_and_repair_are_atomic] Assert each accepted operation's exact inventory,
  wallet and audit event. Stale target or quote, bad input, cap, occupied socket, dead or casting
  player and insufficient resources preserve state and emit no success event. A broken weapon repairs
  and reactivates its existing upgrades. Another instance of the same definition retains its own state.
- [check: equipment_state_round_trips_with_one_owner_revision] Table and protocol versions are
  checked. Round-trip the largest supported inventory, upgrade intent, refusal and per-attack update.
  Keep the largest encoded inventory snapshot within the existing 1,024-byte test budget.
  Extend the decoder fuzz coverage. A single ranged update applies the wear and ammo change together,
  and stale or invalid updates leave the client state intact. A repair presents the correct wallet
  and item together even with a queued coin pickup. Test a command and wear in the same tick.
  Observers receive no private item state.
- [check: equipment_actions_follow_the_displayed_item_and_quote] Verify English and Brazilian
  Portuguese labels, equipped effective stats, selected item details and the displayed costs.
  A captured panel gesture issues one action or cancels, with no world action. A relevant change
  invalidates a confirmation, and an unrelated change between press and release permits it.
- [check: equipment_degree_loop_over_tcp] Acquire the proposed supplies through reserved pickups, then
  refine, socket, wear to zero and repair over real sockets. Assert the owner's views and outcomes,
  the observer's public events and a same-seed replay.
- [check: equipment_wear_preserves_the_ranged_trace_budget] Reuse the milestone 25 20-second,
  100-client ranged workload and direct and conditioned links (150 ms round trip, 20 ms jitter
  and 2% loss). Keep weapons usable through the measurement so the shot counts are comparable.
  Match authoritative outcomes, release and terminal counts and final owner inventory across
  the two links. Report those counts and the length-prefixed private update bytes and maxima
  per client beside milestone 25's 1,539 releases, 1,539 terminal results and 9,843 B/s.
  The maximum average stays within 10,000 B/s per client.
- [owner] Inspect both localized bag states and both clients' offscreen encounter captures.
  Judge whether the costs, installed gem, broken state, denied attack and restored weapon are readable.
  Review the current-machine release stress report with an open and a closed bag.

## Tests

- **`cargo xtask check`**. Data schema validation, instance transfer and stat derivation, attacks and
  projectile lifecycle, atomic actions and exact audit events, protocol bounds and decoder coverage,
  localized view and command routing tests, and the real-socket encounter and deterministic replay above.
- **`cargo xtask accept`**. Run the existing suite for the shared renderer and inventory UI. This draft
  proposes no new GPU acceptance test. Record two-client offscreen captures and an event transcript for
  the owner check, and the release stress report with hardware and valid samples.

## New concepts

- **Durability and a broken weapon**. When an instance becomes unusable and how that transition feeds combat.
- **Refinement grade and gem socket**. Two independently stored upgrades that contribute to effective stats.
- **Repair and atomic spending**. How the player exchanges supplies or coins for a change to one owned item.
- **One revision across an attack's inventory changes**. How the private view advances through wear, ammo and
  effective stats without showing part of the result.

## Notes for the plan

- Milestone 30 owns durable storage and persistent transaction auditing for equipment instance state.
- Milestone 31 owns NPC access and the production economy around repair. Revisit production wear, armor,
  gem catalog and grade risks when their gameplay and economy are designed.
