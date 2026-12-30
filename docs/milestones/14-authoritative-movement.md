# Milestone 14: Authoritative movement

Status: Done (2026-12-29, PR #30)

## Goal

The latency milestone 13 left visible goes away, and the network gets the shape the plan asked for. The owner starts the
server and opens a window **through a simulated bad connection** (150 ms of round trip, jitter and 2% of loss, D9): a
click makes the own capsule start walking **at once**, predicted by the client with `rol-sim`'s rule, and the server's
word, arriving later, only corrects it when it disagrees (a refused goal, a late command, a teleport). A second window
sees that walk smoothly. Bots wander in groups far apart: a window shows only the players within the **area of
interest** (about 150 m, D2) and they appear and disappear at its edge as the owner walks from one group to another; the
overlay shows the round trip, the corrections and the bytes received, which stay under the plan's 10 KB/s in a crowd
(D10). The same conditions run in `cargo xtask check`, deterministically: bots behind a seeded network conditioner
predict their own walks and end exactly where the server puts them.

## Scope

This spec builds on milestone 13 as merged (`46c9d73`, pull request #28, the same tree as the `a825515` this draft
read): its `docs/PLAN.md` holds this milestone's roadmap entry with the notes of milestones 5 to 13, the open questions
of section 5 due here, and the "Network and server" decisions. What exists:

- **`rol-protocol` version 2** (`crates/protocol`): the preamble (`ROLN`, the version as a little-endian `u32`);
  messages behind a `u32` length prefix encoded by `postcard =1.2.0`, read by a `MessageReader` whatever the split of
  the reads; the client's side of the handshake (`rol_protocol::handshake`: `hello`, `read_answer`, `HandshakeError`,
  `Welcome`) shared by the client and the bots. Client to server: `Hello { data_hash, name }`, `WalkTo { x, z }` (**no
  tick**: applied at the server's next tick), `GameMaster(TeleportSelf { x, z })`, `KeepAlive`. Server to client:
  `Welcome { player, tick, players }`, `Rejected`, `PlayerEntered`, `PlayerLeft`, `PlayerTeleported { id, position, tick
  }`, **`State { tick, players }` with every player's id and `f32` position, every tick, to every client** (D7 of
  milestone 13), `Disconnected`.
- **`rol-server`** (`crates/server`): the `Space` owns its players in a `BTreeMap` and orchestrates `enter`, `walk_to`
  (refused only for a goal outside the region, `WalkToDenial::GoalOutsideRegion`: "milestone 14 checks it first"),
  `teleport`, `leave` and `step`; the `Player` aggregate holds its `rol_sim::Movement`; domain events `PlayerEntered`,
  `PlayerLeft`, `MoveGoalSet { player, move_goal }`, `PlayerTeleported`; modules in layers `id`, `name` < `player` <
  `space`.
- **`rol-infrastructure`** (`crates/infrastructure`): the tick loop, the only owner of the `Space`, applies what arrived
  **in arrival order at its next tick**, steps, then sends the events and the whole state, encoded once, to every
  welcomed connection through each connection's **outbox**, the seam with two ways to send (`send_event`, `send_state`),
  both reliable over TCP; every limit (rate 30/s with bursts of 30, idle, handshake time, a bounded outgoing queue, a
  cap on connections; the idle limit counts whole messages); the scheduler (at most 5 ticks of catch-up, the rest
  dropped, tick numbers contiguous); metrics as one log line per 10 s (bytes in and out per second); the end-to-end
  tests on a `ManualClock`.
- **`rol-bot`** (`crates/bot`): connects, wanders within 20 m of the spawn by a seeded `Wanderer`, records what it is
  told (`Observed`, with each player's positions tick by tick); depends on `rol-protocol`, `rol-world`, `rol-cooked`,
  `tokio` only.
- **The client online** (`crates/client`): `net::Link` (`TcpLink` on two threads, `ScriptedLink` for tests and
  captures); `app::online::Online` drains the link in the input phase and sends `WalkTo` on a click (the goal's marker
  from the local click); **every character is a mirror** (`scene::mirror`), the own one included, drawn
  `INTERPOLATION_DELAY` = 2 ticks behind the newest state heard, its playback advanced by the fixed step and snapped
  back outside `SNAP_WINDOW` = 1 tick; the streaming's center is the own mirror's newest position; offline,
  `OfflineCharacter` runs `rol-sim` as the authority (the deliberate exception of milestone 13, D6 (i)). The fixed step
  runs at most `MAX_TICKS_PER_FRAME` = 5 ticks a frame, the excess dropped.
- **`rol-sim`**: `Tick`, `Movement` (`walk_to`, `step` on any `Ground`: a straight line at the speed, recomputed each
  tick from where it stands; stops at ground steeper than `WALKABLE_SLOPE` or without ground), `Command { tick, order
  }`, `Simulation` (a harness of one character applying the commands of each tick, already shaped for replaying
  commands).
- **Measured** (milestone 13): 5.4 KB/s of messages to each client with 20 players (the whole state every tick: this
  milestone's baseline); the tick 0.16 ms on average with 20 bots.

The notes this milestone starts from (its roadmap entry): the client steps `rol-sim` at the server's rate and
**prediction replays the unacknowledged commands, tagged with their tick, from the server's state with the same
functions**; the command is the `move_goal`; **the server checks the goal** with the same rule (D7); dropping ticks
beyond the client's cap becomes **resynchronizing with the server's tick** (D3); decide whether the authoritative state
is **quantized** (D5); measure the **click-to-movement latency**; **the client never predicts into a cell it has not
loaded** (milestone 7, D4); the level-0 morph of the terrain leaves remote players a few centimeters off the drawn
ground beyond 80 m (milestone 8: an owner check here); the **unreliable channel** only if head-of-line blocking shows
under 2% of loss and 150 ms (D6); `WalkTo` gains the client's tick; milestone 13's replication is replaced (D1, D5, D2);
the client's clock follows the server's tick numbers (D3); the own character stops being a plain mirror (D4); the domain
has no `Command` type yet, and a domain command "may take the inbox's place" (milestone 13's review: D13); the baseline
above. The open questions of PLAN section 5 due at milestone 14 are decisions here: **the granularity of the area of
interest** (D2), **snapshots or walk events** (D1), **the rules' version in the handshake** (D8) and **what the ~10 KB/s
per player counts** (D10).

Where the code goes (CONVENTIONS 4, 5 and 7.1):

- **`rol-protocol`**: version 3 of the messages (scope item 1); the rules' version in `Hello` and its refusal,
  `HandshakeError::RulesMismatch` (`rol_protocol::handshake`, D8 (b')); the network conditioner as a pure model over
  the times its caller passes and a seeded generator, with no clock and no socket (D9 (x)).
- **`rol-sim`**: `RULES_VERSION`, the golden walk's digest (D8 (b')); the goal's check and its maximum distance (D7);
  the prediction and its reconciliation as a pure, deterministic core shared by the client and the bots, with the
  correction's tolerance (D4 (x), (2)); the replicated walk's arithmetic, shared by the server's step and the mirrors
  (D1 (b)).
- **`rol-server`**: the goal's validation (D7); the walk's events (D1); a spatial index answering "who stands within a
  distance of a point" (D2), a new module in **layer 2** (a rule context: it names `PlayerId` from layer 1, so it cannot
  sit beside it, and owns no entity), placed in CONVENTIONS 5.1 and in the check; the region's bounds it may need
  (`Area`, today in `space`, layer 4) moved down or passed as plain values (milestone 13's reviewer nit, due now).
- **`rol-infrastructure`**: a jitter buffer holding commands until their tick, calling the `Space`'s operations then
  (D3 (a), D13 (a)); the pings answered by each connection's task (D3); each connection's area of interest and what it
  is told (D2); the replication by walk events (D1); the bytes per client in the metrics (D10).
- **`rol-bot`**: bots that predict through `rol-sim`'s core (D4 (x)), on the region's ground loaded once per bot program
  and a clock trait of its own (D14 (a), (i)), behind the conditioner (D9), in groups placed by the program's options.
- **`rol-client`**: `net`: the conditioner around the link and its options (D9 (α)); `scene`: the own character
  predicted on top of the mirrors (D4), remote mirrors following their walks (D1 (b)); `app`: the client's clock (D3),
  the wiring, the overlay's network line (round trip, corrections, players in view, bytes), a debug key drawing the area
  of interest.
- **`xtask`**: the architecture rows that change (CONVENTIONS 4: `rol-bot` may depend on `rol-sim`, D4 (x);
  `rol-protocol`'s role gains "a model of a connection's conditions", D9 (x)), `rol-server`'s module layers (D2).

Changed together (CONVENTIONS 15): CONVENTIONS 4 (the rows above), 5.1 (the new module's layer), 7 (the client
predicts: "from milestone 14" becomes what it does; a mirror's "interpolated position" becomes a walk followed, D1
(b)), 7.1 rule 6 (`Mirror`, "drawn between the server's states", reworded for walks; names of the predicted character
and the client's clock), 10 (the exception of D3 (2): a command tagged beyond the jitter buffer's window is refused with
its reason, the connection kept; one absurdly far still disconnects), 14 (the glossary: **area of interest** reworded
for D2, and new entries such as the replicated **walk**, **prediction**, **reconciliation**, **round trip**, **jitter
buffer**, **network conditioner**); `CLAUDE.md` if it summarizes a changed rule.

1. **The protocol, version 3** (`rol-protocol`). `PROTOCOL_VERSION` = 3; the fixed bytes recorded again on purpose
   (milestone 13's guard). `WalkTo` carries the server's tick the client wants it applied at (D3 (a)); at most one
   leaves the client a tick, so the tag identifies the command (D12 (a)). The acknowledgement is the own player's walk
   event carrying the tick tagged and the tick applied, and a refused command is acknowledged with its named reason (a
   goal refused by D7, a tick beyond the jitter buffer's window); acknowledgements may be cumulative (the newest tag
   applied acknowledging every older one). `Hello` carries `RULES_VERSION` and `HandshakeError::RulesMismatch` names its
   refusal (D8 (b')). A round-trip pair (for example `Ping { id }` and `Pong { id, tick, into_tick }`, the tick and how
   far into it the server is) measures the round trip (D3). The replication's messages are walk events (D1 (b)): a walk
   started (the player, where it stands **before** tick T's step, its `move_goal`, the tick T the command applies at,
   its speed), a walk stopped **short of its goal** (where and at which tick; arriving at the goal is implied), a
   teleport (as now); nothing is sent every tick, no state and no tick heartbeat (D1 (ii)); positions as exact `f32`
   (D5 (a)). A player **coming into** and **going out of** the area of interest (D2), the first carrying what a mirror
   needs to draw it at once (its name, where it stands, its walk); `Welcome` carries the area of interest's radius for
   the debug drawing. Every message round trips, each at its limits; the seeded fuzzing covers the new ones.
2. **The goal's validation** (`rol-server` and `rol-sim`, D7 (b) with (i)). `Space::walk_to` refuses a goal without
   ground and a goal farther than a maximum distance (about 1 km, the loaded ground's reach; a constant in `rol-sim`
   covered by the rules' version), with named denials and exact events; a goal on steep ground is accepted and the walk
   stops at its foot, as DESIGN 3 reads (unchanged). The client checks the same rule before predicting, so an honest
   client is refused only where its ground differs.
3. **Commands at their tick** (`rol-infrastructure`, D3 (a), D13 (a)). A **jitter buffer** in the infrastructure holds
   a `WalkTo` tagged for a tick still to come and calls the `Space`'s operation when that tick runs: the domain never
   sees a tag and stays synchronous to the tick; recording the applied commands for replays is deferred. A tag at most a
   bounded number of ticks ahead (for example 10, a constant the tests pin) waits; one beyond it is refused with a
   named reason in its acknowledgement and the connection kept; one absurdly far (more than a minute ahead) disconnects
   (CONVENTIONS 10's exception, D3 (2)). One tagged for a tick already run is applied at the next tick; the
   acknowledgement names the tick it was applied at. Within a tick, commands keep their arrival order. The server tells
   at most one walk a player a tick, taken from the state after the tick's commands (D12 (a)).
4. **The client's clock** (`app`, D3 (a) with (iii)). The client pings the server once or twice a second; the `Pong`,
   answered by the connection's task (not the tick loop), carries the tick and how far into it the server is; the
   estimate of the server's tick is filtered by the lowest round trip of a window, so samples delayed by a stall are
   discarded. The client runs its own simulation **ahead** of the server by the one-way latency plus a margin the tests
   pin, so a command arrives before its tick. Drift (iii): within a window the fixed step runs a few percent fast or
   slow until the estimate meets the target; outside it (a stall, or a stall beyond the fixed step's cap of 5 ticks,
   milestone 6's note) it snaps to the server's tick. Remote mirrors are drawn from the same clock: at the estimate
   minus the one-way latency and a margin (the mirrors' delay, data; at 0 they would stand in the present, D1 (ii)).
5. **Prediction and reconciliation** (`rol-sim` and `scene`, D4 (ii), (x), (α), (2)). A click: the client checks the
   goal (D7), tags the command with its tick, sends it and **applies it at once** to its own predicted `Movement`,
   stepped by `rol-sim` on its loaded cells, drawn between its last two predicted states as `OfflineCharacter` is drawn.
   The prediction is a pure, deterministic core in `rol-sim` (the commands not yet acknowledged, kept by tick; the
   predicted states; the replay from an authoritative state), used by the client and by the bots. When the server's word
   about the own player arrives (its walk and the tick it started, a stop, a teleport), the client takes the server's
   state at that tick, **replays** the unacknowledged commands from it with the same functions up to its own tick, and
   compares the result with what it predicted: a difference within **1 mm** is not a correction (the usual case: same
   rule, same ground, same tick; CONVENTIONS 6: no bit-for-bit equality across platforms; the tests, on one platform,
   still demand exact equality); beyond it, the drawn character keeps an offset to the corrected one that decays over
   about 100 to 200 ms, a correction larger than a threshold (for example 2 m) snapping. Only the drawn position is
   smoothed: the predicted state, the streaming's center and the goal's check use the predicted value, the camera
   follows the drawn one. Prediction never steps onto ground the client has not loaded (α): there the own character
   follows the server's word, drawn by the mirrors' walk code, until the ground arrives. A teleport of the own player is
   never predicted nor smoothed: it resets the prediction to the server's position, the pending commands older than it
   dropped. Every correction is counted for the overlay and the tests.
6. **The replication** (`rol-infrastructure`, `rol-server`, client `scene`, D1 (b) with (ii), D5 (a)). Milestone 13's
   whole state every tick is replaced by walk events, sent only to the connections whose area of interest holds the
   player (D2). Each remote mirror follows its walk **tick by tick** (`Movement::step` recomputes the direction every
   tick, so there is no closed form) with the same arithmetic as the server's step, shared in `rol-sim` (on one platform
   the same bits), with the height from the client's ground where it has it; a stop arriving after the mirror passed
   its point is corrected (smoothed as D4 (ii)); a teleport ends the walk without flying. Mirrors are drawn at the
   clock's estimate minus their delay (item 4), so through a stall they keep following their known walk. No slow
   authoritative state as a safety net (D1 (c) deferred: the bit-for-bit end-to-end tests play that role). The outbox's
   second way to send (`send_state`, "state where the newest wins", PLAN 2) loses its caller: the pull request says
   whether it stays (for monsters' state later) or goes, and records it.
7. **The area of interest** (`rol-server` and `rol-infrastructure`, D2 (b), (ii), (x)). A circle: a player comes into
   view within R = 150 m and goes out beyond R + h, h = 20 m, the values as data. The domain's spatial index (a uniform
   grid of 64 m buckets, aligned with the cells, kept up to date as players move) answers "who stands within d of this
   point"; the infrastructure keeps each connection's set in view, updated after every tick (CONVENTIONS 5.6); a player
   coming into view is described in full, one going out is told; the own player is always in view; a teleport moves a
   player out of some sets and into others in the same tick.
8. **The network conditioner and the tests under latency and loss** (D9 (i), (1), (x), (α); D6 (a)). A seeded model of
   a connection's latency, jitter and loss **as TCP shows them**: each message delayed by half the round trip plus a
   seeded jitter, never reordered; with the loss's probability a "lost segment" holds it and every later message for a
   retransmission whose length follows the stream's density (about a round trip plus a few ticks when dense, the larger
   of a minimum timeout and about two round trips when sparse), as the model's data. Applied **both ways**. A pure model
   over the times its caller passes, with no clock inside. The client's options (`--simulate-latency <ms>`,
   `--simulate-jitter <ms>`, `--simulate-loss <percent>`) and the bot program's same options apply it around their
   link; the tests use it with the test clock, deterministically. The plan's 150 ms is the round trip (75 ms each way);
   a 300 ms round trip runs as an extra test. The end-to-end tests run bots behind it at 150 ms and 2%: every bot's
   predicted walk ends where the server's does, the corrections counted and explained (a command that arrived late),
   the others' mirrors converging. Whether head-of-line blocking shows is measured (the 99th percentile of events'
   lateness beyond the mirrors' delay, and the corrections a minute) and recorded; TCP stays, and D6 reopens when
   combat's events ask. The operating system's tools (dummynet, Apple's Network Link Conditioner) documented in the
   pull request, not a criterion.
9. **The rules' version** (`rol-sim`, D8 (b')): `RULES_VERSION` **is** the digest of a golden walk (a few walks over a
   fixed synthetic ground, steep places and edges included, the mirrors' arithmetic, the goal's validation and its
   distance limit), recorded as a constant; changing a rule fails the test showing the new digest, and recording it is
   the bump. The handshake refuses another rules' version with `RulesMismatch`.
10. **Bandwidth** (D10 (a) with (ii)): the payload each client receives (the messages with their length prefixes),
    measured by the server per connection from build step 1 and shown in the overlay, the wire's estimate beside it
    (IPv4 and TCP headers, 40 to 52 bytes a packet). A crowd on the test clock: 100 bots in view, each choosing a new
    goal every 0.5 to 1 s (the worst case, the criterion), the wanderers' case recorded beside it; the bot program's
    groups (for example `--groups`, `--spread` and a center) to see the area of interest.
11. **Seeing it**: `cargo xtask server`; `cargo xtask run -- --connect 127.0.0.1:7777 --name <name>` with the
    conditioner's options (D9 (α)); `cargo run -p rol-bot -- --count <n>` with groups; the owner's walk (the `[owner]`
    criteria).
12. **Recording**: the pull request records the decisions in `docs/PLAN.md` (replication, the area of interest and its
    wording in sections 2 and 3, the clock and commands at their tick, prediction and reconciliation, quantization, the
    transport under loss with the measured numbers, the goal's validation, the rules' version, the conditioner, the
    bandwidth target and its measure), removes the four answered questions from section 5, updates section 3's "Network,
    tick and area of interest" and the test table's "Network under bad conditions" row, records the bytes per client of
    D10's crowd next to milestone 13's 5.4 KB/s, the click-to-movement latency (milestone 6's note) and D6's measure,
    rewords the area of interest wherever the plan says "by cells" (sections 2 and 3, the crates table's "later AoI",
    the roadmap entry's title: the same grid of cells for content, the area of interest a distance found through a finer
    grid), runs the stress scene (the renderer is unchanged but for a debug
    drawing: the numbers stay comparable) and moves this spec's notes into the later milestones' entries.

**Build order**, each step seen working:

1. The protocol, version 3, the rules' version (D8), the goal's validation (D7) and the replication rewritten as walk
   events (D1, D5) for everyone, still without prediction, with the bytes per connection measured (D10's count, to
   measure D1 before the area of interest): the two windows and the bots as in milestone 13, on the new messages. The
   pings and the clock's estimate of the server's tick (without the lead, D3) come into this step, since the mirrors
   are drawn from it (D1 (ii)).
2. The conditioner (D9) and the client's lead (D3), first seen in the overlay (the round trip and the estimated tick)
   before any prediction; then commands at their tick (D3, D13), prediction and reconciliation (D4) in the client and
   the bots; the end-to-end tests under latency and loss. A window through 150 ms and 2%: the click moves at once. This
   is the **stopping point** of D11: the agent stops and asks the owner whether step 3 stays in this milestone or
   becomes one of its own, inserted before combat.
3. The area of interest (D2), the bandwidth measure and its crowd test (D10), the bot program's groups.
4. The overlay's line and the debug drawing, the stress run and the owner's walk.

## Out of scope

- **Combat** and everything that rides on it: targeting, **lag compensation** (the server judging a hit against where
  the attacker saw the target), monsters and their movement (their walks reuse D1's messages), the A* grid, pathfinding
  for players: milestone 15.
- An **unreliable channel** (UDP, `renet`): D6 keeps TCP; encryption, accounts, reconnecting after a lost connection:
  milestone 30.
- A slow authoritative state as a safety net under the walks (D1 (c)), recording the applied commands for replays
  (D13), a minimum interval between walks (D12 (b)), holding the button to walk (a DESIGN question).
- **Load tests** with 300 to 500 bots and the server's budget under them: milestone 33 (this milestone measures a crowd
  of D10's size and the area of interest's effect).
- An **adaptive interpolation delay** following measured jitter for remote mirrors (milestone 13's D7 (ii)), unless the
  owner's walk under the conditioner asks for it (a note for the plan).
- **Facing** (`yaw`) and animation: milestone 16 (with walks, a direction comes for free: a note for the plan).
- **Visibility** by anything but distance (line of sight, stealth): not on the roadmap yet; instances are milestone 29's
  standalone maps.
- Fixing the terrain morph's offset under remote players beyond 80 m (milestone 8's note): judged in the owner's walk;
  if it shows, a follow-up (raise R0, or the morph's CPU twin), not this milestone's work.
- The offline mode's end (captures through the scripted link): milestone 15's note stays.
- Milestones 7 to 13's pull request follow-ups stay follow-ups.

## Decisions needed before starting

Each decision lists the options with the facts behind them, this draft's recommendation, then the expert view and the
owner's choice. Facts checked on 2026-12-28 in milestone 13's code (`15695f1`, then `a825515`, its head after the
review's fixes) and its `docs/PLAN.md`; crate versions and requirements in the crates.io index (`renet` 2.0.1,
`renet_netcode` 2.0.1 and `renetcode` 2.0.0, unchanged since milestone 13's expert review probed them against the
three-platform lint). Byte counts are estimates from `postcard`'s encoding (variable-length integers, `f32` as 4 bytes)
and milestone 13's measured 5.4 KB/s. The expert review (`game-architect`, 2026-12-28) read milestone 13's working copy
(its latest state, with uncommitted changes), the crates.io index, `postcard` 1.2.0's serializer, RFC 6298 and Linux's
TCP sources and documentation; it corrected the facts marked so (D1's bytes, D2's cell edge, D3's attribution, D4's
convexity, D6's stalls, D7's reach) and raised D12 to D14. The recommendations of D1 to D11 are this draft's own,
written before the review and not rewritten after it (only a factual phrase of D1's corrected).
The planner review (2026-12-28) found the scope written as if some answers were chosen (reworded "by D1", "by D3",
"by D8"), the tests changed by design incomplete, milestone 13's newer head (`a825515`: the client's handshake in
`rol_protocol::handshake`), the own player's teleport untested, a tolerance for corrections (CONVENTIONS 6) and the
far-ahead command's refusal (CONVENTIONS 10) missing as choices (added to D4 and D3 as sub-choices), the spatial
index's layer, the outbox's `send_state` under D1 (b), and criteria for D6's measure, D12, the overlay and the metrics
line; applied in this text.

- **D1. Snapshots or walk events** (answered 2026-12-29) (PLAN 5, raised by milestone 6's expert review: "movement is a
  pure function of (position, goal, starting tick, ground), so the server could send 'walks from P to G at tick T' and
  remote clients simulate it, as ROSE does"). What the server sends about where players are, replacing milestone 13's
  whole state every tick.
  - **(a) Snapshots, rewritten**: after every tick (or every other), the players in the connection's area of interest
    whose position changed since the last state sent to it (a delta: over TCP everything sent arrives, so "last sent" is
    "acknowledged"; over an unreliable channel it would need acknowledgements), positions quantized by D5. Remote
    mirrors keep milestone 13's interpolation unchanged. Sent as absolute centimeters, about 8 to 11 bytes a moving
    player (an id of 1 or 2 bytes, x and z as variable-length integers of 3 bytes each, y if sent); **as differences
    from the last state** (PLAN 3's form; corrected by the expert review), a tick's step of 0.25 m is 25 cm, one byte
    each as a zigzag variable-length integer, so about 3 to 4 bytes a moving player: 100 moving players in view at 10
    per second about 4 KB/s, at 20 per second about 8 KB/s; at 10 per second the interpolation delay grows to about 150
    ms. General: anything that moves (a knockback, a dash, later physics) is just a state; it is what PLAN 3 describes
    ("state ... 10 to 20 times per second ... quantized ... as a difference from the last acknowledged state").
  - **(b) Walk events**: the server tells a walk when it starts (the player, where it stands, its `move_goal`, the tick,
    its speed: the domain's `MoveGoalSet` already exists), when it stops **short of its goal** (steep ground, no ground:
    where and at which tick; arriving at the goal is implied) and a teleport (as now). A walk is a straight line at a
    constant speed (milestone 6's rule), so a remote mirror's position at any tick follows from it **without ground and
    without the walking rule**: the client advances it with the same arithmetic as `Movement::step`'s horizontal part
    (shared in `rol-sim`, so on one platform the same bits as the server's, which the end-to-end test can assert), its
    height from the client's ground; a stop arriving after the mirror passed its point is corrected (the overshoot at
    most the speed times the lateness). About 30 to 35 bytes a walk; a bot wandering within 20 m starts a walk about
    every 3.6 s, so 20 bots cost about 0.2 KB/s and 100 in view about 1 KB/s, against 5.4 KB/s for 20 today; the cost
    grows with how often players click (100 players clicking once a second, about 3.5 KB/s: the gap with delta snapshots
    is then 1 to 3 times, not more; expert review). A player coming into view carries its current walk. The per-tick
    state goes; with (i) below the client still needs the server's tick every tick, so 8 or 9 bytes of tick are sent
    when nothing else is (about 0.16 to 0.18 KB/s of payload, and about 1 KB/s of headers; corrected by the expert
    review). Costs: every kind of movement must be told as events (a knockback or a dash later becomes its own event; a
    monster chasing a moving target re-paths, so the server bounds how often a walk is retold); a missing event is a
    wrong mirror until the next one (TCP never loses one; an unreliable channel would need these as reliable messages).
  - **(c) Both**: walk events, plus a slow authoritative state (for example once a second) correcting anything a mirror
    got wrong: a safety net, and a second path that can hide a bug in the first.
  - **The remote mirrors' clock** (sub-choice): **(i)** drawn 2 ticks behind the newest server tick heard, as milestone
    13's playback (its snap window kept); **(ii)** drawn from D3's estimate of the server's tick minus the one-way
    latency and a margin, no tick heard needed.
  - **Recommendation: (b) with (i)**: the plan's leaning, less bandwidth in a crowd (the ~10 KB/s target with room for
    combat's events; the margin is smaller than first written, see the corrected facts above), the reference game's way,
    exact positions on one platform; D5 then becomes moot (exact `f32` in a few messages), and D6's head-of-line
    blocking only delays events the own player's prediction does not wait for. (i) keeps milestone 13's mirror clock and
    tests.
  - **Expert view**: **keep (b), change the sub-choice to (ii)** (`game-architect`, 2026-12-28). (b) is right: the
    reference game's way, exact positions on one platform (D5 moot), straight walks computed from a few events (exact
    dead reckoning), the same format for milestone 15's monsters. On the bytes, (a) was overestimated (deltas, corrected
    above) and (b)'s cost grows with clicks, so the real gap is 1 to 3 times, not "an order of magnitude": (b) still
    wins on its other merits, but the bandwidth argument is weaker (see D12). **Against (i)**: a mirror never draws past
    the newest tick heard (`Mirror::at` holds on the newest state, `advance` pulls the playback back outside its window
    of 1 tick), so in a TCP stall every mirror stops, steps back up to 25 cm, then jumps about 1.5 m when the burst
    arrives; and (i) needs a tick heartbeat to every client every tick: 20 segments a second, so at 2% loss about 24
    stalls a minute (the spec's "a few" is wrong, D6). **With (ii)** mirrors keep following their known walk through a
    stall, only those that changed direction meanwhile are corrected (smoothed as D4 (ii)); the client has **one
    clock**, D3's: the own character at "estimate + lead", the others at "estimate - delay"; the heartbeat goes, D3's
    pings (1 to 2 Hz) suffice, saving about 1 KB/s of headers a client and about 10 000 writes a second on the server
    with 500 clients. Keep the mirrors' delay as data: at 0 they stand in the "present", which matters to milestone 15's
    aim and range. Two conventions to fix: the walk event carries the state **before** tick T's step, T the tick the
    command applies at; `Movement::step` recomputes the direction every tick, so the mirror **iterates** tick by tick
    (no closed form). (c), the slow state as a safety net: defer, it hides bugs, and the bit-for-bit end-to-end tests
    already play that role.
  - **Synthesis** (the agent working with the owner, 2026-12-29): **follow the expert: (b) with (ii), no (c).** Both
    views agree on (b), and the corrected bytes do not change it: exact positions on one platform keep the end-to-end
    tests bit for bit, D5 stays moot, and milestone 15's monsters reuse the format. (ii) follows from D3 (a): the client
    keeps one clock anyway, so the mirrors read it instead of a second playback driven by what arrives; the per-tick
    heartbeat goes (20 segments a second to every client, about 24 stalls a minute at 2% of loss), and mirrors keep
    walking through a stall. The mirrors' delay stays data (ticks behind the estimate, with a margin the tests pin). The
    expert's two conventions go into the scope: a walk carries the state before tick T's step, and a mirror iterates
    tick by tick. The price: milestone 13's playback tests are rewritten, as the Tests section already lists by design.
  - **Owner's choice** (2026-12-29): the synthesis: (b) walk events with (ii), the mirrors drawn from the client's clock
    (no tick heartbeat), their delay as data, the walk carrying the state before tick T's step and mirrors iterating
    tick by tick; (c) deferred. The owner followed the synthesis on every decision.

- **D2. The area of interest: its shape, its size and where it lives** (answered 2026-12-29) (PLAN 5, raised by
  milestone 5's expert review; PLAN 1: "entity AoI radius ~150 m"; PLAN 2: "Authoritative server, AoI by cells"; the
  glossary: "the nearby cells whose events a player receives"). Cells are 256 m: the 3 x 3 cells around a player cover
  768 x 768 m, 589 824 m², about 8 times the 70 686 m² of a 150 m circle, so about 8 times the players sent in an even
  crowd. The client's ground ring is 500 m, so anything within 150 m stands on loaded ground.
  - **(a) Cells**: the 3 x 3 cells around the player (the glossary as written); the cheapest to compute (a player's cell
    is a division), the most players sent; the edge where a player appears or vanishes lies between 256 and 512 m along
    an axis, up to about 724 m on the diagonal (corrected by the expert review).
  - **(b) A circle with hysteresis**: a player comes into view within R of the viewer and goes out beyond R + h; the
    candidates come from a uniform grid of buckets (for example 32 or 64 m) the server keeps up to date as players move,
    so a tick costs about (players x neighbors), not players squared. R = 150 m (PLAN 1).
  - **(c) A finer grid's squares**: the k x k buckets of 64 m around the player's bucket, no distance test; hysteresis
    by bucket.
  - **Hysteresis** (sub-choice for (b)): **(i)** none: two players walking along the edge come and go every tick, each
    time a full description (about 40 bytes with a name); **(ii)** h = 20 m (four seconds of walking away before going
    out); **(iii)** h = 50 m. The values as data, provisional.
  - **Where it lives** (sub-choice): **(x)** the domain keeps a **spatial index** (a module of `rol-server`, a value or
    rule-context layer, CONVENTIONS 5.1) answering "who stands within d of this point", and the infrastructure keeps
    each connection's set in view (CONVENTIONS 5.6: "`rol-infrastructure` ... decides who receives them"); **(y)** both
    in the infrastructure, which reads the positions after each tick; **(z)** both in the domain, the `Space` recording
    "came into view" events. Milestone 15's monsters need the same query inside the rules (who a monster notices, who an
    area skill reaches), which (y) would have to move.
  - **Recommendation: (b) with (ii) and (x)**: the plan's ~150 m, a stable edge, the query where later rules need it and
    the "who receives" where CONVENTIONS 5.6 puts it. PLAN 2's "AoI by cells", PLAN 3's "the same cell serves the server
    (AoI)" and the glossary then read "the same grid of cells for content; the area of interest is a distance, found
    through a finer grid".
  - **Expert view**: **keep (b), (ii) and (x)** (`game-architect`, 2026-12-28). A circle of 150 m with 20 m of
    hysteresis, buckets of 32 or 64 m (divisors of 256, aligned with the cells); the spatial index in the domain, in
    layer 2 (a rule context: it owns no entity), the per-connection sets in the infrastructure as CONVENTIONS 5.6 says.
    Milestone 15 needs the same query for aggro and area effects, so (y) would soon be redone. Corrected the 3 x 3
    cells' edge (applied above). For milestone 33: recomputing the area of interest every 4 or 5 ticks is enough (20 m
    of hysteresis is 4 s of walking); a teleport stays immediate.
  - **Synthesis** (the agent working with the owner, 2026-12-29): **follow both: (b), (ii) and (x)**, R = 150 m, h =
    20 m and buckets of 64 m (a divisor of the 256 m cell) as data, the sets recomputed after every tick in this
    milestone (the expert's cadence of 4 or 5 ticks waits for milestone 33's load test to ask). The plan's and the
    glossary's "by cells" are reworded in this milestone's pull request, as scope item 12 says.
  - **Owner's choice** (2026-12-29): the synthesis: (b) a circle of R = 150 m with (ii) h = 20 m and (x) the spatial
    index in the domain (layer 2), buckets of 64 m, the sets in the infrastructure recomputed after every tick. The
    owner followed the synthesis on every decision.

- **D3. The client's clock, and when a command applies** (answered 2026-12-29) (notes of milestones 6 and 13:
  "prediction replays the unacknowledged commands (already tagged with their tick)"; "the client's clock follows the
  server's tick numbers"; "dropping time beyond the cap of 5 ticks per frame becomes resynchronizing with the server's
  tick"). Today `WalkTo` has no tick and the server applies it at its next tick.
  - **(a) Commands tagged with the server's tick they apply at, the client running ahead** (the model Overwatch
    described at GDC 2017; the expert review corrected the draft's attribution to Valve's Source engine too, which, from
    its memory and not verified, runs commands on arrival with a per-player tick base): the client estimates the
    server's tick from the ticks it hears and the round trip it measures, and runs its simulation ahead by the one-way
    latency plus a margin (for example one tick plus the measured jitter), so a command arrives before its tick; the
    server holds a command until its tick (at most a bounded number of ticks ahead, for example 10, beyond which it is
    refused as invalid), applies a late one at its next tick, and acknowledges each with the tick it applied it at.
    Prediction then compares tick with tick: a correction means a real disagreement (a late command, a refused goal),
    never a timing artifact. The own character is seen by its player ahead of where others see it (the round trip plus
    the margin plus the mirrors' delay): the usual price. It needs a round-trip measure, a clock, and bots that keep one
    too; it is the base combat's timing will want (casting times, cooldowns counted in the server's ticks).
  - **(b) Commands applied on arrival**: tagged only with a sequence number the server echoes with the tick it applied
    it at; the client compares the server's walk with its own as a path (where it started, the goal, where it stopped),
    not tick by tick; its own character leads the server's by the one-way latency (at 150 ms of round trip and 5 m/s,
    about 0.4 m), which nobody else sees; no clock beyond following the server's tick for the mirrors.
  - **Drift** (sub-choice for (a)): **(i)** the client's fixed step runs a few percent fast or slow until its estimate
    meets the target (smooth, never a jump); **(ii)** it snaps to the target when it leaves a window (simple, a visible
    hitch, as milestone 13's mirror playback); **(iii)** (i) within a window, (ii) outside it (a stall, a resync after
    the fixed step's cap).
  - **A command tagged too far ahead** (sub-choice for (a), raised by the planner review from the expert view): **(1)**
    an invalid message, disconnected as CONVENTIONS 10 says ("an invalid message disconnects"); **(2)** an intent
    refused with a named reason in its acknowledgement, the connection kept, disconnecting only when absurd (for example
    more than a minute ahead): a clock that briefly overshoots is a fault of timing, not of intent; it then either reads
    as an intent the domain refuses (CONVENTIONS 10's second clause) or is recorded as an exception to its first
    (CONVENTIONS 15). Drafter's recommendation (written after the reviews): **(2)**, read as a refused intent.
  - **Recommendation: (a) with (iii)**: what the plan's notes describe, the comparison that makes a correction mean
    something (tests can assert "no correction when every command arrived in time"), and the clock combat needs; (b) is
    the simpler path if the owner prefers to defer clocks.
  - **Expert view**: **keep (a) with (iii)** (`game-architect`, 2026-12-28). (b) is worse for click to walk: players
    often redirect while walking, the server would apply the redirection about half a round trip further along the old
    path, a sideways correction of about 0.4 m on every click with jitter; with (a) the server holds the command until
    its tick, the comparison is tick by tick, and a correction appears only on a real disagreement. Adjustments: cite
    only Overwatch (applied above); the `Pong` answered by the connection's task, not the tick loop, carrying the tick
    **and how far into it** the server is (without it the estimate errs by up to 50 ms); the estimate filtered by the
    lowest round trip of a window, so samples delayed by a stall are discarded; a command "too far ahead" **refused with
    a named reason in its acknowledgement**, not a disconnection (disconnect only when absurd, for example more than a
    minute ahead); the acknowledgement can be the own player's walk event carrying the tick tagged and the tick applied,
    and if the client sends at most one `WalkTo` a tick (D12) the tag is the identifier.
  - **Synthesis** (the agent working with the owner, 2026-12-29): **follow both: (a) with (iii) and (2), with the
    expert's adjustments**: the `Pong` answered by the connection's task with the tick and how far into it the server
    is; the estimate filtered by the lowest round trip of a window; the acknowledgement carried by the own player's walk
    event (the tick tagged and the tick applied); the tag as the command's identifier under D12 (a). (b) is simpler, but
    every redirection under jitter would show a sideways correction, and combat's casting times and cooldowns need the
    server's ticks on the client anyway. Where I depart from the drafter's reading of (2): with D13 (a) the tags never
    reach the domain, so the refusal is the infrastructure's, not a denied intent; CONVENTIONS 10 gains the exception in
    the same commit (section 15): a tick beyond the window is refused with its reason, one absurdly far (more than a
    minute) still disconnects.
  - **Owner's choice** (2026-12-29): the synthesis: (a) with (iii) and (2), with the expert's adjustments (the `Pong`
    from the connection's task with the tick and how far into it; the lowest round trip of a window; the acknowledgement
    in the own walk event; the tag as identifier); the refusal of a tick beyond the window is the infrastructure's, an
    exception recorded in CONVENTIONS 10. The owner followed the synthesis on every decision.

- **D4. Prediction and reconciliation: corrections, unloaded ground and where the code lives** (answered 2026-12-29).
  Scope item 5 describes the mechanism; three choices remain.
  - **How a correction shows** (sub-choice): **(i)** a snap to the corrected position; **(ii)** smoothed: the drawn
    character keeps an offset to the corrected one that decays over about 100 to 200 ms, a correction larger than a
    threshold (for example 2 m) snapping (a teleport is never smoothed); **(iii)** a snap below a threshold, smoothed
    above (rarely right: small errors are the ones smoothing hides).
  - **Where prediction lives** (sub-choice): **(x)** in `rol-sim`, as a pure, deterministic core (the commands not yet
    acknowledged by tick, the predicted states, the replay from an authoritative state), used by the client and by
    `rol-bot`, which then depends on `rol-sim` (a change to CONVENTIONS 4's row and the architecture rule); the
    end-to-end tests run the client's reconciliation through the bots, as milestone 13 shared the message reader for the
    same reason; **(y)** in the client only (`scene`), the bots asserting on the server's messages, the reconciliation
    tested in the client against a fake server built from `rol-sim`.
  - **What counts as a correction** (sub-choice raised by the planner review from the expert view; CONVENTIONS 6: "do
    not try to get bit-for-bit equality across platforms"): **(1)** any difference (on one platform the tests demand it;
    between an ARM Mac client and an x86 Linux server a last-bit difference would count, the overlay's number noise);
    **(2)** a difference above a tolerance (for example 1 mm), the tests on one platform still demanding exact equality.
    Drafter's recommendation (written after the reviews): **(2)**.
  - **A step onto ground the client has not loaded** (milestone 7's note): **(α)** prediction holds there, the own
    character following the server's word as a mirror until the ground arrives; **(β)** prediction walks the straight
    line without ground, corrected when the server's word arrives. A click can only pick loaded ground, but the loaded
    set is a union of cells chosen by their nearest point (`rol_world::Ring`), not a circle, so a segment to a far
    corner may cross a cell not loaded (corrected by the expert review); rare, since the ring moves with the character,
    and also after a teleport or a cell that failed to load.
  - **Recommendation: (ii), (x) and (α)**: a 25 cm correction (one tick's stride) is invisible smoothed and visible
    snapped; sharing the core makes the gate's end-to-end tests cover what the client runs; (α) is the note's rule.
  - **Expert view**: **keep (ii), (x) and (α)** (`game-architect`, 2026-12-28). Smooth only the drawn position: the
    predicted state and the streaming's center use the predicted value, not the smoothed one (and the camera follows the
    smoothed one). Tests may demand bit-for-bit equality (one platform); in production, an ARM client on a Mac and an
    x86 Linux server, CONVENTIONS 6 says not to count on it, so count as a "correction" only a difference above a
    tolerance (about 1 mm), though `+ - * / sqrt` are correctly rounded on both sides and should agree. (x) is right,
    but the bots then need ground (raised as D14: today a bot reads none). With D1 (b), (α)'s fallback is almost free:
    without ground the own character is drawn by the mirror's walk code, which needs none. Corrected the convexity claim
    (applied above). Pending commands older than a teleport are dropped.
  - **Synthesis** (the agent working with the owner, 2026-12-29): **follow both: (ii), (x), (α), and (2) with a
    tolerance of 1 mm** (a constant of the shared core; the tests, on one platform, still demand exact equality). With
    the expert's precision: only the drawn position is smoothed; the predicted state, the streaming's center and the
    goal's check use the predicted value, the camera follows the drawn one. With D1 (b), (α) costs almost nothing: on
    unloaded ground the own character is drawn by the mirrors' walk code, which needs none. (x) makes the gate's
    end-to-end tests run the client's own reconciliation, as milestone 13 shared the message reader for that reason.
  - **Owner's choice** (2026-12-29): the synthesis: (ii) smoothed, (x) the core in `rol-sim`, (α) holding at unloaded
    ground, and (2) a tolerance of 1 mm; only the drawn position smoothed. The owner followed the synthesis on every
    decision.

- **D5. Quantization of positions** (answered 2026-12-29) (milestone 6's note: "decide whether the authoritative state
  is quantized every tick"; PLAN 3: "position in centimeters").
  - **(a) `f32` on the wire**, the server's state as it is: exact bits, so the client replays from exactly the server's
    numbers; 4 bytes a coordinate.
  - **(b) Quantized on the wire only** (centimeters as integers): fewer bytes; the client replays from a rounded
    position, so its prediction and the server's differ by up to half a centimeter, and corrections need a tolerance.
  - **(c) The authoritative state quantized every tick** (the server's `Movement` snapped to the wire's grid after each
    step, as Quake 3 did): fewer bytes and the same numbers on both sides; it changes `rol-sim`'s rule (a snap inside
    the walk), and the offline character with it.
  - **Recommendation: follows D1**: with D1 (b), **(a)** (a walk is a few messages, the bytes do not matter, exact
    replays do); with D1 (a) or (c), **(c)**.
  - **Expert view**: **keep (a), `f32`, provided D1 is (b)**; if D1 becomes (a), use (c) (`game-architect`, 2026-12-28).
  - **Synthesis** (the agent working with the owner, 2026-12-29): **follow both: (a), `f32`**, the natural answer with
    D1 (b): a walk is a few messages, and replays start from the server's exact bits.
  - **Owner's choice** (2026-12-29): the synthesis: (a) `f32`. The owner followed the synthesis on every decision.

- **D6. The transport under loss** (answered 2026-12-29) (milestone 13, D1: "head-of-line blocking shows only under
  loss, which milestone 14 measures"; the unreliable channel "(c) TCP+UDP or (d) `renet` with `renet_netcode`" if the
  numbers ask). Facts: over TCP a lost segment holds it and everything after it until it is retransmitted: after three
  duplicate acknowledgements (fast retransmit, about a round trip more; at 20 small messages a second the three take
  about 150 ms) or after the retransmission timeout (Linux's minimum 200 ms, `TCP_RTO_MIN`; RFC 6298 recommends at least
  1 s); Linux's defaults (SACK, RACK, the tail loss probe) recover a loss at the end of the stream in about 2 round
  trips, not at the timeout. A stall hits about 2% of the **segments**: at 20 segments a second (milestone 13's state
  every tick, or D1 (i)'s heartbeat) about 24 stalls a minute of about 200 to 300 ms each (corrected by the expert
  review: the draft said "a few a minute"). The client-to-server stream is sparse (clicks and pings) and retransmitted
  by the client's system (macOS or Windows, whose values were not verified): a lost click arrives late, a correction of
  about 1 to 1.5 m. With prediction (D4), the own player never waits for the server; what is late is other players'
  starts and stops (D1 (b)) or states (D1 (a)), and the own late commands.
  - **(a) Keep TCP**, the seam's two ways to send unchanged; the effect measured with the conditioner's model of TCP
    under loss (D9) and, optionally, real loss on the owner's Mac (macOS's `dnctl` and `pfctl` dummynet, root needed);
    the numbers recorded for when combat asks.
  - **(b) TCP + UDP**: the state on UDP with sequence numbers of our own (the newest wins), tied to the TCP connection
    by a token; meaningful with D1 (a) or (c), almost nothing to carry with D1 (b).
  - **(c) `renet` 2.0.1 with `renet_netcode` 2.0.1** (on `renetcode` 2.0.0 and RustCrypto's `chacha20poly1305` ^0.10;
    passes the three-platform lint, probed in milestone 13's expert review; polls without `tokio`): reliable and
    unreliable channels on one UDP socket, encrypted; its connect tokens assume a login service (milestone 30). New
    dependencies and a rewrite of the transport under the seam (`renet` also requires `bytes` ^1.1, in the lock at
    1.12.2, and `octets` ^0.3, new; planner review).
  - **Recommendation: (a)**: with D1 (b) every movement message is an event that must arrive anyway, so an unreliable
    channel buys little before combat; measuring first is what milestone 13 asked.
  - **Expert view**: **keep (a), TCP** (`game-architect`, 2026-12-28): with walks as events, everything must arrive
    anyway, and an unreliable channel buys nothing before combat. Facts corrected (applied above: the stalls' count,
    RACK and the tail loss probe, the sparse upstream). **Define now the measure that reopens D6**: the 99th percentile
    of events' lateness beyond the mirrors' delay, and the corrections a minute at 150 ms and 2%.
  - **Synthesis** (the agent working with the owner, 2026-12-29): **follow both: (a), TCP, with the expert's measure**
    reported by the end-to-end test and recorded in the pull request. No threshold is fixed now: D6 reopens when
    combat's events ask (milestone 15's note), with these numbers in hand. With D1 (ii) the stream to the client is
    sparse too (walks and pongs), so its stalls are rarer but each longer (a timeout or a tail loss probe rather than a
    fast retransmit), which D9's model must reflect. Real loss on the Mac (dummynet) stays optional, not a criterion.
  - **Owner's choice** (2026-12-29): the synthesis: (a) TCP, with the expert's measure reported and recorded; no
    threshold fixed now. The owner followed the synthesis on every decision.

- **D7. What the server accepts as a move goal** (answered 2026-12-29) (milestone 6's note: "the server checks the goal
  is on the ground and walkable with the same rule"; milestone 13: "today any finite goal in the region is accepted";
  DESIGN 3: "a character walking towards steeper ground **stops** at most one step before it"; CONVENTIONS 10: every
  intent validated, "range" included). A game design choice where it changes what a click does.
  - **(a) Refuse a goal without ground or on steep ground** (a new `WalkToDenial`), the character keeping its current
    walk; the client predicts the refusal with the same rule (a click on a cliff does nothing, its marker perhaps shown
    as refused).
  - **(b) Refuse only a goal without ground** (outside the region, a hole); a goal on steep ground is accepted and the
    walk stops at its foot, as DESIGN 3 reads today.
  - **A maximum distance** (sub-choice): **(i)** a goal farther than the client's loaded ground can reach is refused: no
    honest client can click there, since a click picks loaded ground. The ring loads a cell whose **nearest point** is
    within 500 m and unloads it beyond 600 m, so loaded ground reaches about 500 + 362 = 862 m, and up to about 962 m
    before unloading (corrected by the expert review: the draft put the limit at 600 m, which would silently refuse a
    grazing click from a hilltop); the limit then about 1 km; **(ii)** no limit (the walk is the server's anyway).
  - **Recommendation: (b) with (i)**: DESIGN 3's behavior as written (walking to the foot of a cliff says "I cannot
    climb that" better than nothing happening), and the range check CONVENTIONS 10 asks for. (a) is a design change the
    owner may prefer; it needs DESIGN 3 updated.
  - **Expert view**: **keep (b), correct (i)** (`game-architect`, 2026-12-28). (b) is what DESIGN 3 says, and with
    players' pathfinding later "walk as near as possible" coincides with it. The 600 m was wrong (applied above). The
    constant belongs in `rol-sim`, covered by the rules' version (D8), at about 1 km (the ring's reach); its real value
    is bounding the cost of the future A*, not fighting cheats.
  - **Synthesis** (the agent working with the owner, 2026-12-29): **follow both: (b) with (i), about 1 km**, the
    constant in `rol-sim` and covered by the rules' version (D8). A click on a cliff walks to its foot, as DESIGN 3
    already reads, so DESIGN stays unchanged; the refusals left (no ground, too far) are ones an honest client meets
    only where its ground differs from the server's.
  - **Owner's choice** (2026-12-29): the synthesis: (b) with (i), a maximum distance of about 1 km in `rol-sim`; DESIGN
    3 unchanged. The owner followed the synthesis on every decision.

- **D8. The rules' version in the handshake** (answered 2026-12-29) (PLAN 5, milestone 13's expert review: "changing
  `WALKABLE_SLOPE` does not change `PROTOCOL_VERSION`... with prediction a client and a server from different commits
  diverge").
  - **(a) `PROTOCOL_VERSION` covers the rules**: a test records the result of a fixed **golden walk** (a few walks over
    a fixed synthetic ground, steep places and edges included, their final positions' bits) next to the protocol's
    version; changing a rule fails it until the version is bumped and the bits recorded again. No new field.
  - **(b) A `RULES_VERSION` in `rol-sim`**, sent in `Hello` next to the data hash and refused with a named reason
    (`RulesMismatch`); the same golden walk pins (the version, the bits). Rules will change far more often than messages
    from milestone 15 on, and the data tables' hash joins the handshake then (PLAN 5).
  - **(c) A fingerprint computed at startup**: each side runs the golden walk and hashes the bits, sent in `Hello`;
    automatic, but it refuses two platforms whose `f32` results differ, which CONVENTIONS 6 says not to rely on either
    way (`rol-sim` uses only correctly rounded operations, so in practice they agree).
  - **Recommendation: (b)**: a refusal that names what to update, rules apart from messages, and the golden walk making
    a forgotten bump fail the gate.
  - **Expert view**: **keep (b), with an optional refinement (b')** (`game-architect`, 2026-12-28): `RULES_VERSION`
    **is** the golden walk's digest, recorded as a constant; a rule changes, the test fails showing the new digest, and
    pasting it is the bump, which cannot be forgotten. With (b) the test only asks for the bump: an agent could update
    the recorded bits without raising the version, and only the reviewer would catch it. The golden walk should also
    cover the mirrors' arithmetic (D1), the goal's validation (D7) and the distance limit.
  - **Synthesis** (the agent working with the owner, 2026-12-29): **follow the expert's refinement (b')**:
    `RULES_VERSION` is the golden walk's digest, a constant in `rol-sim`, sent in `Hello` and refused as a named
    `RulesMismatch`; the golden walk covers the walking rule, the mirrors' arithmetic (D1), the goal's validation and
    its distance limit (D7). The reason is the plan's own: a written rule holds nothing, a checked one does. With (b) an
    agent can record the new bits and forget the bump; with (b') recording them is the bump. `rol-sim` uses only
    correctly rounded operations, so the digest is the same on the three platforms (the manual CI would show otherwise).
  - **Owner's choice** (2026-12-29): the synthesis: (b'): `RULES_VERSION` is the golden walk's digest, the golden walk
    covering the walking rule, the mirrors' arithmetic, the goal's validation and its distance limit. The owner followed
    the synthesis on every decision.

- **D9. The network conditioner: its model, where it lives and how the owner uses it** (answered 2026-12-29) (PLAN 3's
  tests: "bots with simulated latency, jitter and loss (150 ms, 2%); prediction converges"; CONVENTIONS 11: a test
  advances the tick, never sleeps). Over TCP a loss is not a missing message but a stall (D6).
  - **The model** (sub-choice): **(i)** TCP's: each message delayed by half the round trip plus a seeded jitter (never
    reordered: TCP delivers in order), and with the loss's probability a "lost segment" holding it and every later
    message for a retransmission (for example one round trip plus three ticks, D6's fast retransmit); **(ii)**
    datagrams': messages dropped and reordered, meaningful only with an unreliable channel (D6 (b) or (c)).
  - **The plan's 150 ms** (sub-choice): **(1)** the round trip (75 ms each way: a distant home connection); **(2)** each
    way (a 300 ms round trip). Both can run in tests; the question is which the acceptance criteria name.
  - **Where it lives** (sub-choice): **(x)** in `rol-protocol`, a pure model over an injected time and a seeded
    generator, no socket (CONVENTIONS 4's row gains "a model of a connection's conditions"), used by the client's `net`,
    `rol-bot` and the tests; **(y)** a small crate of its own (CONVENTIONS 4: reused by two crates); **(z)** each of the
    client and the bot its own copy.
  - **How the owner sees it** (sub-choice): **(α)** the client's options (for example `--simulate-latency <ms>`,
    `--simulate-jitter <ms>`, `--simulate-loss <percent>`) wrap `TcpLink` in `net`, and the bot program takes the same;
    **(β)** only the operating system's tools (dummynet on macOS, `tc netem` on Linux), root needed, outside the gate.
  - **Recommendation: (i), (1), (x) and (α)**: the model of the transport we have, the plan's number read as a round
    trip (the harder (2) as an extra test), one model for every user without a new crate, and a window the owner can
    judge without root; (β) stays a documented option for the real thing.
  - **Expert view**: **keep (i), (1), (x) and (α), with three adjustments** (`game-architect`, 2026-12-28): (1) applied
    **both ways**: the upstream (commands) is what causes corrections; (2) the stall's length follows how dense the
    stream is: a round trip plus a few ticks for a dense stream, something like the larger of the minimum timeout and
    about 2 round trips for a sparse one (the clicks); (3) **a flaky-test risk**: determinism needs the bot's clock, and
    the conditioner's in it, to be the test's `ManualClock`, but `rol-bot` may not depend on `rol-infrastructure`, where
    the `Clock` trait lives today, so the spec must say where the bot's injected time comes from (raised as D14). For
    (β), Apple's Network Link Conditioner is an alternative to dummynet (whether it needs root was not verified).
  - **Synthesis** (the agent working with the owner, 2026-12-29): **follow both: (i), (1), (x) and (α), with the
    expert's three adjustments**: applied both ways (the client's commands are what cause corrections); the stall's
    length by the stream's density (a round trip plus a few ticks when dense, the larger of a minimum timeout and about
    two round trips when sparse), as the model's data; and, for the third, a model **pure over the times its caller
    passes** (no clock inside), so the client, the bots and the tests each drive it with their own clock and
    `rol-protocol` gains no clock (D14). The 300 ms round trip (2) as an extra test, not a criterion; (β) documented in
    the pull request.
  - **Owner's choice** (2026-12-29): the synthesis: (i), (1), (x) and (α), with the expert's three adjustments (both
    ways, the stall by the stream's density, a model pure over the times its caller passes). The owner followed the
    synthesis on every decision.

- **D10. What the ~10 KB/s counts, and the crowd it is measured in** (answered 2026-12-29) (PLAN 5, milestone 13's
  expert review; PLAN 1: "up to ~10 KB/s on average in a crowded area").
  - **What it counts** (sub-choice): **(a)** the payload: the messages with their length prefixes, what milestone 13's
    metrics count, measured exactly and deterministically; the wire's estimate reported beside it (IPv4 and TCP headers,
    40 bytes a packet, 52 with timestamps: at 20 packets a second about 1 KB/s); **(b)** the bytes on the wire,
    estimated from the packets written.
  - **The crowd** (sub-choice): **(i)** 50 bots within 100 m of the client; **(ii)** 100; **(iii)** 200. Plus, for the
    area of interest, groups far apart (for example 4 groups 1 km apart) where a client receives only its group's
    traffic.
  - **Recommendation: (a) with (ii)**: the payload is what the code controls and a test can hold; 100 players in view is
    a crowded square for an MMO of 300 to 500 per region; the groups show the area of interest working.
  - **Expert view**: **keep (a) with (ii), reframing the crowd's behavior** (`game-architect`, 2026-12-28): count the
    payload with the wire's estimate beside it; 100 bots in view is right. But bots that change goal every 3.6 s measure
    D1 (b)'s best case: the crowd test should click at a realistic pace (a new goal every 0.5 to 1 s) and record the
    worst case (D12). D1 (i)'s heartbeat costs about 160 to 180 B/s of payload and about 1 KB/s of headers. Move the
    bytes per connection to build step 1, to measure D1 before the area of interest.
  - **Synthesis** (the agent working with the owner, 2026-12-29): **follow the expert: (a) with (ii), the crowd
    clicking at a realistic pace**: the payload counted, the wire's estimate beside it; 100 bots in view each choosing a
    new goal every 0.5 to 1 s, the worst case the criterion holds, the wanderers' best case recorded beside it; the
    bytes per connection measured from build step 1.
  - **Owner's choice** (2026-12-29): the synthesis: (a) with (ii), the crowd choosing a new goal every 0.5 to 1 s, the
    bytes per connection measured from build step 1. The owner followed the synthesis on every decision.

- **D11. The size of the milestone** (answered 2026-12-29) (as milestone 13's D14). The roadmap's entry holds
  prediction, reconciliation, the clock, the conditioner, the replication's rewrite, the area of interest and the
  bandwidth target.
  - **(a) One milestone with a stopping point** after build step 2 (prediction under latency and loss working), where
    the agent asks whether the area of interest and the bandwidth (step 3) stay or become a milestone of their own.
  - **(b) Split now**: milestone 14 is prediction, reconciliation, the clock, the conditioner, the goal's validation and
    the rules' version; a new milestone 15 the replication's rewrite, the area of interest and the bandwidth (the
    roadmap renumbered).
  - **(c) One milestone, no stop.**
  - **Recommendation: (a)**: the parts share the protocol's version 3 and the end-to-end tests; the stop keeps the
    choice open with the numbers in hand.
  - **Expert view**: **keep (a), with the stopping point** (`game-architect`, 2026-12-28): step 1 already rewrites the
    replication as walks, which reconciliation needs. If the owner splits, the area of interest's milestone must come
    **before** combat: monsters without an area of interest would flood every client.
  - **Synthesis** (the agent working with the owner, 2026-12-29): **follow both: (a), the stopping point after build
    step 2.** Where I depart from option (b) as written: it moves the replication's rewrite out too, but prediction
    needs it (the acknowledgement is the own walk event), so it is the wrong cut. If the owner splits at the stop, only
    step 3 (the area of interest, the crowd's bandwidth, the bots' groups) becomes its own milestone, inserted before
    combat. This is the largest milestone so far (14 decisions); the stop keeps the choice open with the numbers in
    hand.
  - **Owner's choice** (2026-12-29): the synthesis: (a), the stopping point after build step 2; a split there moves only
    step 3, before combat. The owner followed the synthesis on every decision.

- **D12. How often a walk may change** (answered 2026-12-29) (raised by the expert review). Every click is a `WalkTo`,
  and the server tells every observer of each `MoveGoalSet` (D1 (b)); the rate limit (30 messages a second with bursts
  of 30) lets 100 players cause about 70 KB/s to each observer at worst.
  - **(a) At most one a tick**: the client sends at most one `WalkTo` a tick (the last click of the tick), and the
    server tells at most one walk a player a tick, taken from the state **after** the tick's commands rather than from
    each `MoveGoalSet`; no design involved.
  - **(b) (a) plus a minimum interval between changes**: a rule of design, which prediction must then follow too.
  - **(c) Nothing**: as today.
  - Whether holding the button walks continuously is a design question for the owner (DESIGN 4 does not say), which
    changes this decision's numbers; not in this milestone's scope unless the owner adds it.
  - **Recommendation** (written after the review): **(a)**: it bounds the worst case without a design rule; (b) only if
    D10's measure asks.
  - **Expert view**: **(a) now, and measure; (b) only if the numbers ask** (`game-architect`, 2026-12-28).
  - **Synthesis** (the agent working with the owner, 2026-12-29): **follow both: (a)**, no design rule now; D10's
    realistic crowd measures it. Holding the button to walk stays a DESIGN question before milestone 15.
  - **Owner's choice** (2026-12-29): the synthesis: (a), at most one walk a tick. The owner followed the synthesis on
    every decision.

- **D13. Where commands wait for their tick** (answered 2026-12-29) (raised by the expert review; D3 (a) holds a command
  until its tick; milestone 13's review left the note "the domain has no `Command` type yet: the infrastructure's inbox
  queues what clients ask ... a domain command (the glossary's, what a replay runs again) may take the inbox's place").
  (a) a **jitter buffer in the infrastructure**, which calls the `Space`'s operations when their tick comes, the domain
  staying synchronous to the tick (it never sees a command's tag); (b) the domain owning a queue of tagged commands (a
  domain `Command`), which would also be the seed of recording the applied commands for replays.
  - **Recommendation** (written after the review): **(a)**: tags and lateness are network concerns; recording commands
    for replays waits for a need.
  - **Expert view**: **(a)**: a jitter buffer in the infrastructure calling the `Space`'s operations at the tick; the
    domain stays synchronous to the tick; recording the applied commands for replays is deferred; the spec must say so
    explicitly (`game-architect`, 2026-12-28).
  - **Synthesis** (the agent working with the owner, 2026-12-29): **follow both: (a), a jitter buffer in the
    infrastructure** calling the `Space`'s operations at their tick, the domain never seeing a tag, written explicitly
    in the scope; recording the applied commands for replays deferred (milestone 33's note). The glossary's `Command`
    stays `rol-sim`'s.
  - **Owner's choice** (2026-12-29): the synthesis: (a), a jitter buffer in the infrastructure. The owner followed the
    synthesis on every decision.

- **D14. The bots' ground and clock** (answered 2026-12-29) (raised by the expert review; required by D4 (x)). A
  predicting bot needs the ground (today a bot reads none) and a clock the tests can drive (D3, D9), while `rol-bot` may
  not depend on `rol-infrastructure`, where the `Clock` trait and `ManualClock` live.
  - **The ground**: **(a)** the bot program loads the region's core heights once, shared by all its bots, as the server
    does (about 258 MiB for the 8 km region; `rol-world`'s function), the tests handing the bots their small test
    region; **(b)** each bot loads only the cells around it (milestone 13's D4 (b), `rol_world::Ground` over rings).
  - **The clock**: **(i)** a small clock trait in `rol-bot`, the end-to-end test adapting its `ManualClock` to it;
    **(ii)** the trait moved to a crate both can use (`rol-protocol`, or `rol-sim` next to the tick), the server's and
    the bots' clocks one trait.
  - **Recommendation** (written after the review): **(a) with (i)**: the server's loading reused, one copy per process;
    the trait where its only new user is, without widening another crate's role.
  - **Expert view**: the ground loaded once per bot program and shared between its bots, as the server does; the tests
    hand over the test region; where the bots' clock trait lives, `rol-protocol` or `rol-bot` itself, is left to the
    owner (`game-architect`, 2026-12-28).
  - **Synthesis** (the agent working with the owner, 2026-12-29): **follow the drafter: (a) with (i)**: the ground
    loaded once per bot program and shared by its bots (the tests hand over their small region); the clock a small trait
    in `rol-bot`, which the end-to-end test implements over its `ManualClock`. Of the expert's two places, `rol-bot`:
    `rol-protocol` holds messages and pure functions over bytes, and a clock trait with a system clock behind it is not
    that (nor can `rol-sim` hold one: no system clock in the rules). With D9's conditioner taking times rather than a
    clock, nothing else needs the trait; unifying it with the server's later is a move of a few lines.
  - **Owner's choice** (2026-12-29): the synthesis: (a) with (i), the ground loaded once per bot program, a clock trait
    in `rol-bot`. The owner followed the synthesis on every decision.

## Acceptance criteria

- Every client and server message of version 3 encodes and decodes to itself, each variant at its limits, and the
  preamble and fixed messages encode to the bytes recorded in the test, recorded again on purpose for version 3.
  `[check: rol-protocol every_message_round_trips and messages_encode_to_their_recorded_bytes]`
- The decoder still never panics on random or mutated input, the new messages included. `[check: rol-protocol
  decoding_arbitrary_bytes_never_panics]`
- `RULES_VERSION` is the golden walk's digest: the golden walk (the walking rule, the mirrors' arithmetic, the goal's
  validation and its distance limit) matches it, so changing a rule fails the test, showing the new digest to record
  (D8 (b')). `[check: rol-sim the_golden_walk_matches_the_rules_version]`
- A client of other rules is refused with a named reason (D8). `[check: rol-infrastructure
  a_client_of_other_rules_is_refused]`
- The server refuses a goal without ground and one beyond the maximum distance, each a named denial with its exact
  events; a goal on steep ground is accepted and the walk stops at its foot (D7 (b) with (i)); the client predicts the
  same verdict on the same ground. `[check: rol-server walking_to_a_goal_without_ground_is_denied,
  walking_beyond_the_maximum_distance_is_denied and walking_toward_steep_ground_stops_at_its_foot, and rol-client
  the_client_refuses_the_goals_the_server_refuses]`
- A command tagged for a tick to come waits in the jitter buffer and applies at that tick; a late one at the next tick,
  its acknowledgement naming it; one tagged beyond the window is refused with its named reason, the connection kept;
  one absurdly far ahead disconnects (D3 (2)). `[check: rol-infrastructure a_command_applies_at_its_tick,
  a_late_command_applies_at_the_next_tick, a_command_too_far_ahead_is_refused and
  a_command_absurdly_far_ahead_disconnects]`
- The server answers a ping from the connection's task with its tick and how far into it it is (D3). `[check:
  rol-infrastructure a_ping_is_answered_with_the_servers_tick]`
- The client's clock converges on the server's tick plus its lead under the conditioner's latency and jitter (its
  estimate filtered by the lowest round trip of a window), follows a drift by running a few percent fast or slow within
  its window, and snaps to the server's tick after a stall beyond it or beyond the fixed step's cap (D3 (iii)).
  `[check: rol-client the_clock_runs_ahead_of_the_server_by_its_lead, the_clock_follows_a_drift and
  a_stall_resynchronizes_the_clock]`
- A click moves the own character within two ticks, whatever the latency (milestone 6's note: the click-to-movement
  latency measured). `[check: rol-client a_click_moves_the_own_character_at_once]`
- Reconciliation: when every command arrives in time the prediction equals the server's word bit for bit and nothing is
  corrected; a late command or a refused goal is corrected, and the replay from the server's state ends where the
  server ends; a difference within the tolerance (1 mm) is not counted as a correction (D4 (2)). `[check: rol-sim
  a_prediction_in_time_is_never_corrected, a_late_command_is_replayed_from_the_servers_state and
  a_difference_within_the_tolerance_is_not_a_correction]`
- A correction is smoothed: the drawn character's offset decays over about 100 to 200 ms, one beyond the snapping
  threshold snaps, and only the drawn position moves (the predicted state and the streaming's center do not) (D4 (ii)).
  `[check: rol-client a_correction_is_smoothed_and_a_large_one_snaps]`
- Prediction never steps onto ground the client has not loaded: there the own character follows the server's walk
  (D4 (α)). `[check: rol-client prediction_holds_at_unloaded_ground]`
- A teleport of the own player is never predicted: it drops the pending commands older than it and restarts the
  prediction at the server's position, without flying. `[check: rol-sim a_teleport_drops_the_pending_commands and
  rol-client a_teleport_of_the_own_player_resets_the_prediction]`
- At most one `WalkTo` leaves the client a tick, and the server tells at most one walk a player a tick (D12 (a)).
  `[check: rol-client at_most_one_walk_to_a_tick and rol-infrastructure at_most_one_walk_is_told_a_tick]`
- The end-to-end test under loss reports D6's measure (the 99th percentile of events' lateness beyond the mirrors'
  delay, the corrections a minute), and the pull request records it. `[check: rol-infrastructure
  the_test_under_loss_reports_lateness_and_corrections]`
- The overlay's network line shows the round trip, the corrections, the players in view and the bytes in and out per
  second; the server's metrics line shows the bytes per client. `[check: rol-client
  the_overlay_shows_the_network_numbers and rol-infrastructure the_metrics_line_shows_the_bytes_per_client]`
- A remote mirror follows its walk exactly where the server's walk puts it at the drawn tick (the clock's estimate minus
  the mirrors' delay; the same arithmetic, iterated tick by tick); it keeps walking through a stall; a stop arriving
  late is corrected; a teleport is never flown across (D1 (b) with (ii)). `[check: rol-sim
  the_walks_arithmetic_matches_the_servers_step, and rol-client a_remote_walk_is_drawn_as_the_server_walks_it,
  a_mirror_keeps_walking_through_a_stall, a_late_stop_is_corrected and a_teleported_mirror_does_not_fly]`
- Bots behind the conditioner (150 ms of round trip, jitter and 2% of loss, both ways, seeded, on the test clock)
  predict their own walks and end exactly where the server puts them; every correction is explained by a late command;
  each sees the others' walks end where the server ends them. The same at a 300 ms round trip. `[check:
  rol-infrastructure predicting_bots_converge_under_latency_and_loss and
  predicting_bots_converge_at_a_long_round_trip]`
- The conditioner delays, jitters and stalls as its model of TCP says (in order, a stall's length by the stream's
  density), the same seed giving the same schedule. `[check: rol-protocol the_conditioner_follows_its_model]`
- The spatial index finds exactly the players a full scan finds, as players move, enter, leave and teleport (D2).
  `[check: rol-server the_spatial_index_finds_what_a_full_scan_finds]`
- The area of interest: a player beyond it is never sent; one coming within R = 150 m is described in full, one going
  beyond R + h (h = 20 m) is told gone, a teleport moves it between sets in one tick, the own player is always in view.
  `[check: rol-infrastructure players_beyond_the_area_of_interest_are_not_sent, the_area_of_interest_has_hysteresis and
  a_teleport_changes_who_sees_a_player]`
- With 100 bots in view each choosing a new goal every 0.5 to 1 s, on the test clock, each client receives at most 10
  KB/s of payload (the messages with their length prefixes), and a client in one of several groups far apart receives
  only its group's traffic (D10). `[check: rol-infrastructure a_crowd_stays_under_the_bandwidth_target and
  far_groups_are_not_sent]`
- The client's frame never waits for the network, the conditioner included. `[check: rol-client
  the_frame_never_waits_for_the_network]`
- The own character predicted ahead of the server is drawn where the prediction puts it: a capture fed scripted messages
  by a slow scripted link shows the capsule walking before the server's word arrives. `[accept:
  acceptance_own_character_moves_before_the_server_answers]`
- A remote player is drawn where the server puts it (milestone 13's test, its scripted messages rewritten for D1 by
  design). `[accept: acceptance_remote_player_is_drawn_where_the_server_puts_it]`
- Without `--connect` the client behaves as before: milestones 3 to 12's acceptance tests pass unchanged: `[accept:
  acceptance_capture_is_the_same_every_run]`, `[accept: acceptance_axes_are_drawn]`, `[accept:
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
- The architecture holds with this milestone's rows (D4's `rol-bot` on `rol-sim`, D9's `rol-protocol`, D2's module of
  `rol-server` in its layer); `rol-server` still knows no protocol or network. `[check: cargo xtask arch]`
- `cargo xtask check` passes on macOS, Windows and Linux lints. `[check]`
- `cargo xtask deny` passes when the milestone ends, its result in the pull request. `[owner]`
- Through the conditioner at 150 ms of round trip, jitter and 2% of loss, a click walks the own capsule at once;
  corrections are rare (about what D6's measure in the end-to-end test predicts) and, when they come, smooth (D4).
  `[owner]`
- A second window, through the same conditioner, sees that walk smoothly, starting and stopping where the first window's
  capsule does. `[owner]`
- With bots in groups far apart, the window shows only the group around the own character; walking to another group, its
  players appear at about R and the previous ones go beyond R + h (D2), the debug key drawing the circle. `[owner]`
- With 100 bots from the bot program around the own character, the overlay's bytes received per second stay under the
  target. `[owner]`
- Remote players between 80 and 150 m stand on the drawn ground, neither floating nor sinking visibly (milestone 8's
  note). `[owner]`

## Tests

`cargo xtask check` (no GPU):

- **`rol-protocol`**: round trips and recorded bytes of version 3 (changed by design: the version and the messages
  change); the seeded fuzzing over the new messages; the conditioner's model (D9: delays, jitter, stalls in order and
  their length by the stream's density, both ways, the same seed the same schedule).
- **`rol-sim`**: the golden walk's digest against `RULES_VERSION` (D8 (b')); the goal's check and its maximum distance
  (D7); the prediction core (D4 (x): commands kept by tick, a replay from an authoritative state, no correction when in
  time, the correction of a late command, the tolerance of 1 mm, a teleport dropping the pending commands, the
  determinism of replays); the walk's arithmetic shared with remote mirrors (D1 (b): equal bits to `Movement::step` on
  flat and uneven ground).
- **`rol-server`**: `walk_to`'s new denials with their exact events (D7: no ground, beyond the maximum distance; steep
  ground accepted, the walk stopping at its foot); the walk's events (D1: started, stopped short, arrived implied) with
  exact events; the spatial index against a full scan (D2), its updates as players move, enter, leave and teleport; the
  determinism test extended to the new operations; the module's layer.
- **`rol-infrastructure`**: commands at their tick through the jitter buffer (in time, late, beyond the window refused,
  absurdly far disconnected; their acknowledgements); the pings answered by the connection's task; the area of interest
  (never sent beyond it, its hysteresis, a teleport, the own player, the description of a player coming into view); the
  replication's messages per tick for a connection; the bandwidth of a crowd clicking every 0.5 to 1 s on the test clock
  and the far groups (D10); end-to-end: predicting bots behind the conditioner converging (at 150 ms and at 300 ms of
  round trip), D6's measure reported, the rules' refusal. **Changed by design** where D1 changes what bots observe
  (planner review): `two_bots_see_each_other_walk` (walks instead of states, the same positions bit for bit);
  `a_client_that_does_not_read_is_disconnected` (driven today by the state sent every tick: under D1 (b) with (ii)
  nothing is sent every tick, so the queue is filled another way);
  `the_tick_loop_catches_up_at_most_five_ticks_after_a_stall` (asserts on the states' `last_tick` and `out_of_order`);
  `a_game_masters_teleport_reaches_everyone_and_others_are_refused` (reads the states' history at the teleport's tick);
  the harness's pacing of ticks on `last_tick`.
- **`rol-bot`**: its prediction through the shared core (D4 (x)); its ground, the region loaded once per program and
  shared by its bots, and its own clock trait (D14 (a), (i)); its conditioner; its groups placed by its options.
  **Changed by design** under D1 (b): `Observed`'s `history`, `last_tick` and `out_of_order`, and the wander loop
  waiting on `last_tick` and `own_position`.
- **`rol-client`**: the clock (lead, drift within its window, a snap outside it, resync); a click moving the own
  character at once; the goal refused as the server refuses it; corrections smoothed, a large one snapping, only the
  drawn position moving; prediction holding at unloaded ground; remote mirrors following walks at the clock's estimate
  minus their delay (D1), through a stall, a late stop, a teleport; the conditioner around the link never making the
  frame wait; the overlay's line; the debug key; the command line's new options. **Changed by design**: milestone 13's
  mirror tests where D1 replaces per-tick states (`a_mirror_is_drawn_between_the_states_around_its_delay`,
  `a_drifting_playback_snaps_back`, `state_of_an_unannounced_player_is_ignored` rewritten for D1's messages, their
  intent kept), and `the_own_character_follows_the_servers_states` (the own character is predicted now),
  `the_own_mirror_is_the_streaming_center` (the center becomes the predicted position),
  `the_servers_events_change_the_mirrors` and `the_goal_marker_goes_when_the_own_player_stops` (D1's messages).
- **Changed by design elsewhere** (planner review): `rol-server`'s `walking_sets_the_move_goal_and_records_it` (by D12
  (a), which walks are told) and `walking_is_denied_to_an_unknown_player_or_outside_the_region` (D7); `rol-protocol`'s
  handshake tests `the_client_opens_with_its_preamble_and_hello` and `every_refusal_is_named` (D8 (b')).
- **`xtask`**: the changed architecture rows and module layers, their violations reported.

`cargo xtask accept` (GPU): every existing acceptance test, offline and unchanged;
`acceptance_remote_player_is_drawn_where_the_server_puts_it` with its scripted messages rewritten for D1 (by design);
`acceptance_own_character_moves_before_the_server_answers` (new).

## New concepts

To explain to the owner in Portuguese in the pull request:

- **Client-side prediction**: the client runs the same rule as the server on its own commands so the click answers at
  once; why only the own character is predicted.
- **Reconciliation**: the server's word about a past tick, **rewinding** to it and **replaying** the commands it has not
  acknowledged yet; why equal rules and equal ground make it usually a no-op; **smoothing** a correction.
- **Clock synchronization**: the round trip, the one-way estimate, the client **running ahead** of the server so its
  commands arrive in time, the server **holding** early commands (a small jitter buffer); "you see yourself in the
  future and the others in the past".
- **Snapshots versus walk events** (dead reckoning in its exact form): sending state versus sending intent and letting
  every client compute it; what each costs in bytes and in robustness.
- **Interest management** (the area of interest): why a server never sends everything to everyone, a uniform grid as a
  spatial index, hysteresis at the edge.
- **Quantization** and **delta compression**: fewer bits per number, sending only what changed, why quantizing on both
  sides would keep prediction exact, and why walk events make them unnecessary here (exact `f32` in a few messages, D5).
- **Bandwidth budgets**: payload versus the bytes on the wire, headers per packet, measuring per client.
- **A network conditioner**: latency, jitter and loss; why loss over TCP is a stall (head-of-line blocking seen) and
  over UDP a gap; seeded, deterministic network tests.
- **Versioning the rules**: a golden test that fails when behavior changes, and a version both sides compare.

## Notes for the plan

- *For milestone 15*: monsters walk with D1's messages (a walk retold when a chase re-paths, the rate bounded by the
  server); the spatial index of D2 answers who a monster notices and whom an area skill reaches; **lag compensation**
  (judging a hit against where the attacker saw the target, D3's clocks give the ticks); targeting a remote mirror drawn
  in the past.
- *For milestone 16*: with walks, a remote character's facing follows its walk's direction for free; `yaw` returns to
  the protocol only for turning in place.
- *For milestone 17 (effects)*: effects as compact reliable events (PLAN 3), counted against D10's budget.
- *For milestone 30*: the unreliable channel and encryption together, since D6 keeps TCP (`renet` with
  `renet_netcode`'s connect tokens fit a login service), if combat's events and D6's measure ask; reconnecting.
- *For milestone 33*: the load test reads the bytes per client and the area of interest's cost with 300 to 500 bots; an
  adaptive interpolation delay if the owner's walk under the conditioner shows stutter.
- *Research and polish*: the terrain morph's offset under remote players beyond 80 m, if the owner's walk shows it
  (milestone 8's note).
- *Open questions raised by the expert review* (for PLAN 5): **mirrors in the present (a delay of 0) or in the past, and
  whether lag compensation is needed** (milestone 15: with exact walks, drawing the others at the server's estimated
  tick may spare most of it in a click-to-target game); **holding the button to walk** (DESIGN, before milestone 15; it
  changes D12 and the bandwidth); **the area of interest's cadence and the query's cost with 500 players** (milestone
  33: every 4 or 5 ticks is enough with 20 m of hysteresis, teleports immediate).
- *Notes from the expert review*: milestone 15's monsters retell walks at a bounded rate, closing to range becomes a
  walk to a point, and D6 reopens if combat's events show head-of-line blocking; milestone 18's speed buffs retell the
  walk with the new speed; milestone 33: a variable-length length prefix (3 bytes a message saved) only if bandwidth
  asks, a journal of applied commands for replays, the bytes per connection in the exported metrics; if D11 splits the
  milestone, the area of interest comes before combat.
