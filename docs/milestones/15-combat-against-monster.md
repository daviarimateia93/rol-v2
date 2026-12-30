# Milestone 15: Combat against a monster

Status: Done (2026-12-29, PR #32)

## Goal

The game gets its first fight. The owner starts the server and opens a window: near the spawn, a few **monsters**
stand and wander as provisional shapes, each a mirror of a monster the server simulates. The first click **targets**
a monster. A circle appears under it and the HUD shows its localized name and health. A second click **attacks** it:
the own character approaches and strikes at its attack interval. Retaliating monsters fight back when hit; aggressive
monsters attack nearby players. Each hit changes health and shows a **damage number**. At zero health the monster dies
and drops coins for its top damage contributor, who selects the drop and clicks it again to pick it up. The monster
returns after 15 seconds. A second window sees the same fight. On a separate test terrain, the server makes a monster
walk around a cliff using **A\* pathfinding**. Bots fight in `cargo xtask check`'s deterministic end-to-end tests on
the test clock.

## Scope

This spec builds on milestone 14 **as built in its pull request #30**, not yet merged when this draft was written
(branch `m14-authoritative-movement`; this draft read `65f1bf3`, and the planner review the head `1fd5e47`, whose
review fixes rename the connection's `View` to `AreaOfInterest`, let `Player::step` report a stop itself, make the
client's clock forget its samples after the server drops ticks and correct refused goals through the prediction, none of
which changes a decision here), the way milestone 14's spec was drafted on milestone 13's unmerged pull request: its
`docs/PLAN.md` holds this milestone's roadmap entry with the notes of milestones 5 to 14 and the open questions of
section 5 due here. If the owner changes pull request #30 again before merging it, this draft is read again against what
merged. What exists:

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
  groups, behind the conditioner; 32 end-to-end tests.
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

- **Data** (D8): versioned RON under `assets/`, parsed and validated by `rol-data` for the server, client and bots.
  Each row has a stable numeric id. The server uses `tables_hash` in the handshake. The client reads separate
  English and Brazilian Portuguese Fluent files (D10).
- **`rol-sim`**: the A\* grid and search (D7), the chase's arithmetic (D6, D19);
  `RULES_VERSION` re-recorded for whatever the client runs. Rules only the server runs then live there too, so
  CONVENTIONS 4's `rol-sim` row ("rules shared by the client and the server") is reworded.
- **`rol-server`**: a **`combat`** rule context in layer 2 (the damage calculation, its seeded generator passed in,
  CONVENTIONS 6, D15) next to `spatial`; `MonsterId` (and `DropId`, D12) in `id`; a **`monster`** aggregate in layer 3 next to `player` (its health, its temperament,
  its spawn, its AI's state), with a `MonsterFactory` (CONVENTIONS 5.10); health and the melee target on `Player`; the
  `Space` orchestrating attacks, deaths, respawns, drops and pickups (CONVENTIONS 5.5); a `drop` value or aggregate (D5);
  the spatial index over actors (D12); named denials and exact events for every new operation; each new module placed in
  CONVENTIONS 5.1 and in `cargo xtask arch` in the same commit.
- **`rol-infrastructure`**: reading the tables at startup and handing them to the factories; the attack and pickup
  commands through the jitter buffer; the area of interest over monsters and drops; the new events' translation; the
  console's `spawn <kind> <x> <z>` and `heal <name>` (milestone 13's note), logged as every game master command.
- **`rol-protocol`**: version 4 (scope item 7).
- **`rol-bot`**: bots that target, attack and pick up, for the end-to-end tests.
- **`rol-client`**: `scene` holds actor and drop mirrors, including the own character's confirmed approach, and
  provides the selection ring's position. Layer 3's `ui` holds the localized HUD views and view models. It emits
  plain rectangles and text runs for `render`, which draws them using quads and `font8x8` glyphs. `app` routes
  clicks through the interface, actors or drops, and the ground, and wires presentation and `--language`.
- **`xtask`**: records the domain's new layers, the `rol-data` crate and its dependency boundaries.

Changed together (CONVENTIONS 15): CONVENTIONS 4 (`rol-sim`'s row reworded for rules only the server runs;
`rol-data`'s row and those of its callers; the rule that `rol-server` never depends on `rol-data`, `ron` or
`serde`, encoded in `crates/xtask/src/architecture.rs`), 5.1 (the domain's new modules by role: D15's generator
as a value type or a rule context, `drop`,
`MonsterId` and `DropId` in `id`, layer 2's text "next, the damage calculation of milestone 15" made real), 7.1 (the
`ui` module becomes real; `Mirror` covers monsters and drops), 8 (where the data tables live and how their hash is
compared), 14 (the glossary: **data hash** and the separate **tables hash**; **area of interest** extended from players
to actors and drops; **health**, **target** and **melee target** reworded if needed, **auto-attack**, **chase**,
**temperament**, **notice** or **aggro**, **leash**, **evade**, **respawn**, **drop**, **pathfinding grid**, **text
key**'s format and **actor id**, D12); PLAN 2's `font8x8` row (player and debug text) and the new RON dependency;
DESIGN 4, 5, 7, 8 and 11 for the owner's answers to D2 to D5, D13,
D22 and D25; `CLAUDE.md` if it summarizes a changed rule.

1. **Data tables** (D8). Versioned RON files cover monster kinds, spawn areas, drop tables and player combat values.
   `rol-data` parses bytes, validates numeric ranges, ids, references, speeds and whole-tick intervals, and computes
   `tables_hash` from the versioned table files in fixed order. Syntax and type errors report the source file, line
   and column; validation errors report the file and entry key. `Movement::standing` reports invalid speeds as an
   error. Infrastructure converts validated rows to domain values. The client separately validates the English and
   Brazilian Portuguese text keys; the language files are outside `tables_hash`.
2. **Monsters** (`rol-server`, D3). A `Monster` holds its kind, health, movement and spawn area. The test area
   starts five monsters at seeded walkable points in a 20 m radius roughly 40 m from the player spawn. They wander
   every 4 to 8 s at 2 m/s and chase at 4.5 m/s. `Retaliating` notices its attackers and `Aggressive` also
   notices players within 8 m. Keep the first valid combat target and use damage contribution to choose a fallback
   when it becomes invalid. A monster beyond its 30 m leash returns home, ignores damage and new targets along
   the way, and heals fully on arrival. Death leaves a temporary corpse. A regular spawn returns in 15 s at a
   seeded walkable point, with full health and a new id. All motion uses walk messages, at most one per actor per tick.
3. **Combat** (`rol-server`'s `combat` and `Space`, D2, D6, D15–D23). The server denies attacks by dead actors
   or on unknown, dead, non-hostile or more-than-170 m distant targets. Player combat values are 100 health, 8–12
   damage and 1 s between strikes; monster values are 60 health, 3–6 damage and 1.5 s between strikes. Every in-range
   strike hits with an unbiased integer roll. Both ranges are 2 m between horizontal edges, computed from the
   center distance and both radii. Actor id order resolves actions within a tick; an actor killed earlier in that
   tick cannot strike. A walk or target change cancels auto-attack; changing targets or stepping out of range
   preserves the strike interval. Target selection belongs to the client and never starts an attack on its own.
4. **Death and drops** (D4, D5, D16). Damage saturates at zero health. Death stops movement and auto-attacks on
   that actor. A dead player cannot act; monsters clear its target and contribution records. The player appears
   at spawn after 5 s on the same id with full health, no penalty and client prediction reset. A regular monster
   leaves a coin drop whose amount is rolled from its table and whose exclusive owner is the top damage contributor.
  The two test kinds roll 1 to 5 coins per kill.
   The server approaches the drop and credits the money within 2 m. The drop expires after 60 s. The pickup log
   names the player, amount and source monster. This pickup is the sole source of money in this milestone.
5. **Monster pathfinding** (D7). A grid over the heightmap's squares (1 m), a square blocked where either triangle is
   steeper than `WALKABLE_SLOPE` or has no ground. The server uses `rol-sim`'s deterministic, bounded A\* search to
   find a route to an open square within attack range. The walking rule follows its straight legs (each leg's
   supercover only open squares), each leg a walk on the wire. If the search finds no path within its bound, the
   monster abandons the chase and returns home. Ordinary ground clicks still walk in a straight line. A server test
   exercises the chase on a synthetic cliff. The region generator and prop collision stay out of this scope.
6. **Chase and presentation time** (D6, D18, D19). The server approaches a combat target and judges melee range
   at its current tick. Keep attack range and the range for resuming a chase 0.5 m apart. Recompute the approach
   no more than once every five ticks and only when the target moves sufficiently from the current aim. While
   approaching or fighting, the own character follows the server's walks on the same delayed timeline as remote
   actors. A ground walk cancels the approach and resumes movement prediction. Deliver fight events in tick order
   when the corresponding actor's drawn time reaches the event. The end-to-end timing measurement includes the
   delay from an attack click to the visible start of the approach.
7. **Protocol version 4** (`rol-protocol`, D8, D12, D18, D20). `Hello` carries `tables_hash`, with a
   `TablesMismatch` refusal on disagreement. A single counter per space allocates player, monster and drop ids;
   the domain retains their distinct types. Common actor appearance, disappearance and walk messages represent
   players and monsters. Drop appearance, pickup and expiry use drop messages. `Attack` and pickup carry the tick
   like `WalkTo`. Only the last action of a tick is sent and its acknowledgement identifies it by tick.
   Tick-tagged strikes, deaths, player respawns and money changes supply presentation. A monster respawns via a
   new appearance. A strike is sent to clients that see either participant. Protocol fixtures are recorded again
   for version 4; tests round-trip every variant and fuzz the decoder.
8. **The area of interest over actors** (`rol-infrastructure`, D12): monsters and drops are told only to the clients
   whose area of interest holds them, with milestone 14's hysteresis.
9. **Game master controls** (D15, D24). The console's `spawn <kind> <x> <z>` requires walkable ground and
   creates a monster with one life in its own area centered on that point. Its leash uses that center. `heal
   <name>` restores a player's health. Both commands log who, what and the target. The server accepts and
   logs the seed for the counter-based generator; strikes, wandering, spawning and drops use distinct roll purposes.
10. **Client interaction** (D9–D11, D13, D14, D22, D25). The HUD gets a click first, then the nearest actor or
    drop under the cursor, then the ground. The first click selects and shows the available information. Clicking
    the same selected monster again attacks; clicking the same selected drop again approaches and picks it up.
    Clicking a player shows its name and health. The terrain shader draws the ring at the target's drawn position.
    The HUD shows the player's health, target information, rising damage numbers, death and money. Text uses the
    English or Brazilian Portuguese Fluent subset selected by `--language` (default `en`). `app` passes drawn
    positions to `ui`; `ui` and `scene` remain independent. Offline walking remains available and combat
    captures use scripted server messages.
11. **Bots and the end-to-end tests**: a bot targets the nearest monster, attacks it until it dies, picks up its drop
    (D5); the tests assert on the exact events and the final state, deterministically, behind the conditioner too.
12. **Seeing it**: `cargo xtask server`; `cargo xtask run -- --connect 127.0.0.1:7777 --name <name>`; bots attacking;
    the owner's walk (the `[owner]` criteria). Run `cargo run -p rol-bot -- --fight` to show a bot fighting.
13. **Recording**: the pull request records the decisions in `docs/PLAN.md` (the data tables' format, localization,
    the game interface's technology, pathfinding, the attack's timing and lag, the selection circle, the protocol's
    actors), removes the six answered questions from section 5, records DESIGN's answers in `docs/DESIGN.md`, measures
    the bytes per client during a fight next to milestone 14's 4.4 KB/s, measures under the conditioner (150 ms, 20 ms
    of jitter, 2% of loss) the share of a fight's events arriving after their subject's drawn time next to milestone 14's
    3.1% of walks (milestone 14's note: TCP's D6 reopens if combat's events show head-of-line blocking), measures the
    tick's cost with the monsters, their AI and their searches next to milestone 14's 0.04 ms (PLAN 3: "tick within
    budget"), runs the stress scene (the renderer gains the
    HUD and the circle: keep the previous views comparable and report a view with the HUD drawn) and moves this spec's
    notes into the later milestones' entries.

**Build order**, each step seen working:

1. The data tables (D8) and localization (D10); the protocol's version 4 for monsters (D12); monsters standing and
   wandering in the domain (D3), in the area of interest, drawn as mirrors; picking, targeting and the selection
   circle (D11); the HUD's first view model (the target's name, D9). No combat yet.
2. Combat: the attack command, auto-attack, the chase **without A\*** (a straight walk to range, stopping at steep
   ground as players do), damage (D2), health, death and respawn (D3, D4), the drop (D5), damage numbers and health
   bars, lag as D6 says; bots attacking; the end-to-end tests. This is the **review point** of D1 (a): see combat
   working and review the remaining step with the owner. Step 3 is planned for this milestone.
3. Pathfinding (D7): the server runs monster chases around steep ground in a synthetic terrain test.
4. The console's `spawn` and `heal`, the stress run, the bytes of a fight, the owner's walk.

## Out of scope

- **Skills**, casting, cooldowns, the global cooldown, effects as events, items, an **inventory**, equipping: milestone
  18 (a drop here is D5's, not an item instance).
- **Classes, attributes, levels, experience**, the ROSE formulas that need them (hit, dodge, critical hits, defense):
  milestone 31 and DESIGN; this milestone's damage rule is D2's provisional one.
- **Party**, sharing drops or experience, **PvP** (players attacking players), **chat**: milestone 31.
- **Persistence** of health, money or anything: milestone 30 (a server restart forgets everything, as today).
- **Animation**, attack swings, facing, skinned characters, the real monster art: milestone 16 (monsters are provisional
  shapes; a strike is shown by its damage number).
- **Effects**, particles, AoE decals beyond the selection circle, HDR: milestone 17.
- **Audio** (hits, deaths): milestone 27.
- **Ranged attacks**, projectiles and **line of sight** as a combat rule (milestone 5's note: the raycast is ready).
- **Props as obstacles** (milestone 9's note): revisit with the editor in milestone 28. **Pathfinding for ordinary
  player ground clicks** is also out of scope (D7).
- **Text input** in the game interface (chat, typed game master commands): milestone 31 (chat) or a later polish; `T`
  and the console stay.
- **Draggable windows** (inventory, skill book, character): milestone 18 and later, with D9's technology.
- **An unreliable channel**: D6 of milestone 14 stays TCP unless this milestone's measure asks (a note).
- **Load tests** with hundreds of monsters and players: milestone 33.
- **Monster families, bosses, spawns as region data** placed by the editor: milestone 28 and DESIGN 8; the spawn here
  is D3's, in the data tables. DESIGN 8's other temperaments (pack, fearful, aggressive at high health): with the ROSE
  systems (milestone 31) or when DESIGN 8 asks.
- **Names over remote characters' heads**: milestone 13's note puts them with the game interface, in milestone 16's
  entry (with the character); this milestone shows the target's name in the HUD only.
- **Data tables reloadable during development** (PLAN 3): later (the editor, milestone 28, or operations, milestone 33);
  the tables are read at startup.

## Decisions

Each decision lists the options with the facts behind them, this draft's recommendation, then the expert view and the
owner's choice. Facts checked on 2026-12-29 in milestone 14's code as built (pull request #30, head `65f1bf3`), its
`docs/PLAN.md` and the reference project's `docs/reference/combat-units.md`; crate versions and requirements in the
crates.io index the same day. Counts of new crates are the latest versions' non-optional dependencies, resolved
transitively and compared with milestone 14's `Cargo.lock` (approximate: features and platforms change them). The expert
review (`game-architect`, 2026-12-29) read the same code, the reference's Java sources (`Monster`, its temperaments,
`MonsterThreatTable`, `DroppedItem`, `server.properties`), `ron` 0.12.3's source and Fluent's grammar; it corrected the
facts marked so (D2's unarmed attack speed, D3's temperaments, D7's straight legs, D8's `winnow`, D9's fonts, a
criterion's reference to D10) and raised D15 to D24. The recommendations of D1 to D14 are this draft's own, written
before the review and not rewritten after it; those of D15 to D25 and of the sub-choices raised later were written
after it. The planner review (2026-12-29, on pull request #30's head `1fd5e47`) measured the test region's slopes (no
cliff near the spawn: D1's fact, D7's "where it is seen"), found the scope written as if D17 (b) and D23 (b) were chosen
and D15 to D24 unconnected to the scope and the criteria (reworded and connected), the click scheme invented in the
goal (raised as D25), the expert's stop after step 1 missing from D1 (added as D1 (d)), the money's audit and the
combat's late events unmeasured, the bandwidth scenario under-specified, a respawned monster's id unsettled (a D3
sub-choice), and gaps in "changed together", the tests changed by design and the new concepts; applied in this text.
D25 and the two new sub-choices were given to the expert afterwards, and its views are under them.

- **D1. The size of the milestone** (answered 2026-12-29) (as milestone 13's D14 and milestone 14's D11). The roadmap's entry holds
  monsters and their AI, targeting, auto-attack, health, death, a drop, A\* pathfinding, a HUD with localization, damage
  numbers and a selection circle: the most gameplay any milestone has carried, and the first player-facing interface.
  - **(a) One milestone with a stopping point** after build step 2 (combat working, chases in straight lines), where the
    agent asks whether pathfinding (step 3) stays or becomes a milestone of its own, inserted before milestone 16.
  - **(b) Split now**: milestone 15 is combat with straight chases (steps 1, 2 and 4); a new milestone 16 is
    pathfinding (monsters, and players if D7 says so), the roadmap renumbered.
  - **(c) One milestone, no stop.**
  - **(d) Split after step 1** (added by the planner review, from the expert view's fallback): milestone 15 is
    "monsters visible and selectable" (the data tables, localization, version 4, the area of interest over actors,
    picking, the circle, the first HUD), combat a milestone of its own after it, pathfinding as (b) or with combat.
  - A fact (measured by the planner review on the cooked generator): the test region's hills are scaled by
    `SLOPE_FACTOR` = 0.7, so in the central 1 km x 1 km only 62 squares are steeper than `WALKABLE_SLOPE` (slopes of
    1.000 to 1.013, a thin diagonal line, the nearest 118 m from the spawn): no cliff near D3's spawn area, so a
    leashed monster never needs a path there (see D7's test terrain).
  - **Under (b) or (d)**: the Notes for the plan are renumbered; PLAN 3's "Navigation ... from milestone 15" and DESIGN
    3's "Monsters (milestone 15)" change; the pathfinding's criteria and tests move with it.
  - **Recommendation: (a)**: combat is visible and testable without A\* (a monster blocked by a cliff stops at its foot,
    as a player does); the stop keeps the choice open with the size of steps 1 and 2 in hand.
  - **Expert view**: **change to (b), split now** (`game-architect`, 2026-12-29). This is the largest milestone so far:
    step 1 alone holds the data tables, localization, version 4 with the actors' rename, the area of interest over
    monsters, picking, the selection circle and the HUD's first view model. A\* depends on nothing of step 2 (a pure
    function with its own tests), and step 2 produces no information that changes step 3's decision, only the time
    spent. D7's sub-choices are heavy (players' paths change DESIGN 3 and prediction's reach; props as obstacles need
    stable identities) and deserve a spec of their own, written with combat seen working. In milestones 11, 13 and 14
    the owner kept the part after the stop every time: the stop has become routine, not a real decision. Renumbering is
    cheap (milestone 10 did it); with (b), D7 is deferred and leaves this spec. Under (a) or (b) alike, a chase blocked by
    a cliff without A\* needs a rule (raised as D19), or the server retells the same walk at every re-path. If the owner
    wants a stop inside milestone 15, the best place is after step 1 (monsters visible and selectable are already
    something to see).
  - **Synthesis**: Keep (a) after reviewing the roadmap. Finish and review combat with straight chases first, then
    exercise the planned monster detours under the server simulation. The editor milestone can add authored
    obstacles when there is terrain content to use them.
  - **Owner's choice**: (a), with monster pathfinding in the planned scope. See the fight working before adding
    detours, so the two steps can be verified independently.

- **D2. The combat rules and their numbers** (answered 2026-12-29) (DESIGN 5: "damage and hit formulas; critical hits; dodge" open;
  DESIGN 4: attributes open; the reference: unarmed range 70 + 120 cm = 1.9 m, a sword's 3 m, a monster's own range such
  as 2.2 m; an unarmed attack speed of 300 on a base duration of 1 s, so three punches a second (0.333 s, "intentional";
  corrected by the expert review: the draft said every 1 s at speed 100), a monster's interval from its animation; damage
  `ATK x (SR x 0.03 + 26) x ((ATK - DEF + 250) / (145 x (DEF + DODGE x 0.4 + 5)))` with a minimum of 5, plus a hit roll
  from levels, HIT and DODGE). Without attributes, levels or equipment (milestones 18 and 31), ROSE's formulas have no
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
  - **Expert view**: **keep (b), (i) and (x), with four additions** (`game-architect`, 2026-12-29). (b) exercises the
    determinism ROSE's formulas will need. Additions: (1) health, damage and money as **integers** (`u32`, `u64`), never
    `f32`: exact, comparable, ready to persist at milestone 30, the roll in [min, max] unbiased (raised as D16); (2)
    range measured **edge to edge** (the distance between centers minus both radii, a radius per kind in the tables, a
    player's 0.35 m): with 2 m center to center a boss of 3 m radius (DESIGN 8 foresees bosses) can never be hit, and it
    costs a subtraction; (3) the strike timer **never restarts**: the next strike at the first tick in range but never
    before the last strike plus the interval, also when the target is chosen again or the attacker steps out and back
    in, or re-clicking becomes an attack-speed exploit (the reference documents that problem; raised as D17); (4)
    intervals in the tables in milliseconds, validated as multiples of 50 ms (whole ticks). Corrected the reference's
    unarmed attack speed (applied above). (x) is acceptable now (`heal` and death cover the owner's walk); regeneration,
    when it comes, should be a function of the tick like the walks ("from tick T, X a second up to the maximum"), never
    a stream of health messages.
  - **Synthesis**: Use the proposed health, damage and timing values, a uniform integer damage roll,
    guaranteed hits and no regeneration. Measure melee range between the actors' edges and put radii and
    intervals in the tables. The rules then work for differently sized actors, and whole-tick intervals
    make timing reproducible.
  - **Owner's choice**: (b), (i) and (x). Use an unbiased integer roll and a hit on every strike. Use
    the proposed health, damage and interval values, with 2 m measured between the actors' edges. Store
    radii and intervals in the tables and validate intervals in whole ticks. Keep recovery to respawn or
    `heal` so this first fight has a small, reproducible rule set.

- **D3. The monster: kind, temperament, spawn, wandering, leash and respawn** (answered 2026-12-29) (DESIGN 8: "temperaments (passive,
  aggressive, pack, fearful...)", "respawn" open; PLAN 3: monsters walk with A\*). Provisional values, as data:
  - **Temperament** (sub-choice): **(a)** retaliating: it fights back only when attacked (the reference's
    `AGGRESSIVE_ON_HIT`; corrected by the expert review: the draft called this "passive", but the reference's `PASSIVE`
    never attacks at all, and its `AGGRESSIVE` was declared but never implemented); **(b)** aggressive: it attacks a
    player who comes within its notice distance (for example 8 m); **(c)** both, a field of the kind, one kind of each in
    the test spawn.
  - **Who it fights** when several players hit it (sub-choice): **(i)** the last attacker; **(ii)** the first attacker
    until it dies or leaves the leash (a simple threat rule); **(iii)** the one who dealt the most damage (a threat table).
  - **The spawn**: one spawn area in the tables, a circle of 20 m about 40 m from the player's spawn (9, 13), outside the
    flat area (`FLAT_RADIUS`, 18 m) and beyond the props' exclusion (`EXCLUDED_RADIUS`, 32 m: the scatter places no
    props nearer the origin), so the area lies among trees, rocks and bushes, which monsters walk through as players do
    unless D7 makes props obstacles (corrected by the planner review); 5 monsters placed at random walkable points (the
    seeded generator); wandering: every 4 to 8 s a new goal within the area at the walking speed.
  - **A respawned monster's id** (sub-choice, raised by the planner review from the expert view): **(x)** a new id (ids
    never reused; the corpse stays a few seconds and vanishes; a respawn is a new appearance, no message of its own);
    **(y)** the same id, told by a respawn message (a discontinuity like a teleport).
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
    For the respawned monster's id (raised after the review): **(x)**, ids never reused.
  - **Expert view** (on the respawned monster's id, asked after the planner raised it): **(x), a new id**
    (`game-architect`, 2026-12-29): a late `Attack` or pickup tagged for the dead monster fails as an unknown target,
    where with (y) it would hit the respawned monster across its area, exactly what "ids never reused" exists to prevent;
    the lifecycle stays uniform (disappears when the corpse vanishes, appears with a new id: no new message, no
    discontinuity rule in the mirror, nothing to clear in damage counts, drop owners or attackers' targets, all keyed by
    the old id); a lasting identity (a named boss, a quest's "kill that monster") belongs to the spawner or the kind, not
    the actor's session id (milestone 13's note for milestone 30: "the entity's id apart from the character's id"); a
    `u64` counter never runs out.
  - **Expert view**: **keep (c) with (ii), with a correction of terms and three additions** (`game-architect`,
    2026-12-29). Calling the monster that fights back "passive" changes the meaning of DESIGN 8's list: name them
    `Retaliating` (or `Defensive`) and `Aggressive`, and keep `Passive` for "never fights" (fact applied above). The
    reference measures the leash from the monster to its target, at the spawn area's radius times 1.5
    (`server.monster.leash-multiplier=1.5`), with no healing on return seen; the spec's leash from home is better (it
    bounds A\*'s box and is the genre's standard): keep it, knowing it departs from the reference. Additions: (1)
    **evade**: while returning home the monster takes no damage and notices nobody until it arrives, or the leash becomes
    an exploit (pull and hit for free while it walks back); (2) a **damage count per monster** (`BTreeMap<PlayerId,
    u32>`, a few bytes): the fallback of (ii) when the first attacker dies or leaves the leash, the drop's owner (D5) and
    experience at milestone 31; the reference has exactly that (`MonsterThreatTable`); (3) a respawned monster gets a
    **new id** (ids never reused): the corpse stays a few seconds and vanishes, so a monster's respawn is just a new
    appearance, no message of its own. Two speeds cost nothing on the wire (`WalkState` carries `speed`).
  - **Synthesis**: Use retaliating and aggressive kinds, with the first attacker as the initial target,
    the proposed spawn and two speeds, and a fresh id at each respawn. Count damage by attacker for
    fallback targeting and drop ownership. A monster returning to its spawn area ignores attacks and new
    targets until it arrives, so players cannot keep it in a fight outside its leash.
  - **Owner's choice**: (c), (ii) and (x). Use `Retaliating` and `Aggressive` kinds, the proposed spawn,
    five monsters, 2 m/s roaming and 4.5 m/s chasing. Keep the first valid target; count damage per
    attacker for fallback targeting and pickup ownership. Make the return to the spawn area immune to
    damage and new targets. Respawn after 15 s with a new id, so late commands cannot target the new
    monster.

- **D4. A player's death** (answered 2026-12-29) (DESIGN 11: "is experience lost? durability? items? where does the player respawn?"
  open; the reference left it pending). An aggressive monster (D3) or one fighting back can bring a player to 0.
  - **(a) Death and a timed respawn**: the player falls (stops, cannot act, is no longer a monster's target), and after a
    few seconds (for example 5 s) stands again at the spawn point with full health; no penalty (nothing to lose yet).
  - **(b) Death and a respawn button**: the same, the respawn asked by the player through the HUD (a clickable button,
    the interface's first control, D9).
  - **(c) No death for players yet**: a player's health stops at 1 (combat without risk), death designed later.
  - **Recommendation: (a)** with 5 s at the spawn point: the full loop with the smallest interface; the button (b) waits
    for D9's windows; DESIGN 11 records "for now: respawn at the spawn point, no penalty".
  - **Expert view**: **keep (a)**, 5 s at the spawn point (`game-architect`, 2026-12-29): the full loop with the smallest
    interface. To specify: a dead player's commands are denied with a named reason (`Dead`); the client stops
    predicting while dead; monsters forget the dead (its damage counts cleared); the respawn is a discontinuity on the
    same `PlayerId`, like today's `PlayerTeleported`, and resets the `Prediction`.
  - **Synthesis**: Bring the player back at the spawn point after five seconds, at full health and
    without a penalty. While dead the character cannot act, monsters clear its targeting and damage
    records, and respawn resets client prediction on the same player id.
  - **Owner's choice**: (a). Respawn after 5 s at the player spawn with full health on the same id and
    no penalty. Deny actions while dead, clear the monster's records of that player and reset client
    prediction on respawn. This gives the complete combat loop without a respawn control.

- **D5. The drop** (answered 2026-12-29) (DESIGN 7: rarities, "money sources and sinks" open; CONVENTIONS 8: "no code creates items or
  money outside a source foreseen in the design (drop, shop, reward)"; the inventory and item instances are milestone
  18's, persistence milestone 30's).
  - **What drops** (sub-choice): **(a)** money: a pile of coins on the ground, its amount rolled from the kind's drop
    table; picking it up adds to the player's money, shown in the HUD, kept in memory only (lost on leaving: no
    persistence) and never spent yet (no shop before milestone 31); **(b)** an item key from a drop table, shown on
    pickup and counted in the HUD per key, without an inventory or item instances (milestone 18 makes them real); **(c)**
    a visual drop only: it vanishes on pickup, nothing is counted.
  - **Who may pick it up** (sub-choice): **(i)** the one who dealt the killing strike only; **(ii)** the killer for a
    while (for example 10 s), then anyone (ROSE's owner priority); **(iii)** anyone; **(iv)** whoever dealt the most
    damage, exclusive until the drop vanishes (added by the expert review, from D3's damage count).
  - **How**: a click on a drop walks to it and picks it up within a pickup range (for example 2 m), the same way an
    attack closes to range (D6); a drop vanishes after 60 s.
  - **Recommendation: (a) with (i)**: money is the simplest real source, makes DESIGN 7's "money enters through drops"
    concrete and asks nothing of milestone 18; the killer alone avoids priority timers before parties exist.
  - **Expert view**: **keep (a) money; change the pickup sub-choice from (i) the killer to (iv) whoever dealt the most
    damage** (`game-architect`, 2026-12-29). Money is the simplest source and asks nothing of milestone 18. The
    reference gives ownership by damage contribution in time bands (`DroppedItem`: the top damage dealer first, then the
    contributors; despawn after 75 s; a pickup range of 5 m). "The killer" rewards kill stealing (a last strike of 1
    damage takes the drop); with D3's damage count, "the top damage dealer, exclusive until it vanishes" costs the same
    and needs no timer; the bands wait for parties (milestone 31). CONVENTIONS 8 asks an audit trail for money: until
    milestone 30, one log line per money created (who, how much, from which monster), as game master commands are
    logged. An option missing (for the record): **auto-loot**, the money credited at the kill, which removes the drop
    entity, its area of interest, the pickup command and the expiry; the expert still recommends the drop on the ground
    (it prepares milestone 18's items), but it is the valve if the scope tightens.
  - **Synthesis**: Drop money on the ground, reserved for the player who dealt the most damage until the
    drop expires. Use the proposed 2 m pickup range and 60 s lifetime, with a log entry when the pickup
    credits the money. Damage contribution gives ownership to the player who fought for the kill.
  - **Owner's choice**: (a) and (iv). Place money on the ground, owned by the highest damage contributor
    until expiry. Use a 2 m pickup range and a 60 s lifetime. Log the credit on pickup. Ownership
    follows contribution to the fight.

- **D6. Attacking a moving target: who closes to range, whether it is predicted, and when range is judged** (answered 2026-12-29) (PLAN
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
  - **Expert view**: **keep (a) with (ii), (x) and (1), with three required additions** (`game-architect`, 2026-12-29).
    (a) is right, and its strongest long-term argument is missing from the draft: with (a) the chases' pathfinding
    lives only on the server (a player attacking a monster behind a cliff is guided by the server's A\*), where (b) would
    need pathfinding on the client; and one "approach X to within R, then strike or pick up" state serves the attack, the
    pickup (D5) and casting at range (milestone 18). (ii): the jump of about 1.5 m at 150 ms happens only if the
    character is walking at the switch; in the usual case (standing, clicking the monster, the monster dying with the
    character standing in range) there is none; the real cost is the approach starting about the lead plus the delay late
    (about 315 ms at 150 ms of round trip), acceptable for a first version. (1): right for melee with a server-side chase;
    targets are chosen by id, so a target drawn in the past does not matter to the server; reopen at milestone 18
    (ranged attacks and skills). Additions: (1) **every event carries its tick and the client shows it at the time its
    subject is drawn** (the most important, missing from the draft): a strike, a damage number, a health bar, a death and
    a drop's appearance shown when the mirror's drawn time reaches the event's tick (today the estimate minus the delay);
    without it a monster's strike shows damage while its mirror is still about 1.4 m away, a monster dies mid-stride
    before reaching where it died, and the drop appears before the corpse; the cost is a queue by tick in the client
    (raised as D18); (2) the chase's arithmetic (the point within range, the re-path rule) in `rol-sim` from now on,
    though only the server runs it (a small pure function; if the owner's walk asks for (i), the client then runs it too
    and it joins `RULES_VERSION`); (3) range hysteresis and a re-path limit (raised as D19), or the chase oscillates
    between walking and stopping and spends bandwidth.
  - **Synthesis**: Let the server close to range and judge hits at its current tick. Draw the player's
    chase from the server's walks on the same delayed timeline as the target, and keep ordinary movement
    prediction when the player walks freely. Use the D18 event timing and measure the delay from an
    attack click to the start of the approach before revisiting chase prediction.
  - **Owner's choice**: (a), (ii), (x) and (1). The server closes to range and judges hits at its
    current tick. During the chase the client follows server walks on the target's delayed timeline.
    Ordinary movement resumes prediction when it cancels a chase. Use D18 timing and measure the delay
    from clicking to seeing the approach before revisiting chase prediction.

- **D7. Pathfinding: the grid, the search, the legs, obstacles and players** (answered 2026-12-29) (PLAN 3: "A\* pathfinding on a grid
  over the heightmap (slope and obstacles mark blocked cells); a navmesh only if the grid is not enough"; milestone 6's
  note: a square blocked if either triangle is steep; milestone 9's note: props are not obstacles yet; PLAN 5: pathfinding
  for players). Facts: the region is 8192 x 8192 squares of 1 m (about 67 million); `check_goal` bounds a goal to 1 km;
  the walking rule checks only where each tick's stride ends (milestone 6's note for milestone 18: a stride can cut a
  steep triangle's corner), so a straight leg crossing only open squares never stops, **provided the squares checked are
  a supercover** of the segment: both sides where it runs along a grid line or through a vertex, since
  `Heightmap::locate` assigns boundary points by the half-open rule (`floor`); a plain Bresenham walk misses cases
  (corrected by the expert review).
  - **The search** (sub-choice): **(a)** A\* on the 1 m squares, 8 neighbors without cutting a blocked corner, the octile
    distance as its heuristic, ties broken by a fixed order, bounded by a box around start and goal (for example the
    leash's 30 m plus a margin: about 10 000 squares) or a budget of expanded squares; the path straightened into legs by
    walking the grid along each candidate leg (the segment's supercover, a leg kept while every square it touches is
    open);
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
  - **Where it is seen** (sub-choice, raised by the planner review; D1's fact: no cliff near the spawn): **(p)** defer
    A\* with D1 (b) until a real terrain asks (milestone 28's content); **(q)** carve a test cliff near the monsters'
    spawn area in the generator (a `GENERATOR_VERSION` bump and a re-cook, a check that the acceptance captures near the
    spawn are unchanged); **(r)** the owner check a capture over a synthetic ground fed through the scripted link, the
    server's chase shown by scripted walks; **(s)** a spawn area placed by the tables near the region's steepest
    squares.
  - **Players' pathfinding** (sub-choice, PLAN 5): **(1)** players keep walking straight (a click behind a cliff stops at
    its foot, DESIGN 3 unchanged); **(2)** a click is a path: the client and the server run the same search on the same
    ground, the client predicting it (its ground is loaded within about 500 m, goals reach 1 km), DESIGN 3 changed.
  - **Recommendation: (a) with (i), legs as walks, (x), (α) and (1)**: the plan's grid at the walking rule's own
    resolution, small bounded searches for leashed monsters, the protocol unchanged, the core where players can reuse it,
    props and players' paths deferred with their own reasons (props need identities; players' paths change DESIGN 3 and
    prediction's reach). For where it is seen (raised after the reviews): **(q)** if pathfinding stays in this milestone
    (the owner's check needs a real cliff in the window), **(p)** if D1 moves it out.
  - **Expert view** (on where it is seen, asked after the planner raised it): **(p)**, deferring A\* until a real
    terrain asks, with D1 (b), the pathfinding's milestone placed with milestone 28 or right after it rather than right
    after 15 (`game-architect`, 2026-12-29). Verified in `crates/assets/src/terrain.rs`: the whole 32 x 32 region's
    slope is at most 1.099 (`SLOPE_FACTOR` = 0.7, its comment with the measure; the test's ceiling `MAX_SLOPE` = 1.1106,
    48 degrees), so there is no cliff anywhere in the test region (the planner's count of 62 squares consistent, not
    reproduced). Without cliffs and without props as obstacles (α), A\* has nothing to walk around anywhere in today's
    world: premature machinery; the straight chase with D19's "a chase stopped by the ground ends" covers what exists;
    A\*'s real trigger is milestone 28's terrain with cliffs and props as obstacles with stable identities. Against (q):
    a `GENERATOR_VERSION` bump and re-cook, a threat to the captures near the spawn, content invented for a test, and a
    real cliff would show stretched textures (the terrain's planar texturing, milestone 5's D8; `MAX_SLOPE` exists for
    that: "planar texturing stretches textures on slopes ... keeps them under about 50 degrees"). Against (r): scripted
    walks, not the server's A\*, so the owner would see nothing real (the automatic
    `a_monster_walks_around_a_cliff_to_its_target` on synthetic ground already proves it). Against (s): a thin line of
    slopes 1.000 to 1.013, a detour of one square, invisible, tying spawn data to a generator's accident. If the owner
    keeps A\* here anyway: only the automatic tests on synthetic ground, the `[owner]` "walks around a cliff" criterion
    removed, rather than (q).
  - **Expert view**: **defer to a milestone of its own (D1 (b))**, with a view for when it comes, or for now if the owner
    keeps D1 (a) or (c) (`game-architect`, 2026-12-29). (a), 1 m squares, 8 neighbors without cutting a corner, octile:
    yes, bounded by a **budget of expanded squares** besides the box, so a search's CPU cost is deterministic; ties broken
    by f, then h, then coordinates. Corrected the claim that a leg over open squares never stops: only with a supercover
    (applied above); `every_leg_walks_without_stopping` catches it if it generates grid-aligned segments. The start and
    the goal may lie in a "blocked" square (its other triangle steep, while the monster stands on the walkable one): treat
    the start square as open, and the goal as the nearest open square within range. **No path: prefer (ii)**, giving up
    and returning (with D3's evade), rather than (i), or the monster stands at the cliff's foot retrying; add a wait
    before it notices the same target again, so it does not cycle notice, give up, return. Legs as walks, (x) in
    `rol-sim`, (α) and (1): keep all. The grid can be precomputed per cell as a bitset (8 KiB a cell, 8 MiB for the
    region) at load, with `rol_world`'s existing `square_gradients`. A crate does not pay: `pathfinding` 4.18.0 brings 5
    dependencies and does not control the tie-breaking; writing our own A\* is right.
  - **Synthesis**: Keep a local monster search over the terrain in this milestone, with a fixed work budget and
    the existing walk messages. Use a synthetic cliff to exercise a real server chase. The current spawn can
    showcase combat, and milestone 28 can supply authored obstacles.
  - **Owner's choice**: (a), (ii), legs as walks, (x), (α) and (1). Use both a local search area and a limit on
    expanded squares. A monster abandons the chase and returns home when it cannot find a path within those
    bounds. An automated test on a synthetic cliff validates the server chase. Keep the current region generator
    and defer prop collision and pathfinding for ordinary player ground clicks. This keeps the monster's search
    local as the world grows.

- **D8. The data tables: format, reader and hash** (answered 2026-12-29) (PLAN 5: "versioned RON or CSV, validated by tests, with its
  hash in the handshake"; CONVENTIONS 8: content is data, never code, tables validated by tests and hashed in the
  handshake; PLAN 6: items as code generated by a script was a lesson to avoid; the server knows only opaque ids).
  - **The format** (sub-choice): **(a)** RON (`ron` 0.12.3, MIT/Apache-2.0, Rust 1.64; on `serde` 1, `serde_derive`,
    `bitflags` 2, `typeid` 1 and `unicode-ident`: 2 new crates, `ron` and `typeid`; enums and structs as Rust writes
    them, comments allowed); **(b)** TOML (`toml` 1.2.3, Rust 1.85; `toml_parser`, `toml_datetime`, `serde_spanned`
    and others: several new crates, `winnow` 1.0.5 already in the lock (corrected by the expert review); flat tables
    read well, nested lists less); **(c)** CSV (a spreadsheet's
    format: good for many rows of numbers, poor for nested data such as a drop table's entries); **(d)** our own small
    text format, no dependency (a parser to write and test, errors with lines to report).
  - **Who reads it** (sub-choice): **(x)** a small new crate (for example `rol-data`: the tables' types, parsing from
    bytes and validation, no file IO, as `rol-world` is) used by `rol-infrastructure`, `rol-client` and `rol-bot`, a row
    in CONVENTIONS 4; the domain receives plain values through its factories; **(y)** the cooker validates the sources
    and writes a cooked binary table (`rol-cooked`, no dependency there: an encoding of our own), read by the server and
    the client, the source format a cooker's detail; **(z)** each reader parses on its own (two parsers of one format).
  - **The hash** (sub-choice): **(1)** a second field in `Hello` (`tables_hash`, a stable hash of the tables' bytes,
    refused by name as `TablesMismatch`); **(2)** folded into the existing `data_hash` (one field: the region's stamp and
    the tables together, one refusal; what the glossary's `data hash` entry already foresees, "later the data tables'
    hash too", so (1) rewrites that entry).
  - A fact of the code (found by the expert review): `rol_sim::Movement::standing` asserts on its speed, its comment
    saying it becomes a `Result` "once speeds come from data tables"; with D3's speeds in the tables that is now: the
    speed validated at load and the assert made a `Result`.
  - **Recommendation: (a) with (x) and (1)**: the plan's leaning with the fewest new crates on `serde`, already in the
    lock; one reader for the three users; a refusal that names what to update.
  - **Expert view**: **keep (a) RON, (x) a `rol-data` crate and (1), with corrections** (`game-architect`, 2026-12-29).
    Verified: `ron` 0.12.3 (Rust 1.64) brings 2 new crates, `ron` and `typeid`; `bitflags` 2.13.2, `serde_core`,
    `serde_derive` and `unicode-ident` are in the lock. The criterion naming a bad table's line must be rewritten: RON
    gives a line and column only for syntax and type errors (`SpannedError { code, span }`, `Position { line, col }`,
    checked in its source); semantic errors (a broken reference, a number out of range) come after deserialization,
    once the spans are gone: syntax and type errors name file, line and column, validation errors the file and the
    entry's key ("monster kind `wolf`: drop table `wolf_drops` not found") (applied in the criteria). Rows carry an
    explicit, stable numeric id, never their position (PLAN 3's items: "stable numeric id"), which is what goes on the
    wire (`kind: u16`). The hash over the tables' bytes in a fixed order of files, **without the localization files**
    (fixing a translation must not refuse connections). (1) rewrites the glossary's line (fact above); still (1), for the
    precise refusal. `rol-server` does not depend on `rol-data`: the infrastructure converts rows into domain values
    through the factories, and the domain stays free of `serde` and `ron`. The `Movement::standing` assert (fact above).
    (y), cooked tables, only with milestone 33's packages; text read at startup also suits PLAN 3's "data tables
    reloadable during development".
  - **Synthesis**: Use versioned RON with one small `rol-data` crate and a separate `tables_hash` in the
    handshake. Use explicit stable ids, exclude translations from the hash and give the domain validated
    values through its factories. This shares the parser across the three readers and lets a
    compatibility failure name the tables.
  - **Owner's choice**: (a), (x) and (1). Use versioned RON through `rol-data`, with stable numeric ids
    and a separate `tables_hash`. Exclude translations from the hash. This shares validation across the
    readers and identifies a tables mismatch precisely.

- **D9. The game interface's technology and its text** (answered 2026-12-29) (PLAN 5: "before milestone 15: `egui` for the game too at
  first (draggable windows are its strength), once `egui-wgpu` supports our wgpu; reassess later"; PLAN 2: "wgpu upgrades
  follow the ecosystem ... `egui-wgpu` ... still target 30"). Facts: `egui` 0.38.1 (Rust 1.95) has no `wgpu`
  dependency; `egui-wgpu` 0.38.1 requires `wgpu` ^30.0, so it cannot draw for our `wgpu` 31; `egui-winit` 0.38.1
  requires `winit` ^0.30.13 (ours). `egui` alone brings about 28 new crates (this draft's transitive resolution of the
  latest versions' non-optional dependencies against the lock: an upper estimate, optional features and platforms aside) (among them `epaint`, `emath`, `ecolor`,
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
    fit; blocky at large sizes, no proportional spacing); **(ii)** a TrueType font rasterized into an atlas: `ab_glyph`
    **0.2.32 is already in the lock** (pulled by `winit` 0.30.13 through `sctk-adwaita` on Linux, with `owned_ttf_parser`
    0.25.1 and `ab_glyph_rasterizer` 0.1.10), so pinned at `=0.2.32` it costs no new crate (0.2.33 asks
    `owned_ttf_parser` ^0.25.3); or `fontdue` 0.9.5, 1 new crate only with `default-features = false` (its default brings
    `hashbrown` 0.15, not in the lock) (both corrected by the expert review); and a font file under an open license (the
    SIL Open Font License, for example) recorded in `assets/README.md`; **(iii)** `egui`'s own text (with (a)).
  - **Recommendation: (b) with (i)**: the HUD this milestone needs is a few bars and numbers, which our renderer already
    nearly draws; writing a painter for `egui` now would be work `egui-wgpu` replaces later, and its 28 crates buy
    windows that arrive at milestone 18; the bitmap font keeps damage numbers and names readable at a scale of 2 or 3.
  - **Expert view**: **keep (b) with (i)** (`game-architect`, 2026-12-29). Verified: `egui-wgpu` 0.36.0 to 0.38.1 require
    `wgpu` ^30.0; `egui` and `egui-winit` 0.38.1 require Rust 1.95; `egui-winit` requires `winit` ^0.30.13; `epaint`
    brings `harfrust`, `skrifa`, `font-types` and `vello_cpu` (the total of about 28 not verified transitively). An own
    HUD is not throwaway: names over heads, damage numbers and bars anchored in the world are custom even in games that
    use `egui` for windows. Facts the draft missed (applied above): `ab_glyph` 0.2.32 already in the lock, so a TrueType
    font (ii) can cost no new crate; `fontdue`'s one new crate needs `default-features = false`. **Layers**: `ui` and
    `scene` are peers in layer 3 and cannot use each other; damage numbers "over whoever was hit" need the mirror's drawn
    position, so `app` passes anchors and the `Viewpoint` (from `render`) to the view models; `ui` builds its glyphs on
    `render::text` (where `glyph_index` and `GlyphInstance` live), not through `debug`.
  - **Synthesis**: Build a small HUD in `ui` with the existing `font8x8` glyphs and have `render` draw
    the extracted rectangles and text. This covers bars, names and world-anchored damage numbers. Revisit
    a window toolkit when the game needs movable windows.
  - **Owner's choice**: (b) and (i). Build the HUD in `ui`, with bars, rectangles and `font8x8` glyphs
    drawn through `render`. Revisit the UI toolkit when movable windows enter scope.

- **D10. Localization: format and first languages** (answered 2026-12-29) (PLAN 5: "key → text files per language (for example
  Fluent); first languages to be decided (Portuguese and English are the natural candidates)"; CONVENTIONS 7: every
  player-visible text a localization key; the glossary's `TextKey`).
  - **The format** (sub-choice): **(a)** Fluent (`fluent-bundle` 0.16.0, Rust 1.67: about 11 new crates by this
    draft's transitive resolution against the lock, an upper estimate, among them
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
  - **Expert view**: **keep (b) with (i), as a strict subset of Fluent** (`game-architect`, 2026-12-29). Verified in
    Fluent's EBNF: `Identifier ::= [a-zA-Z][a-zA-Z0-9_-]*` (no dots), placeables `{ $name }`, `#` comments. If our own
    parser accepts exactly simple messages in that syntax, the files (`assets/text/en.ftl`, `pt-BR.ftl`, BCP 47 codes)
    are valid Fluent already, and moving to `fluent-bundle` later changes no file and no key; keys like
    `monster-wolf-name`, not `monster.wolf.name`. `fluent-bundle` 0.16.0 (Rust 1.67) and its direct dependencies checked
    (the 11 new crates not verified). Which language is the default is the owner's design choice; technically either.
  - **Synthesis**: Start with English and Brazilian Portuguese, with English as the default and a
    language option on startup. Parse only the simple Fluent grammar needed here, with valid `.ftl` files
    and `{ $name }` arguments. This keeps the files usable if more advanced translations later warrant a
    Fluent library.
  - **Owner's choice**: (b) and (i). Use simple valid Fluent messages in `en.ftl` and `pt-BR.ftl`, with
    English as the default and `--language` selecting a language. A subset parser covers the current
    text and preserves the files for a later Fluent library.

- **D11. The selection circle: how it lies on the ground** (answered 2026-12-29) (the roadmap: "a selection circle (decal)"; PLAN 3:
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
  - **Expert view**: **keep (a)** (`game-architect`, 2026-12-29). Verified: the MSAA depth is a `TRANSIENT_ATTACHMENT`
    (`render/renderer.rs`), unreadable, so (b) would need a prepass or a resolve. (a) is exact over CDLOD's morph, free
    with an empty list, and serves milestone 17's AoE. Details: the center is the mirror's **drawn** position (in the
    past), updated every frame; the radius from the kind's tables; antialiased with `fwidth`; in the main pass only, not
    in the shadow passes. (b) when decals must cover props.
  - **Synthesis**: Draw the selection circle in the terrain shader around the mirror's drawn position.
    This keeps it on the visible surface as the terrain changes detail and gives ground area effects a
    technique to reuse.
  - **Owner's choice**: (a). Draw the ring in the terrain shader at the target's drawn position, with
    its radius from the tables. It follows the visible terrain at every level of detail and can serve
    future ground area effects.

- **D12. Monsters and drops on the wire: ids and messages** (answered 2026-12-29) (glossary: an **actor** is what players and monsters
  have in common; PLAN 2: ids never reused; milestone 13's note for milestone 30: "the entity's id apart from the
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
  - **Expert view**: **keep (a), with three precisions** (`game-architect`, 2026-12-29): **one counter per space** for
    every id on the wire (players, monsters, drops), never reused, the domain keeping `PlayerId`, `MonsterId` and `DropId`
    as types allocated from it, the boundary mapping them one to one without a table; the `SpatialIndex` can become
    generic over the id's type, one instance per type (noticing players needs only the players' index, so the domain
    need not unify them); an event with two actors (a strike, a death) goes to every client that sees **either** of them.
  - **Synthesis**: Give players, monsters and drops a shared id counter per space. Keep typed ids in the
    domain and shared actor messages on the wire for players and monsters. Tell any client that sees
    either participant about a strike, so a blow can be shown when only its attacker or defender is
    visible.
  - **Owner's choice**: (a), with one shared id counter per space for players, monsters and drops.
    Retain typed ids in the domain and actor messages on the wire. Send strike events to clients that
    see either participant so they can show the fight from their view.

- **D13. Holding the button to walk** (answered 2026-12-29) (PLAN 5: "before milestone 15 (DESIGN): not designed; it would change how
  often a walk is told and the bandwidth"). Facts: the left button also turns the camera when dragged (milestone 6, D4:
  a click is told from a drag by 4 logical pixels), so holding it to walk competes with dragging; a held button would
  send a goal at most once a tick (milestone 14, D12 (a)), each a walk told to every observer.
  - **(a) Not now**: click to walk only; DESIGN 4 records it.
  - **(b) Holding walks**: a press held still for a moment (beyond the click's time) walks toward the cursor, a new goal
    at most every few ticks (for example 4: five a second); a drag still turns the camera.
  - **(c) Holding another button** (the right button, or a key) walks toward the cursor.
  - **Recommendation: (a)**: ROSE's click to walk, the camera's drag kept as it is, the bandwidth of milestone 14
    unchanged; revisit with the owner's walk if clicking feels tiring.
  - **Expert view**: **keep (a)** (`game-architect`, 2026-12-29): the camera's drag stays intact and milestone 14's
    bandwidth unchanged; reassess after the owner's walk.
  - **Synthesis**: Keep click-to-walk for this milestone. It leaves the camera drag gesture available and
    keeps this milestone focused on deciding what a click means when it lands on an actor.
  - **Owner's choice**: (a). Keep click-to-walk and drag to turn the camera. This keeps the input
    gestures clear as clicks gain new combat actions.

- **D14. The offline mode** (answered 2026-12-29) (milestone 13's note: "the offline mode cannot run the real `Space` ... from combat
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
  - **Expert view**: **keep (a)** (`game-architect`, 2026-12-29): moving 44 tests and the stress scene is a task of its
    own; combat's captures go through `ScriptedLink`.
  - **Synthesis**: Keep the offline walk and use `ScriptedLink` for combat captures. The scripted link
    supplies the same messages the online presentation consumes, so those captures exercise the client
    without giving it combat rules.
  - **Owner's choice**: (a). Keep offline walking. Use scripted server messages for combat captures so
    captures exercise online presentation and the client does not run combat rules.

The decisions below were **raised by the expert review** (`game-architect`, 2026-12-29): choices this milestone must
make that the draft left implicit. Each carries the expert's view and, where this draft has one, its recommendation
(written after the review).

- **D15. The domain's random generator** (answered 2026-12-29) (raised by the expert review; CONVENTIONS 6: randomness only through a
  seeded generator passed in from outside; no random number crate in the lock). Damage rolls (D2), spawn points
  and wandering goals (D3) and drop amounts (D5) need one.
  - **(a) A sequential generator of our own** (for example a 64-bit xorshift or PCG step, a few lines), one per space,
    seeded from a server option and logged; each roll takes the next number, so a roll depends on every roll before it.
  - **(b) A counter-based generator of our own**: a roll is a hash of (seed, tick, attacker, defender, the n-th strike)
    (or of the subject's id and purpose); it does not depend on the order of operations, so adding a monster does not
    shift the others' rolls, and tests and replays stay stable.
  - **(c) The `rand` family** (`rand`, `rand_core`, a chosen algorithm crate): a new dependency for a few lines.
  - **Recommendation: (b)**: stability under unrelated changes is worth more to tests than the few lines it costs; the
    seed an option of the server, written to its log.
  - **Expert view**: **(b)**: no `rand`; counter-based, the seed from a server option and logged.
  - **Synthesis**: Use a counter-based, seeded generator for gameplay rolls, with separate purposes for
    strikes, spawning, wandering and drops. Keep the seed in the server configuration and log it, so a
    replay can reproduce the rolls without an extra dependency.
  - **Owner's choice**: (b). Use a counter-based gameplay generator, seeded by a server option whose
    value is logged. Separate rolls by purpose so unrelated changes do not shift them, with no new
    dependency.

- **D16. Health, damage and money as integers** (answered 2026-12-29) (raised by the expert review in D2). **(a)** integers (`u32` for
  health and damage, `u64` for money), the roll in [min, max] unbiased; **(b)** `f32` like positions.
  - **Recommendation: (a)**: exact, comparable, and the form persistence (milestone 30) and the economy's audit want.
  - **Expert view**: **(a)**, never `f32`.
  - **Synthesis**: Use `u32` for health and damage and `u64` for money, with an unbiased integer damage
    roll. The counts stay exact in tests and fit the eventual persistence model.
  - **Owner's choice**: (a). Use `u32` health and damage and `u64` money, with unbiased integer damage
    rolls. These counts remain exact when tested, audited and persisted.

- **D17. The strike timer** (answered 2026-12-29) (raised by the expert review in D2; the reference documents the exploit of
  restarting its accumulator). **(a)** the next strike at the first tick in range but never before the last strike plus
  the interval, whatever happens between (a new target, leaving and re-entering range, a walk and a new attack);
  **(b)** the timer restarts with every new attack, the first strike at the next tick in range (the draft's wording in
  scope item 3, which allows re-clicking faster than the interval).
  - **Recommendation: (a)**.
  - **Expert view**: **(a)**: otherwise re-clicking, or stepping out and back in, is an attack-speed exploit.
  - **Synthesis**: Keep the strike cooldown across a change of target, a walk and leaving range. The
    first tick in range after the cooldown expires can strike, so repeated clicks never increase the
    attack rate.
  - **Owner's choice**: (a). Preserve the next strike time across targets, movement and range changes.
    The first eligible tick can strike, and repeated clicks cannot shorten the interval.

- **D18. When the client shows a fight's events** (answered 2026-12-29) (raised by the expert review in D6, its most important
  addition). Remote mirrors are drawn at the clock's estimate minus their delay; events arrive about the one-way latency
  after their tick.
  - **(a) At their tick, in the subject's drawn time**: every event carries its tick; the client queues it and shows it
    (a strike, a damage number, a health bar's change, a death, a drop appearing) when the drawn time of the mirror it
    concerns reaches that tick; the own player's health shown when the own drawn time reaches it.
  - **(b) On arrival**: shown when the message arrives, ahead of the mirrors by their delay: a monster's strike shows
    damage while its mirror is still about 1.4 m away, a monster dies mid-stride before reaching where it died, the drop
    appears before the corpse.
  - **Recommendation: (a)**: what is drawn stays consistent, for the cost of a queue by tick.
  - **Expert view**: **(a)**, required.
  - **Synthesis**: Tag events with the server tick and release them on the client when the affected actor
    is drawn at that tick. Health, damage, death and drops can then follow the positions the player
    actually sees.
  - **Owner's choice**: (a). Timestamp fight events with the server tick and apply them when the
    affected actor is drawn at that tick. Positions, health changes, damage numbers, deaths and drops
    stay in sync.

- **D19. The chase's rules** (answered 2026-12-29) (raised by the expert review in D1 and D6; needed even without A\*). **(a)** strike
  while within R; chase again only beyond R plus a tolerance (the reference uses 0.5 m); re-path only when the target
  moved more than a distance from the current aim, and at most every N ticks (bounding the walks told to observers); **a
  chase walk stopped by the ground ends the chase** with an event (or, with pathfinding, D7's no-path rule) instead of
  being retold; **(b)** re-path every tick the target moves, no tolerance (the oscillation and the flood of walks the
  expert warns of).
  - **Recommendation: (a)**, the tolerance 0.5 m and a re-path at most every 5 ticks as provisional data; the chase's
    arithmetic in `rol-sim` (D6's expert addition).
  - **Expert view**: **(a)**: without it a chase oscillates between walking and stopping and spends bandwidth, and a
    chase blocked by a cliff retells the same walk at every re-path.
  - **Synthesis**: Use 0.5 m of range hysteresis and recompute the aim at most once every five ticks,
    only after the target moves far enough. End a chase when a terrain stop prevents further progress.
    Put the aiming arithmetic in `rol-sim` so a later prediction step can share it.
  - **Owner's choice**: (a). Use 0.5 m of range hysteresis and at most one re-path every five ticks,
    only when the target moves sufficiently. End a blocked straight chase or apply D7's bounded search
    and no-path behavior. Place the aiming arithmetic in `rol-sim`.

- **D20. Commands per tick** (answered 2026-12-29) (raised by the expert review). `Acknowledged { tagged, .. }` is cumulative and keyed
  only by the tick (milestone 14, D12 (a): at most one `WalkTo` a tick, the tick its identifier); a `WalkTo` and an
  `Attack` (or a pickup) in one tick would be ambiguous. **(a)** at most one command a tick of any kind, the last of the
  tick winning; **(b)** a sequence number on every command, acknowledged by it.
  - **Recommendation: (a)**: milestone 14's rule extended, no new field; a click is one intent.
  - **Expert view**: one of the two is needed: one command a tick in all, or a sequence number.
  - **Synthesis**: Keep one action command per tick across walking, attacking and picking up, with the
    last intent winning. An acknowledgement can continue to identify the single command by its tick.
  - **Owner's choice**: (a). Across walks, attacks and pickups, keep at most one action command per tick
    and let the last input win. The tick remains the acknowledgement key.

- **D21. The order of resolution within a tick** (answered 2026-12-29) (raised by the expert review; for the determinism test and
  simultaneous deaths). **(a)** actions by actor id (players and monsters together, in one order), and a strike due by an
  actor who died earlier in the same tick does not happen; **(b)** players first, then monsters (or the reverse), the
  same rule for the dead.
  - **Recommendation: (a)**: one order for every actor, as the `Space` already steps players by id.
  - **Expert view**: it must be written down, actions by actor id, the dead's due strike not happening.
  - **Synthesis**: Resolve actions by actor id and skip an actor killed earlier in that tick. One
    documented order lets the simulation and its tests agree when two strikes become due together.
  - **Owner's choice**: (a). Resolve actions in actor id order and skip actors killed earlier in that
    tick. The same simultaneous inputs give the same result.

- **D22. Targeting another player** (answered 2026-12-29) (raised by the expert review; DESIGN 5: PvP open). **(a)** a player may be
  targeted (its name and health in the HUD), but attacking it is denied with a named reason (`NotHostile`); **(b)** a
  player cannot be targeted at all.
  - **Recommendation: (a)**: targeting is presentation, and the denial names what DESIGN has not decided.
  - **Expert view**: **(a)**, `NotHostile`.
  - **Synthesis**: Allow selecting another player for the HUD. An attempted attack on that player
    receives `NotHostile`, which keeps the distinction between inspecting another character and starting
    PvP.
  - **Owner's choice**: (a). A click can select another player for inspection; an attack on another
    player is denied as `NotHostile`. This supports selection while PvP is still open.

- **D23. The attack's maximum distance** (answered 2026-12-29) (raised by the expert review; the draft bounded it by `check_goal`'s
  1 km). **(a)** the area of interest's radius plus its hysteresis (170 m): nobody targets what it cannot see, and it
  bounds the server's chases and paths; **(b)** `check_goal`'s 1 km.
  - **Recommendation: (a)**.
  - **Expert view**: **(a)**.
  - **Synthesis**: Use 170 m as the maximum distance at which an attack can start. This matches the
    current outer area-of-interest limit and bounds the chase request.
  - **Owner's choice**: (a). Limit attack initiation to 170 m, matching the outer area-of-interest
    boundary and bounding the chase request.

- **D24. The game master's `spawn`** (answered 2026-12-29) (raised by the expert review). What a monster spawned by `spawn <kind> <x>
  <z>` belongs to: **(a)** a spawn area of its own, a circle around the point, its leash measured from it, no respawn
  after death; **(b)** the nearest spawn area of the tables, respawning there.
  - **Recommendation: (a)**: a tool's monster lives once where it was put.
  - **Expert view**: **(a)**.
  - **Synthesis**: Give a monster spawned from the console its own area centered on the requested point,
    with its own leash and a single life. This makes the command suitable for testing fights outside the
    regular spawn areas.
  - **Owner's choice**: (a). A console-spawned monster gets its own area centered at the chosen point,
    with its own leash and one life. A game master can test encounters away from normal spawn areas.

- **D25. What a click does to a monster, a player and a drop** (answered 2026-12-29) (raised by the planner review; DESIGN 5: "click
  on the target, auto-attack", which does not say how many clicks; the reference's plan has a click focusing a monster
  for the HUD, which does not settle it either). Milestone 6's click (on release, told from a drag) stays.
  - **On a monster** (sub-choice): **(a)** one click targets it and attacks it (auto-attack starts at once); **(b)** a
    click targets it, a second click on the targeted monster attacks it; **(c)** a click targets it, a key or the right
    button attacks the target.
  - **On another player**: it targets it (its name and health) and, with D22 (a), never attacks.
  - **On a drop**: walks to it and picks it up (D5's "How"), or targets it first, as (a) or (b).
  - **Recommendation: (a)**: DESIGN 5's plain reading and ROSE's; a click on the ground still walks and ends the
    attack, so a mistaken click costs one more click; DESIGN 5 records the answer.
  - **Expert view**: **change to (b)**: a click selects, a second click on the selected monster attacks
    (`game-architect`, 2026-12-29, asked after the planner raised D25). Milestone 18's skills need a selection without an
    action: with (a) a monster cannot be selected without attacking it, so a ranged player clicking a monster to cast
    runs into melee (D6 (a)'s server chase starts at the click), and nobody can just look at a monster's health or name
    first; with (b) "select" and "act on the selection" are born apart, the skill bar becomes another way to act on it,
    and (c)'s key fits there (the basic attack as a slot of the bar). Accidental pulls: picking prefers actors' capsules
    over the ground, so a click on the ground near or behind a monster picks the monster; with (a) that starts a fight
    (a retaliating monster fights back), with (b) it costs a selection. Consistency: with (b) a player, a monster and a
    drop follow one rule at the first click (select, show in the HUD), only the second depends on the kind (attack, pick
    up, nothing on a player without PvP). The cost: one more click a fight; switching targets stays one click, and a
    click on the ground still walks and ends the attack. Not verified: what the original ROSE does exactly; if the owner
    remembers ROSE attacking with one click, (a) is a legitimate choice of fidelity, its cost (item one) solved at
    milestone 18 (for example with a modifier key). For a drop one click (walk and pick up) is acceptable, since a drop
    does not react, but the same rule as actors is recommended for uniformity.
  - **Synthesis**: Select with the first click and act on the selected entity with the second. Attack a
    monster, pick up a drop and inspect a player. Skills can later use that same selection without
    starting a melee chase, and a stray click on a capsule only changes the selection.
  - **Owner's choice**: (b). The first click selects. A second click on that same monster attacks; a
    second click on a selected drop starts pickup. Selecting a player shows its name and health. This
    allows inspection and later skill targeting without starting a melee chase.

## Acceptance criteria

- Every client and server message of version 4 encodes and decodes to itself, each variant at its limits, and the
  preamble and fixed messages encode to the bytes recorded in the test, recorded again on purpose for version 4.
  `[check: rol-protocol every_message_round_trips and messages_encode_to_their_recorded_bytes]`
- The decoder still never panics on random or mutated input, the new messages included. `[check: rol-protocol
  decoding_arbitrary_bytes_never_panics]`
- The data tables load and validate; a syntax or type error fails naming its file, line and column, and a validation
  error (a broken reference or a number out of range) names its file and entry key. The tables' hash changes with
  their bytes (D8). `[check: rol-data the_data_tables_load_and_validate,
  a_bad_table_is_refused_naming_where and the_tables_hash_follows_their_bytes]`
- A client with other tables is refused as `TablesMismatch` (D8). `[check: rol-infrastructure
  a_client_with_other_tables_is_refused]`
- Every text key the code uses exists in every language, and every language's keys are used (D10). `[check: rol-client
  every_text_key_exists_in_every_language]`
- Monsters spawn at walkable points of their area, wander within it and respawn after 15 s at full health with
  a fresh id (D3). `[check: rol-server monsters_spawn_in_their_area,
  monsters_wander_within_their_area and a_dead_monster_respawns_after_its_time]`
- An attack is refused with a named denial for an unknown, dead, non-hostile (D22) or too distant (D23) target, and by a
  dead attacker (`Dead`, D4), and accepted otherwise with its exact events. `[check: rol-server
  an_attacker_closes_to_range_then_strikes, attacking_a_target_too_far_is_denied,
  a_drop_is_picked_up_by_whom_it_belongs_to and a_dead_player_respawns]`
- Auto-attack: out of range the attacker closes to range as D6 and D19 say; in range (D2's measure) it strikes at the
  attack interval. Re-clicking, a new target or stepping out and back in never advances the next strike;
  a walk or a new target ends the current attack. Each strike's damage follows D2's
  rule through D15's generator, in D16's numbers, health never below 0. `[check: rol-server
  an_attacker_closes_to_range_then_strikes, switching_targets_and_walking_preserve_the_next_strike_tick and
  damage_follows_the_rule_and_health_stays_at_or_above_zero]`
- The chase follows D19: it strikes within R, chases again only beyond R plus the tolerance, re-paths at most at its
  rate, and a chase stopped by the ground ends with its event instead of being retold. `[check: rol-sim or rol-server
  a_chase_has_range_hysteresis, a_chase_repaths_at_most_at_its_rate,
  a_finished_route_can_reaim_before_the_target_moves_half_a_meter and a_chase_stopped_by_the_ground_ends]`
- At most one command a tick leaves the client and is acknowledged unambiguously (D20). `[check: rol-client
  at_most_one_command_a_tick and rol-infrastructure every_command_is_acknowledged_unambiguously]`
- Within a tick, actions resolve in D21's order, and a strike due by an actor who died earlier in that tick does not
  happen; two actors striking each other's last health resolve the same every run. `[check: rol-server
  actions_resolve_in_their_order and a_dead_actor_does_not_strike]`
- The domain's rolls come from D15's generator, seeded by the server's option and logged. The same seed and roll
  inputs give the same result; adding a monster does not change the inputs for an existing actor's rolls. `[check: rol-server
  rolls_follow_the_seed and rol-infrastructure the_seed_is_logged]`
- At 0 health a monster dies: it stops, its attackers stop, its drop appears as D5 says; a player at 0 dies (monsters
  forget it) and respawns as D4 says, the client's prediction reset. `[check: rol-server
  a_drop_is_picked_up_by_whom_it_belongs_to and a_dead_player_respawns, and rol-client
  a_respawn_resets_the_prediction]`
- A monster notices, fights and leashes as its temperament says: an aggressive one attacks a player within its notice
  distance, a retaliating one only when attacked, one beyond its leash returns home (evading as D3 says) and heals
  (D3). `[check: rol-server an_aggressive_monster_notices_a_player, a_retaliating_monster_fights_only_when_hit and
  a_leashed_monster_returns_home]`
- Only the top damage contributor can pick up a drop before it expires at 60 s. The server credits the money within
  2 m of the drop. A seeded sequence of operations never creates money through any other operation. Each credit logs
  the player, amount and source monster (D5). `[check: rol-server
  a_drop_is_picked_up_by_whom_it_belongs_to, a_drop_vanishes_after_its_time and combat_is_deterministic, and
  rol-infrastructure a_bot_kills_a_monster_and_picks_up_its_drop]`
- The same seed and the same commands give the same fight, bit for bit (CONVENTIONS 6). `[check: rol-server
  combat_is_deterministic]`
- Monster pathfinding: the path found avoids blocked
  squares, is as short as the grid allows, its legs walk without the walking rule stopping them (grid-aligned and
  diagonal legs through vertices included), the search stays within its bound, a goal without a path ends as D7 says,
  the same inputs give the same path (D7). `[check: rol-sim a_path_avoids_steep_ground,
  a_path_is_shortest_on_the_grid, every_leg_walks_without_stopping, the_search_stays_within_its_bound,
  a_goal_without_a_path_is_handled and paths_are_deterministic, and rol-server
  a_monster_gives_up_when_its_target_cannot_be_reached]`
- On a synthetic heightmap, a monster chasing a player around a cliff reaches attack range by walking the path the
  server found (D7). `[check: rol-server
  a_monster_walks_around_a_cliff_to_its_target]`
- The area of interest holds monsters and drops: one beyond it is never sent, one coming into view is described in
  full, with milestone 14's hysteresis; an event naming two actors reaches whoever sees either (D12). `[check:
  rol-infrastructure monsters_enter_and_leave_the_area_of_interest, drops_are_told_only_to_those_who_see_them and
  a_strike_reaches_whoever_sees_either_actor]`
- The console's `spawn` and `heal` work, are refused off walkable ground or for an unknown name, and are logged; a
  spawned monster's area, leash and respawn follow D24. `[check: rol-infrastructure the_console_spawns_and_heals and
  rol-server a_game_masters_monster_follows_its_rule]`
- End-to-end: a bot targets a monster, attacks it until it dies and picks up its drop; a second bot sees the fight's
  events; the same seed gives the same fight; behind the conditioner (150 ms, jitter, 2% of loss) the fight ends the same
  on the server. `[check: rol-infrastructure a_bot_kills_a_monster_and_picks_up_its_drop and a_fight_behind_the_conditioner_ends_the_same]`
- Bandwidth during a fight, on the test clock: 100 bots in view (milestone 14's D10 crowd), each fighting one monster of
  D3's kind in view at D2's intervals while choosing a new goal at milestone 14's pace when not fighting, every event
  with its tick (D18); each client receives at most 10 KB/s of payload. `[check: rol-infrastructure
  a_crowd_fighting_stays_under_the_bandwidth_target]`
- Under the conditioner (150 ms, 20 ms of jitter, 2% of loss), the end-to-end test reports the share of a fight's events
  arriving after their subject's drawn time and the tick's cost with the monsters, and the pull request records both
  (milestone 14's D6 measure for combat). `[check: rol-infrastructure the_fight_under_loss_reports_late_events]`
- The client picks the nearest actor or drop under the cursor before the ground, and the HUD before either; a click on a
  monster, another player or a drop does what D25 says. `[check: rol-client
  picking_prefers_the_interface_then_actors_then_the_ground,
  selecting_an_actor_uses_the_nearest_hit_and_its_drawn_position,
  clicking_a_drop_selects_it_then_requests_pickup and changing_targets_cancels_an_attack_still_in_flight]`
- The own character during a chase is drawn as D6 says, and the remote mirrors at D6's time. `[check: rol-client
  the_own_character_during_a_chase_follows_the_rule]`
- A fight's events follow D18: a strike, a damage number, a health change, a death and a drop
  appear when the drawn time of the mirror they concern reaches their tick. `[check: rol-client
  events_show_at_their_subjects_drawn_time]`
- The HUD's view models show the own health, the target's name and health, damage numbers that rise and fade, the
  death state and the money (D5), every text through a key in the chosen language. `[check: rol-client
  the_hud_texts_come_from_the_language, the_target_panel_draws_a_name_and_health_fraction,
  clicking_a_drop_selects_it_then_requests_pickup and a_respawn_resets_the_prediction]`
- A capture fed scripted messages by the scripted link shows a targeted monster with its selection circle on the ground
  under it. `[accept: acceptance_selection_circle_lies_under_the_target]`
- A capture fed scripted messages shows the HUD's health bars and a damage number over the monster hit. `[accept:
  acceptance_hud_shows_health_and_damage]`
- Without `--connect` the client behaves as before (D14): milestones 3 to 12's acceptance tests pass unchanged:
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
  acceptance_shadows_fade_at_their_reach]`, `[accept: acceptance_sunlit_surfaces_show_no_acne]`
- Online through the scripted link, milestones 13 and 14's captures pass with D12's version 4 scripted messages:
  `[accept:
  acceptance_remote_player_is_drawn_where_the_server_puts_it]`, `[accept:
  acceptance_own_character_moves_before_the_server_answers]`
- The architecture holds with this milestone's modules and rows (the domain's `combat`, `monster` and others in their
  layers; the client's `ui` without `wgpu` or `winit`; D8's reader, and `rol-server` never depending on it); `rol-server`
  still knows no protocol or network. `[check: cargo xtask arch]`
- `cargo xtask check` passes on macOS, Windows and Linux lints. `[check]`
- `cargo xtask deny` passes when the milestone ends, its result in the pull request. `[owner]`
- In the window, the first click selects a monster and shows its circle, name and health. The second click on that
  monster starts the approach and auto-attack. Damage numbers rise as the monster fights back, dies, drops money
  and respawns. Selecting the drop and clicking it again picks up the money. `[owner]`
- Through the conditioner at 150 ms of round trip, jitter and 2% of loss, the fight reads correctly: the strikes land
  when the own character stands in range of the monster as drawn, and the start of an attack is not confusing (D6).
  `[owner]`
- A second window sees the same fight: the same strikes, the same death, the same drop. `[owner]`
- The HUD's texts are readable in each language (D9, D10). `[owner]`

## Tests

`cargo xtask check` (no GPU):

- **`rol-protocol`**: round trips and recorded bytes of version 4, including D12's actor messages; seeded fuzzing
  over the new messages; the handshake's `TablesMismatch` refusal (D8).
- **`rol-data`**: loading the test tables; syntax and type errors naming file, line and
  column, validation errors naming the file and the entry's key; the hash following the bytes, the language files
  outside it; intervals in whole ticks; speeds validated. The localization files' parser and its errors where D10 puts
  it (the client's, since the server never reads the language files).
- **`rol-sim`**: the pathfinding (D7: blocked squares, shortest on the grid, legs walking without stopping, the bound,
  no path, determinism, supercover legs); the chase's arithmetic and D19's rules; `RULES_VERSION`
  re-recorded (by design) if the client runs a new rule. **Changed by design**: `Movement::standing`'s assert becomes a
  `Result` (D8's fact), so its callers' tests change (`PlayerFactory`, the bots, the client).
- **`rol-server`**: the damage calculation (D2: its range and measure, D15's generator, D16's integers); `Monster`
  (spawn, wander, notice, chase, strike, leash and evade, death, respawn and its id) with exact events; attacks and their
  denials (D4's `Dead`, D22's `NotHostile`, D23's distance); auto-attack's timing (D17); the order within a tick (D21);
  death and respawn of players (D4); drops, pickups and money entering only through them (D5); D24's spawned monsters;
  the spatial index over actors (D12); the determinism test extended to combat; the modules' layers. **Changed by design**: tests naming `PlayerId` where D12 makes the index or events hold actors.
- **`rol-infrastructure`**: the tables at startup; the seed logged (D15); the attack and pickup commands through the
  jitter buffer, one a tick (D20); the area of interest over monsters and drops, events with two actors; the console's
  `spawn` and `heal`; a pickup logged; the bytes of a fight; end-to-end: a bot killing a monster and picking up its drop,
  another seeing it, the same seed the same fight, behind the conditioner with the late events and the tick's cost
  reported; a client of other tables refused. **Changed by design**: the end-to-end tests whose messages D12 renames;
  the handshake tests for `Hello`'s new field (D8 (1)), in the infrastructure, the bot and the client.
- **`rol-bot`**: targeting, attacking and picking up through its pump.
- **`rol-client`**: picking (interface, actors, drops, ground); D25's clicks; one command a tick (D20); the own
  character during a chase (D6); a respawn resetting the prediction (D4); remote mirrors of monsters and drops; events
  at their subject's drawn time (D18); the HUD's view models (health, target, damage numbers rising and fading, death
  and respawn, money); every text key in every language (D10); the selection circle's data (D11); the HUD quad
  layout test against WGSL (CONVENTIONS 7) and the shader test for any new or changed shader. **Changed by design**:
  mirror, online and capture tests with D12's actor messages; the frame uniform's layout test
  (`assert_layout_matches`) for the terrain circles.
- **`xtask`**: the new module layers and rows, their violations reported.

`cargo xtask accept` (GPU): every offline acceptance test unchanged (D14 (a)); the two online ones
(`acceptance_remote_player_is_drawn_where_the_server_puts_it`, `acceptance_own_character_moves_before_the_server_answers`)
with their scripted messages rewritten for D12 (by design);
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
- **Events on the drawn timeline** (D18): every event carries its tick, and the client shows it when the mirror it
  concerns is drawn at that tick, so a strike lands where the monster is drawn.
- **Hysteresis in a chase's range** (D19): two thresholds so a chase does not flicker between walking and striking.
- **A counter-based random generator** (D15): a roll as a hash of its inputs, stable whatever else happens.
- **A damage count as a simple threat table** (D3, D5): who a monster fights and who owns a drop.
- **Supercover line traversal** (D7): every grid square a segment touches, boundaries included.

## Notes for the plan

- *For milestone 16 (character)*: monsters get skinned meshes and attack animations; a strike's damage number shown at
  the animation's hit event (the reference holds the result until the clip's event); facing toward the melee target.
- *For milestone 17 (effects)*: the selection circle's technique (D11) serves ground AoE; hits as effects.
- *For milestone 18 (skills and items)*: the drop becomes items (D5); the attack's state machine gains casting and
  cooldowns; the interface's windows decide D9's technology if this milestone deferred it.
- *For milestone 28 (editor)*: spawn areas as region data; props as obstacles with stable identities (D7).
- *For milestone 30 (persistence)*: health and money persisted; the drop's money becomes an economic transaction with an
  audit entry.
- *For milestone 31 (ROSE systems)*: attributes, levels, experience and ROSE's formulas replace D2's provisional rule;
  party sharing of drops (D5's pickup rule); PvP if DESIGN says.
- *For milestone 33 (operations)*: monsters in the load test; the AI's cost per tick with hundreds of monsters.
- *From the expert review*: milestone 33: monsters "asleep" outside every player's area of interest, and the AI's cadence
  staggered by id (every 4 or 5 ticks); splitting the tables shared with the client from the server's own (a secret drop
  table; the handshake's hash over the shared ones only), and tables cooked into packages. Milestone 18: predicting the
  chase (D6 (i)) together with closing to a skill's range; lag compensation for ranged attacks. Milestone 16 or 23:
  approach slots so monsters do not stack on one target. Milestone 23 and DESIGN: regeneration as a function of the tick
  (like walks, never a stream of health messages); other players' health exact or as a fraction (privacy, PvP); drop
  ownership bands for parties. Milestone 18 and DESIGN 14: a TrueType font (`ab_glyph`, already in the lock). Milestone
  17: projected decals with a depth prepass. Milestone 20: the grid as a bitset per cell; props as obstacles with stable
  identities.
