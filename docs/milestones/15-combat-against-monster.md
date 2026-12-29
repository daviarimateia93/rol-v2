# Milestone 15: Combat against a monster

Status: Draft

## Goal

The game gets its first fight. The owner starts the server and opens a window: near the spawn, a few **monsters**
stand and wander, drawn as provisional shapes (D3), each a mirror of a monster the server simulates. A click on one
**targets** it: a selection circle lies on the ground under it and the HUD shows its name (a localization key's text,
D10) and its health. A click on a targeted monster **attacks** it: the own character closes to range and strikes at its
attack interval (auto-attack, D6), each hit a **damage number** rising over the monster and its health bar going down;
the monster fights back as its temperament says (D3), and the own health bar goes down too. At zero health the monster
**dies** and leaves a **drop** on the ground (D5); it comes back later where it was spawned. Monsters walk around
obstacles of steep ground with **A\* pathfinding** on a grid over the heightmap (D7). A second window sees the same
fight. Bots attack monsters in `cargo xtask check`'s end-to-end tests, deterministically, on the test clock.

## Scope

This spec builds on milestone 14 **as built in its pull request #30**, not yet merged when this draft was written
(branch `m14-authoritative-movement`, head `65f1bf3`), the way milestone 14's spec was drafted on milestone 13's
unmerged pull request: its `docs/PLAN.md` holds this milestone's roadmap entry with the notes of milestones 5 to 14 and
the open questions of section 5 due here. If the owner changes pull request #30 before merging it, this draft is read
again against what merged. What exists:

- **`rol-protocol` version 3** (`crates/protocol`): the preamble, `postcard =1.2.0` messages behind a `u32` length
  prefix. Client to server: `Hello { data_hash, rules_version, name }`, `WalkTo { tick, x, z }` (tagged with the
  server's tick it applies at, at most one a tick, answered by `Acknowledged`), `GameMaster(TeleportSelf)`,
  `KeepAlive`, `Ping`. Server to client: `Welcome { player, tick, area_of_interest, players }`, `Rejected`,
  `PlayerAppeared(PlayerPresent { id, name, walk })`, `PlayerDisappeared`, `PlayerWalked { id, walk: WalkState }`,
  `PlayerTeleported`, `Acknowledged { tagged, outcome }`, `Pong { id, tick, into_tick }`, `Disconnected`. Ids on the
  wire are `PlayerId = u64`, never reused. The network conditioner (`Conditioner`, a pure model of TCP under latency,
  jitter and loss).
- **`rol-sim`**: `Movement` (the walking rule: a straight line at the speed, recomputed each tick; stops before ground
  steeper than `WALKABLE_SLOPE` = 1, or without ground; `is_walkable` on the drawn triangle's gradient), `stride_toward`,
  `Walk` and `WalkCursor` (a walk followed tick by tick, the server's bits on one platform), `check_goal` (ground, at
  most `MAX_GOAL_DISTANCE` = 1 km), `RULES_VERSION` (the golden walk's digest), `ServerClock` (the estimate, the lead,
  the mirrors' delay: `1 + one_way + jitter + MIRROR_MARGIN` ticks, `MIRROR_MARGIN` = 0.5), `Prediction` (commands kept
  by tick, replayed from the server's word, a tolerance of 1 mm), `Command`/`Order`/`Simulation`. `PLAYER_SPEED` = 5 m/s
  (its comment: "monsters (milestone 15) ... give their own").
- **`rol-server`**, layers `id`, `name`, `area` < `spatial` < `player` < `space`: the `Space` owns players in a
  `BTreeMap`, orchestrates `enter`, `walk_to` (denials `GoalOutsideRegion`, `GoalWithoutGround`, `GoalTooFar`),
  `teleport`, `leave`, `step` (at most one `WalkChanged` a player a tick, from the state after the tick's operations),
  `players_within`; the `SpatialIndex` (buckets of 64 m) holds `PlayerId`s only; domain events `PlayerEntered`,
  `PlayerLeft`, `WalkChanged`, `PlayerTeleported`. No randomness, no monster, no health.
- **`rol-infrastructure`**: the tick loop (the only owner of the `Space`), the jitter buffer (`MAX_TICKS_AHEAD` = 10),
  each connection's area of interest (150 m, out beyond 170 m) over players, the translation of events into messages,
  the console (`teleport`, `kick`, `list`, `metrics`, `help`), metrics with the bytes per client; the region's core
  heights loaded whole at startup (`Sections::GROUND`: no props).
- **`rol-bot`**: bots that predict (the region's ground loaded once, a clock trait of its own, `pump`), wander, in
  groups, behind the conditioner; 31 end-to-end tests.
- **`rol-client`**: `net` (`TcpLink`, `ScriptedLink`, the conditioned link); `scene` (`Mirror`, `Mirrors` following
  walks at the clock's estimate minus the mirrors' delay; `PredictedCharacter` ahead by the lead, corrections smoothed;
  the capsule, 1.8 m by 0.35 m); `app` (`online`, `click` telling a click from a drag on the left button, the fixed
  step); `debug` (lines, text from `font8x8`'s 8 x 8 glyphs scaled by whole numbers, Latin-1, statistics). Offline,
  `OfflineCharacter` runs `rol-sim` as the authority (the deliberate exception of milestone 13, D6 (i)). No `ui` module
  yet (CONVENTIONS 7.1 lists it, layer 3, "MVVM, milestone 15"). Every visible text today is developer text.
- **`rol-world`**: the exact ground raycast over the loaded cells (a segment: `[t_min, t_max]`), `height`, `gradient`,
  `normal`; cells of 256 m at 1 m spacing; a `PROP` section per cell the server skips.

The notes this milestone starts from (its roadmap entry): **line of sight** may use `rol-world`'s raycast (milestone
5); the **A\* grid** marks blocked squares with `rol-sim`'s slope rule, a square blocked if either of its triangles is
steep, so monsters and players agree; monsters walk with the same function at their own speed; **the game interface
takes a click before it becomes a walk**; whether **players get pathfinding** (milestone 6: D7); **props are not
obstacles yet**, and marking them needs a stable identity (milestone 9: D7); the game master's **spawn** and **heal**
(milestone 13: scope item 9); text input could replace `T` and the console (milestone 13: out of scope here); the
**offline mode** cannot run the real `Space`, so the captures move to the scripted link and `OfflineCharacter` goes once
it stops being cheap (milestone 13: D14); **a rule context, the damage calculation, takes the domain's second layer**
(milestone 13); monsters walk with the **walks' messages**, a walk retold when a chase re-paths at a rate the server
bounds, **closing to range is a walk to a point** (milestone 14); the **spatial index** answers whom a monster notices
(milestone 14); **lag compensation** and **targeting a mirror drawn in the past** (milestone 14: D6); TCP's D6 reopens
if combat's events show head-of-line blocking beyond milestone 14's measure (milestone 14: scope item 10). The open
questions of PLAN section 5 due at or before milestone 15 are decisions here: **mirrors in the present or the past and
lag compensation** (D6), **holding the button to walk** (D13), **pathfinding for players** (D7), **the data tables'
format** (D8), **localization** (D10) and **the game interface's technology** (D9). The game's rules and numbers that
DESIGN leaves open (sections 4, 5, 7, 8 and 11) are decisions too (D2 to D5): this draft proposes provisional values
and the owner chooses.

Where the code goes (CONVENTIONS 4, 5 and 7.1):

- **Data** (D8): the monster kinds and drop tables as data files under `assets/` (format and reader by D8), validated by
  tests, their hash compared in the handshake (CONVENTIONS 8).
- **`rol-sim`**: the A\* grid and search (D7: where it lives is a sub-choice), the chase's arithmetic if the client
  predicts it (D6); `RULES_VERSION` re-recorded for whatever the client runs.
- **`rol-server`**: a **`combat`** rule context in layer 2 (the damage calculation, its seeded generator passed in,
  CONVENTIONS 6) next to `spatial`; a **`monster`** aggregate in layer 3 next to `player` (its health, its temperament,
  its spawn, its AI's state), with a `MonsterFactory` (CONVENTIONS 5.10); health and the melee target on `Player`; the
  `Space` orchestrating attacks, deaths, respawns, drops and pickups (CONVENTIONS 5.5); a `drop` value or aggregate (D5);
  the spatial index over actors (D12); named denials and exact events for every new operation; each new module placed in
  CONVENTIONS 5.1 and in `cargo xtask arch` in the same commit.
- **`rol-infrastructure`**: reading the tables at startup and handing them to the factories; the attack and pickup
  commands through the jitter buffer; the area of interest over monsters and drops; the new events' translation; the
  console's `spawn <kind> <x> <z>` and `heal <name>` (milestone 13's note), logged as every game master command.
- **`rol-protocol`**: version 4 (scope item 7).
- **`rol-bot`**: bots that target, attack and pick up, for the end-to-end tests.
- **`rol-client`**: `scene` (monster and drop mirrors, the own character's chase as D6 says, the selection circle's
  data); a new **`ui`** module in layer 3 (CONVENTIONS 7.1: views and view models, MVVM; never names `wgpu` or
  `winit`) with the HUD's view models (the own health, the target's name and health, damage numbers, the death and
  respawn state, the money if D5 has one) and the localized texts (D10); `render` (whatever D9 and D11 need: a HUD's
  quads and text, the selection circle); `app` (picking: the click goes to the interface first, then to an actor or a
  drop under the cursor, then to the ground; the wiring; `--language` if D10 has one).
- **`xtask`**: the domain's new modules in their layers; a crate row if D8 makes a crate; the dependency rows D8, D9 and
  D10 bring.

Changed together (CONVENTIONS 15): CONVENTIONS 4 (a new crate or dependency, if chosen), 5.1 (the domain's new
modules, by role), 7.1 (the `ui` module becomes real; `Mirror` covers monsters and drops), 8 (where the data tables
live and how their hash is compared), 14 (the glossary: **health**, **target** and **melee target** reworded if
needed, **auto-attack**, **chase**, **temperament**, **notice** or **aggro**, **leash**, **respawn**, **drop**,
**pathfinding grid**, **text key**'s format, **actor**'s id if D12 unifies them); DESIGN 4, 5, 7, 8 and 11 for the
owner's answers to D2 to D5 and D13; `CLAUDE.md` if it summarizes a changed rule.

1. **Data tables** (D8). A monster kind: its text key (name), its visual id (CONVENTIONS 5.9), its health, its damage,
   its attack interval and range, its speed(s), its temperament, its notice and leash distances, its respawn time, its
   drop table's id (the fields D2 and D3 keep). A drop table (D5). The player's combat values (D2) as data too, not
   constants in code. Loaded at the server's and the client's startup, validated (every reference resolves, every
   number in its range, every text key in every language: D10), a bad table failing the startup naming its file and
   line; their hash in the handshake.
2. **Monsters** (`rol-server`, D3). A `Monster` aggregate: its kind, health, spawn area, movement (`rol_sim::Movement`
   at its kind's speed), its AI's state (wandering, chasing, attacking, returning, dead); a spawn rule placing the
   monsters D3 sets at startup; respawning after death; the AI each tick: wandering within its spawn area, noticing
   (D3's temperament; the spatial index), chasing (closing to range is a walk to a point, re-pathed at a rate the domain
   bounds), striking at its interval within range, giving up beyond its leash and returning home. Every movement told
   as walks, one a monster a tick at most (milestone 14, D12 (a)).
3. **Combat** (`rol-server`'s `combat` and `Space`, D2, D6). Targeting is the client's (picking a mirror); attacking is
   an intent the server validates: the target exists, is alive, is not too far (`check_goal`'s distance). The **melee
   target** of an attacker; **auto-attack**: within range, a strike every attack interval, the first at the next tick in
   range (the reference's way); out of range, closing to range as D6 says; a strike's damage by D2's rule through the
   seeded generator; health never below 0; at 0, death: the attacker's auto-attack ends, the dead actor stops, its
   death recorded; a walk or a new target cancels the attack. Every outcome a named denial or an exact event.
4. **Death and respawn of a player** (D4) and **the drop** (D5): a dead monster's drop placed on the ground by its drop
   table; picking it up as D5 says; a dead player respawning as D4 says.
5. **Pathfinding** (D7). A grid over the heightmap's squares (1 m), a square blocked where either triangle is steeper
   than `WALKABLE_SLOPE` or has no ground; A\* within a bounded search (D7); the path turned into straight legs that the
   walking rule walks without stopping (each leg crosses only open squares), each leg a walk on the wire; a goal with no
   path handled as D7 says; deterministic (ties broken by a fixed order, CONVENTIONS 6). Players walk as D7 says.
6. **Lag and targets** (D6): how the own character closes to range, whether its chase is predicted, against which time
   the server judges range, and where remote mirrors are drawn.
7. **The protocol, version 4** (`rol-protocol`, D12). `PROTOCOL_VERSION` = 4, the fixed bytes recorded again on
   purpose. Client to server: an attack command (`Attack { tick, target }`, tagged like `WalkTo` and acknowledged), a
   pickup command if D5 needs one; the data tables' hash in `Hello` (D8). Server to client: monsters and drops coming
   into and going out of view, their walks (D12), a strike (attacker, defender, damage, health left), a death, a
   respawn, a drop appearing and being picked up, the own player's health and money (D5) where they change. Every
   message round trips at its limits; the seeded fuzzing covers the new ones. The bytes of a fight counted against the
   ~10 KB/s budget (milestone 14, D10).
8. **The area of interest over actors** (`rol-infrastructure`, D12): monsters and drops are told only to the clients
   whose area of interest holds them, with milestone 14's hysteresis.
9. **The game master's `spawn` and `heal`** (the console; milestone 13's note): `spawn <kind> <x> <z>` places a monster
   of a kind at a point (refused off walkable ground, as `teleport`), `heal <name>` restores a player's health; each
   logged naming who, what and the target.
10. **The client** (`scene`, `ui`, `render`, `app`). **Picking**: the click goes to the HUD first (D9), then to the
    nearest actor or drop whose shape the mouse ray crosses (a vertical capsule or cylinder per mirror, from its kind's
    size), then to the ground; a click on a monster targets it, a click on the targeted monster (or as D6 says) attacks
    it. **The selection circle** under the target (D11). **The HUD** (D9): the own health, the target's name and health,
    damage numbers rising over whoever was hit and fading in about a second, the death state and its respawn (D4), the
    money (D5); every player-visible text a **text key** translated by D10's files (CONVENTIONS 7), a test failing on a
    key missing in a language. Monsters drawn as D3's provisional shapes; drops as a provisional shape.
11. **Bots and the end-to-end tests**: a bot targets the nearest monster, attacks it until it dies, picks up its drop
    (D5); the tests assert on the exact events and the final state, deterministically, behind the conditioner too.
12. **Seeing it**: `cargo xtask server`; `cargo xtask run -- --connect 127.0.0.1:7777 --name <name>`; bots attacking;
    the owner's walk (the `[owner]` criteria).
13. **Recording**: the pull request records the decisions in `docs/PLAN.md` (the data tables' format, localization,
    the game interface's technology, pathfinding, the attack's timing and lag, the selection circle, the protocol's
    actors), removes the six answered questions from section 5, records DESIGN's answers in `docs/DESIGN.md`, measures
    the bytes per client during a fight next to milestone 14's 4.4 KB/s, runs the stress scene (the renderer gains the
    HUD and the circle: the numbers stay comparable; a view with the HUD drawn if D9 adds a pass) and moves this spec's
    notes into the later milestones' entries.

**Build order**, each step seen working:

1. The data tables (D8) and localization (D10); the protocol's version 4 for monsters (D12); monsters standing and
   wandering in the domain (D3), in the area of interest, drawn as mirrors; picking, targeting and the selection
   circle (D11); the HUD's first view model (the target's name, D9). No combat yet.
2. Combat: the attack command, auto-attack, the chase **without A\*** (a straight walk to range, stopping at steep
   ground as players do), damage (D2), health, death and respawn (D3, D4), the drop (D5), damage numbers and health
   bars, lag as D6 says; bots attacking; the end-to-end tests. This is the **stopping point** of D1: the agent stops and
   asks the owner whether step 3 stays in this milestone or becomes one of its own.
3. Pathfinding (D7): monsters walking around steep ground; players as D7 says.
4. The console's `spawn` and `heal`, the stress run, the bytes of a fight, the owner's walk.

## Out of scope

- **Skills**, casting, cooldowns, the global cooldown, effects as events, items, an **inventory**, equipping: milestone
  18 (a drop here is D5's, not an item instance).
- **Classes, attributes, levels, experience**, the ROSE formulas that need them (hit, dodge, critical hits, defense):
  milestone 23 and DESIGN; this milestone's damage rule is D2's provisional one.
- **Party**, sharing drops or experience, **PvP** (players attacking players), **chat**: milestone 23.
- **Persistence** of health, money or anything: milestone 22 (a server restart forgets everything, as today).
- **Animation**, attack swings, facing, skinned characters, the real monster art: milestone 16 (monsters are provisional
  shapes; a strike is shown by its damage number).
- **Effects**, particles, AoE decals beyond the selection circle, HDR: milestone 17.
- **Audio** (hits, deaths): milestone 19.
- **Ranged attacks** and projectiles; **line of sight** as a rule (milestone 5's note: the raycast is ready), unless D2
  makes monsters ranged.
- **Props as obstacles** (milestone 9's note), unless D7 chooses them.
- **Text input** in the game interface (chat, typed game master commands): milestone 23 (chat) or a later polish; `T`
  and the console stay.
- **Draggable windows** (inventory, skill book, character): milestone 18 and later, with D9's technology.
- **An unreliable channel**: D6 of milestone 14 stays TCP unless this milestone's measure asks (a note).
- **Load tests** with hundreds of monsters and players: milestone 25.
- **Monster families, bosses, spawns as region data** placed by the editor: milestone 20 and DESIGN 8; the spawn here
  is D3's, in the data tables.

## Decisions needed before starting

Each decision lists the options with the facts behind them, this draft's recommendation, then the expert view and the
owner's choice. Facts checked on 2026-12-29 in milestone 14's code as built (pull request #30, head `65f1bf3`), its
`docs/PLAN.md` and the reference project's `docs/reference/combat-units.md`; crate versions and requirements in the
crates.io index the same day. Counts of new crates are the latest versions' non-optional dependencies, resolved
transitively and compared with milestone 14's `Cargo.lock` (approximate: features and platforms change them).

- **D1. The size of the milestone** [open] (as milestone 13's D14 and milestone 14's D11). The roadmap's entry holds
  monsters and their AI, targeting, auto-attack, health, death, a drop, A\* pathfinding, a HUD with localization, damage
  numbers and a selection circle: the most gameplay any milestone has carried, and the first player-facing interface.
  - **(a) One milestone with a stopping point** after build step 2 (combat working, chases in straight lines), where the
    agent asks whether pathfinding (step 3) stays or becomes a milestone of its own, inserted before milestone 16.
  - **(b) Split now**: milestone 15 is combat with straight chases (steps 1, 2 and 4); a new milestone 16 is
    pathfinding (monsters, and players if D7 says so), the roadmap renumbered.
  - **(c) One milestone, no stop.**
  - **Recommendation: (a)**: combat is visible and testable without A\* (a monster blocked by a cliff stops at its foot,
    as a player does); the stop keeps the choice open with the size of steps 1 and 2 in hand.
  - **Expert view**: pending (the `game-architect` review is running).
  - **Owner's choice**: pending.

- **D2. The combat rules and their numbers** [open] (DESIGN 5: "damage and hit formulas; critical hits; dodge" open;
  DESIGN 4: attributes open; the reference: unarmed range 70 + 120 cm = 1.9 m, a sword's 3 m, a monster's own range such
  as 2.2 m; an unarmed attack every 1 s at speed 100, a monster's interval from its animation; damage
  `ATK x (SR x 0.03 + 26) x ((ATK - DEF + 250) / (145 x (DEF + DODGE x 0.4 + 5)))` with a minimum of 5, plus a hit roll
  from levels, HIT and DODGE). Without attributes, levels or equipment (milestones 18 and 23), ROSE's formulas have no
  inputs yet. Provisional values, as data (D8):
  - **The damage rule** (sub-choice): **(a)** a fixed amount per strike (no randomness: every fight the same); **(b)** a
    uniform roll between a minimum and a maximum per attacker, from the domain's seeded generator (CONVENTIONS 6: passed
    in from outside; the determinism test still holds); **(c)** a first attack-minus-defense formula with a defense per
    kind (a step towards ROSE's, its numbers to tune).
  - **Hits** (sub-choice): **(i)** every strike hits; **(ii)** a fixed hit chance per attacker (a miss shown as "Miss",
    a text key).
  - **The numbers** (provisional, each a table value): a player 100 health, 8 to 12 damage, a strike every 1.0 s (20
    ticks), a range of 2.0 m; the monster (D3) 60 health, 3 to 6 damage, a strike every 1.5 s (30 ticks), a range of
    2.0 m; range measured horizontally between the two actors' positions (centers), as `check_goal` measures distance.
  - **Regeneration** (sub-choice): **(x)** none: health returns only by death and respawn (D4) or a game master's
    `heal`; **(y)** a slow regeneration out of combat (for example 1% a second after 5 s without being hit).
  - **Recommendation: (b), (i) and (x)** with the numbers above: the smallest rule that makes damage numbers vary and
    exercises the seeded generator the later formulas need; a monster dies in about 6 strikes and a player in about 22 of
    its strikes, so a fight against one monster is safe and against three is not.
  - **Expert view**: pending.
  - **Owner's choice**: pending.

- **D3. The monster: kind, temperament, spawn, wandering, leash and respawn** [open] (DESIGN 8: "temperaments (passive,
  aggressive, pack, fearful...)", "respawn" open; PLAN 3: monsters walk with A\*). Provisional values, as data:
  - **Temperament** (sub-choice): **(a)** passive: it fights back only when attacked (ROSE's first monsters); **(b)**
    aggressive: it attacks a player who comes within its notice distance (for example 8 m); **(c)** both, a field of
    the kind, one kind of each in the test spawn.
  - **Who it fights** when several players hit it (sub-choice): **(i)** the last attacker; **(ii)** the first attacker
    until it dies or leaves the leash (a simple threat rule); **(iii)** the one who dealt the most damage (a threat table).
  - **The spawn**: one spawn area in the tables, a circle of 20 m about 40 m from the player's spawn (9, 13), outside the
    flat area (within 32 m of the origin the scatter places no props, so the spawn is clear of the test objects), holding
    5 monsters placed at random walkable points (the seeded generator); wandering: every 4 to 8 s a new goal within the
    area at the walking speed.
  - **Speeds**: one speed (for example 3 m/s), or a walking speed (2 m/s) and a chasing speed (4.5 m/s, under the
    player's 5 m/s so a player can always walk away).
  - **The leash**: beyond 30 m from its spawn area's center the monster gives up, walks home without fighting and heals
    fully on arrival (the usual MMO rule; without it a monster chases across the map).
  - **Respawn**: 15 s after death, at a random walkable point of its area, at full health.
  - **Its look** (art, provisional until milestone 16): a capsule of another size and tint (for example 1.2 m tall,
    0.5 m wide, red), its visual id mapped by the client.
  - **Recommendation: (c) with (ii)**, the numbers above with two speeds: one passive and one aggressive kind show both
    behaviors the AI needs (noticing is the spatial index's query milestone 14 placed in the domain for this), the first
    attacker keeps a fight readable without a threat table; the leash and the slower chase keep the owner's walk safe.
  - **Expert view**: pending.
  - **Owner's choice**: pending.

- **D4. A player's death** [open] (DESIGN 11: "is experience lost? durability? items? where does the player respawn?"
  open; the reference left it pending). An aggressive monster (D3) or one fighting back can bring a player to 0.
  - **(a) Death and a timed respawn**: the player falls (stops, cannot act, is no longer a monster's target), and after a
    few seconds (for example 5 s) stands again at the spawn point with full health; no penalty (nothing to lose yet).
  - **(b) Death and a respawn button**: the same, the respawn asked by the player through the HUD (a clickable button,
    the interface's first control, D9).
  - **(c) No death for players yet**: a player's health stops at 1 (combat without risk), death designed later.
  - **Recommendation: (a)** with 5 s at the spawn point: the full loop with the smallest interface; the button (b) waits
    for D9's windows; DESIGN 11 records "for now: respawn at the spawn point, no penalty".
  - **Expert view**: pending.
  - **Owner's choice**: pending.

- **D5. The drop** [open] (DESIGN 7: rarities, "money sources and sinks" open; CONVENTIONS 8: "no code creates items or
  money outside a source foreseen in the design (drop, shop, reward)"; the inventory and item instances are milestone
  18's, persistence milestone 22's).
  - **What drops** (sub-choice): **(a)** money: a pile of coins on the ground, its amount rolled from the kind's drop
    table; picking it up adds to the player's money, shown in the HUD, kept in memory only (lost on leaving: no
    persistence) and never spent yet (no shop before milestone 23); **(b)** an item key from a drop table, shown on
    pickup and counted in the HUD per key, without an inventory or item instances (milestone 18 makes them real); **(c)**
    a visual drop only: it vanishes on pickup, nothing is counted.
  - **Who may pick it up** (sub-choice): **(i)** the one who dealt the killing strike only; **(ii)** the killer for a
    while (for example 10 s), then anyone (ROSE's owner priority); **(iii)** anyone.
  - **How**: a click on a drop walks to it and picks it up within a pickup range (for example 2 m), the same way an
    attack closes to range (D6); a drop vanishes after 60 s.
  - **Recommendation: (a) with (i)**: money is the simplest real source, makes DESIGN 7's "money enters through drops"
    concrete and asks nothing of milestone 18; the killer alone avoids priority timers before parties exist.
  - **Expert view**: pending.
  - **Owner's choice**: pending.

- **D6. Attacking a moving target: who closes to range, whether it is predicted, and when range is judged** [open] (PLAN
  5: "mirrors in the present or in the past, and whether lag compensation is needed", milestone 14's expert review: "the
  mirrors' delay is data: at 0 they stand at the server's estimated tick, and with exact walks that may spare most of
  lag compensation in a click-to-target game"; milestone 14's note: "closing to range becomes a walk to a point"; the
  reference: "the chase and the start of the strike follow the server's commands; the client does not recompute the
  limit"). Facts: the own character is predicted at the clock's estimate **plus** its lead (`one_way + jitter + 1`
  ticks) and remote mirrors drawn at the estimate **minus** `1 + one_way + jitter + 0.5` ticks; at 150 ms of round trip
  and 20 ms of jitter about 2.9 ticks ahead and 3.4 behind, so the own character sees a monster about 6.3 ticks (315 ms)
  in its past: a monster chasing at 4.5 m/s is about 1.4 m from where it is drawn, against a range of about 2 m (D2). A
  walk is a function of the tick, so a mirror can be drawn at any tick of a known walk; it is wrong only when the walk
  changed within the last one-way latency.
  - **Who closes to range** (sub-choice): **(a)** the server: `Attack { tick, target }` sets the attacker's melee target;
    each tick the domain walks it to a point within range of the target (re-pathed when the target moves, at a bounded
    rate) and strikes in range: the reference's way, one rule for players and monsters, nothing to trust from the client;
    **(b)** the client: it walks to range with `WalkTo` (a stream of them while the target moves, at most one a tick) and
    sends `Attack` once in range; the server strikes while in range at its present, with a tolerance, and stops striking
    out of range.
  - **The own character during a chase** (sub-choice for (a)): **(i)** predicted: the chase's arithmetic shared in
    `rol-sim` and run by the client against the target's walk extrapolated to the predicted tick, replayed in
    reconciliation like walks (the target's walks kept for the replay window), covered by `RULES_VERSION`; a correction
    when the target changed its walk; **(ii)** not predicted: while it has a melee target the own character follows the
    server's walks as a mirror, in the same time frame as its target (both drawn in the past, so the approach and the
    strikes look consistent); entering the chase is a correction of about the speed times the lead plus the delay (about
    1.5 m at 150 ms, 0.6 m on a local network), smoothed (milestone 14, D4 (ii)); a walk click ends the chase and is
    predicted again.
  - **Remote mirrors** (sub-choice): **(x)** as now, in the past by the mirrors' delay; **(y)** monsters (or every remote
    actor) at the server's estimated tick (a delay of 0: a known walk extrapolated), corrected when a walk arrives late.
  - **Lag compensation** (sub-choice): **(1)** none: range and hits judged at the server's present (with (a) the server's
    chase guarantees range); **(2)** the server keeps each actor's walks for about a second (cheap: walks are functions
    of the tick) and judges an attack against where the attacker saw the target (its tick minus its delay).
  - **Recommendation: (a) with (ii), (x) and (1)**: one authoritative chase for players and monsters, the reference's
    rule, no trust in the client's range; the own character and its target in one time frame during a fight, so what is
    drawn is consistent; no history on the server. Predicting the chase (i) is the follow-up if the owner's walk finds
    the attack's start sluggish under latency.
  - **Expert view**: pending.
  - **Owner's choice**: pending.

- **D7. Pathfinding: the grid, the search, the legs, obstacles and players** [open] (PLAN 3: "A\* pathfinding on a grid
  over the heightmap (slope and obstacles mark blocked cells); a navmesh only if the grid is not enough"; milestone 6's
  note: a square blocked if either triangle is steep; milestone 9's note: props are not obstacles yet; PLAN 5: pathfinding
  for players). Facts: the region is 8192 x 8192 squares of 1 m (about 67 million); `check_goal` bounds a goal to 1 km;
  the walking rule checks only where each tick's stride ends (milestone 6's note for milestone 18: a stride can cut a
  steep triangle's corner), so a straight leg crossing only open squares never stops.
  - **The search** (sub-choice): **(a)** A\* on the 1 m squares, 8 neighbors without cutting a blocked corner, the octile
    distance as its heuristic, ties broken by a fixed order, bounded by a box around start and goal (for example the
    leash's 30 m plus a margin: about 10 000 squares) or a budget of expanded squares; the path straightened into legs by
    walking the grid along each candidate leg (Bresenham-like, a leg kept while every square it crosses is open);
    **(b)** the same on a coarser grid (2 m: a quarter of the squares, more conservative near cliffs); **(c)**
    hierarchical A\* over cells (the 256 m cells as regions): only for searches of hundreds of meters, which a leash of
    30 m never needs.
  - **No path** (sub-choice): **(i)** the monster walks straight and stops at the cliff's foot (the walking rule); **(ii)**
    it gives up the chase and returns home.
  - **On the wire**: each leg a walk (a `WalkChanged` when a leg starts: one message a corner, milestone 14's format
    unchanged) or the whole path in one message (fewer messages, a new message and a new follower on the client).
  - **Where it lives** (sub-choice): **(x)** in `rol-sim` (a pure function over any `Ground`; shareable with the client
    if players get pathfinding; under `RULES_VERSION` only once the client runs it); **(y)** a rule context of
    `rol-server` (layer 2), the server's alone.
  - **Props** (sub-choice): **(α)** not obstacles, for monsters as for players (the server keeps skipping the `PROP`
    section); **(β)** the squares under trunks and rocks blocked, for monsters only (a monster avoids a tree a player
    walks through: inconsistent); **(γ)** for both, the walking rule reading props too (the server loading the `PROP`
    sections, `RULES_VERSION` changing, props needing a stable identity: milestone 9's note).
  - **Players' pathfinding** (sub-choice, PLAN 5): **(1)** players keep walking straight (a click behind a cliff stops at
    its foot, DESIGN 3 unchanged); **(2)** a click is a path: the client and the server run the same search on the same
    ground, the client predicting it (its ground is loaded within about 500 m, goals reach 1 km), DESIGN 3 changed.
  - **Recommendation: (a) with (i), legs as walks, (x), (α) and (1)**: the plan's grid at the walking rule's own
    resolution, small bounded searches for leashed monsters, the protocol unchanged, the core where players can reuse it,
    props and players' paths deferred with their own reasons (props need identities; players' paths change DESIGN 3 and
    prediction's reach).
  - **Expert view**: pending.
  - **Owner's choice**: pending.

- **D8. The data tables: format, reader and hash** [open] (PLAN 5: "versioned RON or CSV, validated by tests, with its
  hash in the handshake"; CONVENTIONS 8: content is data, never code, tables validated by tests and hashed in the
  handshake; PLAN 6: items as code generated by a script was a lesson to avoid; the server knows only opaque ids).
  - **The format** (sub-choice): **(a)** RON (`ron` 0.12.3, MIT/Apache-2.0, Rust 1.64; on `serde` 1, `serde_derive`,
    `bitflags` 2, `typeid` 1 and `unicode-ident`: 2 new crates, `ron` and `typeid`; enums and structs as Rust writes
    them, comments allowed); **(b)** TOML (`toml` 1.2.3, Rust 1.85; `toml_parser`, `toml_datetime`, `serde_spanned`,
    `winnow` and others: several new crates; flat tables read well, nested lists less); **(c)** CSV (a spreadsheet's
    format: good for many rows of numbers, poor for nested data such as a drop table's entries); **(d)** our own small
    text format, no dependency (a parser to write and test, errors with lines to report).
  - **Who reads it** (sub-choice): **(x)** a small new crate (for example `rol-data`: the tables' types, parsing from
    bytes and validation, no file IO, as `rol-world` is) used by `rol-infrastructure`, `rol-client` and `rol-bot`, a row
    in CONVENTIONS 4; the domain receives plain values through its factories; **(y)** the cooker validates the sources
    and writes a cooked binary table (`rol-cooked`, no dependency there: an encoding of our own), read by the server and
    the client, the source format a cooker's detail; **(z)** each reader parses on its own (two parsers of one format).
  - **The hash** (sub-choice): **(1)** a second field in `Hello` (`tables_hash`, a stable hash of the tables' bytes,
    refused by name as `TablesMismatch`); **(2)** folded into the existing `data_hash` (one field: the region's stamp and
    the tables together, one refusal).
  - **Recommendation: (a) with (x) and (1)**: the plan's leaning with the fewest new crates on `serde`, already in the
    lock; one reader for the three users; a refusal that names what to update.
  - **Expert view**: pending.
  - **Owner's choice**: pending.

- **D9. The game interface's technology and its text** [open] (PLAN 5: "before milestone 15: `egui` for the game too at
  first (draggable windows are its strength), once `egui-wgpu` supports our wgpu; reassess later"; PLAN 2: "wgpu upgrades
  follow the ecosystem ... `egui-wgpu` ... still target 30"). Facts: `egui` 0.38.1 (Rust 1.95) has no `wgpu`
  dependency; `egui-wgpu` 0.38.1 requires `wgpu` ^30.0, so it cannot draw for our `wgpu` 31; `egui-winit` 0.38.1
  requires `winit` ^0.30.13 (ours). `egui` alone brings about 28 new crates (among them `epaint`, `emath`, `ecolor`,
  the text shaper `harfrust`, the font readers `skrifa`, `read-fonts` and `font-types`, the CPU rasterizer `vello_cpu`
  with `vello_common`, `kurbo` and `peniko`, `accesskit` with `uuid`, `etagere`, `guillotiere`; pure Rust as far as
  checked). This milestone's interface is a HUD: bars, a name, numbers; draggable windows come with milestone 18.
  - **(a) `egui` with a painter of our own**: `egui` lays out and tessellates (textured triangles, clip rectangles, a
    font atlas updated by deltas); `render` draws them in a pass of its own (a pipeline, a vertex layout test, the atlas
    upload: a few hundred lines that `egui-wgpu` would replace once it supports `wgpu` 31); input fed from `winit` by
    `app` (or `egui-winit`'s, more crates); the `ui` module's views build `egui` frames from view models.
  - **(b) A HUD of our own**: `ui` view models produce plain HUD data (rectangles, bars, text runs at screen or world
    points); `render` draws them with the debug text's glyph pipeline and a quad pipeline; the interface's technology
    for windows decided at milestone 18 (or when `egui-wgpu` supports `wgpu` 31).
  - **The text** (sub-choice): **(i)** `font8x8`'s glyphs, scaled by whole numbers (Latin-1: English and Portuguese
    fit; blocky at large sizes, no proportional spacing); **(ii)** a TrueType font rasterized into an atlas (`fontdue`
    0.9.5: 1 new crate, its `ttf-parser` 0.25 already in the lock; or `ab_glyph` 0.2.33), and a font file under an open
    license (the SIL Open Font License, for example) recorded in `assets/README.md`; **(iii)** `egui`'s own text (with
    (a)).
  - **Recommendation: (b) with (i)**: the HUD this milestone needs is a few bars and numbers, which our renderer already
    nearly draws; writing a painter for `egui` now would be work `egui-wgpu` replaces later, and its 28 crates buy
    windows that arrive at milestone 18; the bitmap font keeps damage numbers and names readable at a scale of 2 or 3.
  - **Expert view**: pending.
  - **Owner's choice**: pending.

- **D10. Localization: format and first languages** [open] (PLAN 5: "key → text files per language (for example
  Fluent); first languages to be decided (Portuguese and English are the natural candidates)"; CONVENTIONS 7: every
  player-visible text a localization key; the glossary's `TextKey`).
  - **The format** (sub-choice): **(a)** Fluent (`fluent-bundle` 0.16.0, Rust 1.67: about 11 new crates, among them
    `fluent-syntax`, `fluent-langneg`, `intl_pluralrules`, `intl-memoizer`, `unic-langid`, `tinystr`; plurals, genders
    and arguments, the format Firefox uses); **(b)** our own files, one per language, `key = text` lines with `{name}`
    arguments and `#` comments, parsed by our code (no dependency; plurals and genders later, a move to Fluent keeping the
    keys); **(c)** the data tables' format of D8 (a map of keys to texts per language).
  - **The languages** (sub-choice): **(i)** English and Brazilian Portuguese, English the default, `--language <code>`
    to choose; **(ii)** English only for now, the machinery tested with a second, pseudo-localized language (every text
    bracketed, which shows any text not going through a key); **(iii)** Brazilian Portuguese and English, Portuguese the
    default.
  - **Where**: `assets/text/<language>` files read by the client at startup; a test that every key used in the code
    exists in every language and no language has a key nobody uses; monster names as keys (D8 names them).
  - **Recommendation: (b) with (i)**: the texts this milestone shows are names, labels and numbers; a page of parser
    keeps the dependency out until plurals matter, and two real languages from day one catch every text that misses a
    key.
  - **Expert view**: pending.
  - **Owner's choice**: pending.

- **D11. The selection circle: how it lies on the ground** [open] (the roadmap: "a selection circle (decal)"; PLAN 3:
  "ground AoE as a decal", milestone 17's AoE decals). Facts: the terrain is drawn by CDLOD (heights in textures,
  morphing beyond about 80 m at level 0); the depth buffer is a transient 4x MSAA `Depth32Float`, not readable as a
  texture today; props and objects use the mesh pipelines.
  - **(a) In the terrain's shader**: a short list of circles (center, radius, color, for example at most 8) in the
    frame's uniform; the terrain's fragment draws a ring where its world position falls on one: exact on the drawn
    ground (morph included), free when the list is empty, nothing on props or objects; milestone 17's AoE circles reuse
    it.
  - **(b) A projected decal**: a box drawn over the ground, its fragments reading the scene's depth to project the circle
    onto whatever is there (terrain and props): needs the depth as a texture (a resolve of the MSAA depth, or a depth
    prepass), which wgpu supports differently across the three backends; the general technique for many decals.
  - **(c) A ring mesh draped on the ground**: vertices every 0.25 m around the circle at the ground query's heights,
    drawn with a depth bias; floats or sinks a few centimeters where the drawn terrain morphs (beyond 80 m, where a
    target is rare), cuts through props.
  - **Recommendation: (a)**: the cheapest exact answer for circles on the ground, the one shader the terrain already has,
    and the shape milestone 17's ground AoE needs; (b) when decals must lie on props or be many.
  - **Expert view**: pending.
  - **Owner's choice**: pending.

- **D12. Monsters and drops on the wire: ids and messages** [open] (glossary: an **actor** is what players and monsters
  have in common; PLAN 2: ids never reused; milestone 13's note for milestone 22: "the entity's id apart from the
  character's id"). Today every message names a `PlayerId` (`u64`) and the area of interest and the spatial index hold
  players only.
  - **(a) One id space for actors on the wire**: an `ActorId` from one counter for players and monsters; messages
    renamed for actors (`ActorAppeared { id, what: Player { name } | Monster { kind }, walk, health }`,
    `ActorWalked`, `ActorDisappeared`, a strike naming attacker and defender by `ActorId`); drops with their own ids and
    messages; the domain keeping `PlayerId` and `MonsterId` as types (from one counter or mapped at the boundary); the
    spatial index over actors.
  - **(b) Separate messages**: `MonsterAppeared`, `MonsterWalked`, `MonsterDisappeared` beside the players' messages, a
    `MonsterId`; a strike naming a side and an id for each actor; the client's mirrors keyed by both.
  - **Recommendation: (a)**: one walk follower, one picking, one strike message whoever attacks whom (players against
    players later, monsters against monsters never needing a new message); a rename now, when every message changes
    anyway with version 4.
  - **Expert view**: pending.
  - **Owner's choice**: pending.

- **D13. Holding the button to walk** [open] (PLAN 5: "before milestone 15 (DESIGN): not designed; it would change how
  often a walk is told and the bandwidth"). Facts: the left button also turns the camera when dragged (milestone 6, D4:
  a click is told from a drag by 4 logical pixels), so holding it to walk competes with dragging; a held button would
  send a goal at most once a tick (milestone 14, D12 (a)), each a walk told to every observer.
  - **(a) Not now**: click to walk only; DESIGN 4 records it.
  - **(b) Holding walks**: a press held still for a moment (beyond the click's time) walks toward the cursor, a new goal
    at most every few ticks (for example 4: five a second); a drag still turns the camera.
  - **(c) Holding another button** (the right button, or a key) walks toward the cursor.
  - **Recommendation: (a)**: ROSE's click to walk, the camera's drag kept as it is, the bandwidth of milestone 14
    unchanged; revisit with the owner's walk if clicking feels tiring.
  - **Expert view**: pending.
  - **Owner's choice**: pending.

- **D14. The offline mode** [open] (milestone 13's note: "the offline mode cannot run the real `Space` ... from combat
  on it diverges from the game: the captures move to the scripted link ... and `OfflineCharacter` goes once it stops
  being cheap"; CONVENTIONS 7's exception).
  - **(a) Keep it as it is**: offline, the character walks and nothing else (no monsters, no combat, no HUD beyond what
    needs no server); combat's captures and acceptance tests go through `ScriptedLink` (a scripted server's messages),
    as `acceptance_remote_player_is_drawn_where_the_server_puts_it` does; the 44 acceptance tests and the stress scene
    unchanged.
  - **(b) Remove it now**: every capture, acceptance test and the stress scene fed by a scripted link; the exception in
    CONVENTIONS 7 ends.
  - **(c) Fake monsters offline**: the client simulating monsters for captures (the client deciding rules: against
    CONVENTIONS 7).
  - **Recommendation: (a)**: it is still cheap (walking only), and moving 44 tests and the stress scene is a task of its
    own, not combat's; the exception's end stays a note.
  - **Expert view**: pending.
  - **Owner's choice**: pending.

## Acceptance criteria

- Every client and server message of version 4 encodes and decodes to itself, each variant at its limits, and the
  preamble and fixed messages encode to the bytes recorded in the test, recorded again on purpose for version 4.
  `[check: rol-protocol every_message_round_trips and messages_encode_to_their_recorded_bytes]`
- The decoder still never panics on random or mutated input, the new messages included. `[check: rol-protocol
  decoding_arbitrary_bytes_never_panics]`
- The data tables load and validate; a table with a broken reference, a number out of range or a text key missing in a
  language fails naming its file and line; the tables' hash changes with their bytes (D8). `[check: the tables' reader
  the_data_tables_load_and_validate, a_bad_table_is_refused_naming_its_line and the_tables_hash_follows_their_bytes]`
- A client with other tables is refused with a named reason (D8). `[check: rol-infrastructure
  a_client_with_other_tables_is_refused]`
- Every text key the code uses exists in every language, and every language's keys are used (D10). `[check: rol-client
  every_text_key_exists_in_every_language]`
- Monsters are spawned as the tables say, at walkable points of their area, wander within it, and respawn after their
  time at full health (D3). `[check: rol-server monsters_spawn_in_their_area, monsters_wander_within_their_area and
  a_dead_monster_respawns_after_its_time]`
- An attack is refused with a named denial for an unknown, dead or too distant target, and accepted otherwise with its
  exact events. `[check: rol-server attacking_an_unknown_or_dead_target_is_denied and
  attacking_a_target_too_far_is_denied]`
- Auto-attack: out of range the attacker closes to range as D6 says; in range it strikes every attack interval, the
  first at the next tick in range; a walk or a new target ends it; each strike's damage follows D2's rule through the
  seeded generator, health never below 0. `[check: rol-server an_attacker_closes_to_range_then_strikes,
  strikes_follow_the_attack_interval, a_walk_ends_the_attack and damage_follows_the_rule_and_health_stays_at_or_above_zero]`
- At 0 health a monster dies: it stops, its attackers stop, its drop appears as D5 says; a player at 0 dies and respawns
  as D4 says. `[check: rol-server a_monster_at_zero_health_dies_and_drops and a_dead_player_respawns]`
- A monster notices, fights and leashes as its temperament says: an aggressive one attacks a player within its notice
  distance, a passive one only when attacked, one beyond its leash returns home and heals (D3). `[check: rol-server
  an_aggressive_monster_notices_a_player, a_passive_monster_fights_back_only and a_leashed_monster_returns_home]`
- A drop is picked up only as D5 allows, adds what D5 says, and vanishes after its time. `[check: rol-server
  a_drop_is_picked_up_by_whom_it_belongs_to and a_drop_vanishes_after_its_time]`
- The same seed and the same commands give the same fight, bit for bit (CONVENTIONS 6). `[check: rol-server
  combat_is_deterministic]`
- Pathfinding: the path found avoids blocked squares, is as short as the grid allows, its legs walk without the walking
  rule stopping them, the search stays within its bound, a goal without a path ends as D7 says, the same inputs give the
  same path (D7). `[check: the pathfinding's crate a_path_avoids_steep_ground, a_path_is_shortest_on_the_grid,
  every_leg_walks_without_stopping, the_search_stays_within_its_bound, a_goal_without_a_path_is_handled and
  paths_are_deterministic]`
- A monster chasing a player around a cliff reaches it through the path (D7). `[check: rol-server
  a_monster_walks_around_a_cliff_to_its_target]`
- The area of interest holds monsters and drops: one beyond it is never sent, one coming into view is described in
  full, with milestone 14's hysteresis (D12). `[check: rol-infrastructure monsters_beyond_the_area_of_interest_are_not_sent
  and drops_are_told_only_to_those_who_see_them]`
- The console's `spawn` and `heal` work, are refused off walkable ground or for an unknown name, and are logged.
  `[check: rol-infrastructure the_console_spawns_and_heals]`
- End-to-end: a bot targets a monster, attacks it until it dies and picks up its drop; a second bot sees the fight's
  events; the same seed gives the same fight; behind the conditioner (150 ms, jitter, 2% of loss) the fight ends the same
  on the server. `[check: rol-infrastructure a_bot_kills_a_monster_and_picks_up_its_drop,
  another_bot_sees_the_fight and a_fight_behind_the_conditioner_ends_the_same]`
- During a fight of D10's crowd size, a client receives at most 10 KB/s of payload (milestone 14, D10). `[check:
  rol-infrastructure a_crowd_fighting_stays_under_the_bandwidth_target]`
- The client picks the nearest actor or drop under the cursor before the ground, and the HUD before either; a click on a
  monster targets it and the next attacks it as D6 says. `[check: rol-client picking_prefers_the_interface_then_actors_then_the_ground
  and a_click_targets_then_attacks]`
- The own character during a chase is drawn as D6 says, and the remote mirrors at D6's time. `[check: rol-client
  the_own_character_during_a_chase_follows_the_rule and remote_mirrors_are_drawn_at_their_time]`
- The HUD's view models show the own health, the target's name and health, damage numbers that rise and fade, the
  death state and the money (D5), every text through a key in the chosen language. `[check: rol-client
  the_hud_shows_health_target_and_damage and the_hud_texts_come_from_the_language]`
- A capture fed scripted messages by the scripted link shows a targeted monster with its selection circle on the ground
  under it. `[accept: acceptance_selection_circle_lies_under_the_target]`
- A capture fed scripted messages shows the HUD's health bars and a damage number over the monster hit. `[accept:
  acceptance_hud_shows_health_and_damage]`
- Without `--connect` the client behaves as before (D14): milestones 3 to 14's acceptance tests pass unchanged:
  `[accept: acceptance_capture_is_the_same_every_run]`, `[accept: acceptance_axes_are_drawn]`, `[accept:
  acceptance_boxes_surround_the_cubes]`, `[accept: acceptance_debug_text_is_drawn]`, `[accept:
  acceptance_msaa_smooths_edges]`, `[accept: acceptance_far_view_renders_the_far_cube]`, `[accept:
  acceptance_depth_cuts_at_the_ground]`, `[accept: acceptance_texture_is_upright]`, `[accept:
  acceptance_srgb_texture_is_decoded]`, `[accept: acceptance_mipmaps_smooth_the_distant_ground]`, `[accept:
  acceptance_terrain_matches_the_ground_query]`, `[accept: acceptance_terrain_shows_its_layers]`, `[accept:
  acceptance_terrain_is_lit_by_its_normals]`, `[accept: acceptance_character_stands_on_the_ground]`, `[accept:
  acceptance_chase_camera_sees_past_the_hill]`, `[accept: acceptance_cells_meet_without_cracks]`, `[accept:
  acceptance_character_walks_across_a_cell_border]`, `[accept: acceptance_sky_is_drawn]`, `[accept:
  acceptance_terrain_reaches_the_horizon]`, `[accept: acceptance_fog_fades_distant_terrain]`, `[accept:
  acceptance_lod_levels_meet_without_cracks]`, `[accept: acceptance_props_stand_where_placed]`, `[accept:
  acceptance_prop_levels_switch_unnoticed]`, `[accept: acceptance_props_are_tinted_by_level]`, `[accept:
  acceptance_stress_scene_reports_its_numbers]`, `[accept: acceptance_props_show_their_textures]`, `[accept:
  acceptance_props_reach_beyond_the_ring]`, `[accept: acceptance_trees_do_not_pop_at_the_ring_edge]`, `[accept:
  acceptance_far_props_fade_at_their_end]`, `[accept: acceptance_foliage_is_cut_by_its_alpha]`, `[accept:
  acceptance_foliage_keeps_its_coverage_far_away]`, `[accept: acceptance_impostor_matches_its_tree]`, `[accept:
  acceptance_cross_fade_leaves_no_holes]`, `[accept: acceptance_double_sided_foliage_shows_its_back_face]`, `[accept:
  acceptance_objects_cast_shadows_on_the_ground]`, `[accept: acceptance_terrain_shadows_itself]`, `[accept:
  acceptance_foliage_casts_cut_shadows]`, `[accept: acceptance_shadows_hold_still_as_the_camera_moves]`, `[accept:
  acceptance_cascades_meet_without_seams]`, `[accept: acceptance_cascade_tint_matches_the_cpu_choice]`, `[accept:
  acceptance_shadows_fade_at_their_reach]`, `[accept: acceptance_sunlit_surfaces_show_no_acne]`, `[accept:
  acceptance_remote_player_is_drawn_where_the_server_puts_it]`, `[accept:
  acceptance_own_character_moves_before_the_server_answers]`
- The architecture holds with this milestone's modules and rows (the domain's `combat`, `monster` and others in their
  layers; the client's `ui` without `wgpu` or `winit`; D8's reader); `rol-server` still knows no protocol or network.
  `[check: cargo xtask arch]`
- `cargo xtask check` passes on macOS, Windows and Linux lints. `[check]`
- `cargo xtask deny` passes when the milestone ends, its result in the pull request. `[owner]`
- In the window, clicking a monster targets it (the circle under it, its name and health in the HUD), clicking it again
  attacks: the own character closes to range and strikes, damage numbers rise, the monster fights back as D3 says, dies,
  drops, and respawns later. `[owner]`
- Through the conditioner at 150 ms of round trip, jitter and 2% of loss, the fight reads correctly: the strikes land
  when the own character stands in range of the monster as drawn, and the start of an attack is not confusing (D6).
  `[owner]`
- A second window sees the same fight: the same strikes, the same death, the same drop. `[owner]`
- A monster chasing the own character walks around a cliff instead of stopping at its foot (D7). `[owner]`
- The HUD's texts are readable in each language (D9, D10). `[owner]`

## Tests

`cargo xtask check` (no GPU):

- **`rol-protocol`**: round trips and recorded bytes of version 4 (changed by design: the version and the messages
  change, D12 renaming them if chosen); the seeded fuzzing over the new messages; the handshake's new refusal (D8).
- **The tables' reader** (D8's crate or module): loading the test tables; every validation's refusal naming its line;
  the hash following the bytes; the localization files' parser and its errors (D10).
- **`rol-sim`**: the pathfinding (D7: blocked squares, shortest on the grid, legs walking without stopping, the bound,
  no path, determinism) if it lives there; the chase's arithmetic if D6 (i) shares it; `RULES_VERSION` re-recorded (by
  design) if the client runs a new rule.
- **`rol-server`**: the damage calculation (D2: its range, its seed); `Monster` (spawn, wander, notice, chase, strike,
  leash, death, respawn) with exact events; attacks and their denials; auto-attack's timing; death and respawn of
  players (D4); drops and pickups (D5); the spatial index over actors (D12); the determinism test extended to combat;
  the modules' layers. **Changed by design**: tests naming `PlayerId` where D12 makes the index or events hold actors.
- **`rol-infrastructure`**: the tables at startup; the attack and pickup commands through the jitter buffer; the area of
  interest over monsters and drops; the console's `spawn` and `heal`; the bytes of a fight; end-to-end: a bot killing a
  monster and picking up its drop, another seeing it, the same seed the same fight, behind the conditioner; a client of
  other tables refused. **Changed by design**: the end-to-end tests whose messages D12 renames.
- **`rol-bot`**: targeting, attacking and picking up through its pump.
- **`rol-client`**: picking (interface, actors, drops, ground); targeting and attacking; the own character during a
  chase (D6); remote mirrors of monsters and drops; the HUD's view models (health, target, damage numbers rising and
  fading, death and respawn, money); every text key in every language (D10); the selection circle's data (D11); the HUD
  render data's layout test against WGSL (CONVENTIONS 7) if a pipeline is added; the shader test for any new or changed
  shader. **Changed by design**: the mirror and online tests whose messages D12 renames.
- **`xtask`**: the new module layers and rows, their violations reported.

`cargo xtask accept` (GPU): every existing acceptance test, unchanged (D14 (a));
`acceptance_selection_circle_lies_under_the_target` and `acceptance_hud_shows_health_and_damage` (new), fed through the
scripted link.

## New concepts

To explain to the owner in Portuguese in the pull request:

- **Targeting and picking**: casting the mouse ray against actors' shapes (capsules) before the ground; why the
  interface takes the click first.
- **Auto-attack as a state machine**: a melee target, closing to range, the attack interval counted in ticks, what
  cancels it.
- **The server-side chase and lag**: why the server closes the distance in the reference game, what the client sees of
  a target drawn in the past, **lag compensation** and why a click-to-target game with exact walks may not need it.
- **Monster AI**: temperaments, noticing through the spatial index, chasing, **leashing**, respawning; a state machine
  per monster run by the tick.
- **A\* pathfinding**: a grid over the heightmap, open and blocked squares, the heuristic, why the search is bounded,
  straightening a path into legs the walking rule walks.
- **Randomness in a deterministic simulation**: a seeded generator passed into the domain, and why the same seed gives
  the same fight.
- **Data tables**: content as data, validation, a hash both sides compare; why not code.
- **Localization**: text keys, files per language, arguments, and why every player-visible text goes through a key from
  day one.
- **Immediate-mode HUD and MVVM**: view models holding presentation state, views drawing it; screen-space text placed
  from world points (damage numbers).
- **Decals**: drawing a shape onto the ground (in the terrain's shader, projected with depth, or a draped mesh) and
  their costs.

## Notes for the plan

- *For milestone 16 (character)*: monsters get skinned meshes and attack animations; a strike's damage number shown at
  the animation's hit event (the reference holds the result until the clip's event); facing toward the melee target.
- *For milestone 17 (effects)*: the selection circle's technique (D11) serves ground AoE; hits as effects.
- *For milestone 18 (skills and items)*: the drop becomes items (D5); the attack's state machine gains casting and
  cooldowns; the interface's windows decide D9's technology if this milestone deferred it.
- *For milestone 20 (editor)*: spawn areas as region data; props as obstacles with stable identities (D7).
- *For milestone 22 (persistence)*: health and money persisted; the drop's money becomes an economic transaction with an
  audit entry.
- *For milestone 23 (ROSE systems)*: attributes, levels, experience and ROSE's formulas replace D2's provisional rule;
  party sharing of drops (D5's pickup rule); PvP if DESIGN says.
- *For milestone 25 (operations)*: monsters in the load test; the AI's cost per tick with hundreds of monsters.
