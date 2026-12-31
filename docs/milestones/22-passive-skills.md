# Milestone 22: Passive skills

Status: Done (2026-12-31, PR #50)

## Goal

Earn the first skill point in the existing encounter, buy a passive rank and see what it
changes in the skill book, character panel and combat. Learn a second rank and compare
a flat bonus with a bonus that grows as a primary attribute increases. Swap weapons to
see when a learned passive applies. Every class line has its own choice alongside a
shared passive. Two players can make different purchases with the same progression curve.

## Scope

The [roadmap entry](../PLAN.md#phase-4-looking-like-a-game) covers flat and
attribute-scaled passives, ranks and spending skill points. D1–D7 record the owner's
choices for the fixture, rules and panel. Milestones
[19](19-attributes-combat-formulas.md), [20](20-equipment-stats-and-weapon-types.md)
and [21](21-progression.md) supply the encounter, weapons, class lines and points.

1. **Authored passives and validation.** Author one shared passive and one passive for
   each of the Soldier, Muse, Hawker and Dealer lines. Store their stable identities,
   rank rows, eligibility and effect values in versioned game tables read by `rol-data`.
   Include the passive bytes in the gameplay hash seen by clients and bots.
   Validate duplicate identities, rank sequence, costs, class and weapon references,
   effect units and reachable effective values before the server starts. Report the
   source file, row and field when data is invalid. The adapter converts the validated
   rows for `rol-server`. The active Ground Burst definition retains its existing cast,
   damage and cooldown.
2. **Learn and advance ranks.** The `Player` owns learned ranks and its skill point
   balance and starts with no learned passives. A ticked request names the passive and
   the desired rank. Rank 1 costs one point and requires level 2. Rank 2 costs two
   points and requires level 3. The server checks the exact next rank, points, level,
   any required class line, and whether the player is alive and out of a cast. The
   command phase may accept a purchase during pursuit or melee. Install the rank and
   spend the points together. A refused or repeated request returns a named private
   result and retains the rank, balance, equipment, effective profile and owner revision.
   The existing request correlation lets the client show that result. Skill learning
   has no visual cast execution.
3. **Activation and effective profile.** A passive with a weapon condition applies
   when the matching family is in the main hand. Rebuild melee attack and horizontal
   speed from the current base and applicable rank totals when the player learns, ranks
   up, allocates a primary, promotes, equips or unequips. Reuse
   `Player`'s authority over progression and equipment and the `Space` publication path.
   Keep equipment eligibility based on permanent primaries as in milestone 21. Retain
   the scheduled strike tick, target, existing strike presentation and all approved
   health policies. Resolve the next attempt using the profile effective at its tick.
   If speed changes, send the walk starting at the first step at that speed so client
   and bot prediction use the same value. Validate the effective range of hand values
   separately from the authored weapon inputs and the composed hand before passives.
4. **Skill book and verification.** A separate localized passive page shows all five
   rows, including those outside the player's class line. It shows ranks, remaining
   points, next cost, benefits, requirements and activation. A purchase has a private
   confirmation or named denial. Use the existing HUD cues for casting and death and
   the correlated result to explain a refused purchase. The book, character panel and
   bag use the same accepted owner revision at entry and on every change to ranks,
   equipment or progression. `app` owns input and applies the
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
- The complete original passive catalog, delivered in a dedicated later milestone.
- New dependencies, assets, effects, animations, general UI infrastructure or skill
  editor tooling. The scope is one encounter and a bounded, player-only catalog.

## Reference behavior verified during drafting

The local Java `roseonline-like` project is a design reference. These observations
describe that Java implementation.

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

## Decisions recorded from the owner

The recommendations and expert views document the drafting discussion. The scope and
the owner's choices define the implementation.

- **D1. Playtest roster, effects and values** (answered 2026-12-31).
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
  - **Expert follow-up for five entries**. Keep the proposed Focused Strike and Quick
    Step. Both origins see +1 and +2 attack at the proposed Muse ranks before allocating
    attributes. At rank two, Mobility can raise Concentration from 11 to 12 for +2 to +3
    attack while the hand's base stays the same. Dealer can combine both speed bonuses
    and demonstrate the first faster or slower step after equipment changes. Put the
    complete original catalog in a dedicated spec under roadmap item 31 once its combat
    and acquisition rules are known.
  - **Synthesis**: Keep Trail Rhythm, Firm Grip and Keen Edge at the proposed values.
    Muse-line Focused Strike adds 15% or 25% of permanent Concentration to basic melee
    attack with any hand, rounded under D5. Dealer-line Quick Step adds 0.3 or 0.6 m/s
    of horizontal speed with the light blade. It can add to Trail Rhythm and shows how
    a hand swap changes the authoritative walk. Both use the effect targets in D5.
  - **Owner's choice**: One shared passive plus one for each class line gives every
    line two investments in this encounter. Use these rank 1 and rank 2 totals:
    - **Trail Rhythm** (shared). Add 0.2 or 0.4 m/s of horizontal speed with any hand.
    - **Firm Grip** (Soldier line). Add 2 or 4 basic melee attack with the waystaff.
    - **Focused Strike** (Muse line). Add 15% or 25% of permanent Concentration to
      basic melee attack with any hand.
    - **Keen Edge** (Hawker line). Add 10% or 20% of permanent Dexterity to basic melee
      attack with the light blade.
    - **Quick Step** (Dealer line). Add 0.3 or 0.6 m/s of horizontal speed with the
      light blade.

    Use the composition in D5. Put the complete passive catalog in a dedicated later
    milestone under roadmap item 31.
- **D2. Skill-point spending and rank gates** (answered 2026-12-31).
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
  - **Synthesis**: Follow the expert's one-point and two-point prices, with minimum
    purchase levels 2 and 3. A player who buys rank 1 at level 2 can afford rank 2
    at level 4. That leaves one point for a second skill by the cap and makes the
    two investment paths meaningfully different for each line in the expanded roster.
    Keep the requested rank explicit.
  - **Owner's choice**: Start with no learned passives. Require level 2 and one point
    for rank 1, and level 3 and two points for rank 2. Request the destination rank
    explicitly. Rank 2 replaces rank 1. The existing progression yields four points,
    enough to finish one passive and start a second. A player who buys only the first
    rank at level 2 can first afford rank 2 at level 4.
- **D3. Learning eligibility and prerequisites** (answered 2026-12-31).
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
  - **Synthesis**: Use the flat list with level, points, previous rank and an optional
    class line. Let a Visitor buy Trail Rhythm from level 2. Either starting origin
    may choose either line, and both promotions in a line preserve its passive. The
    player can compare purchases through the same progression choices as milestone 21.
  - **Owner's choice**: Use a flat list with points, level, exact previous rank and an
    optional class-line requirement. A Visitor can buy Trail Rhythm at level 2.
    Either origin can choose any of the four lines. Both second classes in a line
    retain eligibility for the line's passive, including ranks already purchased.
- **D4. Weapon scope and inactive passives** (answered 2026-12-31).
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
  - **Synthesis**: Use the main-hand family as an activation condition. Allow an
    eligible character to buy before finding the matching drop. Swapping or unequipping
    suspends the effect, and re-equipping restores the same rank. This gives the book a
    concrete inactive state to explain. Apply these attack bonuses to melee.
  - **Owner's choice**: Keep weapon conditions independent of learning. The matching
    main hand activates the effect. Swapping away or unequipping suspends it and keeps
    the purchased rank and point balance. Equipping the matching family again restores
    the same effect once. Attack bonuses apply to basic melee. Ground Burst keeps its
    authored damage, cast and cooldown.
- **D5. Composition order, rounding and bounds** (answered 2026-12-31).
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
  - **Synthesis**: Rebuild from the milestone 21 profile and evaluate the compatible
    ranks against permanent primaries. Sum scaled attack numerators before dividing,
    then add the flat totals. Use the Dexterity 14-to-15 case to isolate scaling and
    check the resulting hand bounds separately from authored weapon limits. Recompute
    the reachable bounds for the expanded roster using the approved rank prices and
    test the live speed change if a hand swap can activate an additional speed bonus.
    With the proposed five entries and the one-point and two-point prices, the global
    maxima are 28 waystaff attack, 23 light-blade attack and 7.6 m/s with rank-two Quick
    Step and rank-one Trail Rhythm. One point per rank would also allow 7.8 m/s with
    both speed bonuses at rank two. Keep horizontal speed and attack as the two targets.
  - **Owner's choice**: Compose the milestone 21 base from permanent primaries, level,
    class and current hand. Each applicable learned rank reads the same permanent
    primaries. For melee attack, sum the scaled numerators, divide by 100 once, and add
    the rounded quotient and flat contributions to the base. For movement, add the
    active fixed speed bonuses before making the walk. Critical chance, cadence, reach
    and other profile rules stay as in milestone 21. Validate authored weapon inputs,
    the base hand and the reachable passive-adjusted profile separately. Under the
    selected ranks and prices, the maximum waystaff attack is 28, the maximum light-blade
    attack is 23 and the maximum horizontal speed is 7.6 m/s.
- **D6. Purchase timing and retained ranks** (answered 2026-12-31).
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
  - **Synthesis**: Reuse the attribute purchase rules in the command phase. Allow it
    during pursuit and melee, and deny it while dead or in an active cast. A purchase
    uses the balance at that point in the tick. Preserve the target and scheduled
    strike, and keep ranks and balances through death and valid promotion.
  - **Owner's choice**: Allow a living player to purchase during pursuit and melee.
    Deny purchases while dead or while a cast is active during the command phase.
    Validate against the point balance at that command, before movement, melee and
    due casts. Keep the current target and scheduled strike. Death and valid promotion
    preserve ranks and unspent points. Refunds and resets are outside this milestone.
- **D7. Skill book, feedback and audience** (answered 2026-12-31).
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
  - **Synthesis**: Give the five skills their own localized page. Show every row,
    with its rank, next price, benefit, requirements and weapon activation. Use the
    paired owner view for persistent eligibility and the existing HUD and correlated
    result for death or casting. That keeps the book aligned with the other panels
    and gives the player a specific explanation for a refused purchase. Keep the
    purchase and ranks private and publish their effects through the existing messages.
  - **Owner's choice**: Put all five rows in a separate localized passive page. Show
    current rank, points, next cost and benefit, purchase requirements and weapon
    activation in the paired owner revision. Use existing HUD cues for death and
    casting, and show the correlated purchase result with confirmation or a named
    denial. Ranks, points and purchase feedback stay private. Observers receive the
    resulting walk, equipment appearance, vitality and melee updates through the
    current area of interest.

## Acceptance criteria

- Versioned passive content loads and changes the gameplay hash. Invalid identities,
  rank sequence, cost, class or family references, effect units and reachable profile
  bounds report the relevant source. Ground Burst still deals 12 damage with a
  learned attack passive active, and its existing cast and cooldown still work.
  The catalog has a shared entry and an entry for each of the four class lines.
  A passive cannot enter the active cast path. [check: table, startup,
  handshake and cast regression tests]
- Rank 1 succeeds at level 2 for one point and rank 2 succeeds at level 4 for two
  points on the earliest funded path. Assert the exact remaining balance and test the
  rank-two level gate below level 3. Insufficient points, wrong class or level,
  skipped ranks, repeated requests, death and an active cast during the command phase
  have named denials. Assert the exact accepted event and unchanged state and revision
  on denial, including two requests for the same rank on the same tick. Exercise
  learning and activation in all four lines and a Visitor's purchase of Trail Rhythm.
  Verify rank and point retention through death and either second-class promotion in
  every line.
  [check: aggregate, ticked action and lifecycle tests]
- Firm Grip adds its flat waystaff bonus. Mobility with a rank-two Keen Edge and the
  light blade goes from 20 to 21 attack when Dexterity rises from 14 to 15 and base
  attack stays at 18. Mobility's rank-two Focused Strike goes from +2 to +3 attack as
  Concentration rises from 11 to 12, with unchanged base attack. A synthetic overlapping
  example exercises rounding and verifies source-order independence. Cover the maximum
  builds in D5, hand swaps, unequip and re-equip, and a deterministic strike that uses
  the new attack at the previously scheduled tick. Schedule its next interval under
  the milestone 20 rules. Test Quick Step and Trail Rhythm together, including the
  first step at the new speed after a hand swap or unequip and the steep-corner rule.
  [check: effective profile, weapon and walk replay tests]
- Two real-socket clients play the learn, rank-up, attribute and equipment loop.
  Learn with a nonmatching hand and equip the matching one to activate the effect.
  In both orders of a purchase and a swap on one tick, verify that each
  owner revision carries the hand, rank and values at that acceptance. Verify the first
  faster step in the owner's and observer's walks, the observer's current public
  state on re-entry to the area of interest, and no private rank, point or denial
  messages for the observer. [check: protocol and conditioned end-to-end tests]
- Extend the fixed 100-client combat trace with purchases and hand changes. Compare
  authoritative outcomes, direct and conditioned. For each run, report the highest
  average receive rate among the 100 clients, in bytes per second including message
  length prefixes, and compare it with the plan's 10,000 B/s target.
  [check: cast_crowd_trace_reports_traffic_and_matching_authoritative_results]
- In English and Brazilian Portuguese, the skill book shows all five entries with
  rank, points, next cost, benefit, requirements and activation. A book click sends
  its correlated intent and captures the gesture without triggering movement or
  targeting. Inspect the owner snapshot and visible rows across a successful purchase,
  a denial and a hand transition. With the book open, check that a server refusal while
  dead or casting shows its localized reason and leaves the accepted owner view intact.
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
- Schedule the complete original passive catalog as its own milestone under roadmap
  item 31. Draft its spec once the relevant combat rules and acquisition paths are known.
  The spec enumerates the shared skills
  and every first- and second-class entry, their ranks, acquisition and activation,
  and verifies the implementation against that list. Milestone 22's five entries
  exercise the system across all four lines now. Preserve stable skill identities and
  distinguish learning from activation.
