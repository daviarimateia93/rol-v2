# Milestone 20: Equipment stats and weapon types

Status: Draft

## Goal

Fight the existing monsters with an empty hand and with the first weapons. Pick up, equip,
replace and remove a weapon through the current bag. The choice changes the server's attack
power, strike interval and reach for both starting profiles. The owner can compare the result
in the current HUD and a second client sees the equipment and the corresponding attack cue.

## Scope

This draft describes the recommended slice. The approved spec will incorporate the owner's
answers to D1–D10, including the fixture data. See the
[roadmap](../PLAN.md#phase-4-looking-like-a-game) and [milestone 19](19-attributes-combat-formulas.md).

Today `rol-data` reads `items.ron` with one main-hand item and no stats. The waystaff follows
the drop reservation, and the bag has eight slots. `PlayerFactory` creates a `CombatProfile`
from primaries and the player table. `Combat` owns current health and the next strike tick.
`Player::equip` and `unequip` change inventory, and `Space` publishes the revision and public
appearance. In the client catalog the empty hand and the waystaff both bind the existing
`Attack` clip and `impact` marker. The current strike message carries identities, tick and
outcome. Its animation is selected from the appearance present when the client consumes
the cue.

1. **Equipment data and initial roster.** Extend the versioned item data with the approved
   weapon families, intrinsic attack, base period, speed index, edge reach and item bonuses
   (D1–D5, D8–D9). Validate references, supported numeric ranges and composition bounds in
   `rol-data`, with diagnostics identifying the offending file, row and field. Version the
   changed tables individually and keep them in the gameplay hash. Exercise the empty hand,
   the existing waystaff and a contrasting weapon. Give each equipped item a distinct
   appearance and localized name using the existing hand socket, catalog and cooking paths.
   Record source and license for any new asset. Reuse the existing crates and dependencies.
2. **Authoritative composition.** The combat context in `rol-server` composes the approved
   effective values from primaries, the empty-hand or weapon inputs and equipped bonuses.
   The `Player` applies the resulting profile as part of a successful equip, replacement or
   unequip. The inventory transition and effective stats take effect together before the
   command completes. The previous item keeps its own identity in the vacated slot. Errors
   leave the inventory revision, effective profile and combat state intact. Use the existing
   item movement audit and keep eligibility denials in domain vocabulary. Preserve current
   vitality, movement speed and skill rules in the recommended slice.
3. **Melee timing and reach.** Use the effective profile for the next eligible strike and one
   center-to-center reach threshold for approach, facing and resolution. The change in profile
   is visible before the combat step of its applied tick. Use D5–D6 to define what happens to
   the in-flight deadline and approach. Continue the seeded miss, hit and critical resolution
   of milestone 19 with the approved inputs. Ground Burst follows its own cast and damage
   path.
4. **Attack presentation.** The infrastructure projects the cues needed by D7. In the
   recommended slice, a ticked result carries or resolves the attack's visual binding and
   timing for the strike that actually occurred. Test a weapon replacement at the same tick
   and an earlier result presented after a later equipment change. `app` schedules the result
   on the existing combat clock, `scene` plays the selected clip and authored marker, and the
   renderer receives extracted poses and meshes. A miss releases recovery without defender
   contact. Version and test any wire layout changes. Keep item instances private to the owner.
5. **Playable comparison.** Use the existing encounter and localized bag and hand panel for
   acquisition and swap. Show the owner the approved comparison values (D10). Exercise Strength
   and Mobility, the empty-hand baseline and each equipped weapon in the same encounter.
   Retain existing capture, stress and end-to-end paths. Record any effect on traffic and frame
   costs using the established fixtures.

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

The local `roseonline-like` reference at `b807897dc` is a design reference for these relationships.
The fixture values and the assets for this milestone are rol-v2's own.

- `WeaponStatFormula` loads one formula per `WeaponType`. The configured sword uses a Strength
  term. Staff and wand use different inputs. Bow and crossbow mix Dexterity and Strength while
  Sense participates in their weapon scaling. The formula can also include level and ammo
  quality. The current rol-v2 damage resolution already accepts effective attack and defence.
- `PlayerAttributeCalculator` gives the unarmed hand its own reach and speed inputs.
  `Player::getBaseAttackDuration` looks up the presented weapon motion key. The reference client
  scales playback using the speed index and times presentation on the clip event. Its separate
  swing accumulator differs from rol-v2's existing absolute strike deadline.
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
  - **Owner's choice**: pending.
- **D4. Accuracy and eligibility to resolve physical melee** [open]. The current chance compares
  the player's Concentration with the target's dodge. Weapon accuracy could add a flat hit
  modifier now or be chosen with level accuracy in 21. Magical melee could require a separate
  rule or stay with the resistance work in 23. Neither the current player's level nor magical
  resistance is available for a meaningful rule.
  - **Recommendation**. Keep the current hit, dodge, critical and mitigation formulas and
    resolve both recommended weapons as physical melee. Revisit weapon accuracy with the
    level terms and magic with the damage categories that can be exercised.
  - **Owner's choice**: pending.
- **D5. Cadence inputs and primary scaling** [open]. Choose whether each weapon supplies both
  base milliseconds and the speed index, modifies the empty-hand duration, or combines either
  with a primary. The existing tick conversion uses the index floor of 30 and upward rounding.
  The approved index range, base period range and rounding order are part of this decision.
  - **Recommendation**. Author the base duration and index in the empty-hand or equipped weapon
    data. Reuse the milestone 19 conversion after composing the inputs. Leave the index at 100
    for the first content examples and give the weapons distinct base periods. Test non-100
    rounding at the existing index 84 example, and keep primary contributions optional for a
    later progression rule. The fixture choices in D9 still need approval.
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
  - **Owner's choice**: pending.
- **D7. Attack motion and timing after an equipment change** [open]. Choose how to match clip
  duration to attack cadence, and how a queued result stays associated with its weapon
  through a same-tick swap or a late presentation. Options include scaling the compatible
  clip from the effective interval and pinning a small attack presentation snapshot, or
  authoring separate fixed cadence clips and associating each result with a ticked equipment
  history. Both must land a hit at the authored impact and recover cleanly after a miss.
  - **Recommendation**. Start from the current compatible clip and marker for each style.
    Scale playback to the effective, tick-rounded duration. Pin the visual binding and duration
    to the server's resolved strike so later appearance changes apply to later strokes. Retain
    the existing late-impact behavior and exercise consecutive attempts. Keep asset keys and
    marker names in the client catalog. Additional clips can use the same binding when authored.
  - **Owner's choice**: pending.
- **D8. Requirements for equipping** [open]. The player already needs to be alive, out of a
  cast and in possession of the instance in a compatible slot. Choose any minimum primary
  requirement or further action restrictions in the first encounter. Job and level
  requirements need the progression rules of milestone 21.
  - **Recommendation**. Preserve the current legality and add no new stat gate to the three
    comparison cases. Start both profiles able to equip either fixture weapon. If a minimum
    primary is selected, refuse the equip by name before changing either the bag or combat state.
  - **Owner's choice**: pending.
- **D9. First encounter numbers** [open]. Approve the authored values and arithmetic bounds for
  each supported row and the empty hand. Comparisons need cases in which the effective power,
  interval and reach actually differ. The following numbers are a candidate only.
  - **Recommendation**. Retain the empty hand at base attack 10, base 1,000 ms, index 100 and
    edge reach 2.0 m. Try the waystaff at base attack 13, flat attack bonus +1, base 1,200 ms,
    index 100 and edge reach 2.4 m. Try the light blade at base attack 9, flat attack bonus +2,
    base 800 ms, index 100 and edge reach 1.6 m. With D3, Strength and Mobility would produce
    effective attacks of 16/14 empty-handed, 20/18 with a waystaff, and 15/16 with the blade.
    The candidate deadlines are spaced 20/24/16 ticks. Against either existing monster the
    center thresholds are 2.6/3.0/2.2 m. These values create visible differences without
    changing the monsters or the Ground Burst numbers. Confirm their bounds and feel in review.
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
  values at the applied tick. A failed change leaves all those values intact.
  [check: player inventory transactions and real-socket owner snapshot tests]
- A clocked fixture verifies reach just inside, at and outside the limits. Change the weapon
  while approaching and between two eligible strikes. Validate same-tick ordering, exact
  deadlines, continuity of the target and the next strike's approved profile. Record exact
  ordered outcomes for matching seeds and applied command ticks.
  [check: server pursuit, cadence and deterministic combat replay tests]
- Two real-socket clients see the same outcomes and appearance through a weapon change, late
  delivery and entry into view. Private inventory and comparison fields reach the owner only.
  Round-trip changed messages, pin their bytes and run decoder fuzzing if the layout changes.
  Repeat the established conditioned encounter for traffic and outcome comparison.
  [check: equipment protocol, audience and conditioned combat trace tests]
- The scripted client timeline plays the right binding and effective cadence across a change.
  Same-tick and late outcomes retain their approved animation association. Miss recovery and
  contact are distinguishable. English and Brazilian Portuguese labels render approved numbers.
  [check: client animation timing, local HUD and combat timeline tests]
- Probe a held weapon's socket, combat feedback at the authoritative impact, and the owner
  comparison display using scripted offscreen frames. Preserve the existing skinning, Ground
  Burst and melee outcome captures. [accept: acceptance_equipped_weapons_present_authoritative_melee]
- In two windows, acquire each approved weapon, compare it with the empty hand, replace it
  during pursuit and fight with both profiles. Judge the feel of timing, reach and the readability
  of the panel. Cast Ground Burst and observe the remote appearance. Run the release scene at
  both crowd zooms on the M1 Pro and compare valid samples with milestone 19.
  [owner]

## Tests

- `cargo xtask check` covers the exact approved fixture calculations, inventory and denial
  transitions, deadline and reach boundaries, table references, wire and audience rules,
  conditioned sockets, playback and localized glyphs. Add a regression for a late strike
  whose attacker already appears with a different weapon.
- `cargo xtask accept` covers the attached weapon and the output of the existing client stack.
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
