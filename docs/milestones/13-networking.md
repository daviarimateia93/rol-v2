# Milestone 13: Networking

Status: Done (2026-12-28, PR #28)

## Goal

The game gets its server. The owner starts it (`cargo xtask server`), opens two client windows connected to it, clicks
on the ground in one of them and sees the capsule walk in **both**: the server decides where every character stands,
and each client draws the other players between the server's states. A bot program connects windowless players that
walk around the spawn on their own, so the owner sees twenty capsules wander in the window, and the same bots run the
first **end-to-end test** in `cargo xtask check`: a real server, real sockets, two bots that see each other walk. The
handshake refuses a client of another protocol version or another cooked region; the server logs its tick time and its
players; a game master can teleport and kick. Without a server the client works as today (D6), so captures, the
acceptance tests and the stress scene do not change.

## Scope

This spec was written against `origin/main` at `1795924` (the milestone 12 spec merged) and milestone 12 as built
(pull request #26, its `docs/PLAN.md`, where this milestone's roadmap entry and the notes for it live, read at
`0359eab`); milestone 12 has since been merged (`c0a2089`) and changed the renderer only, nothing this spec builds on.
What exists:

- **`rol-protocol`** is a skeleton: `serde` only, `PROTOCOL_VERSION = 1`, `ClientMessage::Hello { protocol_version,
  name }` and `MoveInput { sequence, direction_x, direction_z }` (a direction, not the plan's move goal),
  `ServerMessage::Welcome`, `Rejected { ProtocolMismatch | ServerFull }` and `Snapshot { tick, entities }` of
  `EntityState { id, position, yaw }`; no codec ("deliberately not chosen yet"). The client only logs the version.
- **`rol-sim`**: the `Tick` (50 ms, 20 per second), `Movement` (a position on the ground, a `move_goal`, a speed;
  `walk_to`, `step` on any `rol_world::Ground`), `Command { tick, order: Order::WalkTo }` and `Simulation`, a harness of
  one character whose documentation says it is **not** the server's `Space`, whose aggregates "will call the same
  rules". Floating point limited to `+ - * /` and `sqrt`, so client and server agree in practice (CONVENTIONS 6 still
  promises nothing across platforms).
- **`rol-world`**: the `RegionManifest` (its `source` stamp a stable hash of the terrain generator's version, the
  scatter rules' version and the seed), `Cell::decode` with `Sections::GROUND` (no splat, no props: the server's
  reading, milestone 9's note), `Cell::heightmap` building a `Heightmap` with two copies of the heights (the 257 x 257
  core and the 259 x 259 bordered heights, the border serving only `sample_normal`), `LoadedCells` answering the
  `Ground` queries over the cells in memory, the region's grid, the cell and manifest encoders. The cooked region lives
  in `target/cooked/region/` (32 x 32 cells, 8 km), written by `cargo xtask cook`.
- **The client**: `scene::Character` owns a `rol_sim::Simulation` and runs it **as the authority of a single player**
  (its documentation: "the seed of milestone 13's mirror"), keeps its last two states and draws the capsule between
  them; `app::fixed_step` steps it at 20 ticks per second from an integer `Duration` accumulator, at most
  `MAX_TICKS_PER_FRAME = 5` per frame (the excess dropped and logged); `app::session` wires a click to
  `Character::walk_to`, the ticks, the placement and the chase camera; the streaming center is the character; captures,
  the acceptance tests and the stress scene place it with `Character::spawn_at`. Its layers already list a planned
  `net` module in layer 1 (`crates/xtask/src/module_layers.rs`), and CONVENTIONS 7.1 names `Mirror` "the client's visual
  copy of a server entity, from milestone 13".
- **`xtask`**: architecture rules already written for the crates to come (`rol-server` may not depend on the renderer,
  `rol-protocol`, `rol-infrastructure`, `tokio`, `quinn`, `rusqlite`, `sqlx`; `rol-infrastructure` not on the
  renderer); module layer rules for `rol-client` only; the cross-target clippy (`--workspace --all-targets --target`)
  lints Linux and Windows from the Mac, which **a build script compiling C or C++ breaks** (milestone 9, D4).
- **The lock**: `tokio` 1.54.1 is listed only for WebAssembly (`wasm-bindgen-futures` under wgpu and winit) and never
  compiled for our targets; `serde` 1.0.230, `log` 0.4.35, `env_logger` 0.11.13, `thiserror` 2.0.21, `bytes` are there.

The notes this milestone starts from (its roadmap entry): the server reads the same cell files with
`Sections::GROUND`; **a missing or bad cell is a fatal error on the server**, never flat ground; a GM teleport waits for
the destination's ring, as the client's startup does (with D4 the whole region is loaded at startup, so it never waits);
`cargo-deny` comes with the server's dependencies (milestone 9, D15 (b)). The open questions of PLAN section 5 due at
milestone 13 are answered here: the codec and the transport (D1, D2), the async runtime (D3), whether the server loads a
whole region (D4), structured logs and server metrics (D10), the layers of `rol-server`'s modules (D11) and
`cargo-deny` (D13). Two topics the owner chose on 2026-12-24 to leave out of the plan until this spec are answered too:
**the server's tick when it overruns its 50 ms** and measuring its budget (D5), and **the client's `Character` owning a
`Simulation`**, provisional until the client mirrors the server (D6).

Where the code goes (CONVENTIONS 4 and 7.1):

- **`rol-protocol`**: the messages (rewritten, version 2), the preamble (D15), their encoding with `postcard` and their
  length prefixes (D2), the accumulator turning received bytes into messages and the handshake's checks (D3), all as
  pure functions over bytes, shared by the server, the bot and the client; no socket, no rule.
- **`rol-server`** (new, a library): the domain (CONVENTIONS 5): the `Space`, the `Player` aggregate and its factory,
  domain events, denials, the GM operations; time injected as ticks; depends on `rol-sim` and `rol-world` only; its
  modules in layers (D11) checked by `cargo xtask arch`.
- **`rol-infrastructure`** (new, the server executable and a library for its tests): reading the cooked region (D4),
  the listener and the connections on `tokio` (D1, D3), translating messages into commands and domain events and state
  into messages, the limits on what a client sends (D8, D18), the tick loop (D5), logs, metrics and configuration
  (D10), the GM console and the GM message (D9).
- **`rol-bot`** (new, D12): a client without a window, on `tokio`, a library for the end-to-end tests and a program for
  the owner; depends on `rol-protocol` and `rol-world` (the manifest's data hash), never on `rol-server`,
  `rol-infrastructure` or the renderer.
- **`rol-client`**: `net` (layer 1): the connection on two threads of its own (one reads, one writes; no `tokio`), the
  only module that knows sockets, behind the seam of scope item 5; `scene` (layer 3): the remote players' **mirrors**
  and the own character by D6; `app` (layer 4): `--connect` and `--name`, the wiring, the overlay's line;
  `debug::stats`: the connection's numbers.
- **`xtask`**: `cargo xtask server` (cooks what is stale, then starts the server, as `cargo xtask run` does for the
  client), the new crates' architecture rules, `rol-server`'s module layers, `cargo-deny`'s licenses, bans and sources
  in `cargo xtask check` and its advisories in `cargo xtask deny` (D13).

Changed together (CONVENTIONS 15): CONVENTIONS 3 (`cargo-deny` in the check's row, `cargo xtask deny` a row of its
own), 4 (`rol-protocol` may depend on `serde` and `postcard`; a row for `rol-bot`, depending on `rol-protocol`,
`rol-world` and `tokio`, never on `rol-server`, `rol-infrastructure` or the renderer; `tokio` in `rol-client`'s "never"
column and in `rol-infrastructure`'s dependencies), 5.1 (the layers' roles by D11), 7 and 7.1 (`net` and the mirrors
become real; the offline mode as a deliberate exception by D6), 11 (the end-to-end test exists) and 14 (the glossary,
below); the checks in `crates/xtask`; `deny.toml`; `.github/workflows/check.yml` (installing `cargo-deny`); `CLAUDE.md`
where it summarizes them (planner review). CONVENTIONS 10 (logs through `log`) and 12 (`=` for a wire protocol, which
`postcard` follows) stay as they are.

**Names** (glossary and CONVENTIONS 7.1, rule 6): the client's `Session` is one run of its frame loop, so a server's
link with one client is a **`Connection`**, never a session; the client's copy of a remote player is a **`Mirror`**; the
offline stand-in for the server keeps a name of its own role (for example `OfflineCharacter`, D6), never `Mirror`; what
travels on the network is a **message**, its length prefix part of the codec, and "frame" means only the render frame
(D16); the domain's **`Space`**, **`Player`**, **domain event**, **denial**, **game master**, **command**, **tick** and
**`move_goal`** are the glossary's. New glossary entries: **bot** (a client without a window driven by code, for tests
and load), **data hash** (what the handshake compares besides the protocol version: the region manifest's `source`
stamp, D8) and **preamble** (the fixed bytes before the first message, D15).

1. **The protocol, version 2** (`rol-protocol`, D2, D15, D16, D17). A connection opens with a **preamble** in a layout
   that never changes: magic bytes and `PROTOCOL_VERSION` as a little-endian `u32`, from the client; the server answers
   a mismatched version in a fixed layout too, and drops a connection whose magic bytes are wrong without answering.
   Then messages. Client to server: `Hello { data_hash, name }`; `WalkTo { x, z }`, the `move_goal` (movement as intent,
   PLAN 2), applied by the server at its next tick (no tick tag: milestone 14's prediction adds the client's);
   `GameMaster(GameMasterOrder)` (D9: teleport oneself to a point); `KeepAlive`, sent when a client has sent nothing for
   a while, for D8's idle limit. Server to client: `Welcome { player id, tick, the players present }`;
   `Rejected { reason }` (`DataMismatch`, `ServerFull`, `NameTaken`, `InvalidName`); `PlayerEntered { id, name,
   position }`; `PlayerLeft { id }`; `PlayerTeleported { id, position, tick }` (D17); the state (D7: `tick`, each
   player's id and position); `Disconnected { reason }` before the server closes a connection it refuses (a kick, a
   broken limit). Positions as `f32` meters (quantization is milestone 14's). `MoveInput` and `yaw` go (facing starts
   with the character, milestone 16). Each message encoded by `postcard` 1.2.0 (`=1.2.0`, `default-features = false`
   with `alloc`) behind a **length prefix**; a length over the limit of D8 is refused before the message is read, and
   a message is decoded with `take_from_bytes`, refused if bytes remain. Every message round-trips; a few fixed
   messages are compared with bytes recorded in the test (a `postcard` update that changes the format fails); the
   decoder is fuzzed by a seeded generator in a normal test (D2 (i): random bytes and valid messages mutated, thousands
   of cases, deterministic): it returns a message or an error, never panics, and a declared length larger than the bytes
   left is refused. The accumulator (bytes in, whole messages out, across any split of the reads) and the handshake's
   checks live here, shared by the server, the bot and the client (D3).
2. **The domain** (`rol-server`, CONVENTIONS 5). A **`Space`** owns its players by id (a `BTreeMap`, so every walk over
   them has one order), its ground (D4, through `rol_world::Ground`) and its tick, and orchestrates every operation:
   `enter` (a `Result<PlayerId, EnterDenial>`: the space full, the name invalid or taken regardless of case, D8),
   `walk_to` (`WalkToDenial`: an unknown player, a goal outside the region), `leave`, the GM operation `teleport`
   (`TeleportDenial`: an unknown player, no ground or no walkable ground there; D9), and `step`, one tick: the commands
   received for it applied in arrival order, then every player's `Movement` stepped by `rol-sim` on the ground. The
   **`Player`** aggregate holds its id, its name and its `Movement`, its fields private, its operations meaningful
   (CONVENTIONS 5.2 and 5.3); a **`PlayerFactory`** is the infrastructure's only way to make one (5.10), standing at the
   spawn point (D8 (α): every player at the same point, today's (9, 13), a constant of the domain until regions
   describe it). A player's name: 1 to 24 bytes of ASCII letters, digits, `_` and `-` (D8). Operations record **domain
   events** (`PlayerEntered`, `PlayerLeft`, `MoveGoalSet`, `PlayerTeleported`...), drained by the infrastructure after
   each tick; the players' positions are read for the state (D7). Player ids come from a counter that only goes up and
   are never reused (as milestone 7's ids), so a late `PlayerLeft` never reaches another player. No clock, no IO, no
   `HashMap` iteration where order matters, a determinism test (CONVENTIONS 6). Its modules in layers (D11 (c)):
   CONVENTIONS 5.1 describes the layers by role, bottom up (ids and value types, rule contexts, aggregates, the `Space`
   on top), and the check holds the modules this milestone builds (for example `id`, `player`, `space`).
3. **The server** (`rol-infrastructure`). At startup, before taking any connection: the configuration (D10 (α):
   command-line options with defaults: the address, `127.0.0.1` by default (D18); the cooked root; the capacity, 500;
   the game masters' names, none by default (D9); the limits of D8 and D18), then the cooked region's manifest and
   **every cell** (D4 (a)), found as the client finds them, decoded with `Sections::GROUND` and kept as their **core
   heights only** (a small function in `rol-world`, about 258 MiB for the 8 km region, the ground queries identical bit
   for bit to the client's, a test); the region missing or of another version fails naming `cargo xtask cook`, and any
   bad cell fails the startup naming its file. Then the listener and the connections as `tokio` tasks (the runtime built
   with `Builder`, no `macros`; D3), and the tick loop (D5) on a `std::thread` of its own, the only owner of the
   `Space`; the network tasks never touch it and talk to it through channels. Each connection: the preamble, then a
   handshake (`Hello` within a time limit, the data hash compared, the name checked; `Rejected` then closed on a
   refusal), then playing. **Every message is validated** (its length, its decoding, whether it is allowed in the
   connection's state, D8's rate; a `GameMaster` message only from a name the configuration lists); anything else
   disconnects with a log line naming the connection and the reason (CONVENTIONS 10). Translation, at the boundary only
   (PLAN 2): messages become domain commands queued for the next tick; after each tick the domain events and the state
   become messages: `Welcome` to the newcomer, `PlayerEntered`, `PlayerLeft` and `PlayerTeleported` to everyone else,
   the state to everyone (no area of interest yet: milestone 14), the state encoded once per tick and its bytes shared
   by the connections. Each connection sends through **a seam with two ways to send** (D1): reliable events, and the
   state where the newest wins, both reliable over TCP (`set_nodelay`), so milestone 14 can move the state to another
   channel without touching the call sites. The limits (D8, D18, each a configuration value with a default): the
   space's capacity; a message's maximum length from a client (for example 1 KiB); a rate (for example 30 messages a
   second averaged over a second, a burst allowed); the handshake's time limit (for example 5 s) and an idle limit (for
   example 30 s without a message); **a bounded outgoing queue** per connection (in bytes, for example 64 KiB), a client
   that does not drain it disconnected and logged; **a cap on open connections counting those still in the handshake**
   (for example the capacity plus 32). A closed connection makes its player leave at the next tick. The tick loop
   (D5 (b)): a **scheduler as a pure function** (given the instant from an injected monotonic clock, how many ticks to
   run, at most 5 back to back, and how many to drop), the thread a thin wrapper over it, so tests drive it tick by tick
   (CONVENTIONS 11: a test never sleeps waiting for the clock); in a catch-up the state goes out after every tick run.
4. **The bot** (`rol-bot`, D12): connects, sends the preamble and `Hello` with a name and the data hash, and walks to
   goals drawn by its own seeded generator (no `rand`) within a radius of the spawn, a new one when it arrives or
   stops; it never checks the ground (the server's rule decides, and the spawn's flat area covers the radius); it sends
   `KeepAlive` when idle; it keeps what it was told (the players, their last positions, the state's ticks, teleports)
   for the tests to assert on. A program for the owner: `--server <address>`, `--count <n>`, `--seed`; it reads the
   region manifest through `rol-world` for the data hash, found as the client finds the cooked region (the end-to-end
   test passes the hash directly).
5. **The client online** (`net`, `scene`, `app`, D6 (a) with (i)). With `--connect <address>` and `--name <name>`
   (required with `--connect`, so two windows never collide on a name) the client connects before the first frame
   (startup may block, CONVENTIONS 9), sends the preamble and `Hello`, waits for `Welcome` or a refusal within a time
   limit (a refusal or a silent server fails the startup naming the reason), and the spawn and the first ring of cells
   come from the server's position. Then **two threads**, one reading messages into a channel (through `rol-protocol`'s
   accumulator) and one writing what the frame thread queues (`TcpStream::try_clone`); the frame thread drains the
   channel in the input phase and **never waits** for the network (a test, as
   `the_windows_frame_never_waits_for_a_load`). A click sends `WalkTo`; the `move_goal`'s marker comes from the local
   click. **Every character online is a mirror** (`scene::mirror`), the own one included (D6 (a)): a capsule drawn
   between the server's states **2 ticks (100 ms) behind the newest** (D7 (i)), held by the client's fixed step; when
   the playback leaves a window around "newest minus 2 ticks" (a constant the tests pin, for example one tick either
   way) it snaps back to it (D7 (1)); a `PlayerTeleported` drops the mirror's states before its tick and starts again
   there, never interpolating across the jump (D17); state for an id not announced by `PlayerEntered` is ignored (D7).
   A mirror stands at the ground's height where the client has the ground (as `Character::place` does), at the
   server's height elsewhere; it appears with `PlayerEntered` and goes with `PlayerLeft`. The own character starts
   moving about one tick plus the interpolation delay after the click: the latency milestone 14 removes. A lost
   connection is logged and shown in the overlay; the world stays drawn, the characters stand still, no reconnection.
   The network is reached through **a seam** in `net` (a connection the session reads messages from and writes to), so
   tests and captures can feed it scripted messages: the client may not start a real server (CONVENTIONS 4), and the
   acceptance test of a remote player needs one. **Without `--connect`** the client runs offline as today (D6 (i)): the
   local `Simulation` stands in for the authority, its type renamed for that role (for example `OfflineCharacter`), so
   captures, the acceptance tests and the stress scene do not change; the pull request records offline as a deliberate
   exception to PLAN 2 and CONVENTIONS 7 ("the client does not decide rules"), for captures, the acceptance tests and
   the stress scene only, ending when captures are fed through the seam. The `T` debug key (D9 (iii)) sends
   `GameMaster` to teleport the own character to the ground under the mouse (within the loaded cells; a name not listed
   is disconnected by the server, which logs it). The overlay's line: the server's address and the connection's state,
   the server's tick, the players, bytes in and out per second. The streaming center and the chase camera follow the
   own character, as today.
6. **The end-to-end test** (`cargo xtask check`, no GPU): the server in the test's process on `127.0.0.1:0` with a
   test clock and a small region built in the test with `rol-world`'s encoder (no `target/cooked`, no `rol-assets`),
   two bots: both welcomed and told about each other; one walks to a goal and, after enough ticks, both see it
   **exactly** where `rol-sim` puts it (the same walk run alone, compared bit for bit), the other having seen its
   positions tick by tick in order; one leaves and the other is told. Plus: a wrong preamble dropped, a client of
   another protocol version (whose `Hello` may have changed shape) answered in the preamble's fixed layout, a client of
   another data hash refused with `DataMismatch`; a malformed message, a message not allowed before the handshake, a
   client over the rate, a client silent past the handshake's or the idle limit disconnected; the space full, a taken
   name (another case included), an invalid name; a client that does not read disconnected once its outgoing queue is
   full; connections beyond the cap, handshakes included, refused; each GM command of D9, the console's through its
   parser and the client's through the protocol, refused to a name not listed. The test waits on conditions with a
   deadline, never a fixed sleep.
7. **Operations** (D5, D9, D10): the tick's duration measured every tick (the average and the worst over a window of
   10 s, overruns and dropped ticks counted), the players and connections, bytes in and out; **one log line per
   window** (D10 (i)), through `log` with the `kv` features of `log` and `env_logger` (D10 (a): no new crate; the
   connection's and the player's ids as key-value fields on the lines that concern them); a tick over its 50 ms budget
   logged as a warning (PLAN 3: "an alert when the tick goes over budget"), at most once per window. The GM commands
   (D9 (iii)): on the **server's console** (its standard input): `teleport <name> <x> <z>`, `kick <name>` (told
   `Disconnected` with the reason) and `list` (who is online with their positions), plus `metrics` (the window's line
   now); in the game, the `GameMaster` message, teleporting oneself, accepted only from a name in the configuration's
   list (empty by default; a development convenience until accounts and roles, milestone 22). Each GM command logged
   naming who, what and the target (the audit log is milestone 22's); the console's answers go through the log (the
   `print_stdout` lint). A teleport needs no waiting on the server (D4) and is sent as `PlayerTeleported` (D17).
8. **Seeing it**: `cargo xtask server` (cooks what is stale, starts the server on `127.0.0.1` and a default port it
   prints); `cargo xtask run -- --connect 127.0.0.1:<port> --name <name>` in two terminals; `cargo run -p rol-bot --
   --count 20`. The owner's walk (the `[owner]` criteria).
9. **Checks and tools**: the architecture rules for the new crates (`rol-server` and `rol-infrastructure` already
   written; `rol-bot` never on `rol-server`, `rol-infrastructure` or the renderer, D12; `rol-protocol` on `serde` and
   `postcard` only, D2); **`rol-client` may not depend on `tokio`** (D3; it passes today and holds the decision);
   `rol-server`'s module layers (D11), the module rule taking a library's root (`lib.rs`) as it takes the client's
   `main.rs`. **`cargo-deny`** 0.22.3 (D13 (c)), installed with `cargo install` and configured by a `deny.toml`:
   **licenses** (an allow list), **bans** (duplicate versions as `warn`, since the lock already holds several; `ring`,
   `aws-lc-sys` and `openssl-sys` banned, the machine-readable form of "no C"), **sources** (crates.io only), with
   `allow-wildcard-paths = true` and `[graph] targets` set to the three triples; these three run offline as a
   **required step of `cargo xtask check`** (failing with the install command when the tool is missing), and the
   **advisories** (the RustSec database, over the network) in **`cargo xtask deny`**, run by `finish-milestone` and
   whenever a dependency is added; the manual CI workflow installs it. Every new crate opts into the workspace lints.
10. **Recording**: the pull request records the decisions in `docs/PLAN.md` (the transport and its seam, the codec and
    its `=1.2.0` pair, the runtime and threads, the region on the server, the tick loop, the client online and the
    offline exception, replication in this milestone, players without accounts and the handshake, the preamble, GM
    commands, logs, metrics and configuration, the domain's layers, the bot, `cargo-deny`, back-pressure and the
    default address), every new dependency with the versions checked (PLAN 2 and 7), section 3's crates and its MMO
    architecture where this milestone settles a proposal, removes the answered questions from section 5, adds the
    commands to PLAN 7, records the bytes per second each client receives with 20 bots (milestone 14's baseline), runs
    the stress scene (the renderer is unchanged: the numbers stay comparable, CONVENTIONS 9) and moves this spec's
    notes into the later milestones' entries.

**Build order**, each step seen working:

1. The protocol with its codec, the preamble and the accumulator, and the domain with its tests: no network yet.
   `cargo-deny` comes with the first new dependency (D14), its `deny.toml` and the check's step.
2. The server: the region, the tick loop, the connections and their limits; the bot and the end-to-end test.
3. **The client online**: `net` and its seam for scripted messages, the mirrors (teleport included, on scripted
   messages), the own character by D6; two windows and the bots. This is the **stopping point** of D14 (b): the agent
   stops and asks the owner whether step 4 stays in this milestone or becomes one of its own.
4. The GM commands (console and `T`), the metrics and their log line, the stress run and the owner's walk.

## Out of scope

- **Client-side prediction and reconciliation**, the client's clock following the server's tick, the **area of
  interest**, quantization, deltas from an acknowledged state, the bandwidth target, tests under simulated latency and
  loss: milestone 14 (its notes from milestones 6, 7 and 8 stay there). This milestone's replication (D7) is the
  simplest that works on a local network, and milestone 14 rewrites it.
- The server checking that a goal is walkable before accepting it (milestone 14's note): here any finite goal inside the
  region is accepted, and the walking rule stops the character at steep ground or where there is none, as it does
  today.
- **Accounts**, passwords, sessions with tokens, persistence, checkpoints, the database, the economy's audit log, GM
  roles: milestone 22. **Encryption** of the traffic (D1: with accounts, milestone 22, TLS over TCP first).
- Several spaces, the directory, transfers between spaces, services in separate processes: milestones 21 and 25.
- Monsters, combat, health: milestone 15, with the GM commands that act on them (spawn, heal) and the game interface
  (chat, name tags over heads).
- Facing and turning (`yaw`): milestone 16, with the skinned character.
- Reconnecting after a lost connection (milestone 22, with sessions and their tokens), a graceful shutdown of the server
  telling its clients, the metrics of entities and memory and crash reports of PLAN 3's operations, load tests with 300
  to 500 bots (the bot program is their seed), deploying the server: milestone 25 (planner review).
- Milestones 7 to 12's pull request follow-ups stay follow-ups.

## Decisions needed before starting

Each decision lists the options with the facts behind them, this draft's recommendation, then the expert view and the
owner's choice. Facts checked on 2026-12-28: versions and requirements in the crates.io index (`rust_version` of each
latest release against the pinned 1.100.1; dependency lists read from the index entries), publication dates from the
crates.io API, and two **probes** built on the owner's Mac outside the repository with the pinned toolchain, linted with
`cargo clippy --target` for `aarch64-apple-darwin`, `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-msvc` as `cargo
xtask check` does: `quinn` 0.11.12 with its default features plus `tokio` and `postcard` (111 crates in its tree), and
`tokio` 1.55.1 with `postcard` 1.2.0 (about 30 crates). Nothing was added to the project. The expert review
(`game-architect`, 2026-12-28) checked the index, the crates' sources and the crates.io API again, re-ran the `ring`
probe and probed `renet` with `renet_netcode` and `rustls-graviola` (they pass the three-platform clippy); it corrected
the facts marked so (D1 (d), D2's date and decoding, D4's memory, D9's `T`, D12's bot), raised D15 to D18 and the scope
items marked "expert review". The recommendations of D1 to D14 are this draft's own, written before the review and not
rewritten after it.

- **D1. The transport** (answered 2026-12-28) (PLAN 5: "QUIC (`quinn`, which brings encryption and both reliable and unreliable
  messages) or TCP+UDP"). PLAN 3 asks for events reliable and positions possibly unreliable ("the next state replaces
  it"), which matters under loss: milestone 14 tests 150 ms of latency and 2% of loss. Every option keeps the transport
  behind one seam in `net` and `rol-infrastructure` (a connection carrying frames), so swapping it changes neither the
  protocol nor the domain.
  - **(a) TCP alone**: one stream per client, reliable and in order; Nagle's delay turned off (`set_nodelay`). Its
    weakness is **head-of-line blocking**: one lost segment holds every later message until it is retransmitted (about
    a round trip or more), so under loss positions stall and then arrive in a burst. No encryption. All pure Rust: the
    probe of `tokio` 1.55.1 and `postcard` 1.2.0 **passes the three-platform clippy**. Encryption later (accounts,
    milestone 22) would be TLS over the same stream: `rustls` 0.23.49 with a pure-Rust provider (`rustls-graviola`
    0.4.6 on `graviola` 0.4.6: Rust and inline assembly for x86_64 and aarch64, no build script; **passes the
    three-platform clippy**, probed by the expert review; its README requires the CPU extensions `aes`, `ssse3`, `avx`,
    `avx2`, `adx`, `bmi2`, `pclmulqdq` on x86_64 (CPUs from about 2014) and `aes`, `sha2`, `pmull`, `neon` on
    aarch64), or
    `ring` with the lint problem of (b).
  - **(b) QUIC with `quinn`** 0.11.12 (published 2026-09-14; `rustls` 0.23.49, `ring` 0.17.14 by default): independent
    reliable streams (no head-of-line blocking between them), unreliable datagrams, TLS 1.3 built in, congestion
    control. **It breaks the three-platform lint**, verified with the probe: `ring`'s build script compiles C, and from
    the Mac clippy fails for Linux (`failed to find tool "x86_64-linux-gnu-gcc"`) and for Windows (`'assert.h' file not
    found`). `quinn`'s rustls integration exists only with `ring` or `aws-lc-rs` (`quinn-proto` 0.11.19:
    `cfg(any(feature
    = "rustls-aws-lc-rs", feature = "rustls-ring"))`), and `aws-lc-rs` needs CMake and a C compiler too. The client
    would link it, so keeping the lint means a cross C toolchain on every machine that checks (for example `zig` as the
    C compiler for Linux, Microsoft's headers for Windows through `cargo-xwin`, which downloads them under Microsoft's
    license) or leaving the client and the server out of the cross-target lint: the tie that kept `meshopt` out in
    milestone 9. It also needs certificates (self-signed in development, `rcgen` 0.14.12, again on `ring` or
    `aws-lc-rs`), the client trusting the server's.
  - **(c) TCP + UDP**: the reliable messages over TCP, the state over UDP with sequence numbers of our own (the newest
    state wins, an older one is dropped), the UDP endpoint tied to the TCP connection by a token sent over TCP. Pure
    Rust
    (the same probe), no head-of-line blocking for positions; our own small protocol on UDP, two sockets per client
    (firewalls and NAT see both), no encryption of the UDP part unless we add it (`chacha20poly1305` is pure Rust).
  - **(d) UDP through a game networking library**: `renet` 2.0.1 (published 2026-10-30): reliable ordered, reliable
    unordered and unreliable channels over one socket; `renet` itself depends only on `bytes`, `log` and `octets` and
    has no transport: the netcode transport (connect tokens, packets encrypted with `chacha20poly1305`) is the separate
    crate `renet_netcode` 2.0.1, which pulls `renetcode` 2.0.0 and through it RustCrypto's `chacha20poly1305` 0.10.1
    chain (corrected by the expert review: three crates plus that chain). **Probed by the expert review**: `renet`,
    `renet_netcode`, `rustls` 0.23.49 without default features with `rustls-graviola` 0.4.6, `tokio`, `postcard` and
    `tracing-subscriber` pass the three-platform clippy (55 crates, no `ring` or `aws-lc` in the tree); `renet` works by
    polling (`update`, `send_packets`), without `tokio`; built with Bevy in mind but usable alone; its connect tokens
    assume a service
    issuing them (milestone 22's login fits).
  - **Recommendation: (a) for this milestone**, behind the seam: the smallest chain, the three-platform lint kept, and
    on a local network (this milestone's only use) head-of-line blocking does not show. Milestone 14 measures it under
    loss and adds an unreliable channel ((c) or (d)) if the numbers ask; encryption is decided with the accounts
    (milestone 22), where TLS over TCP with a pure-Rust provider is the first thing to try.
  - **Expert view**: **keep (a) TCP, reframing the seam** (`game-architect`, 2026-12-28). For this milestone (a local
    network, up to about 20 players)
    TCP with `set_nodelay` is right: the smallest chain, the three-platform lint kept, easy to debug, what ROSE and
    roseonline-like use; head-of-line blocking shows only under loss, which milestone 14 measures. The reframing: "a
    connection carrying frames" is not enough of a seam to swap in UDP later, since over UDP the state may be lost and
    events may not. The seam's API should have **two ways to send from the start**: reliable events (`PlayerEntered`,
    `PlayerLeft`, `Disconnected`, teleport) and state where the newest wins; TCP implements both as reliable, and the
    state message must be self-contained (D7 (a) already is). Milestone 14 then swaps only the state's path without
    touching the call sites, the same split as roseonline-like's `StateEvent` and `CommandEvent`: almost free now, and
    it avoids a rewrite. Facts: it reproduced `ring`'s failures and confirmed `quinn-proto`'s gating (the draft is
    right); it corrected (d) (`renet` has no netcode: `renet_netcode` is separate, applied above) and probed (d) and
    `rustls-graviola` (both pass the lint, applied above). To record: if milestone 14 chose (d), `renet` polls without
    `tokio`, so D3's `tokio` would shrink, cheaply since it is confined to the adapter.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow the expert: (a) TCP, with the seam's two ways
    to send from the start** (reliable events, and state where the newest wins). The drafter and the expert agree on
    (a); the reframing costs one more method on the seam now and spares milestone 14 a hunt through every call site, the
    same split as roseonline-like's `StateEvent` and `CommandEvent`. It also suits learning: one socket per client,
    readable with any tool, before datagrams and their losses. QUIC stays out for the fact the probe found (a C build
    script breaking the three-platform lint), not for its merits.
  - **Owner's choice** (2026-12-28): the synthesis: (a) TCP with `set_nodelay`, behind a seam with two ways to send from
    the start (reliable events; state where the newest wins), both reliable over TCP. The owner followed the synthesis
    on every decision.

- **D2. The codec, and how the decoder is fuzzed** (answered 2026-12-28) (PLAN 5: leaning `postcard`). How a message becomes bytes.
  CONVENTIONS 11 asks for a round-trip test of every message and fuzzing of the decoder; CONVENTIONS 4 lets
  `rol-protocol` depend on `serde` only, so any codec crate changes its row.
  - **(a) `postcard` 1.2.0** (published 2026-11-21, `rust_version` 1.88; corrected by the expert review),
    `default-features = false` with `alloc`:
    `serde`'s derives already on the messages; integers as variable-length (a small id or tick takes one or two bytes),
    signed ones zigzagged; a wire format documented and declared stable since 1.0. New crates: `postcard` and `cobs`
    (`serde` and `thiserror` 2 already in the lock). `rol-protocol` may then depend on `postcard`. Facts added by the
    expert review: **`postcard` 2.0 is in release candidates** (2.0.0-rc.0 on 2026-11-27 to rc.5 on 2026-12-13; format
    specification 1.1, on `postcard-core` and `serde_core`, without `cobs`); `postcard::from_bytes` **ignores trailing
    bytes** (read in its `src/de/mod.rs`), so a validated frame is decoded with `take_from_bytes` and refused if bytes
    remain; a round-trip test is symmetric and would not see a format change, so a test of **fixed bytes** (a few
    messages encoded and compared with bytes recorded in the test, as the cooker's digests) guards an update.
  - **(b) Our own encoder and decoder**, as the cooked formats are written: no dependency; every message's bytes written
    by hand, kept in step with the types by the round-trip tests; full control when milestone 14 quantizes positions
    and packs bits; `serde` could then leave `rol-protocol`.
  - **(c) `bincode`**: rejected. 2.0.1 is the last working release; **3.0.0 is a tombstone** whose `lib.rs` is one
    `compile_error!` (read from the crate on 2026-12-28): the project stopped.
  - **Fuzzing** (sub-choice): **(i)** a seeded generator in a normal test: random bytes, and valid messages mutated
    (bits flipped, bytes cut or added, lengths changed), thousands of cases, deterministic, in the gate, no dependency;
    the decoder must return an error or a message, never panic, and a declared length larger than the bytes left is
    refused (corrected by the expert review: "never allocate more than the frame's limit" cannot be measured without
    a counting allocator, which `unsafe_code = "forbid"` rules out; `postcard` takes strings and bytes from what is
    left of the frame, its sequences' `size_hint` is `None` when the declared length exceeds it, and `serde` caps
    preallocation at 1 MiB, `MAX_PREALLOC_BYTES` in `serde_core` 1.0.230); **(ii)**
    `cargo-fuzz` (libFuzzer): coverage-guided, far stronger, but it needs a nightly Rust while the toolchain is pinned
    to
    stable 1.100.1, so it runs by hand outside the gate; **(iii)** `proptest` 1.12.0 as a dev-dependency (`rust_version`
    1.88): generated messages and shrinking, a new chain.
  - **The version requirement** (sub-choice raised by the planner review from the expert view): CONVENTIONS 12 asks for
    "an exact `=` requirement where two pieces must match precisely (a wire protocol...)" and the pair recorded in the
    plan. **(x)** `=1.2.0`, as the rule says; **(y)** a caret requirement, the client and the server built from one
    `Cargo.lock` and the fixed-bytes test as the guard, recording in PLAN 2 why this protocol is not the rule's "two
    pieces" (or changing CONVENTIONS 12, CONVENTIONS 15). Drafter's recommendation (written after the reviews raised
    it):
    **(x)**, the rule as written, an upgrade then a deliberate edit.
  - **Recommendation: (a) with (i)**: the plan's leaning, two small crates, the derives already written; (i) keeps the
    fuzzing in the gate without a new chain, and (ii) stays possible by hand.
  - **Expert view**: **keep (a) `postcard` with (i), with four corrections** (`game-architect`, 2026-12-28). Pin 1.2.0
    now and migrate when 2.0 is
    stable (the date and the release candidates corrected above). (1) Decode with `take_from_bytes` and refuse leftover
    bytes (applied above); (2) the "never allocate" criterion is not testable as written and becomes "a declared length
    larger than the bytes left is refused, and a frame over the limit is refused before its body is allocated"
    (applied above); (3) **a test of fixed bytes**, so a `postcard` update that changes the format fails a test instead
    of passing the symmetric round trip (added to the tests); (4) CONVENTIONS 12 asks for `=` on a wire protocol, but
    the client and the server come from the same `Cargo.lock`, so a caret requirement is enough: the fixed-bytes test
    is the real protection.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow both on (a) with (i) and the expert's four
    corrections; on the requirement, follow the drafter: (x) `=1.2.0`.** The fixed-bytes test is the real guard, as the
    expert says, but `=` costs nothing (the lock pins the version anyway), keeps CONVENTIONS 12 as written instead of
    opening a rule change in an already large milestone, and makes the move to `postcard` 2.0, which is coming, the
    deliberate edit it should be. `cargo-fuzz` by hand stays possible.
  - **Owner's choice** (2026-12-28): the synthesis: (a) `postcard` 1.2.0 with fuzzing by (i) and the expert's four
    corrections (`take_from_bytes` refusing leftover bytes, the testable allocation criterion, the fixed-bytes test, the
    release candidates of 2.0 noted), and (x) an exact `=1.2.0` requirement, the pair recorded in the plan. The owner
    followed the synthesis on every decision.

- **D3. The async runtime and the threads** (answered 2026-12-28) (PLAN 5: leaning `tokio`; PLAN 3: "each space simulates on a single
  thread (deterministic, no locks in the domain); network and persistence are asynchronous"; the client: "network on
  its own thread").
  - **(a) `tokio` on the server and the bots, a plain thread in the client.** `tokio` 1.55.1 (`rust_version` 1.85), with
    `rt-multi-thread`, `net`, `time`, `sync`, `io-util` (and `macros` if wanted): new crates `tokio` (in the lock today
    for WebAssembly only), `mio` 1.2.6, `socket2` 0.6.7, `tokio-macros` 2.7.2; no build script compiling C; the probe
    passes the three-platform lint. The space's tick on a dedicated `std::thread` (D5), the connections as tasks,
    channels
    between them. The client keeps one connection on one `std::thread` with a blocking socket: no runtime in the game's
    binary.
  - **(b) `tokio` everywhere**, the client too: one way of writing network code, a runtime in the client for one socket.
  - **(c) No runtime**: `std` threads with blocking sockets, one or two per connection (hundreds of threads at the
    plan's
    300 to 500 players; fine on Linux, wasteful), or one non-blocking polling loop written by hand.
  - **(d) `mio` 1.2.6 directly** (the layer under `tokio`): one readiness loop and our own buffers; fewer crates, more
    code of the kind `tokio` already gets right.
  - **Recommendation: (a)**: the plan's leaning where many connections live (the server, 500 bots in one process for the
    load tests of milestone 25), the simplest thing where there is one (the client).
  - **Expert view**: **keep (a), with adjustments** (`game-architect`, 2026-12-28). Facts confirmed (`tokio` 1.55.1,
    published 2026-12-27; `io-util`
    pulls `bytes`, already in the lock; the lock's `tokio` only for WebAssembly). Adjustments: **drop `macros`** and
    build the runtime with `Builder` (one crate less, and the concept explicit for a learner); **a new architecture
    rule:
    `rol-client` may not depend on `tokio`** (it passes today and locks "no runtime in the client"; applied in scope
    item
    9); in the client, **one reading thread and one writing thread** (`TcpStream::try_clone`), simpler than one thread
    alternating a blocking read and writes; and the connection's parts without IO (the byte accumulator producing
    messages, the handshake's validation) **shared in `rol-protocol`** by the server, the bot and the client: since the
    bot uses `tokio` and the client does not, the end-to-end test never runs the client's socket code, but it then at
    least runs the framing and the handshake the client uses.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow the expert: (a) with its adjustments**: the
    runtime built with `Builder` (no `macros`), the rule that `rol-client` never depends on `tokio`, two threads in the
    client (one reads, one writes), and the parts without IO (the byte accumulator, the preamble of D15, the handshake's
    checks) in `rol-protocol` as pure functions over bytes. The last one matters most: the end-to-end test never runs
    the client's sockets, so sharing the framing is how it still covers what the client reads.
  - **Owner's choice** (2026-12-28): the synthesis: (a) with the expert's adjustments: `tokio` built with `Builder` (no
    `macros`), `rol-client` never depending on `tokio` (a rule), one reading and one writing thread in the client, and
    the parts without IO (the accumulator, the preamble, the handshake's checks) in `rol-protocol`. The owner followed
    the synthesis on every decision.

- **D4. What the server holds of the region** (answered 2026-12-28) (PLAN 5, raised by milestone 7: "whether the server loads a whole
  region or only the cells near players"). Facts (corrected by the expert review): `Cell::heightmap` builds the
  `Heightmap` with `Heightmap::with_border`, which keeps **two copies**, the 257 x 257 core and the 259 x 259 bordered
  heights, about 520 KiB a cell, so the 1 024 cells of the 8 km test region about **520 MiB** as the client reads them;
  the border serves only `sample_normal` (lighting), while `height`, `gradient` and the raycast read the core, so the
  server can keep the core alone (a small function in `rol-world`, the walk identical bit for bit), about 258 MiB (the
  plan's "about 270 MB"); decoding is a part of
  the client's measured 1.1 ms per cell on a loader thread (which also builds GPU data), so the whole region loads in
  about a second on one core, less in parallel; `LoadedCells` already answers over a partial set.
  - **(a) The whole region at startup**: no streaming on the server, every query and GM teleport answered at once, every
    cell checked before the first connection (the roadmap note's fatal error happens at startup, never in play); memory
    grows with the region (a 16 km region four times as much).
  - **(b) Rings around the players**, as the client streams: memory bounded by where players are; the server must load
    ahead of every player (the walking rule stops where there is no ground, which on the server would be a wall), a GM
    teleport waits for its destination's ring (the roadmap note), and a bad cell is found in play: the note asks for a
    fatal error, which would then stop the space while players are in it.
  - **(c) The whole region keeping the 16-bit samples** (half the memory): the ground queries convert on every read;
    `Heightmap`'s exact `f32` heights (milestone 5, D2) would need a second representation.
  - **Recommendation: (a)**, behind `rol_world::Ground`, so (b) can come when regions grow or one process holds several
    spaces (milestone 21's instances are small maps, loaded whole anyway).
  - **Expert view**: **keep (a), correcting the memory** (`game-architect`, 2026-12-28): about 520 MiB as the client
    builds a cell (two copies), about
    258 MiB keeping the core alone, with identical walks (applied above; the draft's own arithmetic also gave 262 MiB,
    not
    268). Reasons for (a): cell errors become startup failures, never in play; teleporting is instant; `Ground` keeps
    (b)
    cheap for when regions grow; (c)'s 16 bits would give the same bits but half the memory is not needed now. Note: the
    end-to-end test should generate a small region in the test itself, without depending on `target/cooked`.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow the expert: (a), keeping only the core
    heights** (about 258 MiB; a small function in `rol-world`, walks identical bit for bit, with a test). Every bad cell
    then fails at startup, as milestone 7's note asks, and a GM teleport never waits. The end-to-end test builds its
    small region with `rol-world`'s encoder in the test itself, so it needs neither `target/cooked` nor `rol-assets`.
  - **Owner's choice** (2026-12-28): the synthesis: (a), the whole region at startup keeping only the core heights
    (about 258 MiB), the end-to-end test's small region built with `rol-world`'s encoder. The owner followed the
    synthesis on every decision.

- **D5. The server's tick when it overruns, and its budget** (answered 2026-12-28) (deferred by the owner on 2026-12-24 to this spec).
  The space ticks 20 times a second (50 ms each, PLAN 1). A tick can take longer (a burst of players, a slow log write,
  the machine swapping, a debugger), and the loop must decide what to do with the ticks that fell due meanwhile. The
  client already caps at 5 ticks a frame and drops the rest (`app::fixed_step`).
  - **(a) Catch up without a cap**: every due tick runs at once, so simulated time always equals real time; after a long
    stall a burst of ticks, and if ticks keep costing more than 50 ms the loop falls further behind and never recovers
    (the "spiral of death").
  - **(b) Catch up with a cap and drop the rest**: at most N ticks back to back (for example 5, 250 ms, the client's
    number), the time beyond dropped and logged. The tick count then lags real time by what was dropped; nothing breaks
    if clients follow the server's tick numbers and never a wall clock (milestone 14's note already says dropped time
    "becomes resynchronizing with the server's tick").
  - **(c) Time dilation** (EVE Online's): under sustained load the server runs its 50 ms ticks at a slower real rate and
    tells the clients the rate, so everyone, clients' interpolation and prediction included, slows down together;
    graceful for long overloads, and milestone 14's client clock must follow a varying rate.
  - **(d) Never catch up**: the next tick starts 50 ms after the previous one started, or at once if it is already late;
    an overload slows the game without saying so (dilation without telling the clients).
  - **Measuring** (for every option): each tick's duration; the average and the worst over a window (for example 10 s);
    overruns and dropped ticks counted; a warning when a tick goes over budget, at most once per window; all reported by
    D10.
  - **The state during a catch-up** (sub-choice raised by the planner review from the expert view): **(1)** sent after
    every tick run; **(2)** only after the last. Drafter's recommendation (written after the reviews): **(1)**, as the
    expert suggests: simpler, every tick's state exists for the clients and the end-to-end test, and TCP delivers it
    all anyway.
  - **Recommendation: (b) with a cap of 5 ticks**, as the client: bounded catch-up for short stalls, and the cost of a
    long one paid as a visible jump, logged, rather than a server that never recovers; (c) is the remedy for sustained
    overload if the load tests of milestone 25 show it.
  - **Expert view**: **keep (b) with a cap of 5** (`game-architect`, 2026-12-28): right and cheap; tick numbers stay
    contiguous, so clients following
    the server's tick do not notice the drops; (c) is for sustained load, from milestone 25's tests. Suggested
    implementation: the scheduler as a **pure function**, in `FixedStep`'s spirit (given the current instant, how many
    ticks to run and how many to drop), tested without threads, the thread a thin wrapper over an injected monotonic
    clock. To decide: in a catch-up, whether the state goes out every tick or only after the last; it suggests every
    tick (simpler, and TCP delivers everything anyway). Note for milestone 22: game durations (buffs, cooldowns) count
    ticks; checkpoints count real time, since simulated time lags when ticks are dropped.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow both: (b) with a cap of 5 and the state sent
    after every tick run (1)**, the scheduler a pure function over an injected monotonic clock (the expert's shape; the
    client's fixed step is the model). The owner deferred this topic on 2026-12-24 to exactly this spec; (b) keeps tick
    numbers contiguous, which milestone 14's client clock needs, and (c) waits for load tests that would justify it.
  - **Owner's choice** (2026-12-28): the synthesis: (b) with a cap of 5 ticks, the state sent after every tick run (1),
    the scheduler a pure function over an injected monotonic clock. The owner followed the synthesis on every decision.

- **D6. The own character, and the client without a server** (answered 2026-12-28) (deferred by the owner on 2026-12-24 to this
  spec: `scene::Character` owning a `rol_sim::Simulation` is provisional). With a server, the client mirrors the
  server's state; milestone 14 adds prediction of the own character. What the own character is until then:
  - **(a) A mirror like the others**: drawn from the server's states with D7's interpolation; a click sends `WalkTo`,
    the server applies it at its next tick and the next state shows it, so the character starts moving about one tick
    plus the interpolation delay after the click (on a local network about 100 to 150 ms with D7's recommendation, about
    the latency milestone 6 measured for the click alone, up to about 200 ms). Milestone 14 adds prediction on top.
  - **(b) Keep its own simulation** and also send `WalkTo`: the own character moves at once, the others see the server's
    version; the two can drift apart (different cells loaded, a float's last bit) with nothing to correct them until
    milestone 14: two truths, which milestone 14 exists to reconcile properly.
  - **(c) Prediction and reconciliation now**: milestone 14's scope pulled in.
  - **Without a server** (sub-choice): **(i)** without `--connect` the client runs **offline as today**, the local
    `Simulation` standing in for the authority (the type renamed for that role, out of the mirror's way), so captures,
    the acceptance tests and the stress scene do not change; `--connect <address>` plays online; **(ii)** online by
    default and `--offline` for captures and tests; **(iii)** always online: captures and tests would need a server, but
    the client may not depend on `rol-infrastructure` (CONVENTIONS 4), so they would start one as a process. Fact
    raised by the planner review: (i) keeps the client running a rule as its own authority offline, against PLAN 2 ("the
    client is presentation ... never decides rules") and CONVENTIONS 7 ("the client does not decide rules"); with (i)
    the
    pull request records the offline mode as a deliberate exception in PLAN 2 (and CONVENTIONS 7), for captures, the
    acceptance tests and the stress scene only, and when it ends (the expert view's path: captures fed by the seam of
    scope item 5).
  - **Recommendation: (a) with (i)**: one truth, the server's, from the first day; the latency shows exactly what
    milestone 14 removes; offline keeps every existing test and the stress scene as they are.
  - **Expert view**: **keep (a) with (i)** (`game-architect`, 2026-12-28): one truth, the server's, and the latency
    visible, exactly what milestone 14
    removes; offline keeps the captures, the acceptance tests and the stress scene. Gaps: the spec did not say how a
    window chooses its `Hello` name (`--name`, or two windows collide on `NameTaken`; applied in scope item 5); the
    `move_goal`'s marker online comes from the local click. Long term: offline cannot run the real `Space` (the client
    may not depend on `rol-server`), so from combat (milestone 15) it diverges from the game; the natural path is
    captures
    fed by the "fake connection" the new acceptance test already uses, the local `Simulation` dropped once it stops
    being cheap.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow both: (a) with (i)**, the pull request
    recording offline as a deliberate exception in PLAN 2 and CONVENTIONS 7 (captures, the acceptance tests and the
    stress scene only), ending when captures are fed through `net`'s seam. Also deferred by the owner on 2026-12-24 to
    this spec. (a) shows the latency milestone 14 exists to remove, worth seeing before it disappears. The offline type
    gets a name for its role (for example `OfflineCharacter`), so `Mirror` stays the only name for a copy of the
    server's state.
  - **Owner's choice** (2026-12-28): the synthesis: (a) with (i), offline recorded as a deliberate exception in PLAN 2
    and CONVENTIONS 7, the offline type named for its role. The owner followed the synthesis on every decision.

- **D7. What this milestone replicates, and how remote players are drawn** (answered 2026-12-28). PLAN 3's design (state 10 to 20 times
  a second, inside the area of interest, quantized, as differences from an acknowledged state) and its open question
  (snapshots or walk events) are milestone 14's; this milestone needs the simplest replication that works for 2 to about
  20 players on a local network, rewritten by milestone 14.
  - **(a) The whole state every tick** (20 per second): every player's id and position (`f32` x, y, z); about 16 bytes
    a player before framing, so 20 players about 6.4 KB/s to each client, under the plan's 10 KB/s; 300 players far
    over it (milestone 14's area of interest and quantization).
  - **(b) Every other tick** (10 per second): half the bytes; the interpolation delay must then cover two ticks plus
    jitter (about 150 ms).
  - **(c) Walk events** (`walks from P to G from tick T`), each client simulating remote players with `rol-sim` (ROSE's
    way, the plan's open question): answers milestone 14's question early, and a remote player walking beyond the
    client's loaded cells walks on no ground there (milestone 7's note).
  - **Interpolation** (sub-choice): **(i)** remote players drawn a fixed **2 ticks (100 ms) behind** the newest state
    (the
    plan's "~100 ms behind"), between the two states around that time, the delay held by the client's own fixed step;
    **(ii)** an adaptive delay following the measured jitter: milestone 14's clock work.
  - **The playback clock** (sub-choice raised by the planner review from the expert view): with (i), when the buffer of
    states runs dry or runs ahead, **(1)** snap to "newest minus 2 ticks" once the playback leaves a window around it
    (for example one tick either way), or **(2)** let it drift (the client's and the server's clocks drifting apart).
    Drafter's recommendation (written after the reviews): **(1)**, with the window a constant the tests pin.
  - **Recommendation: (a) with (i)**: the simplest to read and test (the end-to-end test compares exact positions), and
    no answer forced on milestone 14's question.
  - **Expert view**: **keep (a) with (i), plus three small rules** (`game-architect`, 2026-12-28). (1) **The playback
    clock**: what (i) does when the
    buffer of states runs dry or runs ahead: snap to "newest minus 2 ticks" when it leaves a window; without it the
    client's and the server's clocks drift apart and the `[owner]` "no stutter" is fragile. (2) **A teleport's
    discontinuity**: without it a 4 km teleport is interpolated as a 50 ms flight; the protocol has no message for it
    (raised as D17). (3) **Unknown ids**: the client ignores state of an id it has not been told about with
    `PlayerEntered`; it never happens over TCP, but will over UDP (milestone 14), and doing it right now is free.
    Implementation: encode the state once per tick and share the bytes between the connections (applied in scope item
    3).
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow the expert: (a) with (i), the snap window (1)
    as a constant the tests pin, and unknown ids ignored.** The whole state every tick is the easiest thing to read in a
    test and in a log, and milestone 14 replaces it anyway; the snap window turns the `[owner]` "no stutter" into
    something a test holds.
  - **Owner's choice** (2026-12-28): the synthesis: (a) with (i), the snap window (1) as a constant the tests pin,
    unknown ids ignored. The owner followed the synthesis on every decision.

- **D8. Players without accounts: the handshake, names, the spawn and the limits** (answered 2026-12-28). Accounts are milestone 22's;
  until then a client says who it is with a name. PLAN 3: "the handshake checks the protocol version **and** the hash of
  the data tables"; there are no data tables before milestone 15.
  - **The data hash**: **(a)** the region manifest's `source` stamp (a `u64`: terrain generator, scatter rules, seed),
    what decides the ground both sides walk on; **(b)** a hash of the whole manifest's bytes, which would also refuse a
    client whose visual-only values differ (layers, prop distances); **(c)** none until the data tables (milestone 15).
  - **Names**: **(i)** a name of 1 to 24 bytes of printable UTF-8 (no control characters), unique on the server
    (`Rejected` with `NameTaken` or `InvalidName`); **(ii)** no names, ids only (the bots and windows are then told
    apart
    by numbers).
  - **The spawn** (design: DESIGN.md has no rule): **(α)** every player at the same point (today's (9, 13) on the flat
    area), capsules overlapping until they walk away (there is no collision between characters in the plan); **(β)**
    spread around it (for example on a circle of a few meters, by order of arrival), so two windows started together are
    told apart. The spawn point is a constant of the domain until regions describe it (milestone 20).
  - **The limits** (technical values, configuration with defaults): **the space's capacity** (the plan's 500,
    `ServerFull`
    beyond); **a frame's maximum size** (for example 1 KiB from a client: its messages are a few bytes); **a rate**
    (for example 30 messages a second averaged over a second, a burst allowed: a click acts on release, so a person
    sends far fewer); **the handshake's time limit** (for example 5 s) and an idle time limit (for example 30 s without
    a frame, the client sending a small keep-alive when it has nothing else to send). Over a limit: disconnected
    (CONVENTIONS 10).
  - **Recommendation: (a), (i), (α)**, and the limits as written: the stamp is exactly the data that must agree today;
    names make the logs, the GM commands and the owner's two windows readable; (α) is ROSE's behavior and the simplest,
    and the GM teleport (D9) separates players when needed.
  - **Expert view**: **keep (a), (i) and (α), with additions** (`game-architect`, 2026-12-28). The stamp is right; it
    includes the scatter rules'
    version, so a change to the props alone also refuses a connection: acceptable, even desirable, since props become
    obstacles in milestone 15. Names: "printable UTF-8" through `char::is_control` lets format characters through
    (category Cf, such as U+202E, which reverses text), enough to forge log lines and confuse names in GM commands; for
    provisional names without accounts it recommends **ASCII letters and digits with `_` and `-`, unique regardless of
    case**, the real rules in milestone 22. Missing limits: **a bounded outgoing queue per connection, disconnecting a
    client that does not drain it** (with the whole state every tick over TCP, a stalled client grows the server's
    memory without end), and **a cap on open connections that counts those still in the handshake**, not only the
    space's capacity (raised as D18). Inconsistency: D8's keep-alive had no message in scope item 1 (applied: a
    `KeepAlive` message, which the bot sends too).
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow the expert: (a); names of ASCII letters,
    digits, `_` and `-`, 1 to 24 bytes, unique regardless of case; (α); the limits as written plus D18's.** The stricter
    names cost nothing while they are provisional (accounts replace them in milestone 22) and close the log-forging hole
    of format characters; (α) is ROSE's way and the bots walk apart within seconds. The owner's two windows overlap
    until the first click; if that bothers the owner in the walk, (β) is a few lines.
  - **Owner's choice** (2026-12-28): the synthesis: (a) the manifest's `source` stamp; names of ASCII letters, digits,
    `_` and `-`, 1 to 24 bytes, unique regardless of case; (α) one spawn point; the limits as written plus D18's. The
    owner followed the synthesis on every decision.

- **D9. The GM commands** (answered 2026-12-28) (PLAN 3: "GM commands from milestone 13 (teleport, spawn, heal, kick); ban and inspect
  later"; "GM permissions by role; every GM command goes to the audit log"; roles and the audit log need accounts,
  milestone 22; spawn and heal need monsters and health, milestone 15).
  - **Which**: teleport (a player, oneself included, to a point: refused without ground there, and in this draft without
    walkable ground too; DESIGN 3 expects a character on steep ground after "a spawn, a teleport, a knockback" and lets
    it walk off but never up, so refusing steep ground is a choice for a GM tool, not a rule of the design: planner
    review), kick (a player
    by name, told `Disconnected` with the reason), and a list of who is online with their positions; spawn and heal with
    monsters (milestone 15).
  - **Who and through what**: **(i)** the server's console (its standard input) only: whoever runs the server is the GM;
    no protocol message, nothing a client can abuse; **(ii)** in the game: a `GameMaster` message accepted only from a
    connection whose name the server's configuration lists as a game master (no password before milestone 22: a
    development convenience only), sent by a debug key in the client (for example `T`: teleport to the ground under the
    mouse; the client has no text input before the game interface, milestone 15); **(iii)** both: the console for
    everything, the client's key for teleporting oneself.
  - **Recommendation: (iii)**: the console makes kick and list possible with no input field in the client, and `T` is
    the debug tool the owner will use most (jumps within the loaded cells, about 500 m: there is no ground under the
    mouse beyond them, so crossing the region is the console's `teleport <name> <x> <z>`; corrected by the expert
    review); the end-to-end test drives both
    through the bot and the console's command parser. Teleporting needs no waiting on the server with D4 (a); the client
    streams the destination's ring as it does for any jump (the window never waits).
  - **Expert view**: **keep (iii), on conditions** (`game-architect`, 2026-12-28): the list of GM names **empty by
    default**; the server **listening
    on `127.0.0.1` by default** (a GM by name without a password on a port open to the network is a back door; raised
    with D18); the teleport emits D7's discontinuity (D17); the console's answers go through the log, since the
    `print_stdout` lint forbids `println!`. Correction: `T` cannot cross 8 km, only jumps within the loaded cells (about
    500 m; applied above); crossing the region is the console's `teleport <name> <x> <z>`.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow the expert: (iii) on its conditions**: no
    game master listed by default (the owner starts the server with `--game-master <name>` to use `T`), the server on
    `127.0.0.1` by default (D18), the teleport sent as D17's event, the console's answers through the log. The console
    needs no input field in the client, and `T` is the tool the owner will use most.
  - **Owner's choice** (2026-12-28): the synthesis: (iii) with the expert's conditions: no game master listed by default
    (`--game-master <name>`), listening on `127.0.0.1` by default, the teleport sent as D17's event, the console's
    answers through the log. The owner followed the synthesis on every decision.

- **D10. Logs, metrics and configuration** (answered 2026-12-28) (PLAN 5: "`tracing` for logs; metrics to be discussed"; PLAN 3:
  "structured logs with player and space ids", "metrics per space: tick duration (average and worst), players,
  entities, bandwidth per player, memory", "server configuration in a file, no recompiling").
  - **Logs**: **(a)** `log` and `env_logger`, as the client (no new crate), ids written into each message and the
    key-value fields of `log` 0.4.35's and `env_logger` 0.11.13's `kv` features; **(b)** `tracing` 0.1.45 and
    `tracing-subscriber` 0.3.24 in the server and the bot: **spans** (a connection, a tick) put their ids on every line
    inside them, the ecosystem's way for asynchronous servers, `log` records from `rol-world` and `rol-sim` taken in
    through `tracing-log`; new crates counted with a probe: `tracing-subscriber`, `tracing-log`, `tracing-attributes`,
    `sharded-slab`, `thread_local`, `nu-ansi-term` (`tracing` and `tracing-core` already in the lock). The domain logs
    nothing either way: it records events. With (b), CONVENTIONS 10 ("Logs through the `log` crate") changes too
    (expert review).
  - **Metrics**: **(i)** computed in the server and logged as one line per window (for example every 10 s: the tick's
    average and worst, overruns and dropped ticks, players, connections, bytes in and out), also answered by a console
    command; no dependency; **(ii)** the `metrics` crate (0.25.1) with an exporter (Prometheus over HTTP: an HTTP stack
    of many crates), for dashboards when the servers are deployed (milestone 25).
  - **Configuration**: **(α)** command-line options (the address, the cooked root, the capacity, the GM names, the
    limits), parsed by hand as the client's are; **(β)** a file read at startup, TOML (`toml` 1.2.3) or RON (`ron`
    0.12.3) through `serde`; **(γ)** a file of `key = value` lines parsed by hand.
  - **Recommendation: (b), (i), (α)**: `tracing` is the plan's leaning and pays from the first connection (every line
    of a connection names it); metrics as a log line are enough until there is somewhere to send them; the options are
    few, and a file comes when they grow (the database, milestone 22; deployment, milestone 25), which the plan's "in a
    file" then follows.
  - **Expert view**: **change the logs to (a); keep (i) and (α)** (`game-architect`, 2026-12-28). A close call. Facts:
    `log` 0.4.35's `kv` has no
    extra dependency and `env_logger` 0.11.13's `kv` only enables `log/kv`: **no new crate**; (b) brings about 6 to 8
    crates and a second logging stack into the project; the server's log points are few (the connection's task and the
    tick's thread), so writing `conn=` and `player=` by hand is trivial; moving from `log::info!` to `tracing::info!`
    later is mechanical. `tracing` pays when there are several services and tracing across them (milestones 21 and 25),
    which is where it would put it. If the owner prefers (b) to learn spans now: no `env-filter` (its `Targets` filter
    reads `RUST_LOG`'s syntax, and `env-filter` would bring `matchers` and `regex-automata`), and **CONVENTIONS 10
    changes** ("Logs through the `log` crate"), which the draft's list of changes made together missed.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow the expert: (a) `log` with its `kv` fields,
    (i) and (α).** The deciding facts: no new crate against six to eight and a second logging stack, few log points on
    the server, and the largest milestone since 10; spans pay when there are several services (milestones 21 and 25),
    and the move then is mechanical. CONVENTIONS 10 stays as it is. If the owner wants to learn spans now, (b) without
    `env-filter` is the honest alternative.
  - **Owner's choice** (2026-12-28): the synthesis: (a) `log` and `env_logger` with their `kv` features (no new crate,
    CONVENTIONS 10 unchanged), (i) metrics as a log line per window, (α) command-line options. The owner followed the
    synthesis on every decision.

- **D11. The layers of `rol-server`'s modules** (answered 2026-12-28) (PLAN 5: "start from the reference's graph, without the cycles
  (the `Space` orchestrates)"; CONVENTIONS 5.1: "documented here and checked by `cargo xtask arch` when the crate is
  created"). The reference's graph (roseonline-like, `docs/architecture/server.md`) has five layers, about twenty
  packages and seven accepted cycles, its `map` the cross-aggregate orchestrator; here aggregates refer to each other
  only by id and the `Space` is on top, so the cycles go. The module check already allows planned modules that do not
  exist yet. This milestone builds only a few modules (for example `id` and shared value types, `player`, `space` with
  its events and GM operations).
  - **(a) The whole graph now**: every planned context (`combat`, `stat`, `attribute`, `skill`, `item`, `player`,
    `monster`, `space`...) placed in its layer in the check, later milestones filling the slots.
  - **(b) Only what this milestone builds**, each milestone adding its modules and layers (the `planner` reviewing the
    change).
  - **(c) (a)'s shape written in CONVENTIONS 5 as a guide, (b)'s modules in the check.**
  - **Recommendation: (c)**: the direction is written down where agents read it, and the check enforces only modules
    whose shape is known; placing `skill` or `item` before their milestones would be design ahead of time.
  - **Expert view**: **keep (c)** (`game-architect`, 2026-12-28), with the guide in CONVENTIONS 5 written as **roles
    of layers**, bottom up: ids and
    value types, rule contexts, aggregates, the `Space` on top; written as a list of future modules (`skill`, `item`...)
    it would be design ahead of time, what (c) means to avoid. Extending the module rule to a `lib.rs` root is needed
    and
    small.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow the expert: (c), the guide written as roles
    of layers** (ids and value types, rule contexts, aggregates, the `Space` on top), the check holding only this
    milestone's modules; the module rule reading a `lib.rs` root.
  - **Owner's choice** (2026-12-28): the synthesis: (c), the guide in CONVENTIONS 5 written as roles of layers, the
    check holding this milestone's modules. The owner followed the synthesis on every decision.

- **D12. Where the bot lives** (answered 2026-12-28). PLAN 3's tests: "bots (windowless clients) that connect, walk and attack";
  the load tests of milestone 25 need 300 to 500 of them.
  - **(a) A crate of its own** (for example `rol-bot`, a library and a program), depending on `rol-protocol` (and the
    runtime of D3; `rol-sim` when milestone 14's bots predict), and **never** on `rol-server`, `rol-infrastructure` or
    the renderer: a client like any other, which the server never trusts. A new row in CONVENTIONS 4 and a rule in
    `cargo xtask arch`. Its `Hello` needs the data hash (D8), which these crates do not give: the program
    reads the manifest (adding `rol-world`) or takes `--data-hash`; the end-to-end test passes it directly (expert
    review).
  - **(b) A module of `rol-infrastructure`** (its tests and a second program): no new crate, but the bot would sit next
    to the server's code, one `use` away from calling the domain directly instead of going through the network.
  - **(c) A windowless mode of `rol-client`** (`--bot`): exactly the client's network code, but every bot a process
    linking wgpu, and the client gains a mode for tests.
  - **Recommendation: (a)**: the compiler keeps the bot honest, and one process holds hundreds of them.
  - **Expert view**: **keep (a), filling two gaps** (`game-architect`, 2026-12-28). (1) **The bot needs the data
    hash** for its `Hello`, which
    `rol-protocol` and `tokio` alone do not give: it either reads the manifest (bringing `rol-world` as a dependency,
    acceptable) or takes `--data-hash`; the end-to-end test passes it directly. (2) Its goals "on the ground" would need
    ground in the bot: drop it, the server's rule decides and the spawn's flat area covers the radius (applied in the
    tests). Also: the architecture rules for the bot (no `rol-server`, `rol-infrastructure` or renderer);
    `rol-infrastructure` uses the bot only as a dev-dependency, which the check (normal and build edges) already
    allows; the seeded generator our own, as the tests' `Hash`, without the `rand` crate.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow the expert: (a) `rol-bot`, reading the
    manifest through `rol-world`** for its data hash (found as the client finds the cooked region, so `cargo run -p
    rol-bot -- --count 20` needs no hash typed), the end-to-end test passing the hash directly; goals without ground;
    its own seeded generator, no `rand`.
  - **Owner's choice** (2026-12-28): the synthesis: (a) a crate `rol-bot`, its program reading the manifest through
    `rol-world` for the data hash, the end-to-end test passing it directly; goals without ground; its own seeded
    generator. The owner followed the synthesis on every decision.

- **D13. `cargo-deny`** (answered 2026-12-28) (PLAN 5: due now, "an external tool, not a 'when installed' step of the single gate";
  milestone 9, D15 (b): the cooker's licenses were checked by hand). `cargo-deny` 0.22.3 (`rust_version` 1.95, so it
  installs with the pinned toolchain), installed with `cargo install` like `puffin_viewer`, configured by a `deny.toml`:
  **licenses** (an allow list: MIT, Apache-2.0, Zlib, BSD, Unicode-3.0...), **bans** (duplicate versions, forbidden
  crates), **sources** (crates.io only), all offline; **advisories** (the RustSec database, fetched from GitHub: needs
  the
  network, and a new advisory can fail an unchanged tree overnight).
  - **(a) A required step of `cargo xtask check`**, advisories included: failing with the install command when missing;
    the gate then needs the network.
  - **(b) A command of its own** (`cargo xtask deny`), run by `finish-milestone` and whenever a dependency is added.
  - **(c) Licenses, bans and sources in `cargo xtask check`** (offline, required), **advisories in `cargo xtask deny`**
    (network), run by `finish-milestone`.
  - **(d) Keep checking by hand.**
  - **Recommendation: (c)**: what a commit can break is checked on every commit without the network; what the world can
    break overnight is checked when a milestone ends.
  - **Expert view**: **keep (c)** (`game-architect`, 2026-12-28); the version checks (0.22.3, `rust_version` 1.95).
    The configuration needs care or it
    fails on the first day: **duplicate versions as `warn`, not `deny`** (the lock already has `windows-sys` in four
    versions, `thiserror` 1 and 2, `miniz_oxide` 0.8 and 0.9); **`allow-wildcard-paths = true`** (the workspace's path
    dependencies have no version); **`[graph] targets`** with the three triples, so crates that exist only for
    WebAssembly are not judged; **ban `ring`, `aws-lc-sys` and `openssl-sys` explicitly**, the machine-readable form of
    "no C" (banning `cc` is impossible: 1.13.0 is in the lock); **the CI workflow must install `cargo-deny`**, or the
    manual check breaks.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow the expert: (c) with its configuration**:
    duplicate versions as `warn`, wildcard paths allowed, the three targets in `[graph]`, `ring`, `aws-lc-sys` and
    `openssl-sys` banned, the manual workflow installing `cargo-deny`.
  - **Owner's choice** (2026-12-28): the synthesis: (c) with the expert's configuration (duplicates as `warn`, wildcard
    paths allowed, the three targets, `ring`, `aws-lc-sys` and `openssl-sys` banned, the workflow installing it). The
    owner followed the synthesis on every decision.

- **D14. The size of the milestone** (answered 2026-12-28). The roadmap's entry holds the protocol, two crates, a bot, the first
  end-to-end test, metrics, GM commands, the handshake and the client online, the largest entry since milestone 10,
  which was split (its foliage became milestone 11).
  - **(a) One milestone**, in the build order above.
  - **(b) One milestone with a stopping point after step 3** (two windows and the bots working, the end-to-end test
    passing): the agent stops there and asks the owner whether step 4 (GM commands, metrics and configuration,
    `cargo-deny`) stays or becomes a milestone of its own, as milestone 11 stopped after impostors (D9 (b)).
  - **(c) Split now**: milestone 13 the protocol, the server, the bot and the client online; a new milestone after it
    the operations (GM commands, metrics, configuration, `cargo-deny`); the roadmap renumbered by this milestone's pull
    request.
  - Fact added after the reviews: D15 to D18 add scope (a preamble, a teleport message, back-pressure) after this
    decision was written, and the part up to the stopping point is still the largest (planner review).
  - **Recommendation: (b)**: the visible result comes first and the owner decides with the real size in front of them.
  - **Expert view**: **keep (b), with one adjustment** (`game-architect`, 2026-12-28): **move `cargo-deny` to step 1
    or 2**. The roadmap's note ties it
    to the server's dependencies, and `tokio` and `postcard` enter in those steps; leaving it in step 4, which may
    become
    another milestone, goes against the note. It is small.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow the expert: (b), with `cargo-deny` moved to
    step 1** (it enters with `postcard`, the first new dependency). The stopping point lets the owner judge step 4 with
    the real size in front of them, as milestone 11 did; step 4 then holds the GM commands, the metrics and the
    configuration, and D17's mirror test runs on scripted messages in step 3.
  - **Owner's choice** (2026-12-28): the synthesis: (b), a stopping point after step 3, with `cargo-deny` moved to step
    1. The owner followed the synthesis on every decision.

- **D15. A fixed preamble before the handshake** (answered 2026-12-28) (raised by the expert review, which called it the most
  important choice the draft missed). If version 3's `Hello` changes shape, a version 2 server cannot even decode it to
  answer `ProtocolMismatch`: with `postcard`, a message's layout is its type's, so the version inside it is readable
  only
  while the layout before it is unchanged.
  - **(a) Magic bytes and the version as a little-endian `u32`** sent before any encoded message, in a layout that never
    changes, and the server's refusal of a version in a fixed layout too; anything else (a port scanner, an HTTP
    request)
    is dropped at once.
  - **(b) The version as the first field of `Hello`**, relying on its position staying first in every future version.
  - **Recommendation: (a)**: a few bytes and a test of fixed bytes make version checks survive any change to the
    messages.
  - **Expert view** (`game-architect`, 2026-12-28): raised it; recommends (a), also because it turns away port scanners
    and HTTP.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow both: (a)**: a few bytes under a fixed-bytes
    test, and the server drops a port scanner or a browser at its first read.
  - **Owner's choice** (2026-12-28): the synthesis: (a), magic bytes and the version as a little-endian `u32` before any
    message, the refusal in a fixed layout. The owner followed the synthesis on every decision.

- **D16. The name of the network's unit** (answered 2026-12-28) (raised by the expert review). "Frame" already means the render frame
  in the client ("the frame thread drains frames"), and CONVENTIONS 7.1, rule 6, asks for names by role.
  - **(a) "message"** for what is carried, its length prefix part of the codec, with no word of its own; **(b)**
    another term (for example "packet" or "envelope"), written in the glossary.
  - **Recommendation: (a)**: one word fewer, and "message" is already what the protocol's types are called; this spec's
    "frame" for the network becomes "message" when the scope is rewritten.
  - **Expert view** (`game-architect`, 2026-12-28): raised it; suggests "message" with a length prefix, or another term
    in the glossary.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow both: (a) "message"**, the scope and the
    criteria rewritten so "frame" means only the render frame.
  - **Owner's choice** (2026-12-28): the synthesis: (a) "message". The owner followed the synthesis on every decision.

- **D17. A teleport in the protocol** (answered 2026-12-28) (raised by the expert review, from D7 and D9). Without a mark, a 4 km
  teleport is interpolated as a 50 ms flight across the map.
  - **(a) A reliable event, `PlayerTeleported { id, position, tick }`**: the mirror drops its buffered states before
    that tick and starts again there; it is one of the "reliable events" of D1's reframed seam.
  - **(b) A discontinuity mark in the state** (a counter per player that changes at each teleport): self-contained, so
    it survives a lost state over UDP later, but the state grows by a field for a rare event.
  - **Recommendation: (a)**: a teleport is an event, and D1's seam already carries events reliably.
  - **Expert view** (`game-architect`, 2026-12-28): raised it, either a message or a mark in the state, without
    choosing between them.
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow the drafter: (a) `PlayerTeleported { id,
    position, tick }`** on D1's reliable path; its tick lets the mirror drop the states before it even when, from
    milestone 14, states travel on another channel, and (b) would grow every state for a rare event.
  - **Owner's choice** (2026-12-28): the synthesis: (a) a reliable `PlayerTeleported { id, position, tick }`. The owner
    followed the synthesis on every decision.

- **D18. Back-pressure, open connections and where the server listens** (answered 2026-12-28) (raised by the expert review, from D8
  and D9).
  - **The outgoing queue**: each connection's queue bounded (for example one second of messages, or 64 KiB), a client
    that does not drain it disconnected and logged; or unbounded (a stalled client grows the server's memory without
    end while the whole state goes out every tick).
  - **Open connections**: a cap counting the connections still in the handshake (for example the capacity plus 32), so
    a flood of half-open connections cannot exhaust the server before `ServerFull` ever applies; or only the space's
    capacity.
  - **Where it listens by default**: `127.0.0.1` (only this machine; another machine needs `--listen`), or every
    interface. Facts: D9's GM by name has no password; a listener on every interface may make macOS's firewall ask
    for permission after every rebuild if the firewall is on (not verified).
  - **Recommendation**: the bounded queue, the cap with the handshake counted, and `127.0.0.1` by default, each value
    configuration (D10), the end-to-end test covering the first two.
  - **Expert view** (`game-architect`, 2026-12-28): raised them: the bounded queue with disconnection and the cap
    counting the handshake (D8), listening on `127.0.0.1` by default (D9).
  - **Synthesis** (the agent working with the owner, 2026-12-28): **follow both: the bounded queue, the cap counting
    handshakes, and `127.0.0.1` by default**, each a configuration value with a default (the queue bounded in bytes, for
    example 64 KiB, about ten seconds of the whole state with 20 players), the end-to-end test covering the first two.
  - **Owner's choice** (2026-12-28): the synthesis: a bounded outgoing queue (in bytes, for example 64 KiB)
    disconnecting a client that does not drain it, a cap on open connections counting handshakes, `127.0.0.1` by
    default; each a configuration value with a default. The owner followed the synthesis on every decision.

## Acceptance criteria

- Every client and server message encodes and decodes to itself, each variant at its limits (the longest name, the
  largest coordinates, tick 0 and the largest tick). `[check: rol-protocol every_message_round_trips]`
- The preamble and a few fixed messages encode to the bytes recorded in the test, so a codec update that changes the
  format fails (D2, D15). `[check: rol-protocol messages_encode_to_their_recorded_bytes]`
- The decoder never panics on random or mutated input: it returns a message or an error; a length over the limit is
  refused before the message is read, and bytes left after a message are refused. `[check: rol-protocol
  decoding_arbitrary_bytes_never_panics and an_oversized_message_is_refused_unread]`
- The accumulator gives the same whole messages whatever the split of the reads (one byte at a time, several messages
  in one read). `[check: rol-protocol messages_come_out_whole_across_any_split]`
- The server's ground keeps only the cells' core heights and answers every ground query bit for bit as the full cell
  does (D4). `[check: rol-world core_heights_answer_as_the_full_cell]`
- The space is deterministic: the same entries, goals and teleports at the same ticks give the same players, bit for
  bit, and a player walks exactly as `rol-sim`'s `Movement` alone does. `[check: rol-server
  the_same_commands_give_the_same_space_bit_for_bit and a_player_walks_as_the_walking_rule_does]`
- Every operation's accepted and denied paths record the exact events: entering, a full space, a taken name (another
  case included), an invalid name, walking, a goal outside the region, leaving, teleporting onto walkable ground and
  refused elsewhere. `[check: rol-server tests
  named by operation and denial]`
- The server refuses to start without the cooked region or with a bad cell, naming the file. `[check:
  rol-infrastructure a_bad_cell_stops_the_server_at_startup]`
- Two bots on a real server see each other: both welcomed and told about each other, one walks and both see it end
  exactly where the walking rule puts it, the other having seen its positions tick after tick, in order; one leaves and
  the other is told. `[check: rol-infrastructure two_bots_see_each_other_walk]`
- A client of another protocol version is answered in the preamble's fixed layout and one of another data hash refused
  with `DataMismatch`; a full space and a taken name are refused; a malformed message, a message not allowed before the
  handshake and a client over the rate are disconnected with a logged reason. `[check: rol-infrastructure handshake and misbehaving client tests]`
- The tick loop follows D5's policy under a test clock: on time it runs one tick per 50 ms; after a stall it catches up
  as D5 says and counts what it dropped; the window's average and worst are what the ticks took. `[check:
  rol-infrastructure tick loop tests]`
- Each GM command does what it says: the console's `teleport`, `kick`, `list` and `metrics` through its parser, the
  `GameMaster` teleport through the protocol, which disconnects a name the configuration does not list; a teleport
  sends `PlayerTeleported`. `[check: rol-infrastructure game master tests]`
- The client's frame never waits for the network, and a mirror is drawn between the states around its delay, exactly
  on a state when the delay falls on it; its playback snaps back to "newest minus 2 ticks" when it leaves the window,
  and state for an id never announced is ignored (D7). `[check: rol-client the_frame_never_waits_for_the_network,
  a_mirror_is_drawn_between_the_states_around_its_delay, a_drifting_playback_snaps_back and
  state_of_an_unannounced_player_is_ignored]`
- Online, the own character is a mirror: a click sends `WalkTo` and the capsule moves only with the server's states
  (D6 (a)). `[check: rol-client the_own_character_follows_the_servers_states]`
- A remote player is drawn where the server puts it: a capture fed scripted states by a fake connection shows the
  mirror's capsule at the projected position of the state interpolated for that frame.
  `[accept: acceptance_remote_player_is_drawn_where_the_server_puts_it]`
- Without `--connect` the client behaves as before this milestone: milestones 3 to 12's acceptance tests pass unchanged:
  `[accept: acceptance_capture_is_the_same_every_run]`, `[accept: acceptance_axes_are_drawn]`,
  `[accept: acceptance_boxes_surround_the_cubes]`, `[accept: acceptance_debug_text_is_drawn]`,
  `[accept: acceptance_msaa_smooths_edges]`, `[accept: acceptance_far_view_renders_the_far_cube]`,
  `[accept: acceptance_depth_cuts_at_the_ground]`, `[accept: acceptance_texture_is_upright]`,
  `[accept: acceptance_srgb_texture_is_decoded]`, `[accept: acceptance_mipmaps_smooth_the_distant_ground]`,
  `[accept: acceptance_terrain_matches_the_ground_query]`, `[accept: acceptance_terrain_shows_its_layers]`,
  `[accept: acceptance_terrain_is_lit_by_its_normals]`, `[accept: acceptance_character_stands_on_the_ground]`,
  `[accept: acceptance_chase_camera_sees_past_the_hill]`, `[accept: acceptance_cells_meet_without_cracks]`,
  `[accept: acceptance_character_walks_across_a_cell_border]`, `[accept: acceptance_sky_is_drawn]`,
  `[accept: acceptance_terrain_reaches_the_horizon]`, `[accept: acceptance_fog_fades_distant_terrain]`,
  `[accept: acceptance_lod_levels_meet_without_cracks]`, `[accept: acceptance_props_stand_where_placed]`,
  `[accept: acceptance_prop_levels_switch_unnoticed]`, `[accept: acceptance_props_are_tinted_by_level]`,
  `[accept: acceptance_stress_scene_reports_its_numbers]`, `[accept: acceptance_props_show_their_textures]`,
  `[accept: acceptance_props_reach_beyond_the_ring]`, `[accept: acceptance_trees_do_not_pop_at_the_ring_edge]`,
  `[accept: acceptance_far_props_fade_at_their_end]`, `[accept: acceptance_foliage_is_cut_by_its_alpha]`,
  `[accept: acceptance_foliage_keeps_its_coverage_far_away]`, `[accept: acceptance_impostor_matches_its_tree]`,
  `[accept: acceptance_cross_fade_leaves_no_holes]`, `[accept: acceptance_double_sided_foliage_shows_its_back_face]`,
  `[accept: acceptance_objects_cast_shadows_on_the_ground]`, `[accept: acceptance_terrain_shadows_itself]`,
  `[accept: acceptance_foliage_casts_cut_shadows]`, `[accept: acceptance_shadows_hold_still_as_the_camera_moves]`,
  `[accept: acceptance_cascades_meet_without_seams]`, `[accept: acceptance_cascade_tint_matches_the_cpu_choice]`,
  `[accept: acceptance_shadows_fade_at_their_reach]`, `[accept: acceptance_sunlit_surfaces_show_no_acne]`
- The architecture holds: `rol-server` depends on neither `rol-protocol`, the network nor the infrastructure; `rol-bot`
  on neither the server's crates nor the renderer (D12); `rol-protocol` on `serde` and `postcard` only (D2);
  `rol-client` not on `tokio` (D3); `rol-server`'s modules respect D11's layers. `[check: cargo xtask arch]`
- The dependencies pass `cargo-deny`'s licenses, bans (`ring`, `aws-lc-sys` and `openssl-sys` banned) and sources as a
  required step of `cargo xtask check`, offline (D13 (c)). `[check: cargo xtask check runs cargo-deny's licenses, bans
  and sources]`
- `cargo xtask deny` checks the advisories and passes when the milestone ends, its result in the pull request.
  `[owner]`
- The handshake's edges: a wrong preamble (D15) is dropped without an answer, and a client of another version is
  answered in the preamble's fixed layout whatever its messages look like; a client silent past the handshake's or the
  idle time limit is disconnected, and an invalid name refused (D8). `[check: rol-infrastructure handshake edge tests]`
- Back-pressure (D18): a client that does not read is disconnected once its outgoing queue is full, and connections
  beyond the cap, handshakes included, are refused. `[check: rol-infrastructure back-pressure tests]`
- A teleport (D17) moves a mirror at once, without interpolating across the jump. `[check: rol-client
  a_teleported_mirror_does_not_fly]`
- A lost connection is logged and shown in the overlay's state. `[check: rol-client
  a_lost_connection_is_logged_and_shown]`
- `cargo xtask check` passes on macOS, Windows and Linux lints, every new crate included. `[check]`
- With the server running and two windows connected, a click in one walks its capsule in both, the other window's copy
  moving smoothly (no jumps, no stutter) after the expected delay. `[owner]`
- With the owner's name listed as a game master, `T` teleports the own character to the ground under the mouse, seen
  in both windows without flying across. `[owner]`
- Twenty bots from the bot program wander around the spawn in the window, and the server's log shows its tick time,
  players and bytes once per window. `[owner]`
- Stopping the server: each window keeps drawing, its overlay saying the connection is lost. `[owner]`

## Tests

`cargo xtask check` (no GPU):

- **`rol-protocol`**: a round trip of every message at its limits; the preamble and fixed messages against recorded
  bytes; leftover bytes after a message refused; the accumulator (a message split across reads, two messages in one
  read, a length over the limit); the handshake's checks (another version, another data hash, names); the decoder's
  fuzzing by a seeded generator (D2 (i)).
- **`rol-world`**: the core heights answering every ground query as the full cell (D4).
- **`rol-server`**: every operation's accepted and denied paths with their exact events (CONVENTIONS 11); the tick
  applying commands in arrival order; a player walking exactly as `Movement` alone; the determinism test (seeded entries
  and goals over a seeded ground, run twice, compared bit for bit); the GM operations.
- **`rol-infrastructure`**: startup failures (no region, a bad cell); the scheduler as a pure function (on time, after a
  stall at most 5 ticks and the rest dropped, the counts) and the tick loop under a test clock, the state sent after
  every tick run (D5); the handshake's refusals; the limits; the end-to-end test with two bots; the GM commands through
  the console's parser and through the protocol (a name not listed disconnected); the metrics' arithmetic and their
  log line; back-pressure and the cap on connections (D18); the default address `127.0.0.1`.
- **`rol-bot`**: its goals from a seed stay within the radius (the server's rule decides the ground, and the spawn's
  flat area covers the radius); what it records from scripted messages; its data hash read from a manifest.
- **`rol-client`**: the reading and writing threads against a fake stream (messages in, messages out, a lost
  connection); the frame never waiting for them; a mirror's interpolation (between states, exact on a state, a gap,
  the snap back, an unannounced id, a player appearing and leaving); the own character as a mirror (D6), a teleported
  mirror, a lost connection; `T` sending `GameMaster`; the command line (`--connect`, `--name` required with it).
- **Changed by design** (CONVENTIONS 11; planner review): the tests of `scene/character.rs`, `app/session.rs`,
  `app/capture.rs`, `app/stress.rs` and the acceptance tests' code where D6 renames the offline character (their names
  and what they check unchanged); `rol-protocol`'s types `MoveInput` and `Snapshot` replaced (and the log of
  `PROTOCOL_VERSION` in `app/mod.rs`); the module rule's tests in `crates/xtask/src/module_layers.rs` when it reads a
  `lib.rs` root.
- **`xtask`**: the new architecture rules and module layers (their violations reported), the module rule on a `lib.rs`
  root, `cargo-deny`'s step in the check (a missing tool reported with its install command) and `cargo xtask deny`.

`cargo xtask accept` (GPU): every existing acceptance test, offline and unchanged;
`acceptance_remote_player_is_drawn_where_the_server_puts_it` (new).

## New concepts

To explain to the owner in Portuguese in the pull request:

- **The authoritative server** and the client as presentation: why the client sends intent (a goal) and never a
  position, and what that costs in latency before milestone 14's prediction.
- **Sockets**: TCP (a reliable, ordered byte stream), UDP (datagrams that may be lost or reordered), QUIC (streams and
  datagrams over UDP, encrypted); **head-of-line blocking**; Nagle's algorithm and why games turn it off.
- **Length prefixes**: a byte stream has no messages, so each message gets a length; a maximum length as the first
  defense.
- **Serialization**: a codec, `serde`'s derives, variable-length integers, a stable wire format, versioning the
  protocol.
- **The handshake**: the preamble with the protocol version, the data hash, and why both sides must agree on the
  ground.
- **An async runtime**: tasks, an event loop over sockets that are ready, why a server with hundreds of connections uses
  one and a client with one connection does not; channels between the network and the simulation's thread.
- **The server's fixed tick**, the overrun and its remedies (catching up, capping, time dilation), the tick budget and
  its measures (average and worst).
- **Snapshot interpolation**: drawing remote players in the past, between two states, and the interpolation delay.
- **Mirrors**: the client's copies of server entities, and the line between presentation and authority.
- **The domain in Rust** (CONVENTIONS 5, seen working for the first time): an aggregate with private fields and
  meaningful operations, denials as types, domain events translated into messages at the boundary, the `Space` as the
  orchestrator, one factory per aggregate, time injected.
- **Layers between a crate's modules** on the server, checked by a machine.
- **Never trusting the client**: validating every message, rate limits, disconnecting.
- **Bots and end-to-end tests**: real sockets, a test clock, waiting on conditions instead of sleeping.
- **Fuzzing** a decoder; **structured logs** (key-value fields with `log`; spans, which `tracing` adds later);
  **metrics**.
- **A fixed preamble** and magic bytes (D15); **keep-alive** and idle limits (D8); **back-pressure** (D18); **an
  injected monotonic clock** (D5); **a seam with two ways to send** (reliable events, state where the newest wins; D1).
- **Supply-chain checks** (`cargo-deny`): licenses, advisories, duplicate versions, sources; and **why a C build script
  matters** to a project that lints three platforms from one machine.

## Notes for the plan

- *For milestone 14* (open questions raised by the expert review): **the rules' version in the handshake**: changing
  `WALKABLE_SLOPE` does not change `PROTOCOL_VERSION`; harmless here (the online client does not simulate), but with
  prediction a client and a server from different commits diverge, so the protocol's version must cover `rol-sim`'s
  rules or a hash of them joins the handshake; **what the ~10 KB/s per player counts**: payload or bytes on the wire
  (TCP/IP headers add about 1 KB/s at 20 packets a second).
- *For milestone 14*: if D1's unreliable channel is `renet` with `renet_netcode` (it passes the lint), `tokio` is no
  longer needed for the network; D1's seam with two classes of message and D7's tolerance of unknown ids are ready for
  it; by D1, whether head-of-line blocking shows under 2% of loss and 150 ms, and the unreliable channel
  that answers it; `WalkTo` gains the client's tick for prediction; D7's replication is replaced (snapshots or walk
  events, quantization, deltas, the area of interest); the client's clock follows the server's tick numbers (with D5's
  dropped ticks); the server checking a goal's walkability.
- *For milestone 15*: the GM commands spawn and heal; text input in the game interface could replace D9's debug key.
- *For milestone 16*: facing (`yaw`) returns to the protocol with the skinned character; remote characters' names over
  their heads with the game interface.
- *For milestone 20*: the spawn point becomes region data (D8).
- *For milestone 22*: encryption (D1: TLS over TCP with a pure-Rust provider first; `rustls-graviola` passes the lint
  but needs x86_64 CPUs from about 2014, `adx`, `bmi2`, `avx2`, so a RustCrypto provider is the alternative to weigh,
  not verified); game durations count ticks while checkpoints count real time (simulated time lags when D5 drops
  ticks); the entity's id apart from the character's id; accounts replacing names, GM roles
  replacing D9's list of names, the audit log of GM commands, the configuration file (D10) if not already.
- *For milestone 22*: reconnecting after a lost connection, with sessions and their tokens (planner review).
- *For milestone 25*: a graceful shutdown telling the clients, the metrics of entities and memory, crash reports
  (PLAN 3's operations; planner review).
- *For milestones 21 and 25*: `tracing` when there are several services and tracing across them (D10's expert view);
  `cargo-deny`'s advisories in a scheduled job.
- *`postcard` 2.0*: migrate when it is stable; the fixed-bytes test shows whether the format changed.
- *For milestone 25*: the bot program is the seed of the load tests; metrics exported (D10 (ii)); time dilation (D5 (c))
  if sustained overload shows; the server's region (D4) streamed if regions grow.
