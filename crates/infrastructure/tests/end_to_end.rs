//! The end-to-end tests (milestone 13; docs/CONVENTIONS.md, section 11): a real server in this
//! process, on `127.0.0.1` and a port the system chooses, its tick loop on a **test clock** the
//! test advances one tick at a time, over a small region written by the test; real sockets;
//! bots and raw clients that connect, walk, misbehave and leave, with assertions on what each
//! is told. Every wait is on a condition with a deadline, never a fixed sleep.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use glam::Vec2;
use rol_bot::{Bot, JoinError, Observed};
use rol_infrastructure::console::parse;
use rol_infrastructure::test_region::{TestRegion, ramp_ground};
use rol_infrastructure::{Config, ManualClock, Server, load_region};
use rol_protocol::{
    ClientMessage, CommandOutcome, DisconnectReason, GameMasterOrder, MessageReader,
    PROTOCOL_VERSION, Position, Preamble, RejectReason, ServerMessage, encode_to_vec,
};
use rol_sim::{Movement, PLAYER_SPEED, TICK};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;

/// How long any wait may take before the test fails.
const DEADLINE: Duration = Duration::from_secs(10);

const SPAWN: Vec2 = Vec2::new(9.0, 13.0);

struct TestServer {
    server: Server,
    clock: ManualClock,
    data_hash: u64,
    root: PathBuf,
    runtime: Runtime,
}

impl TestServer {
    fn start(name: &str, configure: impl FnOnce(&mut Config)) -> Self {
        let root = std::env::temp_dir()
            .join(format!("rol-end-to-end-{}", std::process::id()))
            .join(name);
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a temporary directory");
        let region = TestRegion::small();
        region
            .write(&root, ramp_ground)
            .expect("the region is written");
        let mut config = Config::new(root.clone());
        config.listen = SocketAddr::from(([127, 0, 0, 1], 0));
        configure(&mut config);
        let clock = ManualClock::new();
        let loaded = load_region(&root).expect("the region loads");
        let server = Server::start(&config, loaded, clock.clone()).expect("the server starts");
        // the first tick runs at once, at time zero
        assert!(server.wait_for_tick(1, DEADLINE), "the first tick runs");
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_io()
            .enable_time()
            .build()
            .expect("a runtime");
        Self {
            server,
            clock,
            data_hash: region.source,
            root,
            runtime,
        }
    }

    fn addr(&self) -> SocketAddr {
        self.server.local_addr()
    }

    /// One tick: the clock moves 50 ms and the test waits for the tick to have run.
    fn step(&self) {
        let next = self.server.tick() + 1;
        self.clock.advance(TICK);
        assert!(
            self.server.wait_for_tick(next, DEADLINE),
            "tick {next} runs"
        );
    }

    /// Ticks one at a time until `done` holds (checked before each tick), for at most the
    /// deadline in real time: a tick costs microseconds, so a round trip through the network
    /// may take many of them, and what the tests compare never depends on how many.
    fn step_until(&self, what: &str, mut done: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + DEADLINE;
        while std::time::Instant::now() < deadline {
            if done() {
                return;
            }
            self.step();
        }
        panic!("{what} did not happen in time");
    }

    fn join_as(&self, name: &str, data_hash: u64) -> Result<Bot, JoinError> {
        let (addr, owned) = (self.addr(), name.to_owned());
        let joining = self
            .runtime
            .spawn(async move { Bot::join(addr, &owned, data_hash).await });
        self.step_until(&format!("{name} joining"), || joining.is_finished());
        self.runtime
            .block_on(joining)
            .expect("the joining task ends")
    }

    fn join(&self, name: &str) -> Bot {
        self.join_as(name, self.data_hash)
            .unwrap_or_else(|error| panic!("{name} joins: {error}"))
    }

    /// Waits, in real time, until `bot` observes `condition`.
    fn wait(&self, bot: &Bot, what: &str, condition: impl FnMut(&Observed) -> bool) {
        assert!(
            self.runtime.block_on(bot.wait_until(DEADLINE, condition)),
            "{} never saw {what}",
            bot.name()
        );
    }

    /// Ticks until `bot` observes `condition`.
    fn step_until_seen(&self, bot: &Bot, what: &str, mut condition: impl FnMut(&Observed) -> bool) {
        self.step_until(what, || condition(&bot.observed()));
    }

    fn send(&self, bot: &Bot, message: ClientMessage) {
        self.runtime
            .block_on(bot.send(&message))
            .expect("the message is sent");
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn position(x: f32, y: f32, z: f32) -> Position {
    Position { x, y, z }
}

/// Milestone 13's end-to-end test, on walks (milestone 14, D1 (b)): two bots on a real server
/// see each other; one walks and both are told the walk once, and following it with `rol-sim`'s
/// arithmetic puts it **exactly** where the walking rule alone does, tick after tick; one leaves
/// and the other is told.
#[test]
fn two_bots_see_each_other_walk() {
    let test = TestServer::start("two-bots", |_| {});
    let alice = test.join("alice");
    let bob = test.join("bob");
    let (a, b) = (alice.id(), bob.id());
    assert_ne!(a, b);
    // bob's welcome lists alice; alice is told bob came into view
    assert_eq!(
        bob.observed().names.get(&a).map(String::as_str),
        Some("alice")
    );
    test.wait(&alice, "bob enter", |seen| seen.entered.contains(&b));
    assert_eq!(
        alice.observed().names.get(&b).map(String::as_str),
        Some("bob")
    );

    let goal = Vec2::new(20.0, 13.0);
    let walked = |seen: &Observed| {
        seen.walk(a)
            .is_some_and(|walk| walk.move_goal == Some(goal))
    };
    test.runtime
        .block_on(alice.walk_to(goal.x, goal.y))
        .expect("sent");
    test.step_until("alice's walk, told to both", || {
        walked(&bob.observed()) && walked(&alice.observed())
    });
    let walk = bob.observed().walk(a).expect("alice walks");
    assert_eq!(alice.observed().walk(a), Some(walk));
    assert_eq!(walk.from, glam::Vec3::new(SPAWN.x, 0.0, SPAWN.y));
    assert!(
        matches!(
            alice.observed().acknowledged.last(),
            Some((_, CommandOutcome::Applied { tick })) if *tick == walk.start.number()
        ),
        "alice's walk is acknowledged at its tick"
    );

    // the same walk alone, by the walking rule on the same ground
    let ground = load_region(&test.root).expect("the region loads").cells;
    let mut alone = Movement::standing(&ground, SPAWN, PLAYER_SPEED)
        .expect("ground at the spawn")
        .walk_to(goal);
    let mut expected = Vec::new();
    while alone.is_walking() {
        alone = alone.step(&ground);
        let p = alone.position();
        expected.push(Vec2::new(p.x, p.z));
    }
    assert_eq!(expected.len(), 44, "11 m at 0.25 m a tick");
    let bits = |v: Vec2| [v.x.to_bits(), v.y.to_bits()];
    for (watcher, seen) in [
        ("bob", bob.observed().clone()),
        ("alice", alice.observed().clone()),
    ] {
        let start = walk.start.number();
        assert_eq!(seen.horizontal_at(a, start - 1), Some(SPAWN), "{watcher}");
        for (k, at) in expected.iter().enumerate() {
            let tick = start + k as u64;
            let followed = seen.horizontal_at(a, tick).expect("alice is known");
            assert_eq!(bits(followed), bits(*at), "{watcher}, tick {tick}");
        }
        assert_eq!(seen.horizontal_at(a, start + 1000), Some(goal));
        // told once: the walk, not a position every tick
        assert_eq!(seen.walks.get(&a).map(Vec::len), Some(2), "{watcher}");
    }

    drop(bob);
    test.step_until_seen(&alice, "bob leave", |seen| seen.left.contains(&b));
    assert!(!alice.observed().names.contains_key(&b));
}

/// A client of another protocol version is answered with the server's preamble, whatever its
/// messages look like (D15), and the connection is closed.
#[test]
fn a_client_of_another_protocol_version_is_told_the_servers() {
    let test = TestServer::start("other-version", |_| {});
    let answer = test.runtime.block_on(async {
        let mut stream = TcpStream::connect(test.addr()).await.expect("connects");
        let mut bytes = Preamble {
            version: PROTOCOL_VERSION + 1,
        }
        .encode()
        .to_vec();
        // a version 3 Hello of another shape: whatever it is, it is never read
        bytes.extend_from_slice(&[9, 9, 9, 9, 200, 1, 2, 3]);
        stream.write_all(&bytes).await.expect("sent");
        read_to_end(&mut stream).await
    });
    assert_eq!(&answer[..], Preamble::ours().encode());
}

/// Anything that does not start with the preamble is dropped without an answer (D15).
#[test]
fn a_connection_without_the_preamble_is_dropped_unanswered() {
    let test = TestServer::start("no-preamble", |_| {});
    let answer = test.runtime.block_on(async {
        let mut stream = TcpStream::connect(test.addr()).await.expect("connects");
        stream
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .await
            .expect("sent");
        read_to_end(&mut stream).await
    });
    assert!(answer.is_empty(), "{answer:?}");
}

/// Reads until the server closes the connection (or resets it).
async fn read_to_end(stream: &mut TcpStream) -> Vec<u8> {
    let mut all = Vec::new();
    let read = tokio::time::timeout(DEADLINE, async {
        let mut buffer = [0; 4096];
        while let Ok(count @ 1..) = stream.read(&mut buffer).await {
            all.extend_from_slice(&buffer[..count]);
        }
    });
    read.await.expect("the server closes the connection");
    all
}

/// Everything a raw client is sent after its preamble, decoded.
fn server_messages(bytes: &[u8]) -> Vec<ServerMessage> {
    let mut reader = MessageReader::new(1 << 20);
    reader.push(bytes);
    assert_eq!(reader.read_preamble(), Ok(Some(Preamble::ours())));
    let mut messages = Vec::new();
    while let Some(message) = reader.read_message().expect("valid messages") {
        messages.push(message);
    }
    messages
}

#[test]
fn a_client_of_another_data_hash_is_refused() {
    let test = TestServer::start("other-data", |_| {});
    let refused = test.join_as("alice", test.data_hash + 1);
    assert_eq!(
        refused.err().and_then(|error| error.rejected()),
        Some(RejectReason::DataMismatch {
            server_data_hash: test.data_hash
        })
    );
}

/// A client of other rules is refused by name (milestone 14, D8 (b')): it would predict walks
/// the server does not walk.
#[test]
fn a_client_of_other_rules_is_refused() {
    let test = TestServer::start("other-rules", |_| {});
    let (addr, data_hash) = (test.addr(), test.data_hash);
    let joining = test.runtime.spawn(async move {
        Bot::join_with_rules(addr, "alice", data_hash, rol_sim::RULES_VERSION ^ 1).await
    });
    test.step_until("the refusal", || joining.is_finished());
    let refused = test
        .runtime
        .block_on(joining)
        .expect("the joining task ends")
        .expect_err("refused");
    assert_eq!(
        refused,
        JoinError::Handshake(rol_protocol::HandshakeError::RulesMismatch {
            server_rules_version: rol_sim::RULES_VERSION
        })
    );
}

#[test]
fn a_full_space_a_taken_name_and_an_invalid_name_are_refused() {
    let test = TestServer::start("refusals", |config| config.limits.capacity = 2);
    let _alice = test.join("Alice");
    assert_eq!(
        test.join_as("alice", test.data_hash)
            .err()
            .and_then(|error| error.rejected()),
        Some(RejectReason::NameTaken)
    );
    assert_eq!(
        test.join_as("two words", test.data_hash)
            .err()
            .and_then(|error| error.rejected()),
        Some(RejectReason::InvalidName)
    );
    let _bob = test.join("bob");
    assert_eq!(
        test.join_as("carol", test.data_hash)
            .err()
            .and_then(|error| error.rejected()),
        Some(RejectReason::ServerFull)
    );
}

/// A message that does not decode, or a length over the limit, disconnects.
#[test]
fn a_malformed_message_disconnects() {
    let test = TestServer::start("malformed", |_| {});
    let alice = test.join("alice");
    // a WalkTo cut short: variant 1 and two bytes of its x
    test.runtime
        .block_on(alice.send_bytes(&[3, 0, 0, 0, 1, 0, 0]))
        .expect("sent");
    test.wait(&alice, "the disconnection", |seen| seen.closed);
    assert_eq!(
        alice.observed().disconnected,
        Some(DisconnectReason::MalformedMessage)
    );
    let bob = test.join("bob");
    test.runtime
        .block_on(bob.send_bytes(&100_000_u32.to_le_bytes()))
        .expect("sent");
    test.wait(&bob, "the disconnection", |seen| seen.closed);
    assert_eq!(
        bob.observed().disconnected,
        Some(DisconnectReason::MalformedMessage)
    );
}

/// A message other than `Hello` before the handshake is done disconnects.
#[test]
fn a_message_before_the_handshake_disconnects() {
    let test = TestServer::start("before-handshake", |_| {});
    let answer = test.runtime.block_on(async {
        let mut stream = TcpStream::connect(test.addr()).await.expect("connects");
        let mut bytes = Preamble::ours().encode().to_vec();
        bytes.extend(encode_to_vec(&ClientMessage::WalkTo {
            tick: 1,
            x: 1.0,
            z: 1.0,
        }));
        stream.write_all(&bytes).await.expect("sent");
        read_to_end(&mut stream).await
    });
    assert_eq!(
        server_messages(&answer),
        [ServerMessage::Disconnected {
            reason: DisconnectReason::UnexpectedMessage
        }]
    );
}

#[test]
fn a_client_over_the_rate_is_disconnected() {
    let test = TestServer::start("rate", |config| {
        config.limits.messages_per_second = 5;
        config.limits.message_burst = 5;
    });
    let alice = test.join("alice");
    let burst: Vec<u8> = (0..20)
        .flat_map(|_| encode_to_vec(&ClientMessage::KeepAlive))
        .collect();
    test.runtime
        .block_on(alice.send_bytes(&burst))
        .expect("sent");
    test.wait(&alice, "the disconnection", |seen| seen.closed);
    assert_eq!(
        alice.observed().disconnected,
        Some(DisconnectReason::TooManyMessages)
    );
}

/// A client silent past the handshake's limit (before or after its preamble), or past the idle
/// limit once playing, is disconnected.
#[test]
fn silent_clients_are_disconnected() {
    let test = TestServer::start("silent", |config| {
        config.limits.handshake_timeout = Duration::from_millis(200);
        config.limits.idle_timeout = Duration::from_millis(300);
    });
    let (silent, preamble_only) = test.runtime.block_on(async {
        let mut silent = TcpStream::connect(test.addr()).await.expect("connects");
        let mut preamble_only = TcpStream::connect(test.addr()).await.expect("connects");
        preamble_only
            .write_all(&Preamble::ours().encode())
            .await
            .expect("sent");
        (
            read_to_end(&mut silent).await,
            read_to_end(&mut preamble_only).await,
        )
    });
    assert!(silent.is_empty());
    assert_eq!(
        server_messages(&preamble_only),
        [ServerMessage::Disconnected {
            reason: DisconnectReason::HandshakeTimedOut
        }]
    );
    let alice = test.join("alice");
    test.wait(&alice, "the disconnection", |seen| seen.closed);
    assert_eq!(alice.observed().disconnected, Some(DisconnectReason::Idle));
}

/// Back-pressure (D18): a client that does not read what it is sent is disconnected once its
/// outgoing queue is full, and its player leaves. Nothing goes out every tick since milestone 14
/// (D1 (b)), so a game master's teleports, each an event to everyone, fill the queue.
#[test]
fn a_client_that_does_not_read_is_disconnected() {
    let test = TestServer::start("not-reading", |config| {
        config.limits.outgoing_queue_bytes = 2048;
        config.limits.messages_per_second = 100_000;
        config.limits.message_burst = 100_000;
        config.game_masters = vec!["alice".into()];
    });
    let alice = test.join("alice");
    // a client that says hello, then never reads: a small receive buffer, so the bytes pile up
    // on the server's side soon
    let stalled = test.runtime.block_on(async {
        let socket = tokio::net::TcpSocket::new_v4().expect("a socket");
        socket.set_recv_buffer_size(1024).expect("a small buffer");
        let mut stream = socket.connect(test.addr()).await.expect("connects");
        let bytes = rol_protocol::hello("stalled", test.data_hash, rol_sim::RULES_VERSION);
        stream.write_all(&bytes).await.expect("sent");
        stream
    });
    test.step_until_seen(&alice, "the stalled client enter", |seen| {
        seen.names.values().any(|name| name == "stalled")
    });
    let stalled_id = *alice
        .observed()
        .names
        .iter()
        .find(|(_, name)| *name == "stalled")
        .expect("announced")
        .0;
    // every tick, a burst of teleports, each told to everyone (about a kilobyte, so alice's own
    // queue, which her reading empties between ticks, holds it); the kernel's buffers fill, then
    // the stalled client's outgoing queue. The ticks are paced by alice, who reads: unpaced, the
    // ticks would outrun every reader, alice included
    const BURST: usize = 40;
    let burst: Vec<u8> = (0..BURST)
        .flat_map(|k| {
            encode_to_vec(&ClientMessage::GameMaster(GameMasterOrder::TeleportSelf {
                x: 10.0 + (k % 2) as f32,
                z: 13.0,
            }))
        })
        .collect();
    let deadline = std::time::Instant::now() + DEADLINE;
    while !alice.observed().left.contains(&stalled_id) {
        assert!(
            std::time::Instant::now() < deadline,
            "the stalled client never left"
        );
        let told = alice.observed().teleported.len();
        test.runtime
            .block_on(alice.send_bytes(&burst))
            .expect("sent");
        test.step_until_seen(&alice, "the burst's teleports", |seen| {
            seen.closed || seen.teleported.len() >= told + BURST || seen.left.contains(&stalled_id)
        });
        assert!(
            !alice.observed().closed,
            "alice was disconnected: {:?}",
            alice.observed().disconnected
        );
    }
    drop(stalled);
}

/// Connections beyond the cap are refused, those still in their handshake counted (D18).
#[test]
fn connections_beyond_the_cap_are_refused() {
    let test = TestServer::start("cap", |config| config.limits.max_connections = 3);
    let (held, refused) = test.runtime.block_on(async {
        let mut held = Vec::new();
        for _ in 0..3 {
            let mut stream = TcpStream::connect(test.addr()).await.expect("connects");
            stream
                .write_all(&Preamble::ours().encode())
                .await
                .expect("sent");
            // the server's answer: it has counted this connection
            let mut answer = [0; 8];
            stream.read_exact(&mut answer).await.expect("answered");
            held.push(stream);
        }
        let mut fourth = TcpStream::connect(test.addr()).await.expect("connects");
        let _ = fourth.write_all(&Preamble::ours().encode()).await;
        (held, read_to_end(&mut fourth).await)
    });
    assert!(refused.is_empty(), "{refused:?}");
    drop(held);
}

/// A game master's teleport from the game (D9 (iii)): accepted from a listed name and seen by
/// everyone as a teleport, never a walk; refused, by disconnection, from a name not listed.
#[test]
fn a_game_masters_teleport_reaches_everyone_and_others_are_refused() {
    let test = TestServer::start("game-master", |config| {
        config.game_masters = vec!["Owner".into()];
    });
    let owner = test.join("owner");
    let bob = test.join("bob");
    let to = ClientMessage::GameMaster(GameMasterOrder::TeleportSelf { x: 30.0, z: 50.0 });
    test.send(&owner, to.clone());
    let id = owner.id();
    test.step_until_seen(&bob, "the teleport", |seen| {
        seen.teleported.iter().any(|&(who, ..)| who == id)
    });
    let (who, at, tick) = bob.observed().teleported[0];
    assert_eq!((who, at), (id, position(30.0, 0.0, 50.0)));
    // from the teleport's tick it stands there; before it, at the spawn: never in between
    let seen = bob.observed().clone();
    assert_eq!(seen.horizontal_at(id, tick), Some(Vec2::new(30.0, 50.0)));
    assert_eq!(
        seen.horizontal_at(id, tick + 100),
        Some(Vec2::new(30.0, 50.0))
    );
    assert_eq!(seen.horizontal_at(id, tick - 1), Some(SPAWN));
    // onto the ramp: too steep, refused (nothing is sent)
    test.send(
        &owner,
        ClientMessage::GameMaster(GameMasterOrder::TeleportSelf { x: 44.0, z: 50.0 }),
    );
    test.send(&bob, to);
    test.wait(&bob, "the disconnection", |seen| seen.closed);
    assert_eq!(
        bob.observed().disconnected,
        Some(DisconnectReason::NotAGameMaster)
    );
    test.step_until_seen(&owner, "bob leave", |seen| seen.left.contains(&bob.id()));
    assert_eq!(owner.observed().teleported.len(), 1);
}

/// The tick loop under the test clock (D5 (b)): on time, one tick per 50 ms; after a stall of a
/// second, five ticks back to back and the rest dropped, the tick numbers contiguous, as a client
/// reads them in the answers to its pings (milestone 14, D3).
#[test]
fn the_tick_loop_catches_up_at_most_five_ticks_after_a_stall() {
    let test = TestServer::start("stall", |_| {});
    let alice = test.join("alice");
    let start = test.server.tick();
    test.step();
    assert_eq!(test.server.tick(), start + 1);
    test.clock.advance(Duration::from_secs(1));
    assert!(test.server.wait_for_tick(start + 6, DEADLINE));
    test.step();
    assert_eq!(test.server.tick(), start + 7, "15 ticks dropped, never run");
    test.send(&alice, ClientMessage::Ping { id: 9 });
    test.wait(&alice, "the pong", |seen| !seen.pongs.is_empty());
    let (id, tick, into_tick) = alice.observed().pongs[0];
    assert_eq!(
        (id, tick),
        (9, start + 7),
        "the ticks' numbers stay contiguous"
    );
    // the clock has not moved since the tick started
    assert_eq!(into_tick, 0);
}

/// The game master's console (D9 (iii)): each command does what it says, at the next tick, and
/// answers; `teleport` is seen by everyone as a teleport, `kick` tells the player and the others,
/// `list` and `metrics` describe the space.
#[test]
fn the_console_commands_do_what_they_say() {
    let test = TestServer::start("console", |_| {});
    let alice = test.join("alice");
    let bob = test.join("bob");
    // typed lines, read by the console's parser as the server's standard input is
    let answer = |line: &str| -> Vec<String> {
        let command = parse(line).expect("a line").expect("a command");
        let replies = test.server.console(command);
        test.step();
        let mut lines = vec![replies.recv_timeout(DEADLINE).expect("an answer")];
        lines.extend(replies.try_iter());
        lines
    };
    let lines = answer("teleport Bob 20 30");
    assert_eq!(lines, ["teleported Bob to (20, 30)"]);
    test.wait(&alice, "bob's teleport", |seen| {
        seen.teleported
            .iter()
            .any(|&(id, at, _)| id == bob.id() && at == position(20.0, 0.0, 30.0))
    });
    let refused = answer("teleport bob 44 30");
    assert_eq!(refused, ["teleport bob refused: NotWalkable"]);
    assert_eq!(answer("kick carol"), ["kick carol: no such player online"]);

    let listed = answer("list");
    assert_eq!(listed[0], "2 player(s) online");
    assert!(
        listed
            .iter()
            .any(|line| line.contains("alice: (9.00, 0.00, 13.00)")),
        "{listed:?}"
    );
    assert!(
        listed
            .iter()
            .any(|line| line.contains("bob: (20.00, 0.00, 30.00)")),
        "{listed:?}"
    );
    let metrics = answer("metrics");
    assert!(
        metrics[0].contains("2 players, 2 connections"),
        "{metrics:?}"
    );
    assert!(answer("help")[0].contains("teleport <name> <x> <z>"));

    assert_eq!(answer("kick BOB"), ["kicked BOB"]);
    test.wait(&bob, "the kick", |seen| seen.closed);
    assert_eq!(bob.observed().disconnected, Some(DisconnectReason::Kicked));
    test.step_until_seen(&alice, "bob leave", |seen| seen.left.contains(&bob.id()));
    assert_eq!(answer("list")[0], "1 player(s) online");
}

/// A connection that ends abruptly (reset by the client, whichever of the server's tasks sees
/// it first) makes its player leave: the others are told, and the name is free again.
#[test]
fn a_reset_connection_makes_its_player_leave() {
    let test = TestServer::start("reset", |_| {});
    let alice = test.join("alice");
    let bob = test.join("bob");
    let id = bob.id();
    test.step_until_seen(&alice, "bob enter", |seen| seen.names.contains_key(&id));
    // reset rather than closed: no orderly end of the stream
    let reset = test.runtime.block_on(async {
        let socket = tokio::net::TcpSocket::new_v4().expect("a socket");
        let mut stream = socket.connect(test.addr()).await.expect("connects");
        stream
            .write_all(&rol_protocol::hello(
                "carol",
                test.data_hash,
                rol_sim::RULES_VERSION,
            ))
            .await
            .expect("sent");
        stream
    });
    test.step_until_seen(&alice, "carol enter", |seen| {
        seen.names.values().any(|name| name == "carol")
    });
    reset.set_zero_linger().expect("a reset on close");
    drop(reset);
    drop(bob);
    test.step_until_seen(&alice, "bob and carol leave", |seen| {
        seen.left.contains(&id) && !seen.names.values().any(|name| name == "carol")
    });
    let carol = test.join("carol");
    assert!(carol.id() > id, "a new player, a new id");
}

/// The idle limit counts from the last whole message: a client dripping one byte now and then,
/// never finishing a message, is disconnected all the same.
#[test]
fn a_client_dripping_bytes_is_disconnected_when_idle() {
    let test = TestServer::start("drip", |config| {
        config.limits.idle_timeout = Duration::from_millis(400);
    });
    let alice = test.join("alice");
    // a length prefix announcing 100 bytes, then one byte every 100 ms: never a whole message
    let dripped = test.runtime.block_on(async {
        let deadline = tokio::time::Instant::now() + DEADLINE;
        let mut ticker = tokio::time::interval(Duration::from_millis(100));
        let mut drip: &[u8] = &100_u32.to_le_bytes();
        while tokio::time::Instant::now() < deadline {
            ticker.tick().await;
            if alice.observed().closed || alice.send_bytes(drip).await.is_err() {
                break;
            }
            drip = &[0];
        }
        alice.wait_until(DEADLINE, |seen| seen.closed).await
    });
    assert!(dripped, "the dripping client was never disconnected");
    assert_eq!(alice.observed().disconnected, Some(DisconnectReason::Idle));
}
