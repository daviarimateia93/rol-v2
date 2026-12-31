# Milestone 21: Progression

Status: Draft

## Goal

Defeat the existing monsters, earn experience from the fight, gain a level and spend an
attribute point. Choose a first class and advance to an eligible second class in the same
encounter. See what changed in the character panel and in combat. An observer sees the
authoritative changes needed to draw the advancing player while the owner sees their
experience, attributes and point balances.

## Scope

The roadmap entry is [Progression](../PLAN.md#phase-4-looking-like-a-game). The playable
sequence below uses the recommendations in D1–D9 as a draft. Final names, numbers and
rules come from the owner's answers. Milestones [19](19-attributes-combat-formulas.md)
and [20](20-equipment-stats-and-weapon-types.md) supply the current combat encounter.

1. **Progression data and character entry.** Author a bounded level curve, class catalog,
   point awards and monster rewards as versioned game data. Give the class catalog stable
   identities and validated promotion links. Use the existing table reader and gameplay
   hash in `rol-data`. Fail startup with the file, row and field for invalid thresholds,
   references, bounds or reachable effective profiles. The infrastructure hands converted
   inputs to `rol-server`. A `Player` owns its current level, class, unspent balances and
   invested attributes. `PlayerFactory` initializes the approved starting state. Preserve the
   loopback fixture seam for comparing starting profiles. Reuse the existing crates and
   dependencies.
2. **Credit and level gain.** `Space` awards experience at the accepted monster death in
   `space::fight`, where it already sends the death and creates loot. Resolve eligible
   contributors from authoritative applied damage, including damage from Ground Burst.
   Apply each award to the owning player exactly once. Consume crossed thresholds in level
   order, grant both point balances for every level earned, and apply the chosen cap
   behavior. Resolve ordering and ties deterministically. The existing coin and item
   reservation remains independently testable. A progression change emits a domain
   event carrying the accepted state and enough detail to present the gain once.
3. **Promotion, allocation and equipment eligibility.** The current ticked action and
   private action-result path carries a requested destination class or a request to
   increase a primary. The server applies the chosen starting, first and second class
   rules, availability during combat, spending rules and any progression-based equipment
   eligibility chosen in D7. Refused changes preserve the character, balances,
   equipment and revisions. The job lines
   express which first class can reach each second class and can supply requirements to
   future skills and items. Keep unspent skill points available for milestone 22.
4. **Combat and movement on progression.** Recompose the authorized profile from the
   starting attributes, invested primaries, level, class and current hand. Apply the
   chosen health and death policy alongside the profile update. Separate the limits on
   authored weapon inputs from the effective bounds approved for progression. An approved
   allocation can change equipped attack even when the item instance stays in the same
   slot. A change in movement speed produces a ticked authoritative walk that existing
   client and bot prediction can consume while standing or walking. Retain milestone 20's
   already scheduled strike tick. The next eligible attempt uses the effective stats
   at that tick. Preserve the approved rules for movement and casts wherever the owner
   keeps them. Publish effective public vitality and movement when they change and include
   them on entry into view.
5. **Playable comparison and measurement.** At entry and after each accepted change, the
   owner sees authoritative level, class, experience, balances and effective values governed
   by the chosen presentation. The bag comparison shows the current hand and its stats
   from one accepted state, even when an allocation changes stats without swapping an item.
   A small localized character panel uses the existing UI that presents plain data.
   `app` turns interactions into intents and consumes messages or cues. `scene` owns any
   approved world presentation and the renderer keeps drawing extracted data. The wire
   format carries bounded views and intents, with the existing per-connection request
   correlation and a version bump for layout changes. A fresh owner snapshot and any
   observer-visible values arrive on entry. Measure the existing two crowd zooms on the
   current machine and exercise the panel in the scripted combat view. Measure payload
   with progression awards, promotions and purchases through the existing socket trace.

## Out of scope

- Learning, ranking or spending on skills (22). Active mana spending and recovery, timed
  effects, magical mitigation and new active skills (23).
- New weapons, ranged delivery and ammunition (24). Additional equipment slots, storage,
  items and equipment degree follow their roadmap entries (25–26).
- Job masters, quest prerequisites, party experience, party loot and social systems (31).
  A recommendation adds no new map or NPC. Persistence, accounts and character selection
  (30). Player progression belongs to the in-memory session here.
- New rigs, class art, skill effects, a general UI toolkit and a new rendering path.
  A proposal that needs any of these must identify the scope change for approval.

## Reference behavior verified during drafting

The Java `roseonline-like` project is a design reference. Its code and data are useful for
checking behavior before choosing original values and names for this game.

- `server/player/progression/PlayerProgression.java` consumes the current threshold for
  each level gained, carries excess and grants both points using the new level. It keeps
  excess and further experience at the cap. `PlayerExpFormula.java` sets a piecewise
  curve. `server.properties` sets a level cap and
  independent promotion thresholds. Those values describe the reference rather than our
  first encounter.
- `server/monster/behavior/MonsterThreatTable.java` distributes experience among living
  damage contributors in proportion to contribution. Its denominator includes all
  recorded damage, including contributions from dead actors still on the table.
  `server/map/Map.java`, method `awardMonsterExp`, only pays players and applies a
  player-to-monster level penalty. It truncates awards and leaves the remainder
  undistributed. Our `Space` currently uses a separate one-owner drop policy.
- `server/player/job/PlayerJob.java` tests a promotion against the player's current job
  line and the required level. Its first and second tier thresholds are configured
  independently. The server handles the request and sends a private promotion
  notification. `docs/plans/job-system.md`, sections "JOB CHANGE" and "Fase 3",
  proposes a local promotion window before later NPC and quest work.
- `server/player/Player.java`, methods `gainExp` and `allocateStat`, recalculate derived
  values after a level gain or a successful stat purchase. `recalculateAll` adds a
  positive increase in maximum HP or MP to the current amounts. The progression
  component computes a purchase cost and checks a stat cap. Our current effective hand range is
  checked by `HandStats::validated`. The `rol-data` reader also pins the Dexterity of the
  two starting fixtures. A mutable primary can therefore require a new effective bounds
  policy even with the same weapon definitions.

## Decisions needed before starting

- **D1. Starting class, roster and tier identity** [open]. Choose the starting role and
  actual class names, how many lines ship here, whether each first class has one or several
  second classes, and whether the two starting attribute profiles keep their current
  identities. The reference has four first-class lines and two second-class choices
  per line. Distinct lines matter for rejecting an invalid cross-line promotion.
  - **Recommendation**. Keep the two current attribute profiles as comparable local origins
    of the same new starting role. Author two original first classes with one original
    second class each. Represent the promotion links as data so an additional branch later
    uses the same rule. Pick the initial names and two identities with the owner. This gives
    a visible choice, a second tier and a real wrong-line case with a short roster.
  - **Expert view**: Keep two lines, one second class per line, and test profiles
    independent of class. The reference allows a starting class to enter any first
    tier, followed by a second class on the same line. Stable ids and authored links
    let later skills justify additional branches in milestone 22.
  - **Owner's choice**: pending.
- **D2. Initial level, curve, cap and demo pacing** [open]. Choose the initial level,
  level cap, whole XP thresholds, treatment of excess at the cap and desired number of
  kills before each tier is reachable. Compare an explicit table, a bounded formula and
  a more extended production curve. A level cap bounds work from one large award. A
  playtest cap is a content choice separate from the eventual MMO cap.
  - **Recommendation**. Use a small, data-authored playtest curve from level 1 through 5.
    As a candidate, thresholds for moving out of levels 1–4 are 30, 45, 60 and 90 XP.
    Carry leftover XP through all thresholds crossed by a kill, and discard the excess
    once the cap is reached. With the D3 rewards, the first promotion arrives in one
    aggressive or two retaliating kills and the second tier can be reached with five
    aggressive kills under D4. Measure feel before choosing the production curve.
  - **Expert view**: Keep the explicit table, carry excess through thresholds and discard
    it at the fixture cap. The reference keeps residual and further XP at its cap.
    The candidate second tier needs 135 XP, which is five aggressive or nine
    retaliating kills in solo play. The existing area starts with two aggressive and
    three retaliating monsters and uses 15-second respawns. Evaluate the waits and
    the chosen credit rule in the two-window encounter.
  - **Owner's choice**: pending.
- **D3. Kill reward and experience credit** [open]. Pick the experience reward per
  monster, whether it changes with a player's level and whether it goes to the top eligible
  contributor, the last hitter or several contributors. Define eligibility at the lethal
  tick, tie handling and the treatment of a contributor who left, died or is far away.
  For weighted shares, choose a rounding policy and the denominator. The current drops
  go to the top damage contributor, with the lower identity winning equal contributions.
  The contribution ledger forgets a player who dies or leaves and clears on the monster's
  return home. Giving XP for earlier damage after any of those resets would need separate
  XP credit tracking to preserve drop ownership. Aggressive and retaliating monsters
  already have separate authored kinds.
  - **Recommendation**. Try 15 XP for the retaliating kind and 30 XP for the aggressive
    kind. Give the whole authored reward at death to the living, present player who dealt
    the most applied damage during the encounter. Break an equal contribution by lower
    player identity. Use the current per-fight contribution lifetime and the same credit
    path for physical hits and Ground Burst. A player outside the space receives no award.
    Keep eligible players anywhere in the same space and keep the loot formula separate.
    Start with fixed rewards. Introduce level scaling, distance and group sharing when
    their rules and fixtures are available.
  - **Expert view**: Reframe for cooperative play. Share XP by each living, present
    player's positive applied damage divided by the total eligible applied damage.
    Truncate each share to an integer and leave the remainder undistributed in
    this fixture. A single winner is a possible temporary solo rule. The lower-damage
    player can earn zero XP throughout a cooperative session under that rule.
    Preserve the contribution lifetime and the separate drop reservation. Leave
    distance, level adjustment, support credit and group rules for later decisions.
  - **Owner's choice**: pending.
- **D4. Promotion requirements and activation** [open]. Choose the first and second
  tier milestones, how the player chooses a class and whether an eligible player can
  promote during pursuit, combat or casting. Options include the existing style of
  interface action, a local test command or a future quest or job master. Decide
  whether repeated or sibling promotions and changing a prior choice are allowed.
  - **Recommendation**. Open the first tier at level 2 and the next tier at level 4 in
    the proposed fixture. Let a living player choose explicitly in the character panel
    while out of a cast. Keep the existing target and pending strike on an accepted
    promotion. Require a link from the current class and enough levels. Refuse repeats,
    tier skips and sibling changes. Retain points and previously purchased primaries.
    Reserve class changes through NPCs or quests for milestone 31.
  - **Expert view**: Keep the candidate level 2 and 4 gates and the explicit panel action
    for a living player outside a cast. Preserve the character's bought primaries,
    balances and scheduled strike. The reference handles the promotion request and
    notification, and its local job change window is planned. Leave promotion quests
    and NPCs to milestone 31.
  - **Owner's choice**: pending.
- **D5. Point awards, costs and eligible attributes** [open]. Choose the initial point
  balances, the awards per level and the cost to raise a primary. Decide which primaries
  can be invested in, whether costs rise with the current value, whether there are
  separate stat caps, and when the player can spend. Intelligence and Charm exist in
  the starting data without a derived effect in the current encounter.
  - **Recommendation**. Start both balances at zero. For each level reached in this
    fixture, grant two attribute points and one skill point. Spend one attribute point
    for one step of Strength, Dexterity, Concentration or Sense. Show the other primaries
    as read-only until the corresponding systems exist. Let the fixture's point budget
    and the validated profile envelope in D6 bound purchases. Use the same action
    eligibility as class promotion and save all unspent skill points for 22. A fixed cost
    makes the first allocation easy to understand. Escalating pricing, refunds and respec
    need their own policy.
  - **Expert view**: Keep two attribute points, one skill point, cost one and the four
    eligible primaries for the fixture. The reference awards points from the level
    just reached and checks cost and cap against the base primary. One Strength point
    can leave attack and defence unchanged because both use half Strength rounded
    down. Show primaries and derived values, and test a purchase with a visible
    derived effect.
  - **Owner's choice**: pending.
- **D6. Class and level modifiers, profile bounds and current vitality** [open].
  Choose which effective values classes and levels affect, their exact gains and order,
  when recomposition takes effect for voluntary actions and for levels gained from a
  death, how to preserve current health after a maximum changes, and whether to define
  class-dependent mana capacity here or with active resources in 23. Decide the
  allowable resulting speed and combat bounds, including the boundary when a different
  hand is equipped. Today M19 derives hit from Concentration, dodge and speed from
  Dexterity, defence from Strength and critical chance from Sense and Concentration.
  M20 bounds effective hand attack at 13–21, independent of authored period and reach.
  The proposed eight spendable points can take Strength from 12 to 20. The current
  waystaff would then reach 24 attack.
  - **Recommendation**. Preserve the M19 relationships and keep M20's weapon interval
    and reach. Try maximum health equal to the current base plus 3 per level gained
    and a flat bonus from the current class. As candidate fixture modifiers, the
    sturdier line adds 8 and 16 health at its first and second tiers. The accuracy line
    adds 4 and 8 health and 1 and 2 hit at those tiers. Apply only the current tier
    bonus. The starting role has zero class modifiers. Keep current health in absolute
    units, clamp to the new maximum if needed and preserve death. Keep active mana
    and the usable maximum mana rule for milestone 23. Validate a new effective
    envelope against all reachable approved allocations and authored hand rows.
    Keep the individual weapon authoring bounds and support Dexterity growth in the
    existing speed formula. Test recomposition while equipped and unequipped, wounded
    and walking. An accepted allocation must leave a legal character able to switch
    to another eligible weapon. Recompose on the accepted event. A voluntary action
    can update speed before walking in its tick. A kill awards XP after walking, so
    the new speed first applies to the next step and leaves travel already completed
    intact. The next strike resolution uses the latest accepted profile.
  - **Expert view**: Change the proposed current-health rule. For a living player, add
    a positive increase in maximum health to current health. Clamp when the maximum
    falls and preserve zero health. The reference adds positive maximum HP and MP
    changes this way. It preserves the health deficit and makes the class bonus
    visible immediately. The owner must choose whether to allow this partial healing
    in combat. Keep milestone 20's cadence and reach, and leave mana for milestone 23.
    Test reachable extremes. Eight additional Strength points give 24 attack with
    the waystaff and 20 unarmed. Eight additional Dexterity points give the blade
    20 attack and a speed of 6.8 m/s from the Mobility origin.
  - **Owner's choice**: pending.
- **D7. Requirements on equipment** [open]. Choose whether to keep the milestone 20
  rules or add progression requirements. If adding requirements, choose whether
  level, class or family, and primary thresholds gate the shipped waystaff and light blade. Decide whether
  multiple declared requirements all apply, whether primary thresholds use permanent
  attributes or effective values, and what happens if an accepted change
  makes an equipped item ineligible. If D8 allows involuntary level loss, choose how
  an ineligible hand is resolved, including with a full bag. The current encounter checks
  life, active cast, possession and the slot's rules. Replacement uses the bag slot of
  the new item.
  - **Recommendation**. Express optional minimum level, class-line or exact-class,
    and minimum primary predicates. Require every predicate present on the row. Keep
    the current two weapon rows usable in the opening encounter and exercise positive,
    denied and promotion-family cases in the fixture tests. Require a legal initial
    inventory and keep a legal equipped hand throughout an atomic change. Reject a
    progression transition that would invalidate the equipped hand under the chosen
    rules. Provide named denials and preserve the item instance, inventory and effective
    stats. A visible gate on either weapon would change the milestone 20 playtest.
  - **Expert view**: Keep both opening weapons usable, require all declared predicates,
    choose exact class or class line as alternative class predicates and reject a
    promotion that would invalidate the hand atomically. Use starting values plus
    permanent purchases for primary requirements to avoid equipment counting toward its
    own requirement and to leave temporary effects for milestones 22 and 23. The
    reference checks final stats and does not revalidate equipment on promotion.
    Refusal should identify the item to remove. A full bag may require a legal
    replacement first. Milestone 26 still has to account for requirements that
    change outside a voluntary action.
  - **Owner's choice**: pending.
- **D8. Death, recovery and progress** [open]. Choose whether death removes any
  experience, and if so how much, whether it can reduce level or change class, and
  whether it acts before or after a same-tick XP award. The current encounter returns
  the player to the spawn after five seconds at full health without a penalty. Start
  and end bounds matter if XP can go below the previous threshold.
  - **Recommendation**. Preserve the existing death and respawn timing, full health on
    respawn and no progression penalty. The player retains class, level, purchased
    primaries and both balances. Use D3's eligibility at the lethal event for any gain
    in the same tick. Keep a future XP loss policy separate from the first progression
    encounter.
  - **Expert view**: Keep progression and the existing respawn without an XP penalty.
    The reference currently restores HP and MP in place, and lists death penalties as
    roadmap work. In rol-v2, resolve the reward on the monster's lethal event and pin
    eligibility against the existing per-tick order of melee attempts by identity
    followed by casts. A player who dies before that event loses their contribution.
    A player who dies afterward keeps their award.
  - **Owner's choice**: pending.
- **D9. Character panel, cues and visibility** [open]. Choose the comparison data the
  owner needs, the level-up feedback, and whether observers get level, class or a
  promotion cue. Options include extending the current HUD, a dedicated panel built
  from the existing UI primitives, and a developer-only promotion surface. An
  owner snapshot needs to agree with the equipped hand and public health and speed
  updates when changes share a tick.
  - **Recommendation**. Add one compact localized owner panel for level, class,
    current and required XP or cap status, both balances, primary allocation and class
    selection. Present the server's eligibility or denial for blocked actions. A short textual cue reports
    the level or class change. Group or correlate the owner progression and equipped
    stats by accepted revision so the panel cannot compare different states. Show
    observers authoritative changes to current/max health and walk within their
    existing audience. Keep allocations, point balances, XP, level and class private
    in this encounter. Revisit remote labels with the wider character interface.
  - **Expert view**: Keep the private panel and textual cue, with public vitality and
    movement through the area of interest. The reference shares level, class and a
    level-up effect. In rol-v2, appearance already sends current and maximum health
    and the walk. Update maximum health for actors already in view and test that
    an older combat event at the re-entry tick cannot replace fresher appearance
    health. Keep the progression and hand comparison coherent through multiple
    changes on one tick, including an equipment swap. Revisit remote level,
    class and celebration in milestone 31.
  - **Owner's choice**: pending.

## Acceptance criteria

- The approved progression tables load. Invalid identity, unreachable or cyclic
  promotions, invalid thresholds, caps, field or profile bounds and missing text keys
  are refused at their relevant boundary, with actionable location information. The
  gameplay hash changes when authored progression data changes.
  [check: typed data, validation and handshake tests]
- A kill from melee or Ground Burst credits the approved recipient and amount once on
  its lethal transition even with competing same-tick intents. The tests pin priority,
  tied or ineligible contributors, missed hits and the drop reservation independently.
  Cover a contributor who dies and respawns before the kill, a departure, and a monster
  that returns home and starts a new fight.
  The same seed and applied intents produce identical award and death events.
  [check: deterministic server reward and lifecycle tests]
- The starting state and exact threshold, multi-level excess, both point awards, cap,
  death and respawn match the approved rules. Allocation and both promotion transitions
  succeed under approved inputs. Premature promotions, invalid lines, ineligible
  actions, overspending and repeated promotions have named denials and leave the
  accepted state intact.
  [check: progression aggregate and intent tests]
- Growth changes the approved effective profile while preserving or transforming current
  health as approved. An already scheduled strike keeps its tick on a legal change
  and resolves from the effective values at that tick. Pin the first movement step
  using a new speed after each source of progression. Client and bot prediction
  converges on the authoritative walk and the higher speed respects the narrow
  steep terrain corner covered by the milestone 19 rule.
  The current equipped and unarmed configurations remain valid over reachable purchases.
  Exercise accepted and refused equipment requirements if chosen and cover the selected
  behavior when a transition would invalidate the equipped hand.
  [check: profile composition, equipment and walk replay tests]
- Real-socket clients complete the kill, award, purchase and promotion loop. Capture
  private progression at entry and after changes. Put a purchase and an equipment
  swap in one tick and check that each accepted state pairs its own revision and
  effective hand values. A remote observer gets the approved current and maximum health and
  walk state in view and on re-entry. At re-entry on a tick with earlier combat
  events, retain the newest health state. A private award or denial reaches only its owner.
  Verify ordering, denial correlation and changes when the connection is conditioned.
  Include XP, promotion and purchase traffic in the fixed trace, and report length-prefixed
  bytes per second per client against the plan's approximately 10 KB/s budget.
  [check: end-to-end audience, owner snapshot and conditioned replay tests]
- The character panel and bag show matching accepted values and approved localized
  labels after a threshold, allocation, promotion and refusal. Exercise a panel click
  on each action. It sends the corresponding correlated intent, and clicks captured by
  the panel do not also select a target or order movement. Wire changes round-trip and
  have pinned examples. The stream decoder remains covered by its existing fuzzing.
  [check: protocol, client state and localized HUD tests]
- A fixed offscreen scenario starts near a level threshold. Probe the XP and level
  regions and the gain cue after the kill. Probe the class row after promotion,
  then the primary and effective hand rows after a purchase with a derived effect.
  Put a combat number over the bag's comparison in the scripted camera and verify
  that the panel remains readable in that frame.
  [accept: acceptance_progression_updates_owner_panel]
- Play the local encounter through both class tiers in two windows. Review whether the
  path to the first promotion, spending control and panel reads clearly and whether
  the chosen kill counts and class differences feel appropriate. Compare with a player
  who invested and equipped differently.
  [owner]

## Tests

- `cargo xtask check` covers approved worked examples of thresholds, rewards and
  derived values; table and cross-row validation; exact event order; accepted and
  refused intents; effective hand bounds, health and life-cycle changes; protocol
  version, encoding and fuzzing; and local English and Brazilian Portuguese
  presentation. Reuse the real-socket test clock and existing conditioned controls.
  Extend `same_tick_swaps_keep_private_comparison_revisions_and_public_strike_binding`
  or retain it alongside a progression variant. Extend
  `cast_phases_owner_inventory_and_appearance_round_trip_within_bounds` when changing
  the owner snapshot, and retain the steep-terrain movement regressions. Record why
  any pinned bytes or fixture expectations change by design.
- `cargo xtask accept` checks `acceptance_progression_updates_owner_panel` and retains
  milestone 20's equipment, combat cue and HUD layering coverage.
- `cargo xtask stress` records the current machine's adapter and valid timestamps in
  the release fixture at both crowd zooms. Report CPU and GPU frame cost, including
  the progression panel in the combat view. Compare runs on matching hardware.

## New concepts

- **Experience threshold.** An amount of earned experience required to gain the next
  level. The progression rules consume it in order and account for excess and the cap.
- **Point balance.** Points earned at level-up that can be spent on a primary or saved for
  the future skill system. The player owns spending and its denials.
- **Class tier and promotion line.** A class id describes the player's current role.
  An authored link declares which class can follow it, with an independent level gate.
- **Effective profile recomposition.** Starting values, purchases, class and equipment
  produce the runtime values the server uses for vitality, movement and combat.
- **Progression snapshot.** A bounded owner state sent at entry and on an accepted
  change. Its revision or correlation keeps the panel and equipped comparison coherent
  without running advancement rules in the client.

## Notes for the plan

- Milestone 22 consumes the earned skill point balance and class eligibility to learn
  and rank passives. Decide stacking and the order of recomposition with learned changes.
- Milestone 23 defines active resources, mana spending and recovery, magical mitigation
  and the recomposition rules under timed effects.
- Milestone 26 composes equipment eligibility, refining, gems and wear with progression.
  Decide the runtime representation of an equipped instance that loses effectiveness.
- Milestone 29 decides how in-memory progression moves between spaces before persistence.
- Milestone 30 persists the approved level, XP remainder, class, point balances and
  purchased primaries on the selected character. Keep loopback fixture setup separate
  from account entry and restoration.
- Milestone 31 connects class promotion to NPCs or quests and decides party credit and
  visibility of progression in social interfaces.
