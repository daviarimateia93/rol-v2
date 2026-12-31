# Milestone 24: Ranged combat and projectiles

Status: Done (2026-12-31)

## Goal

Equip and compare an original bow, crossbow and launcher in the existing encounter. Select a
monster, attack from range and see a readable launch, flight and arrival. Damage, missed shots
and terrain blocks follow the same server result in both clients.

## Scope

The owner approved this scope and the launcher coefficient on 2026-12-31 after reviewing
the reference combat rules and the revised fixture.

1. **Ranged weapons.** Add three original main-hand weapons with authored attack, edge reach,
   cadence, projectile speed and visual binding. Keep the eight-slot bag, local test origins
   and swap rules. Version and validate the changed gameplay rows in `rol-data` and resolve opaque
   visual references against the client's catalog. Add repeatable acquisition through the
   existing drop and pickup flow, keeping both current weapon drops available.
2. **Approach and shot.** The player aggregate owns its attack target and shared strike deadline.
   The space checks horizontal reach and terrain and advances the attack in fixed ticks. A release
   blocked by terrain leaves the strike deadline intact. An accepted release advances the
   deadline. A later terrain block ends that shot without applying damage. Preserve the basic
   attack input and the approved melee and skill rules.
3. **Flight and resolution.** Give each shot its own space-lifetime projectile identity, distinct
   from skill cast execution IDs. The space schedules and resolves each arrival once. It reuses
   physical resolution and the existing damage, contribution, death and drop paths. The first
   implementation shares world queries through `rol-world::Ground`. Keep item and combat values
   below the aggregates, cross-actor coordination inside `space` and all wire translation in
   `rol-infrastructure`.
4. **Delivery and presentation.** Version the changed `rol-protocol` messages. The client schedules
   launch and arrival against the existing combat presentation clock, then supplies timed visual
   data to the scene. The renderer consumes instances and effect data extracted for its frame.
   Provide localized bag stats and feedback for the owner. Reuse the existing renderer,
   asset pipeline and effect budget. Use original art and no new dependencies.
5. **Verification.** Run deterministic rules and protocol tests, a real-socket direct and
   conditioned trace and the opt-in two-client offscreen playthrough for owner review.
   Add near and far projectile views to the release stress run and record hardware and valid
   timing samples.

## Out of scope

- PvP, splash weapons, piercing, ballistic gravity, interception by actors or props, and
  attacks into another space.
- Ammunition, inventory stacks and resupply (milestone 25). Additional equipment slots and
  weapon families, including pistols, dual guns and wand projectiles, need their own scope.
- New renderer infrastructure, input prediction for approach, and server rewind.
- Content outside the first encounter, ranged monster AI and skill delivery changes.

## Reference behavior verified during drafting

The local `roseonline-like` at `b807897dc`, its bundled `rose-offline` iROSE source
and the local iROSE and naROSE weapon tables are mechanics references. The tables
show damage type and projectile effect fields. The executable rules below are
from the inspected reference implementations.

- `LIST_WEAPON.STB` gives damage type and projectile effect separate fields. Column 37
  is 0 or empty for every bow, crossbow and launcher row in both local tables. The
  readers treat both as physical. Staff and wand rows are marked magical. In
  `rose-offline` this flag feeds `calculate_damage` in `rose-game-irose/src/data/ability_values.rs`.
  In the Java reference it feeds `WeaponItem`, `Player::getDamageType` and
  `AnimateCombatCalculator::calculate`. Both basic-attack paths choose physical or
  magical damage by that flag. The physical path is shared between swords and the
  three ranged families. Its PvE damage uses effective attack, defence, dodge and
  the rolled success rate, with separate normal and critical equations.
- `calculate_attack_power` and the Java `WeaponStatFormula` use equipment and attributes
  to calculate the attack value before mitigation. Bow and crossbow share coefficients
  for Dexterity, Strength, level and arrow quality, with Sense in weapon scaling.
  Launcher uses Strength, Concentration, level and its ammunition quality, with
  Concentration and Sense in weapon scaling. See `docs/reference/combat-units.md`.
- `Animate` resolves and applies ordinary hits on the server. `CombatOrchestrator` queues
  authorized ordinary damage for the client's attack animation. `WorldEventOrchestrator`
  starts the projectile and its completion displays the queued result. The advanced case
  of monster ordinary attacks and the fallback without an effect are documented in
  `docs/plans/monster-ranged-attacks.md`. The `rose-offline-server` command system
  likewise calculates the damage on the accepted basic attack and its damage system
  updates server health. The projectile travels on the client.
- `WeaponType::ammoCategory` maps bow and crossbow to one arrow category, guns to bullets and
  launchers to thrown ammunition. `Player::canHit` checks readiness, and
  `Player::resolveBasicHit` consumes a round from `PlayerEquipment` once an attempt resolves.
  `PlayerEquipment::clearAmmoIfIncompatible` tries to return the remainder to inventory and
  restores the slot if it cannot fit. See `docs/plans/ammo-slot-quantity-unification.md` for
  the corresponding design. A weapon or ammo swap must account for both locations.
- `WeaponType` models hand occupancy separately from ammunition. The initial
  rol-v2 values below are original fixture proposals.

## Decisions recorded from the owner

- **D1. Families, fixture values and acquisition** (answered 2026-12-31). The roadmap names all three families.
  Start implementation with a playable bow checkpoint and continue to the crossbow and launcher
  in the same milestone. A bow-only milestone would be a roadmap change for the owner to approve.
  The current bag has a single main hand. One gear ID fits each drop table.
  Compare a shared Dexterity coefficient for the first encounter with separate attack
  inputs inspired by ROSE, where bow and crossbow favor Dexterity and the launcher
  favors Strength and Concentration. The revised proposal uses the latter option with
  original coefficients.
  - **Drafter's recommendation**. Ship all three main-hand prototypes, available to either
    origin from entry. For each new drop, reuse the retaliating monster's original model, combat,
    XP, coin, respawn and leash values. Change its kind ID, localized label and guaranteed item.
    Proposed table inputs are base attack 10, speed index 100
    and `floor(Dexterity / 2)` for all three. Bow adds 1 attack, 18 ticks, 10 m edge reach and
    24 m/s flight. Crossbow adds 3 attack, 26 ticks, 12 m edge reach and 32 m/s. Launcher adds
    6 attack, 32 ticks, 8 m edge reach and 16 m/s. These differences give a faster cadence,
    longer reach and stronger single hit respectively. The unchanged Strength and Mobility
    origins start at 15/16, 17/18 and 20/21 attack for those three weapons. Reuse the current
    rig with one original held attachment and release binding per prototype.
  - **Expert view**. Keep all three families through one delivery path. Author encounters for normal acquisition
    or label the items as game-master fixtures. Ranged rows need delivery-specific limits in
    both table validation and hand composition. The reference separates weapon family, ammo
    and hand occupancy.
  - **Synthesis**. Put one monster for each new weapon in an additional authored spawn area on
    walkable terrain beyond the opening camp. The game master may stage the same monsters for
    review. Reuse the retaliating prototype's original model and combat and reward values.
    Retain the melee validation limits. The following opening rows use base attack 10 and
    speed index 100.
    - **Bow**. Add 1 attack and `floor(Dexterity / 2)`. Use an 18-tick period (900 ms),
      10 m edge reach and 24 m/s flight speed.
    - **Crossbow**. Add 3 attack and `floor(Dexterity / 2)`. Use a 26-tick period (1,300 ms),
      12 m edge reach and 32 m/s flight speed.
    - **Launcher**. Add 6 attack and `floor((Strength + Concentration) / 4)`. This keeps
      both attributes relevant and the contribution close to a single primary halved.
      Use a 32-tick period (1,600 ms), 8 m edge reach and 16 m/s flight speed.
    - **Worked entry values**. The Strength origin has 15, 17 and 21 attack in this order.
      Mobility has 16, 18 and 20. At the level cap, optimizing each weapon separately over
      the eight available attribute points and rank 2 Focused Strike gives maxima of
      21, 23 and 27 for Strength and 23, 25 and 26 for Mobility. Round the weapon
      contribution down before adding the separately rounded passive contribution.
      With Mobility, rank 2 Focused Strike and no attribute purchases, the launcher
      has `16 + floor(19 / 4) + floor(11 / 4) = 22` attack.
  - **Owner's choice**. Approve the synthesis, including the launcher coefficient and the
    separate Focused Strike contribution. This gives the launcher a distinct attribute profile
    while keeping one physical damage calculation for the three weapons.

- **D2. When the server applies damage** (answered 2026-12-31). A visual-only shot can reuse immediate damage
  as in the reference, with the client deferring feedback. A scheduled arrival changes the
  authoritative result later. A fully simulated projectile can collide along its path or
  miss due to target movement, which adds collision queries and broader combat rules.
  - **Drafter's recommendation**. Schedule targeted arrivals on the server from the release
    horizontal distance and authored speed, rounded up to ticks with a minimum of one tick. A normal
    movement step alone does not dodge a locked shot. Resolve in order of due tick and projectile
    ID after ordinary attack processing and before poison pulses and cast completions.
    Keep flight state bounded by authored range, speed and cadence. Health, XP and drops start
    from the authoritative arrival tick. The server need not integrate a moving physics body
    each tick.
  - **Expert view**. Keep scheduled arrival. The reference applies health at launch and presents it later.
    Use horizontal distance and verify bounds for radius, speed, reach and cadence.
    Order simultaneous arrivals explicitly, since several shots can kill one target.
  - **Synthesis**. Use the horizontal distance at release divided by speed and rounded up to server ticks.
    At the proposed ranges and 0.60 m of combined radii, the maximum fixture flight times
    are 9, 8 and 11 ticks. Validate the inputs that bound flight state. Resolve due shots
    after ordinary attacks, then pulses and casts, with projectile ID breaking ties.
  - **Owner's choice**. Follow the synthesis and apply damage on server arrival. This makes
    flight time observable in health, retaliation and rewards.

- **D3. Reach, terrain and approach** (answered 2026-12-31). Choose between horizontal edge reach and
  three-dimensional reach. Terrain visibility can be checked at release, checked again at
  arrival, or simulated continuously with collision. An obstructed player could stop or
  search for a clear position.
  - **Drafter's recommendation**. Reuse horizontal edge reach plus both body radii, with the
    boundary included. Approach in a straight walk only while beyond that reach. If already
    in reach and blocked, stop and show localized cover feedback so the player can move and
    retry. Test the segment between ground positions raised by a common 1 m gameplay offset.
    Use the existing heightmap raycast on release and recheck from the fixed release origin
    to the current target point at arrival. Apply no second distance gate. A hit along the
    segment, including a crest on a cell edge, blocks the shot. A zero-length segment
    has no intervening terrain. At arrival report the terrain hit point and terminate with
    a blocked result, without defender damage. Scenery props remain outside collision.
  - **Expert view**. Keep horizontal edge reach and two terrain segments. The reference uses horizontal reach
    and does not establish a terrain sight rule. Use normalized ray direction and world-distance
    bounds in the region query. Test a crest across real neighboring cells.
  - **Synthesis**. Test the server ground at release and again from the frozen origin at arrival.
    A launch denial keeps the deadline. A terminal block ends the flight at the ray hit.
    Keep the straight approach and let the player choose a new position after a denial.
  - **Owner's choice**. Follow the synthesis. Use horizontal edge reach, a straight approach,
    and terrain checks at release and arrival so the terrain can provide cover.

- **D4. Ammunition and inventory** (answered 2026-12-31). Free prototype shots keep inventory breadth in
  milestone 25. A dedicated reserve can make resource use visible now. An equipped stack
  needs inventory transfer rules and a source of repeatable resupply.
  - **Drafter's recommendation**. Use free shots in this milestone and decide the ammo slot,
    stacking and loot together in milestone 25. If ammunition is required in 24, use a small,
    bounded fixture reserve outside the bag for two types, arrows for bow and crossbow and
    charges for launcher. Show only the relevant count to the owner and consume one on an
    authorized release even if the result later misses or is blocked. Decide the starting
    quantity, repeatable supply and swap rules before implementing that option.
  - **Expert view**. Defer to milestone 25. Reference tests confirm spending a round even when an eligible
    attack misses and retaining ammunition through compatible swaps. Adding it now requires
    repeatable supply, a limit, timing, display and death and swap policies.
  - **Synthesis**. Use free shots for the encounter so the reserve and inventory transfers can be designed
    together.
  - **Owner's choice**. Follow the synthesis and allow free shots in this encounter. Decide
    ammunition supply, stacks and transfers together in milestone 25.

- **D5. Physical resolution, passives and skill boundaries** (answered 2026-12-31). A projectile describes
  delivery. The family supplies the effective attack inputs in D1. The damage type
  selects mitigation, and D2 decides at which tick damage applies. In the inspected
  references the physical basic-attack path is shared. Its equations differ from rol-v2's
  current flat defence subtraction and critical multiplier. Introducing a separate
  ranged damage formula would be a new game rule. The current family-specific passives
  activate from the equipped hand. Binding Thorn uses direct magical damage and range
  checks at both ends of the cast.
  - **Drafter's recommendation**. Use the current rol-v2 physical contact, critical
    and defence rules for all three weapons, with attack composed separately by family
    as decided in D1. Capture the resolved offensive values and visual binding at release,
    then check the defender and its current defence at arrival. Seed the roll from stable
    shot data. Retain passives with their exact weapon restrictions and keep unrestricted
    passives applicable, preserving the ordinary strike deadline through swaps. Keep
    Ground Burst, Field Mend, Wind Step and Binding Thorn on their existing delivery paths
    and current line-of-sight rules. Revisit magical projectiles with an authored skill or
    weapon that needs them.
  - **Expert view**. Keep physical resolution and exact family passives. Capture the effective offensive
    values at release and use the target's dodge and defence at impact. Cover Binding Thorn
    retaining its direct delivery and existing targeting.
  - **Synthesis**. Apply the existing rol-v2 physical resolution to the approved weapon
    profile. Keep family scaling in attack composition and let D2 govern when to resolve
    the result. With scheduled arrival, freeze the offensive inputs at release and resolve
    against the defender on the arrival tick. Keep skill, passive and hand gates in the domain.
  - **Owner's choice**. Follow the synthesis after verifying ROSE's shared physical damage path.
    Use rol-v2's physical resolution and the new family attack inputs. In this revision the
    unrestricted Focused Strike attack bonus applies to ranged basic attacks while its class
    gate and rounding stay as in milestone 22. Preserve the existing active skill routes
    and the exact weapon restrictions on passives.

- **D6. Monsters and server rewind** (answered 2026-12-31). A ranged monster would exercise the reverse
  direction and change how the player approaches it. Rewinding positions for latency would
  introduce historical combat queries. The current attack intent already selects an actor ID
  and the authority evaluates current positions.
  - **Drafter's recommendation**. Keep the existing monsters' melee behavior and stage any
    new loot fixture as another melee row. Run the direct and conditioned traces with matching
    applied inputs. Use the live presentation evidence to decide whether ranged enemies,
    an approach prediction or rewind merit their own scope.
  - **Expert view**. Defer ranged enemy AI and rewind. The reference has ordinary monster projectile visuals
    with damage already applied, so it cannot establish a ranged AI policy for authoritative
    flight. Match command ticks under network conditioning.
  - **Synthesis**. Prove the player loop with the existing pursuit AI. Compare ranged and melee pacing in the
    playthrough, since some reaches exceed the aggressive monster's notice radius. Report
    conditioned feedback and payload before expanding the scope.
  - **Owner's choice**. Follow the synthesis with existing melee monsters and current-tick
    authority. Compare the early encounter and network evidence before adding ranged AI or rewind.

- **D7. In-flight lifecycle, audience and art** (answered 2026-12-31). Swaps and steering after release can
  coexist with a pending shot. The shooter can die, depart or teleport. The target can die,
  leave play or evade. The current teleport command targets players, and this encounter
  targets monsters. Observers may see one endpoint or join during flight. Choose what
  cancels and what the client shows with partial information.
  - **Drafter's recommendation**. A weapon swap, normal movement, retarget or subsequent cast
    does not change a released shot. Each shot terminates once. Cancel if the shooter dies,
    departs or teleports, or the target dies, disappears or enters evade before resolution.
    Send launch and terminal events to the owner when present and to the viewers of either
    endpoint at the respective event. A late launch starts at the correct progress if flight
    remains. A terminal event can display an authorized outcome without a previous launch.
    Expire flights that have no terminal message locally at the due tick. Discard any launch
    past its useful window. A new viewer in the area of interest receives subsequent events.
    Animate launch at an authored release marker with confirmed hand origin or a source-position
    fallback. Animate flight toward the visible target on the delayed server timeline and use
    a world-position fallback for impact. Budget simultaneous projectiles and effects, preserving
    feedback for the owning player and selected target. Shots remain visually distinct through
    silhouette and motion.
  - **Expert view**. Cancel at the invalidation tick for a dead, departed or teleported shooter or an invalid
    target. A swap or newer action should preserve the flight. Some viewers receive only a
    launch or terminal. Include the due tick, terminal result and world fallback anchors.
    Place the terminal cue on the defender's health and death display clock.
  - **Synthesis**. Keep the flight through voluntary movement and gear changes. End it immediately on a
    specified lifecycle transition, including one earlier in the same tick as the scheduled
    arrival. Carry the release tick, due tick, both endpoints at release, the captured visual
    binding and effective interval on launch, and the terminal tick and position on resolution.
    Use the defender's presentation clock when available and
    the existing fight fallback clock otherwise. Display authoritative damage alongside
    health or death at that tick. A world position covers a missing attachment or launch.
  - **Owner's choice**. Follow the synthesis. An accepted shot survives a weapon swap, move,
    retarget or later cast. End the shot on any specified shooter or target lifecycle
    transition, and use authoritative terminal events for the outcome displayed by each client.

## Acceptance criteria

- [check: ranged_rows_bound_timing_speed_and_reach_independently_of_melee, both_starting_profiles_compose_the_fixture_weapon_stats and passive_builds_reach_the_worked_primary_breakpoints_and_fixture_maxima] The three new definitions
  load with distinct supported reach, period, flight speed and visuals. Invalid rows fail with
  their source identified. Check the three entry values and the per-weapon reachable maxima
  for each origin, including the Focused Strike contribution rounded separately from the
  weapon. Ensure weapon-specific passives stay inactive with an incompatible ranged hand.
- [check: both_origins_can_pick_up_and_equip_every_ranged_weapon, item_transfers_preserve_unique_ownership and projectile_resolves_once_at_due_tick_with_stable_authority] Each weapon can be
  collected from its encounter and used by both origins. The old eight-slot and hand semantics,
  melee drops, passive activation and next-strike deadline remain covered.
- [check: ranged_approach_uses_edge_reach_and_reports_terrain_cover, a_target_that_walks_behind_a_ridge_blocks_the_arrival and projectile_protocol_round_trips_and_respects_viewers] An out-of-range player closes
  into legal reach and an exact-boundary shot fires. A hill stops a blocked attempt without
  spending a strike, including across a cell seam. Repositioning permits a new attempt.
  Moving behind a ridge before impact produces a terminal block. Existing melee and
  Binding Thorn behave as before.
- [check: projectile_resolves_once_at_due_tick_with_stable_authority] A shot cannot change health
  before arrival. At arrival test normal hit, miss, critical and a competing lethal result, with
  the same outcome under replay. Swapping hands after release preserves the original inputs.
  Source death, departure and teleport and target death, removal and evade each cancel a shot
  once. A transition earlier in the due tick wins over the pending arrival. Damage, retaliation,
  death, drops and XP originate once. Starting a valid cast after release preserves the shot.
- [check: projectile_protocol_round_trips_and_respects_viewers] The versioned launch and terminal
  data round-trip and have pinned representative wire bytes. The decoder remains fuzzed.
  Exact events route to the owner and each appropriate endpoint viewer, including entry and
  exit during flight. A third connection outside the audiences receives neither phase.
- [check: ranged_encounter_matches_direct_and_conditioned_authority] A fixed real-socket trace
  compares applied commands, ordered results and length-prefixed payload at 150 ms RTT,
  20 ms jitter and 2% loss. Run the milestone 23 measurement window of 20 seconds. Sustain
  ranged attacks with 100 clients in one area of interest and report the highest per-client
  average against the 10,000 length-prefixed B/s target.
- [check: projectile_playback_handles_late_and_missing_events, early_terrain_result_points_the_flight_at_the_cover_until_arrival and projectile_terminal_and_death_share_the_defenders_clock] Flight begins at the right
  progress, an out-of-view source or target uses the agreed fallback, and duplicate or
  expired presentation cannot recreate a flight or double-show a result. Launch without
  terminal expires visually without producing damage. Terminal and death follow the same
  presentation time for that defender.
- [check: ranged_hand_stats_and_cover_feedback_are_localized_and_private] Range, cadence and
  attack reflect the current bag revision. The hand view and terrain denial resolve in both
  existing languages, and observing clients receive no private stats or release denial.
- [accept: acceptance_projectile_travel_and_impact_are_separate] At authored capture times,
  pixel probes at projected positions find the projectile during flight and the authorized
  world and HUD feedback at arrival within tolerance. Damage feedback is absent before arrival.
  Cover the position fallback in a companion scenario with an already-visible defender.
- [owner] Review the direct and conditioned two-client capture sequence. Compare all
  three weapons, the hill denial and a corrected shot. Judge whether release, flight
  and impact read clearly during a target or gear change.
- [owner] Review the release stress report from the current machine, including near and far
  captures, scene and whole-frame timing sample counts, and the number of visible shots
  under the presentation budget. Compare the same 200-character, 50-effect views with
  and without 50 additional requested projectiles. Report emitted counts separately.

## Tests

`cargo xtask check` covers fixture validation and item flow, deterministic launch and arrival,
terrain obstruction, event routing and bounded playback. Keep the current melee, cast,
progression and passive suites. Exercise existing entries such as click selection and the
live TCP session instead of introducing a separate functional path for ranged attacks.

`cargo xtask accept` checks the offscreen flight and result with bounded pixel probes.
The opt-in playthrough runs the production server and two client sessions on loopback and
records captures and observed events. The release stress run reports the cost of the new
presentation and identifies hardware, settings and valid samples.

## New concepts

- **Projectile identity and scheduled arrival**. A projectile links a release with exactly one
  authoritative arrival or cancellation. The space owns it until it terminates. This gives
  separate times for the server to spend an attack and to apply the damage. Record the
  projectile, release and terminal terms in the glossary and update the melee-specific
  vocabulary where it now describes both kinds of basic attack.
- **Line of sight**. A terrain raycast checks the line between two combat points. The space
  combines the `rol-world` ground query with the attack's rules and keeps the result independent
  of camera and drawn level of detail.
- **Presentation of flight**. Infrastructure translates the shot's times and positions into
  messages. The client advances a visual along its existing presentation clock and displays
  the server's outcome. The scene turns that visual into frame data for the renderer.

## Notes for the plan

- Decide ammunition stacks, item sources and slot transfers together with milestone 25.
  Record any follow-up from the first flight and the measured network trace.
- Keep magical delivery separate from the physical weapons. Record when the game calls for
  ranged monster AI, additional weapon types or obstacle-aware positioning.
