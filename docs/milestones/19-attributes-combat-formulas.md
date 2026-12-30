# Milestone 19: Attributes and combat formulas

Status: Draft

## Goal

Fight the existing monsters in the normal online encounter and see basic attacks, movement and the
health display follow the approved combat profiles. A second client follows the same authoritative
walks and sees the same strike outcomes on its presentation clock. The player can still cast Ground
Burst and collect and equip the waystaff.

## Scope

This builds on milestones 15 and 18 and the roadmap entry in [PLAN](../PLAN.md#phase-4-looking-like-a-game).
Today `player.ron` and `monsters.ron` supply maximum health, a damage range, attack interval, reach
and body radius. The player walks at 5 m/s. Monsters already have separate walk and chase speeds.
Against an eligible target, basic melee has no accuracy roll. Skill damage has its own event.
The client receives current health and reads maximum health from the shared tables.

The current data is in [`player.ron`](../../assets/tables/player.ron) and
[`monsters.ron`](../../assets/tables/monsters.ron). Verify range and cadence through `Combat::reach`
and `Combat::strike` in [the combat context](../../crates/server/src/combat.rs), and skill damage
through `Space::hit_monster` and `HitKind::Skill` in [fight resolution](../../crates/server/src/space/fight.rs).
The existing movement contract comes from `PLAYER_SPEED` and `Movement::step` in
[movement](../../crates/sim/src/movement.rs) and `WalkState` in [protocol messages](../../crates/protocol/src/messages.rs).
The client resolves health display values and translates strike messages in
[the online client](../../crates/client/src/app/online.rs). `Actor::swing` and `Actor::event` in
[actor animation](../../crates/client/src/scene/animated_actors.rs) show how contact releases the queued swing.

1. **Authored inputs and derived values.** Model all six player primaries from D1 and support
   the Strength and Mobility profiles from D2 in the same online encounter. Validate the versioned
   player and monster tables in `rol-data` under the fixture input contract, with diagnostics by
   file, row and field. Keep the tables in the existing handshake hash. The infrastructure adapter
   assigns the Strength profile by default and looks up a named override only when the local test
   setup is enabled. It passes validated inputs through `PlayerFactory` and `MonsterFactory`.
   The rule calculations live in `rol-server`'s combat context and the aggregates own the resulting
   values and current health. Use the existing crates and dependencies. Define new domain terms
   in the glossary when implementing them.
2. **Melee resolution and timing.** Replace the provisional range roll with the D3–D6 resolution
   for player-versus-monster and monster-versus-player. Keep the existing action order, target
   validation, contribution, death, drop and respawn paths. `Space` coordinates roles and records
   outcomes. The damage calculation consumes the attacker's effective attack power and the defender's
   physical defence. For this melee fixture, Strength contributes to player attack power. Milestone
   20 decides how each equipped weapon and its attributes supply that input. The actor's combat
   state owns the next eligible strike tick. Derive the interval from the base duration and the
   fixture attack-speed index. Use one reach calculation for approach, facing and strike eligibility.
   Measure from the actors' horizontal edges as in milestone 15. Walking and retargeting
   preserve the next eligible tick. A miss consumes its scheduled attempt and follows D3's
   retaliation policy. A miss never applies damage or contributes to loot. A landed hit can be
   critical under D5.
3. **Movement and recovery.** Establish authoritative movement speed at actor creation and
   preserve it across ordinary walks, approaches, teleports and respawn as appropriate to the
   approved profile. `WalkState` already carries the speed. Predicting clients and bots take the
   server's speed at initialization, reconciliation and resets, including the current constant-speed
   fallbacks in `app::online` and `rol-bot`. Keep tick and terrain handling in `rol-sim`. Check
   the walk segment against the shared terrain rule to close the verified steep-corner crossing
   in D9. Refresh the golden-walk fixture and `RULES_VERSION` for the speed and terrain change.
   Keep the separate offline capture path usable.
4. **Online presentation.** Send one ticked melee result with an explicit miss, hit or critical
   outcome. The server adapter keeps the current combat audience. In the client,
   `app::online` consumes the outcome on the existing presentation clock, `scene` plays the
   appropriate motion and impact, and `ui` draws localized feedback and the health display from
   authoritative values. On a miss, release the queued swing when the result is presented and
   play recovery without defender contact. Today only `MotionEvent::Contact` releases the swing held
   before its impact marker. Show the damage actually applied and add a localized marker for a
   critical. Skill hits keep their separate presentation. The renderer still receives plain
   extracted frame data.
5. **Playable fixture.** Use the existing player character, two monster kinds, animations and HUD.
   Use the recorded initial inputs and worked outcomes below for deterministic fixtures. In the
   owner check, compare the two profiles in the normal encounter at the approved speeds, cadence
   and reach.

## Out of scope

- **Weapon types and equipment modifiers.** Milestone 20 composes weapon attack, cadence and reach
  with this profile. It decides both which primary attributes contribute to attack power for each
  weapon type and how weapon styles affect clip timing. D7 and D8 assign primary-attribute
  contributions to cadence and reach to milestone 20. The milestone 18 waystaff has a visual effect
  and carries no stat bonus under the approved encounter rules.
- **Classes, levels, experience and allocation.** Milestone 21 provides these sources of attributes.
  D2 chooses the starting values and their source for this encounter. Class and level contributions
  to maximum health and mana belong to milestone 21 under D10.
- **Weapon and level terms in the reference's accuracy formula.** D3 uses a single draw for this
  encounter. Revisit those terms and the separate escape draw while deciding weapon accuracy and
  levels in milestones 20–21.
- **Passive modifiers and skill ranks.** Milestone 22 decides how learned skills change primary
  attributes and derived values, including critical bonuses, after milestone 21 introduces advancement.
- **Active skill costs, buffs, debuffs, statuses and monster casting.** Milestone 23 supplies the
  resource and timed effects rules needed by those systems. Ground Burst gives this milestone an
  existing cast to exercise alongside basic attacks. Magical resistance and mana spending belong
  to milestone 23 under D6 and D10.
- **Basic ranged attacks and projectile travel.** Milestone 24 follows the weapon and skill work.
  The roadmap names bows, crossbows and launchers. It leaves projectile authority and ranged
  monster attacks open. It also revisits lag compensation for ranged combat and skills. Predicted
  combat results have no agreed destination. This encounter uses the existing authoritative
  combat timeline.
- **Consumables, stacks and equipment wear.** Milestone 25 covers consumables and stacks, and
  milestone 26 covers durability, refining and gems. The existing bag, item and equipment paths
  are sufficient to exercise the encounter and receive its drops.
- **Persistence and audio.** Milestone 30 persists progression and items, and milestone 27
  connects audio to the presentation timeline. The formula fixture uses in-memory actors and
  existing visual cues.
- **Live character profile selection.** The name mapping in D2 is a local test setup. Milestone 21
  defines progression and attribute allocation. Milestone 30 adds accounts and character selection,
  giving persistent player attributes a character identity independent of the connection name.
- **New monster kinds, art, rendering and navigation.** The two shipped kinds, clips and terrain
  provide the inputs needed for formula and presentation tests. Milestone 28 revisits obstacles
  and routes for ordinary clicks with authored content. A broader navigation system, new kind,
  clip or pipeline for this encounter has no agreed destination.
- **Extra engagement margin.** The first encounter uses the approved reach for both approach and
  strike. The reference's extra engagement band is a candidate for the reach and pursuit review
  in milestone 24.
- **Damage absorption.** Absorption and other effects that change damage without an accuracy
  miss belong with active skills and states in milestone 23.
- **Broader character UI and observer health policy.** D14 concerns visible outcomes in the
  current encounter and D10 covers the values needed by its HUD. The wider interface has an
  open destination. The roadmap places observer health policy and regeneration in milestone 31.

### Later and open follow-ups

- **Player run and walk modes (D9).** The fixture uses one derived player speed for the
  encounter. A mode switch would need a new intent and rules, with its destination open.
- **PvP and elements (D11–D12).** The roadmap places both in milestone 31, where combat
  permissions and consequences or actual elemental attacks can exercise the proposed formulas.

## Reference behavior verified during planning

The independent review inspected `roseonline-like` at `b807897dc` with local working changes, using
the normal code paths, configuration and relevant tests. Its Java tests were read. The terrain
probe described under D9 ran against the current rol-v2 crates.

- **D1–D2. Attributes and identity.** `PlayerAttributeCalculator` uses Strength for physical
  defence and health, Concentration for hit, Dexterity for dodge and movement, Intelligence for
  mana and magical defence, and Sense with Concentration for the critical stat. The reference also
  reads Charm in passive and timed skill effects (`preparePassiveAttributes` and
  `AnimateSkillEffectApplier`). `MapServer::handleHello` authenticates character identity and
  `PlayerDTO::toPlayer` loads the six saved values. The name mapping here is a local fixture.
- **D3–D5. Contact, mitigation and criticals.** `AnimateCombatCalculator::rollSuccessRate` and its
  hit gate use level, hit and dodge with a conditional escape roll. The zero-damage path in
  `Animate::applyOutgoingHit` emits a result while the monster's damage handler records actual
  damage. `AnimateDamageFormula` also uses dodge in physical mitigation and the normal PvE
  configuration floors damage at 5. `rollCritRate` uses the derived critical stat, a separate
  draw and level. A critical selects its own damage formula, with hit stun handled separately.
  The approved rol-v2 encounter uses one hit draw, flat defence and a post-mitigation multiplier.
  Revisit weapon and level terms in 20–21, passive modifiers in 22, hit stun in 23 and the
  equipment-grade and durability terms documented by `PlayerAttributeCalculator` in 26.
- **D6 and D10. Damage delivery, resistance and resources.** `Player::getDamageType` reads the
  equipped weapon, and `AnimateCombatCalculator::calculateMagic` uses magical resistance with a
  physical defence term. `ItemDefinitions` includes magical melee staves and magical projectile
  wands. `JobProfile::calculateMaxHp` and `calculateMaxMp` use level, job and primary stats. The
  approved encounter uses fixed health values and retains Ground Burst's existing fixed damage.
  Keep weapon eligibility, magical mitigation and projectile delivery distinct in 20, 23 and 24.
- **D7–D8. Timing and reach.** `Animate::getBasicAttackPeriod` scales base duration by the attack
  index. `Animate::tickMeleeSwing` consumes accumulator time before checking range, as tested in
  `AnimateTest`. In rol-v2, `Combat::strike` checks range before advancing its deadline, and the
  deadline survives walking and retargeting. Both measure horizontal distance. Rol-v2 derives the
  center-to-center strike limit from authored edge reach and the actor radii. The reference's
  `isInsideMeleeEngagementBand` uses the configured 0.5 m margin to maintain engagement. Its
  strike still uses `isInsideAttackRange`. The planned encounter uses a single reach threshold
  for deciding that the target is in range.
- **D9. Movement.** `PlayerAttributeCalculator` reads Dexterity for movement speed. The reference's
  ordinary movement uses horizontal positions. Rol-v2's `Movement::step` reads actual terrain,
  including slopes, and must enforce DESIGN's 45-degree rule across the move.
- **D11–D12. PvP and elements.** `AnimateCombatCalculator` has distinct PvP formulas. The reviewed
  normal client input did not establish a complete server-side zone policy. The reference roadmap
  lists elemental formula integration as pending. The rol-v2 roadmap places PvP and elements in 31.
- **D13–D14. Monster inputs and feedback.** `MonsterDTO::toMonster` and `MonsterAttributesDTO`
  hydrate direct attributes and the base attack duration. `AnimateNode` distinguishes a critical
  visually with its hit effect, and `AnimateFloatingTextOverlay` displays `MISS` for zero damage.
  `CombatOrchestrator` coordinates the presentation of basic hits on the cue or projectile arrival.
  The reference's `Animate::applyOutgoingHit` also publishes zero after full absorption, and
  sends the damage before clipping to remaining health. The rol-v2 event distinguishes
  a miss and carries the actual applied damage, including the remaining-health cap.

## Decisions

The dated owner choices and roadmap dispositions define the agreed scope. The recommendations,
expert views and synthesis entries record how each decision was reached. The worked examples
give the exact initial values. The spec stays in Draft while the owner reviews this final text.

- **D1. Primary attributes and initial roles** (answered 2026-12-30). The player profile stores Strength, Dexterity, Intelligence, Concentration, Charm and
  Sense as nonnegative integer inputs. The encounter derives combat values from those inputs
  according to D3–D5 and D9.
  - **Recommendation**. Keep all six in the profile. Start by using Strength for attack,
    Concentration for hit and Dexterity for dodge and movement. Consider Sense for criticals in
    D5, Intelligence for mana and magical defence in D6 and D10, and Charm for skill effects in
    milestones 22–23. Activate a relationship when the corresponding rule is approved.
  - **Expert view**: The initial review supported starting with primaries whose effects are
    observable now. Dexterity fits dodge if D3 uses it and speed if D9 selects derivation.
    Define units and bounds, and keep the primary inputs separate from the derived results so
    milestones 20–23 can compose changes.
  - **Synthesis**: Keep the six approved primaries. Propose Strength for physical attack in the
    melee fixture and for physical defence, Dexterity for dodge and movement, Concentration for hit,
    and Sense plus Concentration for the critical stat if D5 is accepted. Reserve Intelligence for mana and
    magic and Charm for skill scaling. Confirm their roles where milestones 21–23 introduce
    the corresponding rules. The 19 profile can carry values for roles activated later.
  - **Owner's choice**: Include all six primaries (2026-12-30). Strength contributes to attack
    power and physical defence in the melee fixture. Concentration supplies hit. Dexterity
    supplies dodge and movement speed. Sense contributes with Concentration to the critical
    stat. Intelligence and Charm have authored values for the later resource and skill rules
    in milestones 21–23.
- **D2. Starting profiles and assignment** (answered 2026-12-30). The two starting profiles, Strength and Mobility, join the same server. Infrastructure
  selects a validated profile using an explicit local test mapping and the join name already
  carried by the protocol.
  - **Recommendation**. Use fixed profiles defined in `player.ron` and let local server configuration
    assign them to test players. Choose the actual roster and valid ranges after working through
    the selected formulas against the current encounter's 100 player HP, 60 monster HP and basic
    damage bands of 8–12 and 3–6.
  - **Expert view**: The initial review supported one shipped profile with contrasting test
    profiles. Its balance advice also applies to distinct shipped profiles. Calibrate encounter
    duration alongside health and damage, since chance and interval change expected damage over time.
  - **Synthesis**: Use the approved local name mapping to compare two fixed profiles in the
    same encounter. Propose one weighted toward Strength and one toward Dexterity and
    Concentration, with the same maximum health to make the combat trade-off visible. An unlisted
    name can enter with a designated default test profile. Approve the roster and its six values
    after the hit, damage and movement formulas are chosen.
  - **Owner's choice**: Use the two authored profiles below (2026-12-30). Assign named
    overrides through the explicitly enabled local server test setup, using the existing name
    comparison. Strength is the default for an unlisted name or when the test mapping is
    disabled. Reject an invalid mapping with a startup diagnostic. Character selection and
    persistent attributes belong to milestone 30.
- **D3. Hit, dodge and retaliation** (answered 2026-12-30). One deterministic integer draw resolves contact against the bounded hit chance.
  The reference also uses level and a conditional escape roll. The first encounter uses the
  single-draw rule and the existing retaliation trigger on applied damage.
  - **Recommendation**. Use one seeded integer roll against a clamped base chance plus hit minus
    dodge, with the conversion factors and limits approved explicitly. Spend the interval on an
    in-range miss, leave health and contribution alone, and keep the retaliating monster's
    damage-based trigger for this encounter.
  - **Expert view**: **Keep**. Use one bounded integer draw from the existing deterministic generator and
    consume the interval on a miss. Preserve the damage-based retaliation in DESIGN section 8.
    Skip `Monster::take_damage` on a miss because even a zero argument can affect contribution and
    start a chase.
  - **Synthesis**: Use one deterministic roll against a bounded hit chance that rises with
    accuracy and falls with dodge. The reference's PvE hit gate uses level, hit and defender
    dodge, can use a second factor roll, and can still roll escape below the success threshold.
    The single roll is a proposed first-slice choice while weapon accuracy modifiers and levels are
    absent. Revisit the level and weapon terms in milestones 20–21. A miss uses the scheduled
    attempt and leaves the retaliating monster's damage trigger intact.
  - **Owner's choice**: Use the worked hit formula with the 10–95% bounds and a draw in
    0–99 (2026-12-30). A draw below the chance hits. Player Concentration supplies hit and
    Dexterity supplies dodge. A miss spends the scheduled strike, leaves health and damage
    contribution alone and has no damage-triggered retaliation. Review weapon and level terms
    with milestones 20–21.
- **D4. Physical damage and defence** (answered 2026-12-30). The resolution takes effective attack power and physical defence as inputs. The local
  melee fixture uses Strength to derive both player values. Milestone 20 decides how an
  equipped weapon and its primary attributes supply attack power.
  - **Recommendation**. Keep dodge in the contact decision. Start with attack plus a bounded
    variance roll minus defence, with a positive floor approved for this encounter. Use an authored
    base plus a Strength term for player attack and authored defence until equipment modifiers
    arrive. Use distinct roll purposes for contact and variance, and pin exact results in tests.
  - **Expert view**: **Reframe**. Set the source, units and bounds of attack and defence before choosing the
    mitigation formula. Subtraction, bounded variance and a positive floor fit this slice if the
    examples show defence having an effect above the floor. Pin operation order and use wide,
    signed intermediate values to handle subtraction safely.
  - **Synthesis**: Propose a physical attack value for the melee fixture with a Strength term and
    defence with its own Strength term, each over an authored base for players. Use bounded damage
    variance, flat subtraction and a positive floor for a landed hit. Pin examples in both directions before
    approving coefficients. The reference example with ATK 51 and 59, DEF 99, DODGE 87 and success
    rate zero yields 13 and 16 damage. Flat subtraction of those same attack and defence values
    with variance fixed at zero would put both results at a positive floor. Calibrate this game's
    values to the selected equation so that the two profiles differ above the floor.
  - **Owner's choice**: Use the worked integer attack and defence inputs, inclusive variance
    range, flat defence subtraction and the damage floor of 1 (2026-12-30). Draw variance after
    hit eligibility with its own deterministic roll purpose. Evaluate signed intermediate values
    safely and apply at most the defender's remaining health. Keep weapon-specific attack power
    for milestone 20.
- **D5. Critical strikes** (answered 2026-12-30). Resolve a critical on a landed basic strike from a separate deterministic draw. The
  current player formula uses Sense and Concentration. Passive bonuses and hit stun have
  separate destinations in milestones 22 and 23.
  - **Recommendation**. Defer criticals to the passive-skill spec (22), where a source and its
    composition can be chosen. Keep the distinction between a missed attempt and damage applied
    whichever way the owner answers.
  - **Expert view**: **Defer** to milestone 22, when a passive can use a critical outcome. Use a separate roll
    purpose if that milestone adds criticals and avoid carrying an unused attribute today.
  - **Synthesis**: Include a basic critical outcome if the owner wants Sense to have a
    visible role in this encounter. Follow the reference's link from Sense and Concentration to a
    critical stat. Propose a separate seeded roll after a successful hit and an explicitly
    approved damage multiplier and order, with visible feedback. Keep passive critical bonuses
    for milestone 22. This adds a result case to the strike event proposed in D14.
  - **Owner's choice**: Use the worked player critical index and chance conversion up to 25%
    (2026-12-30). Strength has 7% and Mobility 8% critical chance per hit. A critical multiplies
    mitigated damage by 1.5 and rounds up before the remaining-health cap. Both monster kinds
    have zero critical chance for this encounter.
- **D6. Physical and magical damage** (answered 2026-12-30). The basic attack formulas apply
  to physical strikes. Ground Burst continues following the approved milestone 18 cast, target,
  damage, resource and contribution rules in DESIGN section 6. The monster rows under "moveSpeed"
  in `combat-units.md` distinguish defence and resistance, as do the second-job bonuses in `job-system.md`.
  - **Recommendation**. Apply the formulas to physical basic attacks and leave Ground Burst's
    damage and cast rules in place. Decide mitigation and resistance for magical skills in 23.
  - **Expert view**: **Keep**. Preserve the approved Ground Burst value of 12 before limiting actual damage to
    the defender's remaining health, and retain the separate cast path. Introduce resistance and
    magical damage with a skill that uses them in milestone 23.
  - **Synthesis**: Apply the new formulas to physical basic strikes and keep Ground Burst's
    approved request for 12 damage and existing cast rules. Treat magical resistance and mana cost
    with the first skill that uses them in milestone 23. Basic magic projectiles remain a separate
    weapon-scope decision in milestone 24.
  - **Owner's choice**: Keep Ground Burst's requested 12 damage before limiting it to the target's
    remaining health (2026-12-30). Introduce magical resistance with skills in milestone 23.
- **D7. Attack interval** (answered 2026-12-30). The next eligible strike is derived from the authored base duration and the fixture's
  attack-speed index. A valid attempt advances the deadline. The timing model is independent of
  visual clip playback.
  - **Recommendation**. Use a base duration and bounded index, with 100 meaning base speed,
    round the resulting duration up to a whole tick and require at least one tick. Approve a
    fixture interval range that lets the existing cues read, keep the server timing independent
    of clip assets and revisit per-weapon clip scaling in 20.
  - **Expert view**: **Keep**. A base duration and an effective index compose naturally with future weapons,
    passives and buffs. Round the ratio up once to whole ticks, with a positive denominator,
    validated intermediates and boundary tests. Bound cadence for the existing clips and traffic.
    The combat state should keep owning the next strike tick. A future profile change needs a
    decision before it can restart that deadline.
  - **Synthesis**: Derive the interval from an authored base duration and a speed index with
    100 as normal, and round the ratio up once to a 50 ms tick. For illustration, 1000 ms at index
    84 becomes 24 ticks. Approve authored fixture indices and their bounds. Defer primary or
    weapon scaling of the index to milestone 20 if the owner accepts this scope split. Keep the
    scheduled strike deadline through movement and retargeting.
  - **Owner's choice**: Use the worked conversion to 50 ms ticks with index 100 for the
    fixture (2026-12-30). The interval is 20 ticks for both player profiles and 30 for both
    monster kinds. Walking, chasing and retargeting preserve the deadline. An invalid or
    out-of-range target consumes no attempt. Keep the current clip timing and assign weapon
    and primary-attribute contributions, along with authored equipment index ranges, to
    milestone 20.
- **D8. Attack reach** (answered 2026-12-30). The encounter measures edge-to-edge reach using one threshold for approach, facing and
  attack. It accounts for both body radii when it compares centers.
  - **Recommendation**. Make reach a bounded derived profile value with an authored base and a
    small Strength contribution if primary scaling is desired. Anchor the fixture near the
    current 2 m edge reach and reserve weapon contributions for 20.
  - **Expert view**: **Change**. Author the edge reach in the profile and derive the center-to-center threshold by
    adding the two body radii. Defer a Strength contribution until milestone 20, when weapons can
    differentiate reach. Strength scaling would tie connection distance to damage. If the owner
    chooses this option, record the deferral of primary scaling explicitly against the roadmap.
  - **Synthesis**: Follow the expert proposal. Author reach between the actors' edges and add
    each radius to obtain the server's center-to-center limit. The existing 2 m edge reach and
    0.35 m and 0.25 m radii produce a 2.6 m center limit. A Strength bonus would make the same
    primary govern both damage and contact distance. Reschedule the reach contribution question
    with weapon types in milestone 20 if approved.
  - **Owner's choice**: Keep 2 m between the edges for the first encounter (2026-12-30).
    The 0.35 m player radius and 0.25 m monster radius give a 2.6 m center-to-center limit in
    both directions. Move primary-attribute and weapon contributions to reach to milestone 20
    (2026-12-30).
- **D9. Movement speed and modes** (answered 2026-12-30). The approved player speeds derive from
  Dexterity, following the relationship in the reference in rol-v2 units. The two monster speeds
  are authored. DESIGN section 3 already sets the terrain rule at 45 degrees. Segment checking is
  needed to preserve that rule at both approved speeds.
  - **Verified case**. A temporary Rust test against `rol_world::Heightmap` and `rol_sim::Movement`
    used a 4 × 4 heightmap at 1 m spacing, with all heights zero except 2 m at sample `(1, 1)`.
    A segment centered at `(1.95, 1.95)` along the horizontal direction `(1, −1)` has flat
    endpoints at both 0.24 m and 0.26 m of length, and crosses terrain steeper than 45 degrees.
    The current `Movement::step` crossed the steep corner at both speeds in both directions.
  - **Recommendation**. Use one bounded Dexterity-based player speed anchored at 5 m/s, with
    the existing monster walk and chase values as profile inputs. Defer a player mode switch.
    Use the server's existing walk speed field for remote movement and own prediction.
  - **Expert view**: **Reframe**. Use a single Dexterity-derived player speed and two authored monster speeds.
    Approve the range against the terrain behavior. Endpoint checks alone cannot guarantee
    detection of every narrow crossing at a triangle corner. Verify authoritative speed on join,
    approach, teleport, respawn and stationary reconciliation. Decide running and in-flight speed
    changes when their gameplay exists.
  - **Synthesis**: Use one bounded horizontal player speed derived from Dexterity, anchored
    at the current 5 m/s at the approved reference value. Keep the authored monster walk and
    chase speeds. The server transmits the resulting speed through the existing walk contract.
    Add the shared segment check and exercise both approved strides in both directions and from
    an already steep start. The test demonstrated the failure of checking the endpoints alone.
    Keep a separate run mode open.
  - **Owner's choice**: Use 5 m/s at Dexterity 10, changing speed by 0.2 m/s per point for the
    first test (2026-12-30). That gives 4.8 m/s for Strength and 5.2 m/s for Mobility. Keep the
    existing 45-degree terrain rule. The supported speeds of this fixture are the two approved
    profiles. Broader movement ranges and a separate run mode remain open for later work.
- **D10. Maximum health and mana** (answered 2026-12-30). The fixture uses authored maximum
  health shared by player profiles and authored maximum health for each monster kind. The
  reference's job formulas include level, class coefficients and Strength or Intelligence
  ("Formulas HP/MP por job" in `job-system.md`).
  - **Recommendation**. Keep the authored maximums for this slice and settle health scaling in
    21. Leave mana for 21 and 23 to coordinate with class formulas and actual spend rules.
    If the chosen profiles have different maximums, supply the authoritative maximum alongside
    current health when the actor appears, within the existing HUD audience, and refill to that
    value on respawn or heal as before.
  - **Expert view**: **Keep**. Use authored maximum health and defer mana. If a later choice makes the maximum
    vary per character, project it authoritatively at entry and when it changes. Heal and respawn
    use the current maximum. The shared data already covers the case with one maximum for all players.
  - **Synthesis**: Start the fixture at the existing authored maximums (100 for players
    and 60 for each monster kind) to isolate changes in combat. If the owner chooses different
    maximums per profile, ensure both views use the actor's authoritative value. Defer class and
    level scaling to milestone 21, skill costs to milestone 23 and general regeneration to
    milestone 31.
  - **Owner's choice**: Keep 100 maximum health for both player profiles and 60 for both monster
    kinds in the test (2026-12-30). Move class-based health and mana to milestone 21 and mana
    spending to milestone 23.
- **D11. PvP formula policy** (roadmap scope). The current encounter keeps player targeting for
  inspection. The PvE damage section of `combat-units.md` also documents the separate PvP
  expression and its boundary cases. An actionable PvP mode needs permission, area and consequence
  rules, which the roadmap places in milestone 31.
  - **Recommendation**. Preserve inspect-only player targeting and defer a PvP formula to the
    PvP design in 31.
  - **Expert view**: **Defer**. Keep player selection for inspection. Combat permissions and consequences
    belong with PvP in milestone 31.
  - **Synthesis**: Retain inspection of other players. Choose the PvP formula with the
    permission, area and consequence rules in milestone 31, where the formula can be exercised
    in an approved PvP scenario.
  - **Roadmap disposition**. PvP rules and formulas belong to milestone 31.
- **D12. Elements** (roadmap scope). DESIGN section 5 names elements on weapons, armor and
  monsters as reference mechanics. `roseonline-like/docs/ROADMAP.md` records that their formula
  integration was still pending. The rol-v2 roadmap places elemental matchups in milestone 31.
  - **Recommendation**. Defer the fields, matchups and modifier ordering to 31.
  - **Expert view**: **Defer**. Choose elemental inputs and damage ordering in milestone 31 when there are real
    elemental attacks and defences to test.
  - **Synthesis**: Schedule elemental matchups and their place in the damage formula for
    milestone 31, with an attack and defence that exercise the selected rules.
  - **Roadmap disposition**. Element inputs, matchups and damage ordering belong to milestone 31.
- **D13. Monster table shape** (answered 2026-12-30). The two existing monster kinds store the effective combat inputs directly. Both use the
  same physical strike resolution as players, with their own authored inputs and their established
  temperament, leash, respawn and loot behavior.
  - **Recommendation**. Author the monster values consumed by the selected formulas and resolve
    both kinds through the same melee context. Keep temperament, radius, leash, respawn and loot in
    their current roles. Introduce level, resistance and other fields when a chosen formula reads
    them. Version the files with changed schemas and continue reading the existing skill and item
    schema versions.
  - **Expert view**: **Keep**. Use authored monster inputs to the same melee rules without requiring player
    primaries. The current reader has one global `VERSION`. Version changed schemas per file
    so unchanged tables remain readable.
  - **Synthesis**: Keep the two existing monster kinds and author the inputs the chosen
    formulas consume. Use the same PvE resolution for both directions and leave temperament,
    leash, loot and respawn in their current roles. Read each changed file at its own schema
    version, since the current reader shares one version constant.
  - **Owner's choice**: Use direct authored combat inputs for the two kinds, including zero
    critical chance in this encounter (2026-12-30). Version the changed player and monster tables
    individually and retain the existing schemas for other gameplay tables. Cover the values in
    the worked fixture and keep future monster levels, resistance and skills for their milestones.
- **D14. Visible outcome and wire representation** (answered 2026-12-30). One compact ticked melee event carries explicit miss, hit and critical outcomes.
  Keep the existing audience and presentation clock. The HUD distinguishes the outcomes
  using the existing feedback path.
  - **Recommendation**. Keep the existing HUD, show localized miss feedback and use
    an explicit outcome in the ticked melee event. Pass health and damage only where the outcome
    needs them, keep the existing audience and bump the preamble version when the message layout
    changes. Exercise contrasting profiles with fixtures and use the existing overlays for
    development diagnostics.
  - **Expert view**: **Reframe**. Keep one compact typed result and the current HUD. A miss must finish the
    animation attempt on the presentation clock without contact on the defender. Check late
    and consecutive misses. Measure message frequency as well as bytes per event under the
    approved cadence. Bump the preamble version for a changed wire format.
  - **Synthesis**: Use an explicit outcome on the compact, ticked melee event and the
    current localized HUD. A miss completes the swing and lets it recover without a contact cue.
    A critical shows its own feedback. Keep the existing audience, advance
    the protocol version if the layout changes, and measure bytes per client at the approved
    cadence.
  - **Owner's choice**: Display localized miss and critical markers at the target feedback
    anchor in the current HUD (2026-12-30). A miss resolves the swing into recovery without
    defender contact or damage text. A hit or critical shows the damage actually applied and
    updates health when the result is presented. Version the changed protocol and retain the
    current combat audience.

## Opening combat benchmarks and worked examples

The values below define the first local melee test. The current encounter values in `player.ron`
and `monsters.ron` serve as the comparison baseline. Use the approved cadence, reach and movement
to compare the two profiles in the encounter.

- **D3. Hit chance.** Use `clamp(85 + hit - dodge, 10, 95)` percent. For players, use
  `hit = Concentration` and `dodge = Dexterity`. Roll an integer from 0 through 99 and hit
  when it is strictly below the chance. The hit, variance and critical draws use distinct
  purposes in the existing seeded generator. A miss spends the interval, leaves health and contribution
  intact and leaves the damage-triggered retaliation rule in place.
- **D4. Physical damage.** Set attack power for the melee fixture to `10 + floor(Strength / 2)`
  and physical defence to `floor(Strength / 2)` with an authored defence base of zero for these profiles. After a hit,
  roll an inclusive variance of −2 through +2 for players and −1 through +2 for these monsters.
  Compute `max(1, attack + variance - defence)` using signed intermediate values.
- **D5. Criticals.** Use `Sense + floor((Concentration + 20) / 5)` for the player critical stat,
  following `PlayerAttributeCalculator` in the reference for these fixture inputs. Map the stat
  to `min(25, floor(critical_stat / 2))` percent in this fixture, with an independent integer draw
  from 0 through 99 after a hit. A draw strictly below the critical chance multiplies the
  mitigated damage by 1.5 and rounds up.
  Apply the resulting damage up to the target's remaining health. The monster example in
  `combat-units.md` derives a critical stat from level. Use a zero critical chance for these
  two kinds to isolate the player attribute's effect before monster levels are in use.
- **D2 and D13. Fixture inputs.** The Strength profile has Strength 12, Dexterity 9 and
  Concentration 9. The Mobility profile has Strength 8, Dexterity 11 and Concentration 11.
  Both have Intelligence, Sense and Charm at 10 and a maximum of 100 health. Strength is the
  default profile. Both monster kinds have attack 10, defence 6, hit 10, dodge 10 and a maximum
  of 60 health.

Worked cases with prescribed draws and the defender at full health:

- **Strength profile against monster.** Chance to hit is 84% and critical chance on a hit is 7%.
  With hit draw 83 and variance +1, the mitigated damage is 11. Critical draw 6 raises the
  applied damage to 17 and leaves the monster at 43 health. Hit draw 84 misses and leaves it at 60.
- **Mobility profile against monster.** Chance to hit is 86% and critical chance on a hit is 8%.
  Hit draw 85, variance zero and critical draw 8 produce 8 normal damage and leave 52 health.
- **Monster against both profiles.** Against the Strength profile, hit draw 85 is within the
  86% chance and zero variance gives 4 damage. Against the Mobility profile, the chance is 84%.
  Hit draw 83 with zero variance gives 6 damage, while 84 misses.
- **Damage bands after defence and before criticals.** The Strength and Mobility profiles deal
  8–12 and 6–10 respectively to the monsters. The monsters deal 3–6 and 5–8 respectively to the
  profiles. Dexterity gives the Mobility profile a two-point dodge advantage here. Use the
  approved fixture cadence, reach and speeds below in two windows to judge that trade-off.

## Cadence, reach and movement for the first test

- **D7. Cadence.** Use `ceil(base_ms × 100 / (max(speed_index, 30) × 50))` ticks. Index 100 and
  bases of 1,000 ms and 1,500 ms yield 20 ticks for players and 30 for monsters.
  The index and floor follow the shape documented under "attackSpeed" in `combat-units.md`.
  The tick rounding follows our 50 ms simulation. Weapon and primary-attribute contributions and
  wider authored index ranges belong to milestone 20.
- **D8. Reach.** Keep the existing authored 2 m between the actors' edges in this encounter.
  Adding the 0.35 m player radius and 0.25 m monster radius gives 2.6 m between centers in
  either direction. Use that same limit for approach and attack. Decide weapon and primary
  reach contributions in milestone 20.
- **D9. Movement.** Use `5 + 0.2 × (Dexterity − 10)` m/s horizontally with the fixture values
  above. The Strength profile's Dexterity 9 gives 4.8 m/s (0.24 m per tick). The Mobility
  profile's Dexterity 11 gives 5.2 m/s (0.26 m per tick). The owner approved this slope for the
  test. The reference's Dexterity term is documented in different units. Keep the
  monster speeds at the current 2 m/s for walking and 4.5 m/s for chasing. The temporary test
  reproduced a steep-corner crossing at both player speeds. Check the segment in the shared
  movement path and test both strides when implementing the milestone.

## Approved package and implementation boundaries

The owner approved the consolidated package on 2026-12-30. This draft incorporates the decisions
and is ready for review as a whole.

- **Profile fallback (D2).** Use Strength for a name without a mapping, so ordinary joins and
  bots can exercise the encounter. A named override belongs to the explicitly enabled local test
  setup. The persistent character supplies its own attributes when milestone 30 adds character selection.
- **Fixture rules (D1–D5 and D13).** Use the exact integer equations in the worked
  examples, including the 10–95% hit bounds, positive damage floor of 1 and critical chance cap
  of 25%. The two monsters have zero critical chance for this test. They supply effective combat
  inputs per kind while the same PvE resolution handles both attacker roles. Version the changed
  tables individually. The supported inputs for this milestone are the two named player profiles
  and two existing monster kinds. Validate profile references and nonnegative integer primaries.
  Require positive health, radii, edge reach, base period and movement speeds, with finite
  distances and speeds. Use checked integer arithmetic for attack power, defence, damage, variance,
  criticals and deadlines. Validate the values fit the domain and wire representations. The
  shipped profile speeds and cadences define this fixture's supported behavior. Wider gameplay stat
  and movement ranges belong with progression and movement modifiers.
- **Attack and movement timing (D7–D9).** Use the documented index conversion with the approved
  index-100 fixture, tested upward rounding and the existing strike deadline rule. Derive cadence
  from the authored attack-speed index and reach from the authored edge reach and actor radii.
  The owner approved moving primary contributions to those two derived values to milestone 20,
  where weapon contributions and supported index ranges will be decided. The encounter uses
  index 100 and the conversion test verifies rounding at index 84.
  The approved Dexterity movement scaling stays in 19.
  The 45-degree terrain rule and the demonstrated corner crossing call for a shared segment
  check in `rol-sim`, using `rol-world` terrain data.
- **Combat feedback (D14).** Use one compact ticked result for hit, critical and miss. Display
  actual applied damage in the current HUD. The hit and critical outcomes carry the applied damage
  and remaining health. Each result identifies the attacker, defender and resolution tick.
  The miss result releases the queued swing into recovery without contact. Place a localized
  critical marker alongside the damage number and a localized miss marker at the same feedback
  anchor. Prefer the defender's anchor and use the existing attacker fallback when the defender
  is outside the observer's view. Keep the existing combat audience and measure traffic under
  the chosen cadence.

The approved outcomes establish a testable trade-off. Under the fixture formulas,
including criticals, expected damage per attempted strike is about 8.71 for Strength and 7.17 for
Mobility. Monsters deliver about 3.87 and 5.46 respectively. These are arithmetic expectations at
fixed inputs. Evaluate the movement advantage and encounter duration in two windows during gameplay.

## Acceptance criteria

- Same seed and applied commands produce the same ordered attempts, outcomes, applied health, deaths
  and drops. Pin exact expected examples for both attacker roles, hit boundaries, mitigation,
  rounding, damage and chance floors or caps, and criticals. Health saturates at zero. A miss
  emits a distinct result, leaves health and contribution intact and preserves the
  damage-triggered retaliation rule. Ground Burst follows D6 and retains its cast, target and cooldown
  rules. [check: server formula, combat replay and skill regression tests]
- The clocked fight verifies the 20- and 30-tick strike intervals. Conversion tests cover an
  index of 100 and rounding a 1,000 ms duration at index 84 up to 24 ticks. Walking, chase and
  retargeting preserve the timer. Approach and strike logic use the same reach threshold. Test
  just inside, at and outside that limit, and verify that invalid and out-of-range targets leave
  the deadline available. With a player attempt at tick 100, the next eligible tick is 120. If
  reach is restored at tick 126, the next deadline is 146. A monster attempt at tick 100 gives
  a deadline of 130.
  [check: server melee cadence and reach lifecycle tests]
- Table loads accept approved player profiles and monster fixtures and diagnose unsupported
  versions, missing or invalid inputs, non-finite distances and arithmetic bounds. Each player
  profile loads and preserves its six primary values. Two named players entering the same local
  test server receive distinct profiles through D2's mapping. An unlisted name joins with Strength.
  With the test setup disabled, joins use Strength regardless of the name. An unknown profile
  reference is rejected at startup. Verify at least one derived difference through the encounter.
  Changing an authored gameplay input changes the tables hash and causes the existing handshake
  rejection for a different hash. The server factories build the expected profile from the shipped tables.
  [check: gameplay table, version, startup and online profile assignment tests]
- A real-socket trace exercises walking at both opening player speeds and the existing
  walk, approach, teleport and death/respawn transitions. The owner and a remote mirror receive
  the authoritative speed and predicting bots converge under the existing latency and loss
  fixture. A stationary prediction also adopts a different authoritative speed before its next
  walk if it receives one. Both authorized speeds reject steep crossings at the verified corner
  in both directions even when the endpoints are flat. An actor starting on a steep triangle can
  leave without climbing farther. Pin the updated rules version with the golden walk.
  [check: speed propagation, terrain boundary and prediction tests]
- A clocked socket encounter verifies hit, miss and critical outcomes for the
  attacker, defender and eligible observers. Check actors newly in view, health initialization,
  healing and respawn with the correct maximum, plus exclusion of an out-of-view observer under
  the current audience rules. Round-trip any changed wire type, pin its bytes, test version
  rejection and run the decoder fuzz tests. Under the approved profiles and cadence, record
  attempts, outcomes and average length-prefixed message bytes per second for each client.
  Compare with the milestone 18 crowd trace and PLAN's approximately 10 KB/s per-client target.
  [check: combat audience, health lifecycle and protocol tests]
- A scripted-link timeline presents each applicable outcome once, when the existing clock
  for that actor reaches the resolution tick or on the first eligible presentation update
  after late delivery. Damage uses the authored impact and updates the existing health
  presentation. A miss plays a swing, recovery and localized feedback in English and
  Brazilian Portuguese without damage text or contact particles. Verify consecutive misses and a
  miss followed by a hit, including recovery after a late outcome. A critical has distinguishable
  feedback. Verify the feedback anchor for an observer who sees only the attacker. Skill impact
  remains separate.
  [check: client outcome timeline and localized HUD tests]
- Offscreen scripted outcomes probe normal impact and health feedback. Probe the critical marker
  alongside the applied damage and the miss marker at the defender's projected feedback anchor.
  For a miss, probe the defender's projected contact region
  for the absence of contact particles. Retain the existing skinned impact capture.
  [accept: acceptance_melee_outcomes_match_authoritative_combat]
- In two windows with distinct starting profiles, walk and fight the existing monsters, compare
  the approved cadence, reach and other stats against the current encounter, and judge the
  readability of the outcome cues. Cast Ground Burst and equip the dropped waystaff in the same
  encounter. Compare the regular release stress report
  at both crowd zooms on the M1 Pro with milestone 18, recording valid timings against the 16.6 ms
  frame target. [owner]

## Tests

- `cargo xtask check`. Add formula boundary cases and deterministic traces in `rol-server`.
  Update the provisional damage assertions in `damage_follows_the_rule_and_health_stays_at_or_above_zero`
  and keep its range and health checks. Extend `switching_targets_and_walking_preserve_the_next_strike_tick`,
  `a_strike_reaches_whoever_sees_either_actor` and `predicting_bots_converge_under_latency_and_loss`
  to cover the selected profile and outcomes. Cover table loading, version and hash changes, and
  script the presentation clock and HUD.
- `cargo xtask accept`. Keep the existing skinned melee, Ground Burst and equipment checks.
  Probe the approved melee outcome feedback using the same scripted-link path.
- `cargo xtask stress`. Run the existing release views, including the 200-actor, 50-effect crowd
  at both zooms. Record the adapter and valid sample counts. In the comparable 20-second trace
  with 100 players and 100 monsters, measure length-prefixed traffic with the same applied command
  ticks for direct and conditioned variants. Use milestone 18's conditioned settings of 150 ms
  round trip, 20 ms jitter and 2% loss.

## New concepts

- **Primary attributes and derived values**. An authored input such as Dexterity can affect
  effective dodge and speed. The combat context derives those values from approved inputs, and
  the actor owns the results used by its rules.
- **Combat outcome and mitigation**. An eligible melee attempt resolves contact separately from
  how much damage the defender takes. Defence affects damage, and a miss can consume an attempt
  without transferring damage to the defender.
- **Tick quantization**. A derived duration is converted to whole 50 ms simulation steps so the
  combat state can store the next eligible tick. The clip marker controls the visible cue.
- **Authoritative speed**. A walk already includes the speed chosen by the server. The client and
  bots consume it for prediction and remote playback, with corrections from later server messages.

## Notes for the plan

- At closeout, record the approved deferral of primary-attribute contributions to cadence and
  reach to milestone 20 in `docs/PLAN.md`. Dexterity-based movement remains part of milestone 19.
- Milestone 20 should compose weapon reach, attack and cadence with the chosen profile and decide
  that transition's effect on an already scheduled strike. Choose and verify attack-power inputs
  per weapon family, including the unarmed baseline. The reference's `WeaponStatFormula` loads
  one formula per `WeaponType`. The bow and crossbow rows in `server/src/main/resources/server.properties`
  use Dexterity, Strength and Sense, while the staff and wand rows use different attributes.
  Check the reference's weapon and attribute interactions before deciding which to adopt. Coordinate
  any ammunition contribution with milestone 24.
- Milestones 21–23 should decide recalculation triggers for class changes, attribute allocation,
  passive ranks and timed modifiers, including current health when its maximum changes. Verify
  the shared segment check at any faster speeds proposed for buffs.
- Milestone 30 should load the chosen character's persistent attributes. Keep the milestone 19
  name-to-profile mapping confined to its local test setup.
- For milestone 24, compare ordinary player and monster shots with the reference described under
  "attackSpeed" in `docs/reference/combat-units.md` and in `docs/plans/monster-ranged-attacks.md`.
  The client shows the result on projectile arrival after the server has resolved the strike.
  The reference's `WeaponType::ammoCategory` includes pistols and dual guns, and
  `ProjectileSourceResolver.resolve(AnimateEquipmentSourceData)` also handles a wand's basic
  projectile using the weapon effect without ammunition. Pistols, dual guns and magic wand shots
  are open weapon scope decisions for milestones 20 and 24. Check magical basic attacks with the
  weapon families in 20, their mitigation in 23 and their delivery in 24. The reference includes
  both a magical melee staff and a magical projectile wand. Milestone 26 should revisit the
  reference's grade and durability contributions to hit and dodge alongside equipment wear.
- Milestone 31 should settle regeneration, health visibility and PvP and elemental formulas.
- Personal shops are listed as a reference mechanic in [DESIGN](../DESIGN.md), section 7. Their
  scope and milestone destination are open.
- Additional monster temperaments are reference mechanics in DESIGN section 8. The
  [milestone 15 exclusions](15-combat-against-monster.md#out-of-scope) place pack, fearful and
  aggressive-at-high-health behavior with milestone 31 or when the design calls for it. The
  exact selection and timing remain open.
