# Milestone 22: Passive skills

Status: Draft

## Goal

Earn the first skill point in the existing encounter, buy a passive rank and see what it
changes in the skill book, character panel and combat. Learn a second rank and compare
a flat bonus with a bonus that grows as a primary attribute increases. Swap weapons to
see when a learned passive applies. Two players can make different purchases with the
same progression curve.

## Scope

The [roadmap entry](../PLAN.md#phase-4-looking-like-a-game) covers flat and
attribute-scaled passives, ranks and spending skill points. This draft uses D1–D7 as
proposals. The final fixture, rules and panel follow the owner's answers. Milestones
[19](19-attributes-combat-formulas.md), [20](20-equipment-stats-and-weapon-types.md)
and [21](21-progression.md) supply the encounter, weapons, class lines and points.

1. **Authored passives and validation.** Author a small set of passive skills with stable
   identities, rank rows, eligibility and effect values in versioned game tables read by
   `rol-data`. Include the passive bytes in the gameplay hash seen by clients and bots.
   Validate duplicate identities, rank sequence, costs, class and weapon references,
   effect units and reachable effective values before the server starts. Report the
   source file, row and field when data is invalid. The adapter converts the validated
   rows for `rol-server`. The active Ground Burst definition retains its existing cast,
   damage and cooldown.
2. **Learn and advance ranks.** The `Player` owns learned ranks and its skill point
   balance. A ticked request identifies the skill and the rank the player wants to buy.
   The server checks the current rank, cost, class and other approved requirements and
   the player's ability to act. Install the reviewed rank and spend points in one
   accepted change. A refused or repeated request returns a named result and retains the
   rank, balance, equipment, effective profile and owner revision. The existing private
   request correlation lets the client show that result. Skill learning has no visual
   cast execution.
3. **Activation and effective profile.** Resolve which learned passives apply to the
   proposed class and hand and rebuild the affected values from their inputs when the
   player learns, ranks up, allocates a primary, promotes, equips or unequips. Reuse
   `Player`'s authority over progression and equipment and the `Space` publication path.
   Keep equipment eligibility based on permanent primaries as in milestone 21. Retain
   the scheduled strike tick, target, existing strike presentation and all approved
   health policies. Resolve the next attempt using the profile effective at its tick.
   If speed changes, send the walk starting at the first step at that speed so client
   and bot prediction use the same value. Validate the effective range of hand values
   separately from the authored weapon inputs and the composed hand before passives.
4. **Skill book and verification.** A localized skill book shows the current ranks,
   remaining skill points, rank cost, requirements and approved activation or denial
   feedback. It lets the player request a purchase and tell why a learned effect is
   inactive. The book, character panel and bag use the same accepted owner revision at
   entry and on every change to ranks, equipment or progression. D7 defines which
   transient availability cues appear in the book. `app` owns input and applies the
   server messages, `ui` draws the views and the renderer receives plain data. Version
   the wire change and bound the owner payload. Public movement, vitality and melee
   messages keep their existing audiences. Exercise the book in the scripted combat
   view and both crowd zooms on the current machine. Exercise the purchase and
   equipment loop in two clients and extend the fixed 100-client combat trace.

## Out of scope

- New active skills, casting rules, mana, temporary buffs, debuffs, statuses and enemy
  skills (23). Passives neither start a cast nor occupy the Ground Burst hotkey.
- Ranged combat and ammunition (24), and new weapons, consumables, equipment slots,
  refining, gems and wear in their roadmap milestones (24–26).
- Accounts, persistence and character selection (30), and trainers, quests, inventory
  skill books, class progression quests and social systems (31).
- New dependencies, assets, effects, animations, general UI infrastructure or skill
  editor tooling. The scope is one encounter and a bounded, player-only catalog.

## Reference behavior verified during drafting

The local Java `roseonline-like` project is a design reference. Its implementation
is distinct from the original game's behavior and from the proposals below.

- `server/player/skill/PlayerSkillBook.java` checks acquisition, class, level, stats,
  prerequisites, slots and points before learning a first rank. Rank-up advances to
  the next entry of the learned line, with its own requirements and cost. The caller
  receives detailed denials.
- `server/player/attribute/PlayerAttributeCalculator.java` filters applicable passives
  against the equipped items, prepares primary stat contributions before applying the
  derivation, then collects fixed, percentage and stat-scaled contributions to derived
  values. `SkillEffect.StatScaledAttributeModifier` divides each primary by its divisor
  before multiplying. The calculator sums direct rates, applies them once to a baseline
  without direct passive or temporary modifiers, then adds the flat contributions.
  `PlayerEquipment.matchesRequiredEquipment` and `SkillCasting.matchesRequiredEquipment`
  check a weapon condition against the main hand and can check a subitem condition
  against the off hand. Learning and rank-up from points have separate requirements.
- `SkillBookPanel` and `SkillBookViewModel` implement the pages, and
  `PlayerSkillBook.getTree` filters the tree by acquired class.
  `PlayerSkillLearnRequest` and `PlayerSkillLevelUpRequest` distinguish the first purchase
  from rank-up. The small catalog here can express both through one action per row.
- `Player.learn` and `Player.levelUp` delegate to `PlayerSkillBook`. This purchase path has
  no explicit death or cast checks. Those checks exist in `Player.cast`.

## Decisions needed before starting

- **D1. Playtest roster, effects and values** [open]. Choose which classes receive a
  passive in this encounter, whether a shared option is available and which derived
  values each rank changes. Compare one shared and two class-line choices with a
  larger catalog representing all four lines. The current encounter supplies an
  original waystaff and light blade and has only four total spendable skill points.
  - **Recommendation**. Try three original passives with these candidate rank totals.
    Shared Trail Rhythm adds 0.2 or 0.4 m/s to horizontal speed. Soldier-line Firm Grip
    adds 2 or 4 attack with the waystaff. Hawker-line Keen Edge adds attack based on
    10% or 20% of permanent Dexterity with the light blade. Muse and Dealer can use the
    shared passive. Two lines give contrasting weapons and leave a shared experiment
    for every class. Keep the other combat values on the milestone 21 profile.
  - **Expert view**. Keep the three passives. They demonstrate speed, flat and
    primary-scaled attack, and weapon activation in one encounter. Muse and Dealer
    exercise the shared effect and can get specialization choices in a later catalog.
    Milestone 20's waystaff is a physical Strength weapon. Firm Grip tests that hand
    within this fixture and leaves future class affinities open.
  - **Owner's choice**: pending.
- **D2. Skill-point spending and rank gates** [open]. Choose the number of ranks, their
  prices and minimum purchase levels. Decide whether the encounter should let players
  fill their eligible catalog at level 5 or preserve a specialization choice at the
  cap. Milestone 21 yields one skill point per level after entry, four in total at level 5.
  - **Recommendation**. Start with no learned passives. Each passive has two ranks at
    one skill point each, with rank 1 available from level 2 and rank 2 from level 3.
    Request the next rank explicitly so a stale request for rank 1 cannot also buy
    rank 2 by accident. Apply the current rank total once. Preserve the existing earning
    rate. A player can sample two rank-one effects, or focus on one and see it advance.
  - **Expert view**. Charge one point for rank 1 and two for rank 2. A first
    purchase is possible at level 2. By level 3, a player with two eligible skills can
    try both first ranks or save for rank 2 at level 4. At level 5, a Soldier- or
    Hawker-line character can max one and buy the other's first rank. With the
    one-point price for both ranks, these lines can max both skills, and Muse and Dealer
    have two points left over. Choose one point per rank if the goal is to show rank 2
    at level 3. The Java reference replaces the rank in its existing slot and charges
    the price of the corresponding row. Keep the explicit destination rank in rol-v2
    to prevent a delayed request from advancing the skill again.
  - **Owner's choice**: pending.
- **D3. Learning eligibility and prerequisites** [open]. Choose a flat list or
  prerequisite tree and the supported conditions for learning the first or later rank.
  If a requirement names an exact class, decide whether a promotion blocks only the
  next purchase or also suspends an already learned effect. A class-line requirement
  covers that first class and its two second classes under milestone 21's terminology.
  The reference supports required skills and primary values as well as class, level
  and points.
  - **Recommendation**. Use a flat list with minimum level and optional class-line
    requirements. The current rank is the only rank prerequisite. Either starting origin
    may choose the same class line. Give a wrong-line or premature request a named
    denial. Keep the chosen class line eligible after either of its promotions. Defer
    linked trees, exact-class gates, required primaries and acquisition items until
    there is a catalog with a reason for them.
  - **Expert view**. Keep the flat list with minimum purchase level, optional class
    line and previous rank. Let a Visitor buy Trail Rhythm once the level gate is met.
    Either origin can take either line, and both promotions in each line preserve
    eligibility and activation. `ProgressionRules::class_line` already resolves the
    line. Reserve primary and linked skill requirements for a catalog that uses them,
    and consider acquisition by trainer, quest or item in milestone 31.
  - **Owner's choice**: pending.
- **D4. Weapon scope and inactive passives** [open]. Choose whether a weapon condition
  gates learning, gates effects or is absent. Choose what happens to the rank and cost
  when the player swaps, unequips or returns to the qualifying hand. The proposed
  attack bonuses target ordinary physical attacks. Active skill interactions belong
  to milestone 23.
  - **Recommendation**. Keep learning independent of the current weapon. A declared
    family activates the passive's effects only with the matching main hand. Other
    hands switch the effects off and preserve the rank and spent points. Returning to
    that hand restores the same rank's effect once. Apply the two attack examples to
    ordinary physical attacks. Ground Burst retains the damage in its own table.
  - **Expert view**. Keep purchase eligibility independent of the hand. A main-hand
    family match is enough for this encounter. Unequip and hand swaps preserve rank and
    balance, and re-equipping restores the original effect once. Apply the attack
    bonuses to melee and keep Ground Burst's 12 damage from its definition. The Java
    reference can also modify an active skill's resource cost through
    `Player.resolveSkillCost`. Leave active skill interactions for milestone 23,
    ranged weapon families for 24 and equipment wear for 26.
  - **Owner's choice**: pending.
- **D5. Composition order, rounding and bounds** [open]. Choose whether rates multiply
  the destination's base, scale a named primary or support both, and whether a passive
  can feed another passive. Choose where to round and which effective values the first
  catalog can modify. The current hand validator covers attack 13–24. A legal purchase
  and rank may exceed its old bound even though the authored weapon is unchanged.
  - **Recommendation**. For this fixture, use fixed additions and additions scaled by
    a named permanent primary. Build the milestone 21 base from starting attributes,
    purchases, level, class and the current hand. Evaluate each compatible passive
    independently from those inputs. For the integer attack target, sum the exact
    scaled numerators, divide by the common denominator once, then add that result and
    the flat additions to the base. For horizontal speed, add the fixed speed bonus
    before making a walk. Retain the existing critical chance formula, weapon cadence,
    reach and other profile values.
    Validate the reachable combinations of ranks, budgets, class, primaries and hand
    against effective limits. If D1 stands, the proposed maxima are 28 waystaff attack
    (24 + 4), 23 light-blade attack (20 + floor(19 × 20%)) and 7.2 m/s (6.8 + 0.4).
    These are worked fixture values for validation alongside the existing weapon inputs.
  - **Expert view**. Keep attack and speed as the two targets. Compute from a
    permanent primary and round attack once after summing the scaled terms. The Java
    reference includes equipment and passive primary bonuses before derivation and
    truncates each primary-scaled term before multiplication. Preserve the existing
    weapon and base hand checks and validate the effective hand separately.
    The current tables give the proposed maxima of 28 waystaff attack, 23 light-blade
    attack and 7.2 m/s. The Keen Edge rank-two example also checks out. Dexterity
    14 to 15 changes the effective attack from 20 to 21 while the base stays at 18.
    Carry destination-relative rates, modified primaries and timed composition to
    milestone 23, and composition with equipment degree to 26.
  - **Owner's choice**: pending.
- **D6. Purchase timing and retained ranks** [open]. Choose whether learning and
  ranking may happen while pursuing, fighting or casting and whether there are refunds
  or losses on death or promotion. A change during combat has to preserve the accepted
  movement, target and deadline of any strike already scheduled.
  - **Recommendation**. Follow the availability rules for milestone 21 attribute
    spending. Allow a living player to spend during pursuit and melee, and refuse
    purchases during an active cast or while dead. Apply the accepted change before
    movement and strikes in its tick and preserve previous deadlines. Keep learned ranks
    and spent points through death and valid promotions. Save refunds, resets and
    persistence for later milestones.
  - **Expert view**. Keep the milestone 21 action rules and retain ranks and skill
    points through death and valid promotions. Use the points present during the
    command phase, which runs before movement, strikes and cast completion. A cast
    still active during that phase blocks a purchase even if it completes later that
    tick. The Java purchase path lacks those explicit death and cast checks and
    supports guarded removal with refunds. Defer a reset policy.
  - **Owner's choice**: pending.
- **D7. Skill book, feedback and audience** [open]. Choose a passive list in a skill
  book, an extension to the character panel or the first page of a multi-page book.
  Specify which rows show excluded classes, how a learned rank can look active or
  inactive, and what other players should see on learning or ranking up.
  Decide whether the book shows purchase requirements from level, class, rank and
  balance alone or also shows transient unavailability while dead or casting, using
  the existing server messages for those transitions.
  - **Recommendation**. Use one compact localized passive page reachable separately
    from the character panel. Show the current rank, the next cost, the level or class
    gate and the effect's activation from the owner view. Keep incompatible rows in
    the list with their class requirement. Use a short owner
    confirmation or named denial, including the server's answer when a cast or death
    blocks a purchase. The book can rely on the existing cast and death cues in the
    HUD. Keep ranks and points private. Other players see authoritative movement,
    vitality where applicable and the normal melee result through their current view.
    Leave active pages and public celebration for later milestones.
  - **Expert view**. Keep one compact page and show all three rows with rank, next
    cost, benefit and required weapon. The learned effect's activation follows the
    hand. Eligibility to buy follows rank, balance, class and level from the paired
    owner view. Death and casting can change between those revisions. If the book
    shows those transient cues, use the existing transition messages with
    `ActionResult` as the final answer to the click. Observers receive the existing
    walk, equipment appearance, vitality and melee updates.
  - **Owner's choice**: pending.

## Acceptance criteria

- Versioned passive content loads and changes the gameplay hash. Invalid identities,
  rank sequence, cost, class or family references, effect units and reachable profile
  bounds report the relevant source. Ground Burst still deals 12 damage with a
  learned attack passive active, and its existing cast and cooldown still work.
  A passive cannot enter the active cast path. [check: table, startup,
  handshake and cast regression tests]
- A player can buy rank 1 and then rank 2 at the agreed levels and cost, keeping an
  exact remaining balance. Insufficient points, wrong class or level, skipped ranks,
  repeated requests and the approved unavailable states have named denials. Assert
  the exact accepted event and absence of any state or revision change on denial,
  including two requests for the same rank on the same tick.
  Verify death and promotion against the chosen retention rule.
  [check: aggregate, ticked action and lifecycle tests]
- The effective profile matches the approved flat and primary-scaled examples. If the
  recommendations stand, Mobility's rank-two light blade changes from 20 to 21 attack
  when Dexterity rises from 14 to 15, a step where its base attack stays at 18. A
  synthetic overlapping example exercises rounding and verifies that recomposition is
  independent of source order. Cover the approved maximum builds, hand swaps,
  unequip and re-equip, and a deterministic strike that uses the new attack at the
  previously scheduled tick. Its next interval follows the milestone 20 contract.
  With a speed bonus, check the first faster step and preserve
  the steep-corner rule. [check: effective profile, weapon and walk replay tests]
- Two real-socket clients play the learn, rank-up, attribute and equipment loop. If
  D4 stands, learn with the wrong hand and equip the matching one to activate the
  effect. In both orders of a purchase and a swap on one tick, verify that each
  owner revision carries the hand, rank and values at that acceptance. Verify the first
  faster step in the owner's and observer's walks, the observer's current public
  state on re-entry to the area of interest, and no private rank, point or denial
  messages for the observer. [check: protocol and conditioned end-to-end tests]
- Extend the fixed 100-client combat trace with purchases and hand changes. Compare
  authoritative outcomes, direct and conditioned. For each run, report the highest
  average receive rate among the 100 clients, in bytes per second including message
  length prefixes, and compare it with the plan's 10,000 B/s target.
  [check: cast_crowd_trace_reports_traffic_and_matching_authoritative_results]
- In English and Brazilian Portuguese, the skill book shows the approved rank, points
  and learning or activation state. A book click sends its correlated intent and
  captures the gesture without triggering movement or targeting. Inspect the owner
  snapshot and visible rows across a successful purchase, a denial and a hand
  transition. If D7 adds transient availability cues, check death, respawn and cast
  completion or cancellation with the book open.
  [check: client interaction, view and localization tests]
- In a fixed offscreen combat view, render the book at entry, after a rank purchase and
  after a weapon-dependent effect changes. Probe the rank, point and activation rows
  and the paired effective value in the character or bag display.
  [accept: acceptance_passive_skill_book_shows_authoritative_ranks]
- Compare the investment paths and both weapons in two clients. Judge whether the
  first purchase, rank-up and inactive weapon bonus are understandable at the existing
  progression pace. Use the [live review procedure](../CONVENTIONS.md#live-two-client-review)
  if reviewing offscreen, and inspect the current machine's stress report. [owner]

## Tests

- `cargo xtask check` covers validation, exact acceptance and denial, rank spending,
  deterministic composition, the active skill regression, same-tick ordering,
  authoritatively replicated speed, localization, protocol round trips and pinned bytes.
  Extend the existing real-socket test clock and the fixed combat trace with passive
  purchases and at least one hand transition. Preserve the bounded decoder and its fuzzing.
- `cargo xtask accept` runs
  `acceptance_passive_skill_book_shows_authoritative_ranks` alongside the progression,
  combat and equipment cases already in the gate.
- `cargo xtask stress` records the current machine's adapter and valid GPU samples in
  the two crowd zooms and the combat view with the skill book. Compare compatible
  hardware and report the CPU and GPU timings and sample counts.

## New concepts

- **Passive skill.** A learned effect that participates in the player's effective
  profile when its requirements are met. It has no cast execution.
- **Skill rank.** The current learned tier of one skill. Buying the next tier changes
  its effect and consumes a measured amount from the skill point balance.
- **Primary scaling.** An effect whose magnitude reads a permanent primary, so
  allocating a relevant attribute can change a learned passive's contribution.
- **Activation condition.** A game condition such as the matching equipped weapon that
  determines when a learned effect applies. The learned rank records the purchase.
- **Skill-book view.** The private rank, eligibility and activation data paired with the
  current profile revision so the client can present its controls from the server's word.

## Notes for the plan

- Milestone 23 decides whether active ranks and timed effects use the same learning
  lifecycle and how temporary modifiers combine with permanent passive contributions.
- Milestone 24 decides how passive activation applies to ranged weapon families and
  which public values those attacks require.
- Milestones 29 and 30 decide how learned ranks and the unspent balance follow a space
  transfer and survive character restoration. The effective profile can be rebuilt
  from the recorded ranks, permanent attributes, class and hand. Leave the policy for
  catalog changes and refunds to the milestones that introduce persistence and resets.
- Milestone 31 considers trainers, skill books as acquisition sources, larger catalogs
  and resets. Preserve stable skill identities and distinguish learning from activation.
