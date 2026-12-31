# Milestone 23: Active skills, buffs, debuffs and statuses

Status: Done (2026-12-31, PR #51)

## Goal

Play an encounter using four active skills and see the resulting health and timed effects
in two clients, including after entering the area of interest. Heal yourself or another
player, accelerate briefly, and slow and poison a living monster. The HUD shows mana,
cast outcomes and skill readiness.

## Scope

The [roadmap entry](../PLAN.md#phase-4-looking-like-a-game) covers active skills,
target filters, buffs, debuffs and heals. D1–D11 record the owner's choices for the
playtest. Milestones
[18](18-skills-and-items.md) and [22](22-passive-skills.md) supply the existing cast,
equipment, progression and permanent passive profiles.

1. **Active definitions and targets.** Extend the versioned gameplay tables in
   `rol-data` and include the added data in the gameplay hash. Validate stable ids,
   target and effect combinations, reachable resource and profile values, timing and
   caps. The adapter builds pure domain values. Extend the current ticked cast intent
   to support self, actor and ground targets. Both origins start with the four skills
   in D1, and skill points continue to buy passive ranks. Ground Burst keeps its fixed
   point, ordered victims and eight-target cap. Field Mend targets a living player,
   including the caster. Wind Step targets the caster. Binding Thorn targets a living,
   vulnerable monster. Check eligibility and horizontal center distance at authorization
   and resolution. Follow actor targets by id and use their resolved positions for cues.
2. **Mana, healing and cast lifecycle.** The `Player` owns mana and cast deadlines.
   The `Space` coordinates casts. Both origins have 24 mana, full on entry and respawn.
   Recovery grants up to 2 mana every 20 ticks, starting 20 ticks after entry or respawn.
   Due casts resolve before recovery. Check affordability at authorization and resolution.
   A valid completion debits mana and starts the skill's individual cooldown and the
   caster's five-tick shared active-skill cooldown. The end tick is ready. A legal heal
   at full health applies zero healing and pays its normal cost. A rejected request
   preserves any existing cast, including in the command phase of its due tick. Explicit
   cancel, accepted walk, death, teleport and departure interrupt a cast. Casts continue
   through ordinary damage. Failed revalidation reports a named private reason and one
   public cancellation. Interrupted and failed casts spend zero mana and start zero
   cooldowns. Individual cooldowns survive death and respawn.
3. **Timed effects and effective values.** An actor owns its current timed effects.
   A pure rule context evaluates composition, expiry and pulses on server ticks.
   `Space` coordinates applications and periodic damage. Apply Binding Thorn's magical
   resistance to the direct hit and apply slow and poison to a surviving eligible target
   without a success roll. Store one active instance per effect definition on a target.
   Refresh its expiry and source, preserving the next poison pulse. At the start of
   the expiry tick, the effect is inactive. Process commands, movement, melee, due
   pulses, due casts and mana recovery in that order. A pulse on the refresh tick uses
   the prior source. Lethal pulses use the existing applied-damage, death and reward paths.
   Apply the combined timed speed rate once after permanent and eligible hand bonuses.
   Recompose after application, expiry, progression or equipment changes, preserving
   the scheduled strike. Publish effective speed from the first affected step. Slow
   affects monster wandering and chasing, and evade restores speed for the first step
   home. Follow D5 for death, teleport and departure, and validate all resource, queue,
   profile and effect bounds.
4. **Wire, HUD and verification.** Version the wire change, retain private request
   correlation and use ticked events for public execution, outcomes and effect state.
   Bind the four localized slots to `1` through `4` in D9 order. Preserve the caster's
   cast-phase audience. Deliver a heal, hit or pulse once per client that sees either
   participant. Re-entry recovers the visible target's active effects and deadlines.
   Keep mana and the correlated request receipt and private result owner-only. `app`
   dispatches input, `ui` presents the localized slots and state, and `scene` presents
   timed world cues using the existing animation and effects catalog. Exercise the
   fixture in two clients, the fixed 100-client trace and the release stress scene.

## Out of scope

- Ranged basic attacks, projectiles and ammunition (24), consumables (25), equipment
  wear and refinements (26), and sound (27).
- Accounts, persistence and transfers between spaces (29–30), and party, clan,
  trainer, quest and item acquisition systems (31).
- Skill ranks and acquisition, production catalog, monster casts, hard control,
  summons, resurrection, stealth, line of sight and PvP (D1, D3, D8).
- New dependencies, new render pipelines and general UI tooling.
- The complete original passive catalog has its own milestone under roadmap item 31.

## Reference behavior verified during drafting

The local `roseonline-like` Java project is a design reference. Its implementation
uses the following rules and is separate from the proposed fixture here.

- `AnimateSkillCasting` validates the caller, target, states, range and requirements.
  `Animate` debits `SkillCost` and starts cooldowns at accepted start. The application
  path checks that a direct target is alive and filters area victims again in
  `AnimateSkillEffectApplier`. The reference supports optional global and shared
  cooldowns and has an approach and queued-cast lifecycle.
- `AnimateSkillEffectApplier` separates healing, timed modifiers and timed combat
  states. Its harmful status success calculation can use resistance and avoid. The
  reference represents slow as a timed speed modifier. Some control states stop new
  intents, with different policies for movement and intents already underway.
- `AnimateBuffs` accumulates full poison and burn intervals, with one second as the
  default, and preserves individual source contributions. Its periodic calculation
  includes a full interval due exactly at expiry. Accepted replacement preserves a
  pulse that is already due and starts a new interval. `Animate.applyPendingDotDrain`
  caps poison at 1 HP and allows burn to kill.

## Decisions

- **D1. Active skill roster, fixture values and rank availability** (answered 2026-12-31). Compare a
  small shared catalog with class-specific unlocks or ranked active purchases. Decide
  which skill types are represented now and which need future rules or content.
  - **Recommendation**. Start every playtest player with the same four available
    skills. Keep Ground Burst's 12 damage, 12-tick wind-up, 50-tick individual cooldown,
    8 m range, 2.5 m radius and eight-target cap. Add Field Mend (heal 16 HP, 8 m, 8
    ticks to cast, 50-tick cooldown), Wind Step (self speed buff for 60 ticks, 4 ticks
    to cast, 90-tick cooldown), and Binding Thorn (one monster, 8 m, 8 ticks to cast,
    45-tick cooldown, 9 raw magical damage, 60 ticks of slow and 70 ticks of poison).
    The values are provisional playtest inputs. Use the existing active cast lifecycle,
    retain skill points for the milestone 22 passives, and revisit shared acquisition
    and rank purchases when active rank differences are authored. Defer summons,
    resurrection, stealth, projectiles and other specialty types to their own rules.
  - **Expert view**: Keep the four-skill fixture. Ground Burst is the existing ground
    cast regression. The three new entries cover healing, a beneficial timed modifier,
    and a hostile modifier and pulse. Keep skill points available for passives so two
    players can exercise every active path at entry. Design active acquisition and ranks
    when the catalog has content to distinguish them.
  - **Synthesis**: Follow both views. Keep the proposed values and make all four skills
    available to both origins on entry. A single two-client encounter can then exercise
    ground targeting, healing, speed changes and periodic damage while the existing
    skill-point budget continues to exercise passive purchases.
  - **Owner's choice**: Use the four shared skills and the encounter values above for both
    origins. This covers all four casts on entry and leaves skill points for passive ranks.
- **D2. Mana, cost and recovery** (answered 2026-12-31). Choose mana, stamina or free use, whether
  capacity is fixed or derived, when to pay, how regeneration works and what happens
  on cancellation, late denial and respawn.
  - **Recommendation**. Use 24 maximum mana on both origins. Start at full mana and
    restore it on respawn. Regain 2 per 20 ticks while alive, capped at maximum, in a
    phase after due casts. Ground Burst stays free; Field Mend costs 6, Wind Step 5 and
    Binding Thorn 8. Check at start, recheck at resolution and debit on a valid
    completion. Cancelling, dying or losing the target before completion spends
    nothing. Treat capacity, costs and recovery as authored encounter values. Leave
    Intelligence scaling, mana consumables and persistent restoration to the milestones
    that design them. The alternative is payment at start without refunds, as in the
    reference, which makes interrupted casts a resource risk.
  - **Expert view**: Pay mana and start cooldowns together on valid resolution. The Java
    implementation pays and starts deadlines at authorization. Resolution payment fits
    rol-v2's existing completion-based individual cooldown and keeps lost targets and
    cancelled casts easy to reason about. Run recovery after due casts, with the first
    recovery interval due 20 ticks after entry or respawn.
  - **Synthesis**: Keep the recommended capacity, costs and recovery, including the
    expert's first recovery deadline. Pair mana spending with the cooldowns in D4 so
    one valid resolution accounts for both. Recovery after due casts gives commands
    and casts a consistent balance even on a recovery tick.
  - **Owner's choice**: Use fixed mana, the stated costs and recovery after due casts. Charge
    on valid completion so payment and cooldowns account for the same outcome.
- **D3. Target filters and healing** (answered 2026-12-31). Choose the first relationship categories,
  whether an actor target follows the actor through the wind-up and whether a heal on
  a full target completes. Decide whether range is measured from centers or body edges
  and whether terrain can block a cast.
  - **Recommendation**. Wind Step targets self. Field Mend targets self or another
    living player in the same space. Binding Thorn targets a living, vulnerable monster.
    Ground Burst keeps its fixed point. Keep actor targets by id, recheck current life,
    eligibility and horizontal center distance at completion, and use the actor's
    current position as the impact anchor. An unknown, departed, dead, invulnerable or
    out-of-range target is refused at authorization or fails revalidation at completion.
    In-range healing restores up to the missing health. A legal full-health heal completes with
    zero applied healing. Use the existing range and ground checks for Ground Burst.
    Keep line of sight, PvP, party-only targeting and resurrection for their own rules.
  - **Expert view**: Follow actor ids and revalidate life, eligibility and range at
    completion. Accept a full-health heal with zero applied healing and the normal cost.
    The Java direct path checks that the target is alive on application, and its area
    path reapplies the target category filter to victims. The proposed direct-target
    range recheck belongs to rol-v2's approval policy.
  - **Synthesis**: Follow both views. Keep the same horizontal center-distance check
    at both phases. An actor cast follows a moving target within range, while Ground
    Burst stays at the chosen point. A legal heal at full health uses the normal
    payment and cooldown, with an applied amount of zero.
  - **Owner's choice**: Use the stated target filters and horizontal center distance at both
    phases. An actor cast follows its target by id, and a valid full-health heal applies zero.
- **D4. Global cooldown, cast interruption and failed completion** (answered 2026-12-31). Choose no
  global cooldown or a shared delay, its start phase and the effect of taking damage.
  Decide how control, failed revalidation and a cast still due later in the same tick
  affect a new request.
  - **Recommendation**. A valid completion starts the authored individual cooldown and
    a five-tick global cooldown across the four active skills, including Ground Burst.
    Use exclusive end ticks, with readiness at the end tick. A still-active cast
    blocks a new cast during the command phase. Keep explicit cancel, accepted walk,
    death, teleport and departure as interruptions. Keep ordinary damage from
    interrupting a cast and let D8 decide any hard control. Failed revalidation reports
    a private reason and a public cancellation, without starting cooldowns. Preserve
    the existing individual cooldown lifetime through death and respawn. Retain an
    individual's scheduled melee deadline across profile recomposition.
  - **Expert view**: Keep the five-tick global cooldown at valid completion and the
    existing order of commands, movement, melee and cast resolution. A request received
    in the command phase can receive `AlreadyCasting` on the existing cast's due tick.
    A lethal hit should retire the cast once and emit one public cancellation. Keep
    ordinary damage from introducing a new interruption rule.
  - **Synthesis**: Follow both views. A five-tick shared deadline gives skill chaining
    an observable rule while the longer individual cooldowns set each skill's pace.
    Keep the existing interruptions and the cast's ownership of its due tick until
    resolution. On failed revalidation, send the private reason and one public
    cancellation and leave the two cooldown deadlines untouched.
  - **Owner's choice**: Use the five-tick shared active-skill cooldown and the individual
    cooldown at valid completion. Keep the existing interruptions and keep payment and
    cooldowns tied to successful resolution.
- **D5. Effect identity, stacking, expiry and damage attribution** (answered 2026-12-31). Compare
  per-caster stacks with one effect per definition on a target. Decide refresh policy,
  pulse timing, source death or departure, and whether effects survive target death,
  home return or same-space teleport.
  - **Recommendation**. Store one instance per effect definition on a target and
    permit different definitions to coexist. Reapplying the same effect refreshes its
    duration and replaces its source for future pulses. Use an exclusive expiry tick.
    An unrefreshed Binding Thorn poison pulses for 2 damage at 20, 40 and 60 ticks
    after application. D10 sets the cadence after refresh.
    Check expiry before movement, run due pulses after melee and before due casts,
    and handle targets and concurrent applications in stable order. A pulse due on
    a refresh tick uses its existing source. Pulses use the existing damage ledger;
    source death retains the poison, and source departure cancels that source's poison.
    Clear a target's effects on death or a monster's return to evade. Keep effects
    through a same-space teleport and clear them on departure. Publish the accepted
    application, refresh and removal at their ticks. Preserve the existing XP and loot
    eligibility rules for damage and lethal outcomes under D11.
  - **Expert view**: Refresh one definition per target and transfer credit for future
    pulses to the source that refreshed it. Resolve the due pulse before the refresh so
    its old source keeps that credit. Cancel a departing source's poison. If poison
    persists after source death, test the existing separate eligibility rules for XP
    and for loot reservation. Decide explicitly whether a refresh retains the next
    pulse deadline, as raised in D10.
  - **Synthesis**: Follow both views. Keep one instance per definition on the target,
    with expiry before movement and due pulses between melee and cast resolution.
    Changing the source on a refresh transfers future pulses only. Keep the proposed
    death, departure, evade and teleport policies. Test pulse attribution, XP and loot
    separately when the source dies, because those paths have distinct eligibility rules.
  - **Owner's choice**: Keep one instance per effect definition, refresh its expiry and credit
    future pulses to the new source. Use the stated lifecycle and existing damage ledger to
    preserve source and reward eligibility.
- **D6. Profile composition and movement handoffs** (answered 2026-12-31). Choose the first timed
  stat targets, whether a percentage reads the unmodified base or the profile with
  passives, how to combine multiple rates and which hands activate or suppress an effect.
  - **Recommendation**. Use movement speed as the only timed profile modifier in the
    opening catalog: Wind Step adds 10% and Binding Thorn subtracts 20%. Rebuild the
    permanent profile and active hand passives first. Sum compatible timed speed rates
    and apply the resulting rate once to that speed. The modifiers have no hand gate.
    A change after movement becomes the next tick's first step; an expiry before movement
    affects the step of its expiry tick. Re-evaluate when rank, class, permanent primary
    or hand changes. Preserve target and strike deadlines. Validate the proposed maximum
    player speed of 8.36 m/s from 7.6 m/s and exercise the existing slope check along the
    longer stride. Later catalogs can propose cadence, attack and further target values.
  - **Expert view**: Compose the permanent profile and hand passives first. Apply the
    combined timed speed rate once. The proposed 8.36 m/s maximum is a player value.
    For monsters, apply slow to both wandering and chasing. Clearing slow on evade
    must restore the speed for the first step of the return home.
  - **Synthesis**: Keep the proposed rates and the expert's first-step check on evade.
    Apply the summed timed rate once to the recomposed profile, after permanent and
    eligible hand bonuses. Reuse the existing walk message from the first affected
    step so both clients follow the authoritative speed on the correct tick.
  - **Owner's choice**: Apply the summed timed speed rate once after the permanent profile and
    eligible hand bonuses. Publish the first affected walk step, including restored speed on
    evade.
- **D7. Magical mitigation and harmful effect success** (answered 2026-12-31). Choose fixed damage,
  defence reuse or a distinct magical resistance. Decide whether harmful statuses have
  a success roll against resistance or avoid, and how direct and periodic damage relate.
  - **Recommendation**. Give Binding Thorn's direct magical hit a flat resistance
    deduction, with a minimum of 1 before the remaining-health cap. Author resistance 1
    for the retaliating kind and 3 for the aggressive kind, giving 8 and 6 damage in the
    worked cases. Keep physical melee and the existing Ground Burst formula on their
    own paths. Apply the slow and poison to a living, vulnerable target after the direct
    hit. Poison pulses are fixed and do not repeat the magical deduction. Defer a harmful
    success roll until combat needs build-driven resistance or avoidance; this makes
    expiry and refresh directly observable in the first encounter.
  - **Expert view**: Keep monster resistance 1 and 3, for direct damage of 8 and 6,
    with fixed poison pulses. Apply the statuses if the victim is still alive after
    the direct hit. The Java implementation accepts zero success ratio without a roll.
    A deterministic success path makes renewal, expiry and attribution measurable in
    this fixture.
  - **Synthesis**: Follow both views. Use the two authored resistance values on the
    direct hit and keep fixed poison damage. Applying the effects to a surviving,
    eligible monster without a success roll lets the playthrough compare the two
    resistance values and reliably exercise expiry and refresh.
  - **Owner's choice**: Use the two magical resistance values for direct damage and fixed
    poison pulses. Apply effects without a success roll to an eligible survivor so the fixture
    can exercise refresh and expiry.
- **D8. Monster casts, hard control and further statuses** (answered 2026-12-31). Choose player-only
  casting with monsters as effect recipients, or give a monster a telegraphed cast to
  exercise negative effects on players. Decide whether the first control state includes
  stun and what it would cancel or suspend.
  - **Recommendation**. Let the two existing monster kinds receive the same timed
    effects and retain their current melee AI. Ship player casting, speed increase,
    slow and poison first. Defer stun, sleep, silence, monster casts and enemy targeting
    priorities until a telegraphed encounter can exercise them. If a monster cast enters
    scope, pick one ability, its trigger, timing, cooldown, interruption, player effect
    and display before approval. A stun choice needs an explicit rule for interrupted
    casts, walks, attacks and recovery at expiry.
  - **Expert view**: Defer monster casting and hard control. The reference's
    `AggressiveOnHitMonsterBehavior` can try a skill on first retaliation and
    `MonsterSkillKit` filters and weights available skills. Existing Java tests exercise
    paid casts and intent interruption under control states. An original encounter
    introducing these mechanics needs a readable warning, a retreat rule, and a policy
    for suspending or cancelling movement, attacks and casts.
  - **Synthesis**: Follow both views. Use the existing melee monsters to exercise slow
    and poison. Keep monster casts and hard control for an encounter that can test the
    warning, the player's response and the return to normal movement and combat.
  - **Owner's choice**: Use player casts with speed increase, slow and poison and retain
    monster melee AI. A future telegraphed encounter can exercise monster casts and hard
    control.
- **D9. Input, feedback and public audience** (answered 2026-12-31). Choose how the small active
  catalog is invoked and how to show individual and global readiness, healing, timed
  effects and private resource information. Compare fixed slots with a configurable
  action bar and effect markers on actors with effects shown only when selected. Set
  the audience for cast phases, outcomes and status changes when an observer can see
  only one participant.
  - **Recommendation**. Retain `1` aiming for Ground Burst. Use fixed `2` for Field
    Mend (self when no other actor is selected), `3` for Wind Step and `4` for Binding
    Thorn on the selected monster. Show the four localized slots, mana and cooldown
    readiness to the owner, named denials, and active effects with remaining time on
    the own and selected actor. Keep the existing cast-phase audience around the
    caster. Report a heal, hit or pulse to clients that see either participant, once
    per client, and publish target status and expiry to current and entering observers
    of the affected actor. A viewer that sees only the target can present the target's
    outcome from that message. Keep mana and private action results owner-only. Use
    phase and effect identities so late delivery can recover or skip an already-expired
    cue. Use fixed HUD slots for the fixture and leave rebinds and general hotbar setup
    to wider UI work.
  - **Expert view**: Keep fixed slots, observer state on entry and effect deadlines.
    When no actor is selected, Field Mend can target self. An explicitly selected
    incompatible actor should produce a clear refusal. Keep the receipt for an
    accepted cast separate from its final outcome. The Java client sends a request id
    with the target and displays failed and rejected results. It handles success through
    updates and cues. Preserve distinct identities for the cast execution, the active
    effect and each periodic pulse.
  - **Synthesis**: Keep the recommended keys, readouts and audiences, with the expert's
    rule for an incompatible selection. Keep the private request receipt separate
    from the outcome. Ensure an observer who sees the target alone can present the
    outcome and recover any active effects on entry, using their server deadlines.
  - **Owner's choice**: Use the four fixed keys, localized readouts and the stated privacy and
    audience rules. A viewer who sees only the target can present the outcome and recover its
    active effects.
- **D10. Poison pulse cadence on refresh** (answered 2026-12-31) (raised by the expert review).
  Decide whether refreshing a ticking effect preserves the next scheduled pulse or
  begins a full new interval. This is independent of the new expiry and source in D5.
  - **Recommendation**. Keep the next due tick and extend the expiry. A refresh just
    before a scheduled pulse should preserve the cadence established by the original
    application. The alternative starts a new interval from every refresh.
  - **Expert view**: Keep the next scheduled pulse. Two players alternating casts can
    otherwise refresh faster than the pulse interval and indefinitely delay damage.
    Java starts a new interval after preserving already-due damage. Resolve an
    already-due pulse before the cast that refreshes it, and apply the source
    attribution selected in D5 to subsequent pulses.
  - **Synthesis**: Follow both views. Keep the current pulse schedule and extend only
    the expiry. This gives two players alternating Binding Thorn the same pulse
    cadence as one player and lets each due tick have one well-defined source.
  - **Owner's choice**: Preserve the next scheduled pulse on refresh. Alternating casters
    retain the original cadence, with the due pulse credited to its current source.
- **D11. Poison lethality** (answered 2026-12-31) (raised by the expert review). Choose whether a poison
  pulse can deal the killing blow or stops at 1 HP, and which existing combat paths it uses.
  - **Recommendation**. Allow Binding Thorn poison to kill. Its two-point pulse still
    caps at the victim's remaining health and contributes only applied damage. This
    exercises the existing death, XP and loot resolution with a periodic source.
  - **Expert view**: Allow lethal poison in this first encounter and verify the existing
    credit paths. The Java reference deliberately leaves a poisoned victim at 1 HP
    while burn can kill, with separate regressions. Reserve the lethality of future
    statuses for their own definitions.
  - **Synthesis**: Follow both views. Let this poison deal the killing blow using the
    existing applied-damage, death and reward paths. A lethal pulse and a cast due on
    the same tick must produce only one death and reward resolution. Future effects
    can choose a different lethality policy in their own specs.
  - **Owner's choice**: Allow Binding Thorn poison to kill through the existing damage, death
    and reward paths. This exercises lethal periodic damage with a single death and reward
    resolution.

## Acceptance criteria

- Authored active definitions and target types load and change the gameplay hash.
  Invalid combinations, references, values, durations and caps give actionable source
  diagnostics. Shared passive ranks, melee and the approved Ground Burst regression
  keep their authoritative behavior. [check: table, startup and handshake tests]
- Life, target type, range, cooldown and mana cost are authoritative. Exercise self
  and another living player, hostile monster targets and fixed ground. Test unsuitable
  or unavailable targets, motion during wind-up, capped and zero-applied healing,
  readiness at both cooldown deadlines and recovery after due casts. Assert exact
  denials, mana, cooldown and lifecycle events for success, rejection, cancellation
  and failed resolution. [check: domain command and lifecycle tests]
- Timed effects start, refresh, pulse and expire on the selected tick boundaries.
  Assert exact damage, source, output events and contribution through a lethal pulse.
  Test overlapping effects and alternating refreshes that preserve the pulse schedule.
  Exercise target death, evade, teleport and departure and verify that a source's
  departure removes its poison. After source death, check pulse attribution, XP
  eligibility and loot reservation separately. When a lethal pulse and a cast are due
  on the same tick, assert a single death and reward resolution.
  [check: deterministic effect and replay tests]
- Effective values use the D6 composition for every supported origin, hand and
  effect combination. Observe the first stride at the new and restored speeds, check
  the same walk on the direct and conditioned clients, and exercise the steep-corner
  check at the highest buffed speed. Test slowed wandering and chasing and the first
  restored step on evade. Verify that Binding Thorn deals 8 and 6 direct damage to the
  two monster kinds and applies slow and poison to surviving eligible monsters.
  [check: profile, combat and walk replay tests]
- Round-trip the versioned intents and views, pin the changed bytes and retain the
  bounded decoder and fuzzing. Two real TCP clients see matching authoritative heal,
  damage, movement and status results. Check the D9 audience with an observer
  outside the caster's area of interest who can see the target. Exercise entry on the
  tick of application or removal, recovery of the current effect state, rejection of
  expired cues, owner-only denials and mana privacy. Extend the
  20-second 100-client trace, compare direct and conditioned outcomes at 150 ms round trip,
  20 ms jitter and 2% loss, and report the maximum average length-prefixed B/s per
  client against 10,000 B/s.
  [check: protocol and conditioned end-to-end tests]
- Both languages show mana, targeting, individual and shared skill readiness,
  healing and status cues from the server. Exercise the four keys, a private named
  denial, a late or expired status and the shared cooldown in a windowless scripted client.
  [check: client input, presentation and localization tests]
- A fixed offscreen encounter visibly shows a heal, active and expired timed state,
  and a change in mana or skill readiness. Sample the affected HUD or world cues
  from known positions. [accept: acceptance_timed_skills_show_authoritative_effects]
- In two clients, judge how clearly targeting, healing, cancellation and temporary
  effects read during a fight. Inspect the current machine's stress report and the
  near and far effect scenes using the [live review procedure](../CONVENTIONS.md#live-two-client-review).
  [owner]

## Tests

- `cargo xtask check` covers authored inputs and typed denials, phase and tick ordering,
  deterministic composition and source attribution, wire bounds, the scripted client
  and direct and conditioned TCP play. Extend `casting_resolves_once_on_its_due_tick`,
  `skill_and_equipment_follow_authoritative_state` and
  `cast_crowd_trace_reports_traffic_and_matching_authoritative_results` for new cases.
  Update the preamble version expectation in `messages_encode_to_their_recorded_bytes`
  and update fixtures in `cast_phases_owner_inventory_and_appearance_round_trip_within_bounds`
  for the wire changes. Preserve the Ground Burst, melee and passive regressions that
  cover behavior retained in this milestone.
- `cargo xtask accept` runs `acceptance_timed_skills_show_authoritative_effects`
  alongside the existing casts, equipment and passives cases.
- `cargo xtask stress` reports both crowd zooms and the scripted combat view with the
  new HUD and timed cues. Keep the 200-character, 50-effect load and record the adapter,
  CPU and GPU medians and valid sample counts next to milestone 22.

## New concepts

- **Target filter.** The server's rule for which actor or ground point a skill may
  affect. Authorization and resolution check the target at their own ticks.
- **Global cooldown.** A common readiness deadline for multiple active skills,
  independent of when each individual skill becomes available again.
- **Resource recovery cadence.** A tick-based schedule for restoring the chosen
  resource. The phase determines whether a cast can spend recovery due on that tick.
- **Timed effect.** A modifier or status with an authoritative start and expiry tick.
  Some effects schedule pulses, which are applications at specific ticks attributed
  to the recorded source for damage and reward credit.
- **Magical resistance.** A defensive value for the approved magical damage path.
- **Effect refresh.** A legal reapplication updates timing and attribution according
  to the stacking rule. The client presents the resulting state and deadlines.

## Notes for the plan

- Milestone 24 decides ranged delivery and line of sight once active target validation
  and the magical path are known. Keep cast execution separate from projectile identity.
- Milestone 25 chooses consumable targeting, recovery, cooldown lengths and sharing
  among consumables, and use during casts. Keep item-use cooldowns separate from active
  skill cooldowns. Reuse the resource and timed effect rules for the results of using
  an item. Its use deadline, effect expiry and any pulse cadence are separate.
- Milestone 26 composes refining, gems and wear with the permanent and timed profiles.
- Milestone 27 uses cast and outcome timing for audio.
- Milestones 29 and 30 decide which resource values, cooldowns and effects survive a
  transfer or restart. Milestone 31 reviews active skill acquisition and ranks with
  trainers and quests, and defines group targeting and any PvP relationships.
- Add an open question to PLAN section 5 for the first telegraphed encounter with
  monster casts and hard control, including warnings and recovery. The owner chooses
  its roadmap slot. Keep summons, resurrection and other deferred active types in that
  section for a future active catalog spec.
