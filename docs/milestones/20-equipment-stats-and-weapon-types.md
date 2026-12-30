# Milestone 20: Equipment stats and weapon types

Status: Draft

## Goal

Fight the existing monsters with an empty hand and with the first weapons. Pick up, equip,
replace and remove a weapon through the current bag. The choice changes the server's attack
power, strike interval and reach for both starting profiles. The owner can compare the result
in the current HUD and a second client sees the equipment and the corresponding attack cue.

## Scope

This draft describes the recommended slice. The approved spec will incorporate the owner's
answers to D1–D11, including the fixture data. See the
[roadmap](../PLAN.md#phase-4-looking-like-a-game) and [milestone 19](19-attributes-combat-formulas.md).

Today `rol-data` reads `items.ron` with one main-hand item and no stats. The waystaff follows
the drop reservation, and the bag has eight slots. The infrastructure derives a `CombatProfile`
from primaries and the player table and passes it to `PlayerFactory`. `Combat` owns current
health and the next strike tick.
`Player::equip` and `unequip` change inventory, and `Space` publishes the revision and public
appearance. In the client catalog the empty hand and the waystaff both bind the existing
`Attack` clip and `impact` marker. The current strike message carries identities, tick and
outcome. Its animation is selected from the appearance present when the client consumes
the cue.

1. **Equipment data and initial roster.** Extend the versioned item data with the approved
   weapon families, intrinsic attack, base period, speed index, edge reach and item bonuses
   (D1–D5, D8–D9). Validate references and authored field bounds in `rol-data`, with
   diagnostics identifying the offending file, row and field. Version each table whose
   schema changes and keep authored values and references in the gameplay hash. The existing
   drop schema already supports a guaranteed item reference. Exercise the empty hand,
   the existing waystaff and a contrasting weapon. Give each equipped item a distinct
   appearance and localized name using the existing hand socket, catalog and cooking paths.
   Record source and license for any new asset. Reuse the existing crates and dependencies.
2. **Authoritative composition.** The combat context in `rol-server` composes the approved
   effective values from primaries, the empty-hand or weapon inputs and equipped bonuses.
   Validate effective results and representation bounds in the domain. At startup, the
   infrastructure checks the supported combinations and reports the source file, profile
   and item when an effective result is outside the approved bounds.
   The `Player` applies the resulting profile as part of a successful equip, replacement or
   unequip. The inventory transition and effective stats take effect together before the
   command completes. The previous item keeps its own identity in the vacated slot. Errors
   leave the inventory revision, effective profile and combat state intact. Use the existing
   item movement audit and keep eligibility denials in domain vocabulary. Preserve current
   vitality, movement speed and skill rules in the recommended slice.
3. **Melee timing and reach.** Use the effective profile for the next eligible strike and one
   center-to-center reach threshold for approach, facing and resolution. The change in profile
   is visible before the combat step of its applied tick. Use D5–D6 to define what happens to
   the in-flight deadline and approach. In the recommended slice, invalidate the cached
   melee route when reach changes so the next approach checks the new limit even if the
   target was stationary. Continue the seeded miss, hit and critical resolution
   of milestone 19 with the approved inputs. Ground Burst follows its own cast and damage
   path.
4. **Attack presentation.** The infrastructure projects the cues needed by D7. In the
   recommended slice, a ticked result carries or resolves the attack's visual binding and
   timing for the strike that actually occurred. Test a weapon replacement at the same tick
   and an earlier result presented after a later equipment change. `app` schedules the result
   on the existing combat clock, `scene` retains the selected clip and authored marker
   through recovery, and the renderer receives extracted poses and meshes. Apply the
   visible attachment policy in D11. A miss releases recovery without defender
   contact. Version and test any wire layout changes. Keep item instances private to the owner.
5. **Playable comparison.** Use the existing encounter and localized bag and hand panel for
   acquisition and swap. Show the owner the approved comparison values (D10). Exercise Strength
   and Mobility, the empty-hand baseline and each equipped weapon in the same encounter.
   Retain the existing 200-character and 50-effect workload for comparison. Exercise the
   new equipment in the scripted combat view and conditioned trace. Record the traffic and
   frame costs beside milestone 19's measurements.

## Out of scope

- Class, level, experience and allocation systems (21), learned passive modifiers (22), and
  magical mitigation, resources, buffs and statuses (23).
- Ranged basic attacks, native projectiles, ammo consumption, line of sight and lag compensation
  (24). Weapon family, melee or projectile delivery, and damage category can be decided separately.
- Consumables, stacks and wider inventory (25), durability, refining and gems (26), and persistence,
  new economy sources beyond the approved encounter drops, crafting and shops.
- Weapon rigs on additional sockets, other body parts, a general UI toolkit and a rendering rewrite.
  A proposal that needs any of those must identify the scope change for approval.

## Reference behavior verified during drafting

The review inspected the versioned `roseonline-like` tree at `b807897dc`.
The fixture values and the assets for this milestone are rol-v2's own.

- `WeaponStatFormula` loads one formula per `WeaponType`. The configured sword uses a Strength
  term. Staff and wand use different inputs. Bow and crossbow mix Dexterity and Strength while
  Sense participates in their weapon scaling. The formula can also include level and ammo
  quality. The current rol-v2 damage resolution already accepts effective attack and defence.
- `PlayerAttributeCalculator` gives the unarmed hand its own reach and speed inputs. The
  reference's base attack coefficients are zero and its unarmed branch contributes only
  range and speed, so it does not supply the proposed rol-v2 unarmed Strength attack term.
  `Player::getBaseAttackDuration` looks up the configured duration for the weapon family or empty
  hand, using values sourced from its clips. The reference client scales playback using the
  speed index and times presentation on the clip event. Its separate swing accumulator differs from rol-v2's existing absolute strike deadline.
- `Player::getDamageType` reads the item's declared type, and `ItemDefinitions` declares magical
  staff rows. The reference's wand has a projectile path. Those examples separate damage,
  delivery and equipment eligibility. In rol-v2 the current waystaff is a visual main-hand item
  and the approved melee fixture is physical.

## Decisions needed before starting

- **D1. Initial slots and defence** [open]. Which slots enter this playable slice? One option
  keeps MainHand and enables a weapon's combat stats. Another adds one defensive slot and an
  item that changes physical defence. A wider slot list needs a compatible bag layout and
  explicit slot and two-handed rules. The roadmap leaves the full slot set open.
  - **Recommendation**. Keep MainHand and the eight-slot bag for this milestone. Keep player
    physical defence from Strength and cover a distinct authored attack bonus on at least
    one weapon. Reserve armour slots and their defence bonuses for a later owner decision.
  - **Expert view**: Keep. The reference supports 13 positions and its off-hand rules constrain
    two-handed weapons in both directions. Armour and some off-hand items add defence. The two
    rol-v2 profiles already have different physical defence, 6 and 4, so the comparison can use
    MainHand without adding another slot, acquisition path or display.
  - **Owner's choice**: pending.
- **D2. Weapon roster, appearance and source** [open]. Choose which physical weapon families
  the first build includes and how players obtain examples. Options include keeping the
  existing waystaff and adding one contrasting melee blade, or selecting another pair from the
  roadmap. Existing drops, a fixture grant or initial inventory have different economy and
  play-test paths. What kind of basic attack should the waystaff perform now?
  - **Recommendation**. Use a physical waystaff and one original light blade with the current
    hand socket. Keep the guaranteed staff on the retaliating kind and, for this encounter,
    give the aggressive kind its own guaranteed blade through the existing drop path. Keep
    both coin rolls and the current reservation and expiry. Review a magical weapon when a
    damage and mitigation rule can exercise it.
  - **Expert view**: Keep. The existing loot path can add a guaranteed item to the aggressive kind
    and apply the established contribution, reservation and expiry rules. A physical waystaff and
    a light blade can exercise reach and cadence through one socket. The reference's magical
    short-range staff and projectile wand motivate a later damage and delivery decision.
  - **Owner's choice**: pending.
- **D3. Base attack, attribute contributions and equipment bonuses** [open]. Specify the empty
  hand's attack and the formula for every selected family. A weapon can add to one universal
  Strength formula, replace its offensive inputs with family-specific inputs, or use an approved
  multi-attribute formula. Choose which bonuses are authored separately from intrinsic weapon
  stats and their combination order, including rounding.
  - **Recommendation**. Keep the empty hand at `10 + floor(Strength / 2)`. Compute a weapon's
    attack as its authored base plus one half of the family's primary rounded down, plus an
    integer flat attack bonus. Use Strength for the waystaff and Dexterity for the light blade
    so the two profiles show a different result with the same item. Calculate once when the
    equipped state changes. Use tested integer bounds and defer percentage and cross-slot modifiers.
  - **Expert view**: Keep. The reference sword scales with Strength, the staff uses Intelligence
    and Sense, and bows use Dexterity, Strength and Sense with level and ammunition terms. The
    rol-v2 empty-hand baseline gives a useful control. One primary per family and an explicit flat
    bonus expose the profile differences and leave room for later grade, gems and passives without
    a general modifier engine.
  - **Owner's choice**: pending.
- **D4. Accuracy and eligibility to resolve physical melee** [open]. The current chance compares
  the player's Concentration with the target's dodge. Weapon accuracy could add a flat hit
  modifier now or be chosen with level accuracy in 21. Magical melee could require a separate
  rule or stay with the resistance work in 23. Neither the current player's level nor magical
  resistance is available for a meaningful rule.
  - **Recommendation**. Keep the current hit, dodge, critical and mitigation formulas and
    resolve both recommended weapons as physical melee. Revisit weapon accuracy with the
    level terms and magic with the damage categories that can be exercised.
  - **Expert view**: Keep. The reference's armed accuracy includes quality, grade and durability,
    and its PvE resolution uses level. Magic uses resistance and part of physical defence.
    Rol-v2's two profiles already have distinct accuracy of 84% and 86% in this encounter. Keep
    the current physical path and separate Ground Burst damage while accuracy and magic get their
    own supported inputs.
  - **Owner's choice**: pending.
- **D5. Cadence inputs and primary scaling** [open]. Choose whether each weapon supplies both
  base milliseconds and the speed index, modifies the empty-hand duration, or combines either
  with a primary. The existing tick conversion uses the index floor of 30 and upward rounding.
  The approved index range, base period range and rounding order are part of this decision.
  Choose whether to accept only a narrow authored range around the opening encounter or
  specify a wider supported range and exercise the resulting clip timings at both ends.
  - **Recommendation**. Author the base duration and index in the empty-hand or equipped weapon
    data. Reuse the milestone 19 conversion after composing the inputs. Leave the index at 100
    for the first content examples and give the weapons distinct base periods. Test non-100
    rounding at the existing index 84 example, and keep primary contributions optional for a
    later progression rule. For the narrow range, consider base periods of 800–1,200 ms
    and speed indices of 84–100, inclusive. These inputs give effective intervals of
    16–29 ticks. The fixture choices and bounds need approval.
  - **Expert view**: Keep. The reference authors base durations and scales both interval and
    playback by the speed index. Rol-v2 already rounds the result up to 50 ms ticks. Keep authored
    values for both inputs and exercise rounding away from 100. Choose authored index, base period
    and effective interval bounds explicitly. The floor of 30 alone does not define which rows the
    table should accept.
  - **Owner's choice**: pending.
- **D6. Reach and a weapon swap during combat** [open]. Choose how a weapon and any primary
  change edge reach. Decide whether an already scheduled strike keeps its original deadline,
  keeps a proportion of remaining time, or changes at a combat boundary. Decide whether a
  successful swap keeps the current target and how the approach responds when it is suddenly
  inside or outside range. If combat can deny a swap, state the exact condition.
  - **Recommendation**. Use the authored edge reach for the current weapon or empty hand and
    add both body radii. Keep primary reach scaling for a rule that needs it. Preserve the
    already scheduled tick and the target on a legal swap. Re-evaluate pursuit using the new
    reach before resolving a strike. An eligible attempt then sets its next deadline using
    the new interval. This keeps a swap from bypassing the wait or clearing the action.
  - **Expert view**: Keep with route invalidation. Retain the absolute deadline and use the new
    interval after a valid attempt, including a miss. Out-of-range ticks spend no attempt. The
    chase caches an aim and waits five ticks between route changes. When reach changes, discard
    only the cached melee approach so a stationary target can be approached or stopped at the new
    reach in either direction. Keep the pickup approach independent.
  - **Owner's choice**: pending.
- **D7. Attack motion and timing after an equipment change** [open]. Choose how to match clip
  duration to attack cadence, and how a queued result stays associated with its weapon
  through a same-tick swap or a late presentation. Options include scaling the compatible
  clip from the effective interval and pinning a small attack presentation snapshot, or
  authoring separate fixed cadence clips and associating each result with a ticked equipment
  history. Both must land a hit at the authored impact and recover cleanly after a miss.
  Decide which motion takes priority if a new wind-up overlaps the previous recovery.
  With the candidate timings, a blade strike at 0.00 s can recover through 0.44 s, while
  a following waystaff strike at 0.80 s would start its wind-up around 0.27 s. Options
  include ending the old recovery at the new wind-up or choosing clip timing that avoids
  the overlap. In either case, preserve the authoritative impact ticks.
  - **Recommendation**. Start from the current compatible clip and marker for each style.
    Scale playback to the effective, tick-rounded duration. Pin the visual binding and duration
    to the server's resolved strike so later appearance changes apply to later strokes. Retain
    the existing late-impact behavior and exercise consecutive attempts. Keep asset keys and
    marker names in the client catalog. Additional clips can use the same binding when authored.
  - **Expert view**: Reframe. Carry an opaque visual ID and effective interval in ticks with the
    resolved strike. Preserve that binding through wind-up, impact and recovery. The live client
    looks up current equipment at both event and frame time, the adapter sends equipment changes
    after strikes in the event batch, and new appearance carries final state. When a faster
    previous deadline overlaps the next weapon's wind-up with its recovery, allow the next
    authorized wind-up to end that recovery. Keep the contact tick and the existing late marker
    behavior. Use visibly distinct test bindings to catch incorrect association when production
    clips are shared.
  - **Owner's choice**: pending.
- **D8. Requirements for equipping** [open]. The player already needs to be alive, out of a
  cast and in possession of the instance. The table admits only MainHand equipment today,
  so slot compatibility is guaranteed by the data. Choose any minimum primary
  requirement or further action restrictions in the first encounter. Job and level
  requirements need the progression rules of milestone 21.
  - **Recommendation**. Preserve the current legality and add no new stat gate to the three
    comparison cases. Start both profiles able to equip either fixture weapon. If a minimum
    primary is selected, refuse the equip by name before changing either the bag or combat state.
  - **Expert view**: Keep. The reference checks inventory, position, hand occupancy, level, class
    and stats. Rol-v2 checks life, cast and possession, with MainHand ensured by the table. Both
    profiles should equip both fixture weapons. Keep full-bag replacement and the free-slot
    requirement for unequip. Revisit level, job and primary requirements alongside progression.
  - **Owner's choice**: pending.
- **D9. First encounter numbers** [open]. Approve the authored values and arithmetic bounds for
  each supported row and the empty hand. Comparisons need cases in which the effective power,
  interval and reach actually differ. Choose an authoring envelope around the candidate
  rows or approve a wider one with examples at its extremes. The following values and
  bounds are candidates for the owner's approval.
  - **Recommendation**. Retain the empty hand at base attack 10, base 1,000 ms, index 100 and
    edge reach 2.0 m. Try the waystaff at base attack 13, flat attack bonus +1, base 1,200 ms,
    index 100 and edge reach 2.4 m. Try the light blade at base attack 9, flat attack bonus +2,
    base 800 ms, index 100 and edge reach 1.6 m. With D3, Strength and Mobility would produce
    effective attacks of 16/14 empty-handed, 20/18 with a waystaff, and 15/16 with the blade.
    The candidate deadlines are spaced 20/24/16 ticks. Against either existing monster the
    center thresholds are 2.6/3.0/2.2 m. These values create visible differences without
    changing the monsters or the Ground Burst numbers. For the narrow envelope, consider
    base attack 9–13, flat attack bonus 0–2 and finite edge reach 1.6–2.4 m, all inclusive.
    With the two current profiles and D3's formulas, accept effective attack 13–21. D5
    supplies candidate timing limits. Review the approved bounds, roundings and feel in
    the two-profile comparison.
  - **Expert view**: Keep for the owner's play review. The stated values are arithmetically
    consistent. At continuous reach before clipping damage to remaining health, the candidate
    damage per second is 8.71/10.15/9.80 for Strength and 7.17/8.96/11.20 for Mobility, in the
    order empty hand, waystaff and blade. The blade gains cadence and costs approach distance, so
    attack power alone would miss the trade-off.
  - **Owner's choice**: pending.
- **D10. Owner feedback and observer data** [open]. Choose how players compare a selected item and
  the equipped profile. Options include a compact current-stat line within the existing bag and
  hand panel, a stored item preview with projected values, or a developer-only readout plus
  the visible combat cues. Decide which private values the server sends and their consistency
  with the inventory revision.
  - **Recommendation**. Show a localized compact line with authoritative attack power, interval
    and edge reach for the current hand. Carry the comparison stats with the owner's inventory
    revision so a refused swap or late snapshot cannot show the wrong weapon's values. Keep
    public equipment messages limited to appearance and whatever timing is needed to play an
    observed strike. Revisit projected item tooltips with a larger equipment UI.
  - **Expert view**: Keep. Capture the effective attack, interval and edge reach in the same
    private snapshot and revision as the equipped instance, including the initial revision. When
    two swaps share a tick, an intermediate revision must still carry its own stats. Public
    appearance and strike playback need their own data. A fuller character sheet and item previews
    can wait for a larger equipment interface.
  - **Owner's choice**: pending.

- **D11. Held mesh during a late or interrupted strike** [open] (raised by expert review). A
  snapshotted binding can play a strike whose weapon is no longer equipped when the cue
  arrives. Keep the currently equipped mesh while playing the strike's original motion, or
  show the strike's original mesh through its recovery and then restore the authoritative
  appearance. Define what an interrupt or a subsequent swing does if the mesh is temporarily
  overridden.
  - **Recommendation**. Keep the current mesh on the hand and keep the strike's binding and
    cadence through the allowed recovery. This preserves the visible equipment timeline.
    Review the pose with a late swap in two windows.
  - **Expert view**: Keep the current public attachment during a late strike and retain the old
    strike's motion binding and impact timing. This can briefly show a new weapon with the
    previous motion. If mesh-to-strike correspondence is required instead, snapshot the mesh as
    well, limit the override to the active pose and cover interruption and resumption of the
    authoritative appearance.
  - **Owner's choice**: pending.

## Acceptance criteria

- Approved fixture rows load at their declared schemas. Invalid type, incompatible slot,
  unsupported numeric bounds, broken references and missing assets fail at the appropriate
  table or catalog boundary. A change to an authored combat value changes the handshake hash.
  [check: item data, combat bounds, content links and handshake tests]
- Formula tests pin attack, defence, interval rounding and both edge and center reach for
  Strength and Mobility in every approved hand configuration. The unchanged skill and
  monster fixtures retain their behavior. [check: combat composition and skill regression tests]
- Pickup, replacement, unequip, refusal and departure preserve the agreed item identities,
  ownership, audit events and inventory revisions. A successful change exposes its effective
  values at the applied tick. A failed change leaves all those values intact. Two successful
  changes at the same tick carry each snapshot's own effective values and revision. An accepted
  swap while wounded preserves current health, and death and respawn preserve the equipped
  instance and its effective profile under the existing recovery rules.
  [check: player inventory transactions and real-socket owner snapshot tests]
- A clocked fixture verifies reach just inside, at and outside the limits. Change the weapon
  while approaching and between two eligible strikes. Validate same-tick ordering, exact
  deadlines, continuity of the target and the next strike's approved profile. Record exact
  ordered outcomes for matching seeds and applied command ticks.
  [check: server pursuit, cadence and deterministic combat replay tests]
- Two real-socket clients see the same outcomes and appearance through a weapon change, late
  delivery and entry into view. A new connection receives the current appearance at welcome.
  An existing connection that first sees the actor on a strike tick receives its appearance and that
  tick's eligible result. Private inventory and comparison fields reach the owner only.
  Round-trip changed messages, pin their bytes and run decoder fuzzing if the layout changes.
  Repeat the established conditioned encounter for traffic and outcome comparison.
  [check: equipment protocol, audience and conditioned combat trace tests]
- The scripted client timeline plays the right binding and effective cadence across a change.
  Same-tick and late outcomes retain their approved animation association, exercised with
  distinct bindings in the test rig. Each authored player binding resolves on the player rig.
  Exercise two timed strikes with a fast-to-slow swap where the new wind-up overlaps the
  preceding recovery. Verify the exact marker ticks, one contact per landed result and
  the approved attachment during a late result under D7 and D11. Miss recovery and contact are distinguishable. English and Brazilian Portuguese labels
  render the approved numbers.
  [check: client animation timing, local HUD and combat timeline tests]
- Script equip, replacement and unequip. Probe the two distinct attachments at the projected
  hand socket as each weapon is equipped, and the empty hand after unequip. Probe feedback at the
  projected defender when the impact tick is shown and read the owner comparison in the
  panel after its revision changes. Include a late strike after a swap under D11. Preserve
  the existing skinning, Ground Burst and melee outcome captures.
  [accept: acceptance_equipped_weapons_present_authoritative_melee]
- In two windows, acquire each approved weapon, compare it with the empty hand, replace it
  during pursuit and fight with both profiles. Judge the feel of timing, reach and the readability
  of the panel. Cast Ground Burst and observe the remote appearance. Run the release scene at
  both crowd zooms on the M1 Pro and compare valid samples with milestone 19.
  [owner]

## Tests

- `cargo xtask check` covers the exact approved fixture calculations, inventory and denial
  transitions, deadline and reach boundaries, table references, wire and audience rules,
  conditioned sockets, playback and localized glyphs. Add a regression for a late strike
  whose attacker already appears with a different weapon. Extend
  `switching_targets_and_walking_preserve_the_next_strike_tick` with the approved swap rule.
  If the wire layout changes in D7 or D10, update the recorded assertions in
  `melee_outcomes_encode_to_their_recorded_bytes` and extend
  `cast_phases_owner_inventory_and_appearance_round_trip_within_bounds` for the revised
  owner snapshot and public appearance. Record the reason for changed expectations.
- `cargo xtask accept` probes the hand, the defender and the owner's comparison in
  `acceptance_equipped_weapons_present_authoritative_melee`.
- `cargo xtask stress` retains the current release workload and records the adapter and valid
  timestamps. Compare CPU, scene, bloom and whole-frame times at the two crowd zooms and capture
  any cost of the approved equipment presentation in the combat view.

## New concepts

- **Equipment definition and instance.** The definition supplies the authored weapon stats.
  The instance keeps its identity as it moves from the ground to bag to hand.
- **Combat profile composition.** The server combines the starting primaries, weapon values
  and bonuses into the effective values used for a strike. A swap updates the inputs once.
- **Scheduled strike deadline.** The server's absolute tick controls the next eligible attempt.
  This deadline and the interval used to schedule the following attempt can differ after a swap.
- **Weapon family, attack presentation and damage category.** A family determines how the item
  contributes to the rules. The clip and marker shape the visible motion, and delivery and
  mitigation can evolve separately.
- **Revisioned comparison data.** The owner sees inventory and effective stats from the same
  accepted state, including after an equip denial or a delayed message.

## Notes for the plan

- In milestone 21, use the selected composition rule to decide level, job and primary
  requirements, attribute allocation and the effect of recalculation on combat state.
- In 22–23, decide the order of passive and timed bonuses, which effects vary by weapon
  family, and magical mitigation. Review expiry and recalculation alongside active deadlines.
- In 24, decide the ranged families, ammo inputs and delivery, including whether pistols, dual
  guns or wand projectiles belong. Keep weapon family, damage category, hand occupancy and
  delivery as separate decisions when those mechanics need them.
- In 26, compose refining, gems, grade and wear with the selected item/stat boundary. Schedule
  the remaining equipment slots, armour, off-hand restrictions and item tooltips when their
  mechanics and presentation are chosen.
