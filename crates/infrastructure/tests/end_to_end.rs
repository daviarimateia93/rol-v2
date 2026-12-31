//! The end-to-end tests (milestone 13; docs/CONVENTIONS.md, section 11): a real server in this
//! process, on `127.0.0.1` and a port the system chooses, its tick loop on a **test clock** the
//! test advances one tick at a time, over a small region written by the test; real sockets;
//! bots and raw clients that connect, walk, misbehave and leave, with assertions on what each
//! is told. Every wait is on a condition with a deadline, never a fixed sleep.

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use glam::Vec2;
use rol_bot::{Bot, JoinError, Observed};
use rol_infrastructure::console::parse;
use rol_infrastructure::test_region::{TestRegion, ramp_ground};
use rol_infrastructure::{Config, ManualClock, Server, load_region, load_tables};
use rol_protocol::{
    ClientMessage, CommandOutcome, DisconnectReason, GameMasterOrder, MessageReader,
    PROTOCOL_VERSION, Position, Preamble, RejectReason, ServerMessage, encode_to_vec,
};
use rol_sim::{Movement, TICK};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::runtime::Runtime;

#[path = "end_to_end/skills_items.rs"]
mod skills_items;

/// How long any wait may take before the test fails.
const DEADLINE: Duration = Duration::from_secs(10);

const SPAWN: Vec2 = Vec2::new(9.0, 13.0);

static AUDIT: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn test_logs() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        env_logger::builder()
            .is_test(true)
            .filter_level(log::LevelFilter::Info)
            .format(|out, record| {
                use std::io::Write as _;
                let message = record.args().to_string();
                if message.starts_with("simulation seed ")
                    || message.starts_with("game master console:")
                    || message.contains(" picked up ")
                {
                    let mut entry = message.clone();
                    if let Some(source) = record.key_values().get(log::kv::Key::from_str("monster"))
                    {
                        entry.push_str(&format!(" (monster {source})"));
                    }
                    AUDIT.lock().unwrap().push(entry);
                }
                writeln!(out, "{} {}: {message}", record.level(), record.target())
            })
            .init();
    });
}

#[test]
fn the_seed_is_logged() {
    let _test = TestServer::start("audit-seed", |config| config.seed = 150_039);
    assert!(
        AUDIT
            .lock()
            .unwrap()
            .iter()
            .any(|entry| entry == "simulation seed 150039")
    );
}

struct TestServer {
    server: Server,
    clock: ManualClock,
    data_hash: u64,
    tables_hash: u64,
    root: PathBuf,
    runtime: Runtime,
}

impl TestServer {
    fn start(name: &str, configure: impl FnOnce(&mut Config)) -> Self {
        Self::start_on(name, TestRegion::small(), ramp_ground, false, configure)
    }

    /// On the wide region, flat (milestone 14: the area of interest's tests).
    fn start_wide(name: &str, configure: impl FnOnce(&mut Config)) -> Self {
        Self::start_on(name, TestRegion::wide(), |_, _| 0.0, false, configure)
    }

    fn start_on(
        name: &str,
        region: TestRegion,
        ground: impl Fn(f32, f32) -> f32,
        with_monsters: bool,
        configure: impl FnOnce(&mut Config),
    ) -> Self {
        Self::start_on_with_tables(name, region, ground, with_monsters, configure, None)
    }

    fn start_on_with_tables(
        name: &str,
        region: TestRegion,
        ground: impl Fn(f32, f32) -> f32,
        with_monsters: bool,
        configure: impl FnOnce(&mut Config),
        tables: Option<rol_data::Tables>,
    ) -> Self {
        test_logs();
        let root = std::env::temp_dir()
            .join(format!("rol-end-to-end-{}", std::process::id()))
            .join(name);
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a temporary directory");
        region.write(&root, ground).expect("the region is written");
        let mut config = Config::new(root.clone());
        config.listen = SocketAddr::from(([127, 0, 0, 1], 0));
        configure(&mut config);
        let clock = ManualClock::new();
        let loaded = load_region(&root).expect("the region loads");
        let tables = if let Some(tables) = tables {
            Ok(tables)
        } else if with_monsters {
            load_tables()
        } else {
            // The player-only network fixtures have no monster spawns. Keep their timing and
            // traffic assertions focused on movement and the player area of interest.
            let root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .ancestors()
                .nth(2)
                .expect("two levels below the workspace")
                .join("assets")
                .join("tables");
            rol_data::Tables::read_with(TICK, |file| {
                if file == "spawns.ron" {
                    Ok(b"(version: 1, data: [])".to_vec())
                } else {
                    std::fs::read(root.join(file))
                }
            })
        }
        .expect("the tables load");
        let server =
            Server::start(&config, loaded, &tables, clock.clone()).expect("the server starts");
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
            tables_hash: tables.hash(),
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

    fn join_as(&self, name: &str, data_hash: u64, tables_hash: u64) -> Result<Bot, JoinError> {
        let (addr, owned) = (self.addr(), name.to_owned());
        let joining = self
            .runtime
            .spawn(async move { Bot::join(addr, &owned, data_hash, tables_hash).await });
        self.step_until(&format!("{name} joining"), || joining.is_finished());
        self.runtime
            .block_on(joining)
            .expect("the joining task ends")
    }

    fn join(&self, name: &str) -> Bot {
        self.join_as(name, self.data_hash, self.tables_hash)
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

    /// Waits until nothing is in flight between the server and `bots`, its only clients: the
    /// server has handled every byte they wrote, and they have read every byte it queued for
    /// them. Then moving the clock is deterministic: what was sent before arrives before.
    fn settle(&self, bots: &[&Bot]) {
        let deadline = std::time::Instant::now() + DEADLINE;
        loop {
            let (written, read) = bots.iter().fold((0, 0), |(written, read), bot| {
                let (w, r) = bot.traffic();
                (written + w, read + r)
            });
            if self.server.traffic_totals() == (written, read) {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "never settled: the server handled and queued {:?}, the bots wrote and read {:?}",
                self.server.traffic_totals(),
                (written, read)
            );
            std::thread::yield_now();
        }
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
    // The walk and its acknowledgement are separate messages on Alice's connection.
    test.wait(&alice, "the walk acknowledgement", |seen| {
        !seen.acknowledged.is_empty()
    });
    assert!(
        matches!(
            alice.observed().acknowledged.last(),
            Some((_, CommandOutcome::Applied { tick })) if *tick == walk.start.number()
        ),
        "alice's walk is acknowledged at its tick"
    );

    // the same walk alone, by the walking rule on the same ground
    let ground = load_region(&test.root).expect("the region loads").cells;
    let mut alone = Movement::standing(&ground, SPAWN, 4.8)
        .expect("ground at the spawn")
        .walk_to(goal);
    let mut expected = Vec::new();
    while alone.is_walking() {
        alone = alone.step(&ground);
        let p = alone.position();
        expected.push(Vec2::new(p.x, p.z));
    }
    assert_eq!(expected.len(), 46, "11 m at 0.24 m a tick");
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
    let refused = test.join_as("alice", test.data_hash + 1, test.tables_hash);
    assert_eq!(
        refused.err().and_then(|error| error.rejected()),
        Some(RejectReason::DataMismatch {
            server_data_hash: test.data_hash
        })
    );
}

#[test]
fn a_client_with_other_tables_is_refused() {
    let test = TestServer::start("other-tables", |_| {});
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/tables");
    let modified = rol_data::Tables::read_with(TICK, |file| match file {
        "passives.ron" => std::fs::read_to_string(root.join(file)).map(|data| {
            data.replacen("SpeedTenths(2)", "SpeedTenths(1)", 1)
                .into_bytes()
        }),
        "spawns.ron" => Ok(b"(version: 1, data: [])".to_vec()),
        _ => std::fs::read(root.join(file)),
    })
    .unwrap();
    assert_ne!(modified.hash(), test.tables_hash);
    let refused = test.join_as("alice", test.data_hash, modified.hash());
    assert_eq!(
        refused.err().and_then(|error| error.rejected()),
        Some(RejectReason::TablesMismatch {
            server_tables_hash: test.tables_hash,
        })
    );
    assert_eq!(test.join("alice").name(), "alice");
}

#[test]
fn monsters_enter_and_leave_the_area_of_interest() {
    let test = TestServer::start_on(
        "monsters",
        TestRegion::wide(),
        |_, _| 0.0,
        true,
        |config| {
            config.game_masters.push("observer".to_owned());
        },
    );
    let player = test.join("observer");
    let monsters = player.observed().monsters.clone();
    assert_eq!(monsters.len(), 8);
    for kind in 3..=5 {
        assert_eq!(monsters.values().filter(|&&seen| seen == kind).count(), 1);
    }
    assert!(monsters.keys().all(|id| *id != player.id()));
    test.step_until_seen(&player, "a monster's new walk", |seen| {
        monsters
            .keys()
            .any(|id| seen.walks.get(id).is_some_and(|walks| walks.len() > 1))
    });
    teleport(&test, &player, &[&player], 205.0, 205.0);
    test.step_until_seen(&player, "the monsters leave view", |seen| {
        seen.monsters.is_empty()
    });
    teleport(&test, &player, &[&player], SPAWN.x, SPAWN.y);
    test.step_until_seen(&player, "the monsters enter view", |seen| {
        seen.monsters == monsters
    });
}

fn action_at(tick: u64, action: rol_protocol::Action) -> ClientMessage {
    ClientMessage::Action {
        tick,
        request: tick,
        action,
    }
}

#[test]
fn a_bot_kills_a_monster_and_picks_up_its_drop() {
    let test = TestServer::start_wide("bot-attack", |_| {});
    let player = test.join("looter");
    let observer = test.join("observer");
    // Keep the pursuit and loot reservation under test without letting unrelated
    // aggressive spawns join the fight while the test clock advances.
    let spawned = console(&test, "spawn 1 14 13");
    let target = spawned.split_whitespace().nth(2).unwrap().parse().unwrap();
    let tagged = test.server.tick() + 3;
    test.send(
        &player,
        action_at(tagged, rol_protocol::Action::Attack { target }),
    );
    let all = [&player, &observer];
    test.settle(&all);
    let player_id = player.id();
    let is_player_strike = |hit: &rol_bot::Hit| hit.attacker == player_id && hit.defender == target;
    test.step_until_seen(&player, "the player strikes the target", |seen| {
        seen.strikes.iter().any(is_player_strike)
    });
    test.settle(&all);
    let hit = player
        .observed()
        .strikes
        .iter()
        .find(|hit| is_player_strike(hit))
        .copied()
        .unwrap();
    assert!(observer.observed().strikes.contains(&hit));
    assert!(hit.tick > tagged);
    let attempt = player
        .observed()
        .melee_attempts
        .iter()
        .find(|attempt| {
            attempt.attacker == player_id && attempt.defender == target && attempt.tick == hit.tick
        })
        .copied()
        .unwrap();
    match attempt.outcome {
        rol_protocol::MeleeOutcome::Hit { damage, health } => {
            assert_eq!((damage, health), (hit.damage, hit.health));
            assert!((8..=12).contains(&damage));
        }
        rol_protocol::MeleeOutcome::Critical { damage, health } => {
            assert_eq!((damage, health), (hit.damage, hit.health));
            assert!([12, 14, 15, 17, 18].contains(&damage));
        }
        rol_protocol::MeleeOutcome::Miss => panic!("the observed strike made contact"),
    }
    test.step_until_seen(&player, "the monster dies and drops coins", |seen| {
        seen.deaths.iter().any(|&(id, _)| id == target) && !seen.drops.is_empty()
    });
    test.settle(&all);
    let (death, drop, position) = {
        let seen = player.observed();
        let death = seen
            .deaths
            .iter()
            .find(|&&(id, _)| id == target)
            .copied()
            .unwrap();
        let (&drop, &position) = seen.drops.iter().next().unwrap();
        (death, drop, position)
    };
    test.wait(&observer, "the same death and drop", |seen| {
        seen.deaths.contains(&death) && seen.drops.get(&drop) == Some(&position)
    });
    let fight = |bot: &Bot| {
        bot.observed()
            .strikes
            .iter()
            .copied()
            .filter(|hit| hit.attacker == target || hit.defender == target)
            .collect::<Vec<_>>()
    };
    assert_eq!(fight(&player), fight(&observer));
    let tagged = test.server.tick() + 2;
    test.send(
        &observer,
        action_at(tagged, rol_protocol::Action::PickUp { drop }),
    );
    test.settle(&all);
    test.step_until_seen(&observer, "the reservation is enforced", |seen| {
        seen.actions.contains(&(
            tagged,
            CommandOutcome::Refused(rol_protocol::CommandRefusal::NotDropOwner),
        ))
    });
    test.send(
        &player,
        action_at(
            test.server.tick() + 2,
            rol_protocol::Action::PickUp { drop },
        ),
    );
    test.settle(&all);
    test.step_until_seen(&player, "the pickup credits the fighter", |seen| {
        !seen.drops.contains_key(&drop) && (1..=5).contains(&seen.money)
    });
    test.wait(&observer, "the drop vanishes", |seen| {
        !seen.drops.contains_key(&drop)
    });
    assert_eq!(observer.observed().money, 0);
    let credit = format!(
        "looter picked up {} coins (monster {target})",
        player.observed().money
    );
    assert!(AUDIT.lock().unwrap().contains(&credit));
}

/// A client of other rules is refused by name (milestone 14, D8 (b')): it would predict walks
/// the server does not walk.
#[test]
fn a_client_of_other_rules_is_refused() {
    let test = TestServer::start("other-rules", |_| {});
    let (addr, data_hash, tables_hash) = (test.addr(), test.data_hash, test.tables_hash);
    let joining = test.runtime.spawn(async move {
        Bot::join_with_rules(
            addr,
            "alice",
            data_hash,
            tables_hash,
            rol_sim::RULES_VERSION ^ 1,
        )
        .await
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
        test.join_as("alice", test.data_hash, test.tables_hash)
            .err()
            .and_then(|error| error.rejected()),
        Some(RejectReason::NameTaken)
    );
    assert_eq!(
        test.join_as("two words", test.data_hash, test.tables_hash)
            .err()
            .and_then(|error| error.rejected()),
        Some(RejectReason::InvalidName)
    );
    let _bob = test.join("bob");
    assert_eq!(
        test.join_as("carol", test.data_hash, test.tables_hash)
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
        let bytes = rol_protocol::hello(
            "stalled",
            test.data_hash,
            test.tables_hash,
            rol_sim::RULES_VERSION,
        );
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
                test.tables_hash,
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

/// The newest answer to a walk tagged `tagged` sent after `answers` answers had arrived, once it
/// arrives.
fn answer_after(test: &TestServer, bot: &Bot, tagged: u64, answers: usize) -> CommandOutcome {
    let found = |seen: &Observed| {
        seen.acknowledged[answers.min(seen.acknowledged.len())..]
            .iter()
            .rev()
            .find(|&&(tag, _)| tag == tagged)
            .map(|&(_, outcome)| outcome)
    };
    test.step_until_seen(bot, "the answer", |seen| found(seen).is_some());
    found(&bot.observed()).expect("answered")
}

/// The answer to a bot's first walk, tagged `tagged`.
fn answer(test: &TestServer, bot: &Bot, tagged: u64) -> CommandOutcome {
    answer_after(test, bot, tagged, 0)
}

/// A command tagged for a tick to come waits in the jitter buffer and applies at that tick
/// (milestone 14, D3 (a), D13 (a)): its walk starts there, and its answer names it.
#[test]
fn a_command_applies_at_its_tick() {
    let test = TestServer::start("at-its-tick", |_| {});
    let alice = test.join("alice");
    let tagged = test.server.tick() + 6;
    test.send(
        &alice,
        ClientMessage::WalkTo {
            tick: tagged,
            x: 20.0,
            z: 13.0,
        },
    );
    test.settle(&[&alice]);
    assert_eq!(
        answer(&test, &alice, tagged),
        CommandOutcome::Applied { tick: tagged }
    );
    assert_eq!(
        alice.observed().own_walk().map(|walk| walk.start.number()),
        Some(tagged)
    );
}

/// A command tagged for a tick already run applies at the next tick, and its answer says when.
#[test]
fn a_late_command_applies_at_the_next_tick() {
    let test = TestServer::start("late", |_| {});
    let alice = test.join("alice");
    for _ in 0..10 {
        test.step();
    }
    let now = test.server.tick();
    let tagged = now - 5;
    test.send(
        &alice,
        ClientMessage::WalkTo {
            tick: tagged,
            x: 20.0,
            z: 13.0,
        },
    );
    test.settle(&[&alice]);
    // settled before the next tick: it applies exactly there
    assert_eq!(
        answer(&test, &alice, tagged),
        CommandOutcome::Applied { tick: now + 1 }
    );
    assert_eq!(
        alice.observed().own_walk().map(|walk| walk.start.number()),
        Some(now + 1)
    );
}

/// A command tagged beyond the jitter buffer's window is refused with its reason, the connection
/// kept (D3 (2)): a clock that ran ahead for a moment, not a misbehaving client.
#[test]
fn a_command_too_far_ahead_is_refused() {
    let test = TestServer::start("too-far", |_| {});
    let alice = test.join("alice");
    let tagged = test.server.tick() + 1 + rol_infrastructure::tick_loop::MAX_TICKS_AHEAD + 2;
    test.send(
        &alice,
        ClientMessage::WalkTo {
            tick: tagged,
            x: 20.0,
            z: 13.0,
        },
    );
    test.settle(&[&alice]);
    assert_eq!(
        answer(&test, &alice, tagged),
        CommandOutcome::Refused(rol_protocol::CommandRefusal::TickTooFarAhead)
    );
    // still connected: a walk exactly at the window's edge waits for its tick (its tag may be
    // the refused one's, ticks later: only the answers after the refusal count)
    let answers = alice.observed().acknowledged.len();
    let next = test.server.tick() + 1 + rol_infrastructure::tick_loop::MAX_TICKS_AHEAD;
    test.send(
        &alice,
        ClientMessage::WalkTo {
            tick: next,
            x: 20.0,
            z: 13.0,
        },
    );
    test.settle(&[&alice]);
    assert_eq!(
        answer_after(&test, &alice, next, answers),
        CommandOutcome::Applied { tick: next }
    );
    assert!(!alice.observed().closed);
}

/// A command tagged absurdly far ahead (more than a minute) disconnects (D3 (2)).
#[test]
fn a_command_absurdly_far_ahead_disconnects() {
    let test = TestServer::start("absurd", |_| {});
    let alice = test.join("alice");
    test.send(
        &alice,
        ClientMessage::WalkTo {
            tick: test.server.tick() + 100_000,
            x: 20.0,
            z: 13.0,
        },
    );
    test.step_until_seen(&alice, "the disconnection", |seen| seen.closed);
    assert_eq!(
        alice.observed().disconnected,
        Some(DisconnectReason::AbsurdTick)
    );
}

/// The server tells at most one walk a player a tick, from the state after the tick's commands
/// (D12 (a)): two walks for one tick are one walk, to the last goal.
#[test]
fn at_most_one_walk_is_told_a_tick() {
    let test = TestServer::start("one-walk", |_| {});
    let alice = test.join("alice");
    let bob = test.join("bob");
    let a = alice.id();
    test.wait(&bob, "alice", |seen| seen.names.contains_key(&a));
    let tagged = test.server.tick() + 3;
    for x in [20.0, 15.0] {
        test.send(
            &alice,
            ClientMessage::WalkTo {
                tick: tagged,
                x,
                z: 13.0,
            },
        );
    }
    test.settle(&[&alice, &bob]);
    let told = |seen: &Observed| {
        seen.walks.get(&a).map(|walks| {
            walks
                .iter()
                .filter(|walk| walk.start.number() == tagged)
                .count()
        })
    };
    test.step_until_seen(&bob, "alice's walk", |seen| told(seen) == Some(1));
    for _ in 0..5 {
        test.step();
    }
    assert_eq!(told(&bob.observed()), Some(1));
    assert_eq!(
        bob.observed().walk(a).and_then(|walk| walk.move_goal),
        Some(Vec2::new(15.0, 13.0))
    );
}

/// A ping is answered at once by the connection's task, with the server's last tick and how far
/// into it the server is on its clock (D3).
#[test]
fn a_ping_is_answered_with_the_servers_tick() {
    let test = TestServer::start("ping", |_| {});
    let alice = test.join("alice");
    let tick = test.server.tick();
    test.send(&alice, ClientMessage::Ping { id: 1 });
    test.wait(&alice, "the pong", |seen| !seen.pongs.is_empty());
    assert_eq!(alice.observed().pongs[0], (1, tick, 0));
    // 20 ms into the tick, nothing run since
    test.clock.advance(Duration::from_millis(20));
    test.send(&alice, ClientMessage::Ping { id: 2 });
    test.wait(&alice, "the second pong", |seen| seen.pongs.len() == 2);
    assert_eq!(alice.observed().pongs[1], (2, tick, 20_000));
}

/// A bot's clock that is the test's manual clock: the bots, their conditioners and the server
/// share one time (milestone 14, D14 (i)).
struct TestClock(ManualClock);

impl rol_bot::Clock for TestClock {
    fn now(&self) -> Duration {
        use rol_infrastructure::Clock;
        self.0.now()
    }
}

/// What a run of predicting bots behind the conditioner measured.
#[derive(Debug, Clone, PartialEq)]
struct UnderLoss {
    /// Each bot's final own position (x, z) as it predicted it, as bits.
    predicted: Vec<[u32; 2]>,
    walks: u64,
    late_commands: u64,
    corrections: u64,
    /// How late the others' walks arrived for their mirrors, in ticks.
    lateness: Vec<f64>,
    seconds: f64,
}

/// `count` predicting bots wandering for `seconds` behind a conditioner of `round_trip`, 20 ms of
/// jitter and `loss`, seeded by `seed`, on the test clock, every step settled: the server's word
/// and every bot's prediction and view of the others, checked at the end once they stand still.
fn run_under_loss(
    name: &str,
    count: u32,
    round_trip: Duration,
    loss: f64,
    seconds: u32,
    seed: u64,
) -> UnderLoss {
    // the test's time runs faster than the wall clock that limits rates: no limit to meet here
    let test = TestServer::start(name, |config| {
        config.test_profiles.push("bot1=Mobility".into());
        config.limits.messages_per_second = 100_000;
        config.limits.message_burst = 100_000;
    });
    let ground: rol_bot::SharedGround =
        std::sync::Arc::new(load_region(&test.root).expect("the region loads").cells);
    let clock: std::sync::Arc<dyn rol_bot::Clock> =
        std::sync::Arc::new(TestClock(test.clock.clone()));
    let conditions =
        rol_protocol::Conditions::new(round_trip, Duration::from_millis(20), loss, seed);
    // each bot joins in exactly one tick: the server handles its Hello, then one tick welcomes
    // it, so every run welcomes every bot at the same tick
    let mut bots: Vec<Bot> = Vec::new();
    for index in 0..count {
        let setup = rol_bot::Setup {
            conditions: Some(conditions.with_seed(seed * 100 + u64::from(index))),
            ground: Some(std::sync::Arc::clone(&ground)),
            clock: std::sync::Arc::clone(&clock),
            ..rol_bot::Setup::direct()
        };
        let bot_name = format!("bot{index}");
        let hello = rol_protocol::hello(
            &bot_name,
            test.data_hash,
            test.tables_hash,
            rol_sim::RULES_VERSION,
        )
        .len();
        let (handled, _) = test.server.traffic_totals();
        let (addr, hash, tables_hash) = (test.addr(), test.data_hash, test.tables_hash);
        let joining = test
            .runtime
            .spawn(async move { Bot::join_with(addr, &bot_name, hash, tables_hash, setup).await });
        let deadline = std::time::Instant::now() + DEADLINE;
        while test.server.traffic_totals().0 < handled + hello as u64 {
            assert!(
                std::time::Instant::now() < deadline,
                "the Hello is never handled"
            );
            std::thread::yield_now();
        }
        test.step();
        let bot = test
            .runtime
            .block_on(joining)
            .expect("the joining task ends")
            .expect("joins");
        bots.push(bot);
        let all: Vec<&Bot> = bots.iter().collect();
        test.settle(&all);
    }
    let all: Vec<&Bot> = bots.iter().collect();
    for (index, bot) in bots.iter().enumerate() {
        let wanderer =
            rol_bot::Wanderer::new(seed as u32 * 10 + index as u32, (SPAWN.x, SPAWN.y), 15.0);
        bot.set_wanderer(Some(wanderer));
    }
    // 10 ms a step: the clock moves, the ticks due run, then every bot at that time
    const STEP: Duration = Duration::from_millis(10);
    let run = |steps: u32| {
        for _ in 0..steps {
            test.settle(&all);
            test.clock.advance(STEP);
            let now = {
                use rol_infrastructure::Clock;
                test.clock.now()
            };
            let due = (now.as_nanos() / TICK.as_nanos()) as u64 + 1;
            assert!(test.server.wait_for_tick(due, DEADLINE), "tick {due} runs");
            test.settle(&all);
            for bot in &bots {
                test.runtime.block_on(bot.pump()).expect("the bot pumps");
            }
        }
    };
    run(seconds * 100);
    // still: every walk ends, every word arrives
    for bot in &bots {
        bot.set_wanderer(None);
    }
    run(20 * 100);
    let ids: Vec<u64> = bots.iter().map(Bot::id).collect();
    let mut predicted = Vec::new();
    for bot in &bots {
        let (tick, own) = bot.predicted().expect("it predicts");
        assert!(!own.is_walking(), "{} still walks", bot.name());
        let at = Vec2::new(own.position().x, own.position().z);
        let seen = bot.observed().clone();
        assert!(
            !seen.closed,
            "{} was disconnected: {:?}",
            bot.name(),
            seen.disconnected
        );
        // its prediction ends exactly where the server's word puts it
        assert_eq!(
            seen.horizontal_at(bot.id(), tick)
                .map(|v| v.to_array().map(f32::to_bits)),
            Some(at.to_array().map(f32::to_bits)),
            "{}'s prediction",
            bot.name()
        );
        // and every other bot sees it there
        for (other, &id) in bots.iter().zip(&ids) {
            if id != bot.id() {
                assert_eq!(
                    other.observed().horizontal_at(bot.id(), tick),
                    Some(at),
                    "{} seen by {}",
                    bot.name(),
                    other.name()
                );
            }
        }
        predicted.push(at.to_array().map(f32::to_bits));
    }
    let sum = |f: &dyn Fn(&Observed) -> u64| bots.iter().map(|bot| f(&bot.observed())).sum();
    UnderLoss {
        predicted,
        walks: sum(&|seen| seen.acknowledged.len() as u64),
        late_commands: sum(&|seen| seen.late_commands),
        corrections: sum(&|seen| seen.corrections),
        lateness: bots
            .iter()
            .flat_map(|bot| bot.observed().lateness.clone())
            .collect(),
        seconds: f64::from(seconds),
    }
}

/// The milestone's test (milestone 14, D9, D4): predicting bots behind a conditioner of 150 ms of
/// round trip, jitter and 2% of loss, seeded, on the test clock. Each bot's prediction ends
/// exactly where the server puts it, every other bot sees it there, every correction is explained
/// by a command that arrived late, and the same seed gives the same run.
#[test]
fn predicting_bots_converge_under_latency_and_loss() {
    let run = || run_under_loss("under-loss", 4, Duration::from_millis(150), 0.02, 30, 7);
    let first = run();
    assert!(first.walks >= 40, "the bots walked: {first:?}");
    assert!(
        first.corrections <= first.late_commands,
        "every correction explained by a late command: {first:?}"
    );
    assert_eq!(run(), first, "the same seed, the same run");
}

/// The same at a 300 ms round trip (D9 (2), an extra test): the lead grows, nothing else changes.
#[test]
fn predicting_bots_converge_at_a_long_round_trip() {
    let run = run_under_loss(
        "long-round-trip",
        3,
        Duration::from_millis(300),
        0.02,
        30,
        11,
    );
    assert!(run.walks >= 30, "the bots walked: {run:?}");
    assert!(run.corrections <= run.late_commands, "{run:?}");
}

/// D6's measure, reported for the pull request: over two minutes at 150 ms and 2% of loss, the
/// 99th percentile of how late the others' walks arrived for their mirrors, and the corrections a
/// minute. Written to `target/end-to-end/under-loss.txt`.
#[test]
fn the_test_under_loss_reports_lateness_and_corrections() {
    let run = run_under_loss("report", 4, Duration::from_millis(150), 0.02, 120, 3);
    let mut lateness = run.lateness.clone();
    assert!(lateness.len() >= 100, "{} walks measured", lateness.len());
    lateness.sort_by(f64::total_cmp);
    let percentile = |p: f64| lateness[((lateness.len() - 1) as f64 * p).round() as usize];
    let ms = |ticks: f64| ticks * TICK.as_secs_f64() * 1000.0;
    let late_share =
        lateness.iter().filter(|&&late| late > 0.0).count() as f64 / lateness.len() as f64;
    let minutes = run.seconds / 60.0;
    let report = format!(
        "under loss: 4 bots, 150 ms round trip, 20 ms jitter, 2% loss, {:.0} s\n\
         others' walks measured: {}, late for their mirrors: {:.1}%\n\
         lateness beyond the mirrors' delay: p50 {:.0} ms, p99 {:.0} ms, worst {:.0} ms\n\
         own walks: {}, applied late: {}, corrections: {} ({:.1} a minute per bot)\n",
        run.seconds,
        lateness.len(),
        late_share * 100.0,
        ms(percentile(0.5)),
        ms(percentile(0.99)),
        ms(*lateness.last().expect("measured")),
        run.walks,
        run.late_commands,
        run.corrections,
        run.corrections as f64 / minutes / 4.0,
    );
    log::info!("{report}");
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/end-to-end");
    std::fs::create_dir_all(&dir).expect("the report's directory");
    std::fs::write(dir.join("under-loss.txt"), &report).expect("the report is written");
    assert!(run.corrections <= run.late_commands, "{run:?}");
}

/// A game master's teleport of `bot` to (x, z), settled and run at one tick.
fn teleport(test: &TestServer, bot: &Bot, everyone: &[&Bot], x: f32, z: f32) {
    test.send(
        bot,
        ClientMessage::GameMaster(GameMasterOrder::TeleportSelf { x, z }),
    );
    test.settle(everyone);
    test.step();
    test.settle(everyone);
}

/// A player beyond the area of interest is never sent (D2): bob, teleported 400 m away, goes
/// out of alice's view, and nothing of his walks there reaches her; each still sees itself.
#[test]
fn players_beyond_the_area_of_interest_are_not_sent() {
    let test = TestServer::start_wide("beyond", |config| {
        config.game_masters = vec!["alice".into(), "bob".into()];
    });
    let alice = test.join("alice");
    let bob = test.join("bob");
    let (a, b) = (alice.id(), bob.id());
    test.settle(&[&alice, &bob]);
    assert!(alice.observed().names.contains_key(&b));
    teleport(&test, &bob, &[&alice, &bob], 400.0, 13.0);
    assert_eq!(alice.observed().left, [b]);
    assert!(!alice.observed().names.contains_key(&b));
    assert!(!bob.observed().names.contains_key(&a));
    // bob walks out there: alice is told nothing
    let told = alice.observed().walks.values().map(Vec::len).sum::<usize>();
    test.runtime
        .block_on(bob.walk_to(450.0, 40.0))
        .expect("sent");
    for _ in 0..200 {
        test.step();
    }
    test.settle(&[&alice, &bob]);
    assert_eq!(
        alice.observed().walks.values().map(Vec::len).sum::<usize>(),
        told
    );
    assert!(
        alice.observed().names.contains_key(&a),
        "the own player always in view"
    );
    assert!(
        bob.observed()
            .walk(b)
            .is_some_and(|walk| walk.start.number() > 0)
    );
}

/// The area of interest has hysteresis (D2 (ii)): a player in view stays in view up to the
/// radius plus 20 m, and one out of view comes back only within the radius.
#[test]
fn the_area_of_interest_has_hysteresis() {
    let test = TestServer::start_wide("hysteresis", |config| {
        config.game_masters = vec!["bob".into()];
    });
    let alice = test.join("alice");
    let bob = test.join("bob");
    let b = bob.id();
    let everyone = [&alice, &bob];
    let spawn = SPAWN;
    let sees = |test: &TestServer| {
        test.settle(&everyone);
        alice.observed().names.contains_key(&b)
    };
    assert!(sees(&test));
    // 160 m away: beyond the radius, within its hysteresis: still in view, told the teleport
    teleport(&test, &bob, &everyone, spawn.x + 160.0, spawn.y);
    assert!(sees(&test));
    assert_eq!(alice.observed().teleported.len(), 1);
    // 180 m: gone
    teleport(&test, &bob, &everyone, spawn.x + 180.0, spawn.y);
    assert!(!sees(&test));
    // back to 160 m: not yet
    teleport(&test, &bob, &everyone, spawn.x + 160.0, spawn.y);
    assert!(!sees(&test));
    // 140 m: in view again, described in full where it stands
    teleport(&test, &bob, &everyone, spawn.x + 140.0, spawn.y);
    assert!(sees(&test));
    assert_eq!(alice.observed().entered.last(), Some(&b));
    assert_eq!(
        alice.observed().horizontal_at(b, test.server.tick() + 10),
        Some(Vec2::new(spawn.x + 140.0, spawn.y))
    );
}

/// A teleport moves a player out of some views and into others in the same tick (D2): bob,
/// teleported from alice's side to carol's, is gone for alice and described to carol after one
/// tick.
#[test]
fn a_teleport_changes_who_sees_a_player() {
    let test = TestServer::start_wide("teleport-view", |config| {
        config.game_masters = vec!["bob".into(), "carol".into()];
    });
    let alice = test.join("alice");
    let bob = test.join("bob");
    let carol = test.join("carol");
    let everyone = [&alice, &bob, &carol];
    teleport(&test, &carol, &everyone, 900.0, 900.0);
    let b = bob.id();
    assert!(alice.observed().names.contains_key(&b));
    assert!(!carol.observed().names.contains_key(&b));
    teleport(&test, &bob, &everyone, 910.0, 905.0);
    assert!(!alice.observed().names.contains_key(&b), "gone for alice");
    assert!(
        carol.observed().names.contains_key(&b),
        "described to carol"
    );
    assert_eq!(
        carol.observed().horizontal_at(b, test.server.tick() + 1),
        Some(Vec2::new(910.0, 905.0))
    );
    assert!(bob.observed().names.contains_key(&carol.id()));
    assert!(!bob.observed().names.contains_key(&alice.id()));
}

/// `count` predicting bots on `test`'s server, joined one a tick, each with `wanderer(index)`;
/// direct connections, on the test clock.
fn crowd(test: &TestServer, count: u32, wanderer: impl Fn(u32) -> rol_bot::Wanderer) -> Vec<Bot> {
    let ground: rol_bot::SharedGround =
        std::sync::Arc::new(load_region(&test.root).expect("the region loads").cells);
    let clock: std::sync::Arc<dyn rol_bot::Clock> =
        std::sync::Arc::new(TestClock(test.clock.clone()));
    let mut bots: Vec<Bot> = Vec::new();
    for index in 0..count {
        let setup = rol_bot::Setup {
            ground: Some(std::sync::Arc::clone(&ground)),
            clock: std::sync::Arc::clone(&clock),
            ..rol_bot::Setup::direct()
        };
        let (addr, hash, tables_hash, name) = (
            test.addr(),
            test.data_hash,
            test.tables_hash,
            format!("bot{index}"),
        );
        let joining = test
            .runtime
            .spawn(async move { Bot::join_with(addr, &name, hash, tables_hash, setup).await });
        test.step_until("a bot joining", || joining.is_finished());
        let bot = test
            .runtime
            .block_on(joining)
            .expect("the joining task ends")
            .expect("joins");
        bot.set_wanderer(Some(wanderer(index)));
        bots.push(bot);
    }
    bots
}

/// Runs `ticks` ticks, every bot pumped after each, everything settled.
fn run_crowd(test: &TestServer, bots: &[Bot], ticks: u32) {
    let all: Vec<&Bot> = bots.iter().collect();
    for _ in 0..ticks {
        test.settle(&all);
        test.step();
        test.settle(&all);
        for bot in bots {
            test.runtime.block_on(bot.pump()).expect("the bot pumps");
        }
    }
    test.settle(&all);
}

/// What each client received per second of the test clock over `ticks` ticks: (payload on
/// average, payload at most, the wire's estimate at most: 40 bytes of IPv4 and TCP headers a
/// message, each written on its own).
fn bytes_per_client(test: &TestServer, bots: &[Bot], ticks: u32) -> (f64, f64, f64) {
    let before: Vec<(u64, u64)> = bots
        .iter()
        .map(|bot| (bot.traffic().1, bot.observed().messages))
        .collect();
    run_crowd(test, bots, ticks);
    let seconds = f64::from(ticks) * TICK.as_secs_f64();
    let rates: Vec<(f64, f64)> = bots
        .iter()
        .zip(before)
        .map(|(bot, (read, messages))| {
            let payload = (bot.traffic().1 - read) as f64 / seconds;
            let packets = (bot.observed().messages - messages) as f64 / seconds;
            (payload, payload + 40.0 * packets)
        })
        .collect();
    let average = rates.iter().map(|&(payload, _)| payload).sum::<f64>() / rates.len() as f64;
    let most = rates
        .iter()
        .map(|&(payload, _)| payload)
        .fold(0.0, f64::max);
    let wire = rates.iter().map(|&(_, wire)| wire).fold(0.0, f64::max);
    (average, most, wire)
}

/// D10: in a crowd of 100 players in view, each choosing a new goal every 0.5 to 1 s (a
/// player's pace, the worst case), each client receives at most 10 KB/s of payload (its messages
/// with their length prefixes). The wanderers' case (a new goal once arrived) is recorded beside
/// it, with the wire's estimate, in `target/end-to-end/crowd.txt`.
#[test]
fn a_crowd_stays_under_the_bandwidth_target() {
    const BOTS: u32 = 100;
    // the test's time runs faster than the wall clock that limits rates
    let configure = |config: &mut Config| {
        config.limits.messages_per_second = 100_000;
        config.limits.message_burst = 100_000;
    };
    let center = (20.0, 30.0);
    let test = TestServer::start("crowd", configure);
    let restless = crowd(&test, BOTS, |index| {
        rol_bot::Wanderer::restless(index + 1, center, 18.0, (10, 20))
    });
    run_crowd(&test, &restless, 40);
    let (average, most, wire) = bytes_per_client(&test, &restless, 400);
    let clicks: usize = restless
        .iter()
        .map(|bot| bot.observed().acknowledged.len())
        .sum();
    assert!(clicks > 100 * 20, "the crowd clicked {clicks} times");
    drop(restless);
    drop(test);
    let test = TestServer::start("crowd-wanderers", configure);
    let wanderers = crowd(&test, BOTS, |index| {
        rol_bot::Wanderer::new(index + 1, center, 18.0)
    });
    run_crowd(&test, &wanderers, 40);
    let (calm_average, calm_most, calm_wire) = bytes_per_client(&test, &wanderers, 400);
    let report = format!(
        "crowd: {BOTS} players in view, 20 s of the test clock\n\
         clicking every 0.5 to 1 s: {average:.0} B/s on average, {most:.0} B/s at most \
         (wire estimate at most {wire:.0} B/s)\n\
         wandering (a new goal once arrived): {calm_average:.0} B/s on average, {calm_most:.0} \
         B/s at most (wire estimate at most {calm_wire:.0} B/s)\n\
         milestone 13's baseline: 5 400 B/s with 20 players\n"
    );
    log::info!("{report}");
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/end-to-end");
    std::fs::create_dir_all(&dir).expect("the report's directory");
    std::fs::write(dir.join("crowd.txt"), &report).expect("the report is written");
    assert!(most <= 10_000.0, "{report}");
}

/// D10's groups: four groups of players 1 km apart, each wandering around its corner; a client
/// in one is sent only its own group's players and walks.
#[test]
fn far_groups_are_not_sent() {
    let names: Vec<String> = (0..12).map(|index| format!("bot{index}")).collect();
    let test = TestServer::start_wide("far-groups", |config| {
        config.limits.messages_per_second = 100_000;
        config.limits.message_burst = 100_000;
        config.game_masters = names.clone();
    });
    let corners = [
        (100.0, 100.0),
        (1100.0, 100.0),
        (100.0, 1100.0),
        (1100.0, 1100.0),
    ];
    let group = |index: u32| corners[(index % 4) as usize];
    let bots = crowd(&test, 12, |index| {
        rol_bot::Wanderer::restless(index + 1, group(index), 20.0, (10, 20))
    });
    let all: Vec<&Bot> = bots.iter().collect();
    for (index, bot) in bots.iter().enumerate() {
        let (x, z) = group(index as u32);
        teleport(&test, bot, &all, x, z);
    }
    let walks_before: Vec<usize> = bots
        .iter()
        .map(|bot| bot.observed().walks.values().map(Vec::len).sum())
        .collect();
    run_crowd(&test, &bots, 200);
    let ids: Vec<u64> = bots.iter().map(Bot::id).collect();
    for (index, bot) in bots.iter().enumerate() {
        let mates: BTreeSet<u64> = ids
            .iter()
            .enumerate()
            .filter(|&(other, _)| other % 4 == index % 4)
            .map(|(_, &mate)| mate)
            .collect();
        let seen = bot.observed();
        let known: BTreeSet<u64> = seen.names.keys().copied().collect();
        assert_eq!(known, mates, "{} knows only its group", bot.name());
        let walked: usize = seen.walks.values().map(Vec::len).sum();
        assert!(
            walked > walks_before[index],
            "{} saw its group walk",
            bot.name()
        );
    }
}

/// A goal the domain refuses is answered with its named reason (D7; scope item 1): outside the
/// region, or farther than the rules allow; the player goes on as before.
#[test]
fn a_goal_the_domain_refuses_is_answered_with_its_reason() {
    let test = TestServer::start_wide("refused-goals", |_| {});
    let alice = test.join("alice");
    for (x, z, reason) in [
        (-5.0, 13.0, rol_protocol::CommandRefusal::GoalOutsideRegion),
        (1250.0, 1250.0, rol_protocol::CommandRefusal::GoalTooFar),
    ] {
        let answers = alice.observed().acknowledged.len();
        let tagged = test.server.tick() + 2;
        test.send(&alice, ClientMessage::WalkTo { tick: tagged, x, z });
        test.settle(&[&alice]);
        assert_eq!(
            answer_after(&test, &alice, tagged, answers),
            CommandOutcome::Refused(reason),
            "({x}, {z})"
        );
    }
    let walk = alice.observed().own_walk().expect("its walk");
    assert_eq!(walk.move_goal, None, "still standing");
}

fn console(test: &TestServer, command: &str) -> String {
    let reply = test.server.console(parse(command).unwrap().unwrap());
    test.step();
    reply.recv_timeout(DEADLINE).unwrap()
}

#[test]
fn starting_profiles_are_assigned_by_name_and_survive_lifecycle_transitions() {
    let normal = TestServer::start("test-profiles-disabled", |_| {});
    assert_eq!(
        normal.join("fast").observed().own_walk().unwrap().speed,
        4.8
    );

    let test = TestServer::start_wide("test-profiles-enabled", |config| {
        config.test_profiles = vec!["fast=Mobility".into(), "strong=Strength".into()];
    });
    let fast = test.join("FAST");
    let strong = test.join("strong");
    let unlisted = test.join("unlisted");
    let all = [&fast, &strong, &unlisted];
    let (fast_id, strong_id, unlisted_id) = (fast.id(), strong.id(), unlisted.id());
    test.settle(&all);
    for observer in all {
        let seen = observer.observed();
        for (id, speed) in [(fast_id, 5.2), (strong_id, 4.8), (unlisted_id, 4.8)] {
            assert_eq!(seen.walk(id).unwrap().speed, speed);
            assert_eq!(seen.maximum_health[&id], 100);
        }
    }

    let tagged = test.server.tick() + 2;
    for player in [&fast, &strong] {
        test.send(
            player,
            ClientMessage::WalkTo {
                tick: tagged,
                x: 40.0,
                z: 13.0,
            },
        );
    }
    test.settle(&all);
    for _ in 0..4 {
        test.step();
        test.settle(&all);
    }
    let seen = strong.observed().clone();
    let tick = test.server.tick();
    assert!(
        seen.horizontal_at(fast_id, tick).unwrap().x
            > seen.horizontal_at(strong_id, tick).unwrap().x
    );
    assert!(console(&test, "teleport FAST 40 40").starts_with("teleported"));
    assert!(console(&test, "spawn 2 42 40").starts_with("spawned monster"));
    test.settle(&all);
    let enemy = *fast.observed().monsters.keys().next().unwrap();
    let hit = |seen: &Observed| {
        seen.strikes
            .iter()
            .any(|hit| hit.attacker == enemy && hit.defender == fast_id)
    };
    test.step_until_seen(&fast, "damage from the aggressive monster", hit);
    assert_eq!(console(&test, "heal FAST"), "healed FAST to 100 health");
    test.wait(&fast, "healed to the authored maximum", |seen| {
        seen.health[&fast_id] == seen.maximum_health[&fast_id]
    });
    test.step_until_seen(&fast, "authoritative death", |seen| {
        seen.deaths.iter().any(|&(id, _)| id == fast_id)
    });
    test.step_until_seen(&fast, "authoritative respawn", |seen| {
        seen.respawned.iter().any(|&(id, _)| id == fast_id)
    });
    test.settle(&all);
    for observer in all {
        let seen = observer.observed();
        assert_eq!(seen.walk(fast_id).unwrap().speed, 5.2);
        assert_eq!(seen.health[&fast_id], 100);
        assert_eq!(seen.maximum_health[&fast_id], 100);
    }
}

#[test]
fn an_unknown_test_profile_is_refused_at_server_startup() {
    let fixture = TestServer::start("invalid-test-profile", |_| {});
    let mut config = Config::new(fixture.root.clone());
    config.test_profiles = vec!["tester=unknown".into()];
    let error = Server::start(
        &config,
        load_region(&fixture.root).unwrap(),
        &load_tables().unwrap(),
        ManualClock::new(),
    )
    .err()
    .expect("invalid mapping must fail before listening");
    assert_eq!(
        error.to_string(),
        r#"--test-profile: unknown profile "unknown" for tester"#
    );
}

#[test]
fn the_console_spawns_and_heals() {
    let test = TestServer::start("spawn-and-heal", |_| {});
    let fighter = test.join("fighter");
    assert!(console(&test, "spawn 1 45 13").contains("NoWalkablePoint"));
    assert!(console(&test, "spawn 99 11 13").contains("no such monster kind"));
    assert!(console(&test, "heal missing").contains("no such player"));
    assert!(console(&test, "spawn 2 11 13").starts_with("spawned monster"));
    let fighter_id = fighter.id();
    test.step_until_seen(&fighter, "the spawned monster strikes", |seen| {
        seen.health[&fighter_id] < 100
    });
    assert_eq!(
        console(&test, "heal fighter"),
        "healed fighter to 100 health"
    );
    assert!(
        AUDIT
            .lock()
            .unwrap()
            .iter()
            .any(|line| line == "game master console: spawn 2 11 13")
    );
    assert!(
        AUDIT
            .lock()
            .unwrap()
            .iter()
            .any(|line| line == "game master console: heal fighter")
    );
    test.wait(&fighter, "health restored", |seen| {
        seen.health[&fighter_id] == 100
    });
}

fn join_fighter(test: &TestServer, conditions: Option<rol_protocol::Conditions>) -> Bot {
    let name = "fighter";
    let hello = rol_protocol::hello(
        name,
        test.data_hash,
        test.tables_hash,
        rol_sim::RULES_VERSION,
    )
    .len();
    let (handled, _) = test.server.traffic_totals();
    let setup = rol_bot::Setup {
        conditions,
        ground: Some(std::sync::Arc::new(load_region(&test.root).unwrap().cells)),
        clock: std::sync::Arc::new(TestClock(test.clock.clone())),
        ..rol_bot::Setup::direct()
    };
    let (addr, hash, tables) = (test.addr(), test.data_hash, test.tables_hash);
    let joining = test
        .runtime
        .spawn(async move { Bot::join_with(addr, name, hash, tables, setup).await });
    let deadline = std::time::Instant::now() + DEADLINE;
    while test.server.traffic_totals().0 < handled + hello as u64 {
        assert!(
            std::time::Instant::now() < deadline,
            "the fighter never sent Hello"
        );
        std::thread::yield_now();
    }
    test.step();
    test.runtime.block_on(joining).unwrap().unwrap()
}

fn pump_fighter(test: &TestServer, fighter: &Bot, steps: u32) {
    use rol_infrastructure::Clock;
    for _ in 0..steps {
        test.settle(&[fighter]);
        test.clock.advance(Duration::from_millis(10));
        let due = (test.clock.now().as_nanos() / TICK.as_nanos()) as u64 + 1;
        assert!(test.server.wait_for_tick(due, DEADLINE));
        test.settle(&[fighter]);
        test.runtime.block_on(fighter.pump()).unwrap();
    }
}

#[derive(Debug, PartialEq)]
struct FightResult {
    attempts: Vec<rol_bot::MeleeAttempt>,
    strikes: Vec<rol_bot::Hit>,
    deaths: Vec<(u64, u64)>,
    money: u64,
}

fn clocked_fight(
    name: &str,
    conditions: Option<rol_protocol::Conditions>,
    fixed_tag: bool,
) -> (FightResult, String) {
    use rol_infrastructure::Clock;
    let test = TestServer::start(name, |_| {});
    let fighter = join_fighter(&test, conditions);
    assert!(console(&test, "spawn 1 16 13").starts_with("spawned monster"));
    pump_fighter(&test, &fighter, 100);
    let target = fighter.observed().monsters.keys().next().copied().unwrap();
    let sent = test.clock.now();
    let tagged = if fixed_tag {
        test.server.tick() + 9
    } else {
        fighter.predicted().unwrap().0 + 1
    };
    test.send(
        &fighter,
        action_at(tagged, rol_protocol::Action::Attack { target }),
    );
    pump_fighter(&test, &fighter, 750);
    let drop = fighter
        .observed()
        .drops
        .keys()
        .next()
        .copied()
        .expect("the monster dropped coins");
    let tick = console(&test, "metrics");
    let pickup = test.server.tick() + 9;
    test.send(
        &fighter,
        action_at(pickup, rol_protocol::Action::PickUp { drop }),
    );
    pump_fighter(&test, &fighter, 105);
    let fighter_id = fighter.id();
    let seen = fighter.observed();
    assert!(!seen.closed);
    assert!(seen.actions.iter().any(|&(tag, outcome)| tag == tagged
        && matches!(outcome, CommandOutcome::Applied { tick } if !fixed_tag || tick == tag)));
    assert!(
        seen.actions
            .iter()
            .any(|&(request, result)| request == pickup
                && matches!(result, CommandOutcome::Applied { tick } if tick >= pickup))
    );
    assert!((1..=5).contains(&seen.money));
    assert_eq!(
        seen.drops.len(),
        seen.equipment_drops.len() + seen.stack_drops.len()
    );
    assert!(!seen.fight_lateness.is_empty());
    let late = seen
        .fight_lateness
        .iter()
        .filter(|&&delay| delay > 0.0)
        .count();
    for (id, period) in [(fighter_id, 20), (target, 30)] {
        let ticks: Vec<_> = seen
            .melee_attempts
            .iter()
            .filter(|attempt| attempt.attacker == id)
            .map(|attempt| attempt.tick)
            .collect();
        assert!(ticks.len() >= 2, "cadence must cover repeated attempts");
        assert!(ticks.windows(2).any(|pair| pair[1] - pair[0] == period));
        assert!(ticks.windows(2).all(|pair| pair[1] - pair[0] >= period));
    }
    let count = seen.fight_lateness.len();
    let click_delay = (seen.visible_approaches[0] - sent).as_secs_f64() * 1000.0;
    let report = format!(
        "{name}: {late}/{count} late fight events ({:.1}%), attack to drawn approach {click_delay:.1} ms\n{tick}\n",
        100.0 * late as f64 / count as f64
    );
    (
        FightResult {
            attempts: seen.melee_attempts.clone(),
            strikes: seen.strikes.clone(),
            deaths: seen.deaths.clone(),
            money: seen.money,
        },
        report,
    )
}

fn fight_conditions() -> rol_protocol::Conditions {
    rol_protocol::Conditions::new(
        Duration::from_millis(150),
        Duration::from_millis(20),
        0.02,
        91,
    )
}

#[test]
fn a_fight_behind_the_conditioner_ends_the_same() {
    let (direct, _) = clocked_fight("direct-fight", None, true);
    let (conditioned, _) = clocked_fight("conditioned-fight", Some(fight_conditions()), true);
    assert_eq!(conditioned, direct);
}

#[test]
fn the_fight_under_loss_reports_late_events() {
    let (_, report) = clocked_fight("fight-lateness", Some(fight_conditions()), false);
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/end-to-end");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("fight-lateness.txt"), &report).unwrap();
    log::info!("{report}");
}

#[test]
fn a_crowd_fighting_stays_under_the_bandwidth_target() {
    let test = TestServer::start_wide("crowd-fighting", |config| {
        config.limits.messages_per_second = 100_000;
        config.limits.message_burst = 100_000;
        config.game_masters = (0..100).map(|index| format!("bot{index}")).collect();
    });
    let bots = crowd(&test, 100, |index| {
        rol_bot::Wanderer::restless(index + 81, (60.0, 60.0), 8.0, (10, 20))
    });
    let all: Vec<_> = bots.iter().collect();
    let places = |i: usize| (18.0 + (i % 10) as f32 * 9.0, 18.0 + (i / 10) as f32 * 9.0);
    for (i, bot) in bots.iter().enumerate() {
        bot.set_wanderer(None);
        let (x, z) = places(i);
        test.send(
            bot,
            ClientMessage::GameMaster(GameMasterOrder::TeleportSelf { x, z }),
        );
    }
    test.settle(&all);
    test.step();
    test.settle(&all);

    let mut replies = Vec::new();
    for i in 0..100 {
        let (x, z) = places(i);
        let command = format!("spawn 1 {} {z}", x + 2.0);
        replies.push(test.server.console(parse(&command).unwrap().unwrap()));
    }
    test.step();
    test.settle(&all);
    let monsters: Vec<u64> = replies
        .into_iter()
        .map(|reply| {
            reply
                .recv_timeout(DEADLINE)
                .unwrap()
                .split_whitespace()
                .nth(2)
                .unwrap()
                .parse()
                .unwrap()
        })
        .collect();
    let before: Vec<_> = bots.iter().map(|bot| bot.traffic().1).collect();
    let tagged = test.server.tick() + 2;
    for (bot, &monster) in bots.iter().zip(&monsters) {
        assert_eq!(bot.observed().monsters.len(), 100);
        test.send(
            bot,
            action_at(tagged, rol_protocol::Action::Attack { target: monster }),
        );
    }
    const TICKS: u32 = 400;
    let mut defeated = [false; 100];
    for _ in 0..TICKS {
        test.settle(&all);
        test.step();
        test.settle(&all);
        for (index, bot) in bots.iter().enumerate() {
            if !defeated[index]
                && bot
                    .observed()
                    .deaths
                    .iter()
                    .any(|&(id, _)| id == monsters[index])
            {
                defeated[index] = true;
                let (x, z) = places(index);
                bot.set_wanderer(Some(rol_bot::Wanderer::restless(
                    index as u32 + 1,
                    (x, z),
                    7.0,
                    (6, 12),
                )));
            }
            test.runtime.block_on(bot.pump()).unwrap();
        }
    }
    assert!(defeated.into_iter().all(|died| died));
    assert!(
        bots.iter()
            .all(|bot| bot.observed().acknowledged.len() > 10)
    );
    let seconds = f64::from(TICKS) * TICK.as_secs_f64();
    let rates: Vec<_> = bots
        .iter()
        .zip(before)
        .map(|(bot, start)| (bot.traffic().1 - start) as f64 / seconds)
        .collect();
    let average = rates.iter().sum::<f64>() / rates.len() as f64;
    let most = rates.into_iter().fold(0.0, f64::max);
    let report = format!(
        "100 bots and 100 monsters in view, {seconds:.0} s: {average:.0} B/s average, {most:.0} B/s maximum payload per client\n"
    );
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/end-to-end");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("combat-crowd.txt"), &report).unwrap();
    assert!(most <= 10_000.0, "{report}");
}

#[test]
fn every_command_is_acknowledged_unambiguously() {
    use rol_protocol::{Action, CommandRefusal};
    let test = TestServer::start("mixed-actions", |_| {});
    let player = test.join("player");
    let tick = test.server.tick() + 3;
    for message in [
        ClientMessage::WalkTo {
            tick,
            x: 19.0,
            z: 13.0,
        },
        ClientMessage::Action {
            tick,
            request: 1,
            action: Action::Attack { target: 999 },
        },
        ClientMessage::WalkTo {
            tick,
            x: 20.0,
            z: 13.0,
        },
        ClientMessage::Action {
            tick,
            request: 2,
            action: Action::PickUp { drop: 999 },
        },
    ] {
        test.send(&player, message);
    }
    test.settle(&[&player]);
    assert_eq!(
        answer(&test, &player, tick),
        CommandOutcome::Applied { tick }
    );
    test.wait(&player, "one result per action", |seen| {
        seen.actions.len() == 2
    });
    let seen = player.observed();
    assert_eq!(
        seen.actions,
        [
            (1, CommandOutcome::Refused(CommandRefusal::UnknownTarget)),
            (2, CommandOutcome::Refused(CommandRefusal::UnknownDrop)),
        ]
    );
    assert_eq!(seen.acknowledged.len(), 1);
    assert_eq!(
        seen.own_walk().unwrap().move_goal,
        Some(Vec2::new(20.0, 13.0))
    );
}

#[test]
fn a_strike_reaches_whoever_sees_either_actor() {
    let test = TestServer::start("fight-view", |config| {
        config.area_of_interest.radius = 1.25;
        config.area_of_interest.hysteresis = 0.0;
    });
    let fighter = test.join("fighter");
    let attacker_view = test.join("near_fighter");
    let defender_view = test.join("near_monster");
    assert!(console(&test, "teleport near_fighter 8 13").starts_with("teleported"));
    assert!(console(&test, "teleport near_monster 12.5 13").starts_with("teleported"));
    assert!(console(&test, "spawn 1 11.5 13").starts_with("spawned monster"));
    let distant = test.join("distant");
    assert!(console(&test, "teleport distant 35 35").starts_with("teleported"));
    let all = [&fighter, &attacker_view, &defender_view, &distant];
    test.settle(&all);
    let attacker = fighter.id();
    let defender = defender_view
        .observed()
        .monsters
        .keys()
        .next()
        .copied()
        .unwrap();
    assert!(attacker_view.observed().names.contains_key(&attacker));
    assert!(!attacker_view.observed().monsters.contains_key(&defender));
    assert!(!defender_view.observed().names.contains_key(&attacker));
    let tick = test.server.tick() + 2;
    test.send(
        &fighter,
        action_at(tick, rol_protocol::Action::Attack { target: defender }),
    );
    test.settle(&all);
    test.step_until_seen(&fighter, "the private attack result", |seen| {
        seen.actions
            .contains(&(tick, CommandOutcome::Applied { tick }))
    });
    for observer in [&attacker_view, &defender_view] {
        test.wait(observer, "the same strike", |seen| {
            seen.melee_attempts
                .iter()
                .any(|hit| (hit.attacker, hit.defender, hit.tick) == (attacker, defender, tick))
        });
    }
    let matching_strike = |observer: &Bot| {
        observer
            .observed()
            .melee_attempts
            .iter()
            .find(|hit| (hit.attacker, hit.defender, hit.tick) == (attacker, defender, tick))
            .cloned()
    };
    let result = matching_strike(&fighter).expect("the attacker sees its attempt");
    assert_eq!(matching_strike(&attacker_view), Some(result));
    assert_eq!(matching_strike(&defender_view), Some(result));
    assert_eq!(matching_strike(&distant), None);
}

#[test]
fn drops_are_told_only_to_those_who_see_them() {
    let test = TestServer::start_wide("drop-view", |config| {
        config.game_masters.push("observer".into())
    });
    let player = test.join("fighter");
    let observer = test.join("observer");
    let all = [&player, &observer];
    teleport(&test, &observer, &all, 300.0, 13.0);
    assert!(console(&test, "spawn 1 11 13").starts_with("spawned monster"));
    test.settle(&all);
    let target = player.observed().monsters.keys().next().copied().unwrap();
    let tick = test.server.tick() + 2;
    test.send(
        &player,
        action_at(tick, rol_protocol::Action::Attack { target }),
    );
    test.settle(&all);
    test.step_until_seen(&player, "the drop appears", |seen| !seen.drops.is_empty());
    test.settle(&all);
    assert!(observer.observed().drops.is_empty());
    let (&drop, &at) = player.observed().drops.iter().next().unwrap();
    for (distance, visible) in [(160.0, false), (140.0, true), (160.0, true), (171.0, false)] {
        teleport(&test, &observer, &all, at.x + distance, at.z);
        assert_eq!(
            observer.observed().drops.get(&drop).copied(),
            visible.then_some(at)
        );
    }
}

#[test]
fn the_bot_pump_fights_the_closest_monster_and_picks_up_its_drop() {
    let test = TestServer::start("bot-fighter", |_| {});
    let fighter = join_fighter(&test, Some(fight_conditions()));
    assert!(console(&test, "spawn 1 24 13").starts_with("spawned monster"));
    assert!(console(&test, "spawn 1 14 13").starts_with("spawned monster"));
    pump_fighter(&test, &fighter, 100);
    let seen = fighter.observed();
    let near = seen.monsters.keys().next_back().copied().unwrap();
    let own = seen.player;
    drop(seen);
    fighter.fight();
    for _ in 0..100 {
        pump_fighter(&test, &fighter, 10);
        if fighter.observed().money > 0 {
            break;
        }
    }
    let seen = fighter.observed();
    assert_eq!(
        seen.strikes
            .iter()
            .find(|hit| hit.attacker == own)
            .unwrap()
            .defender,
        near
    );
    assert!(seen.deaths.iter().any(|&(id, _)| id == near));
    assert!((1..=5).contains(&seen.money));
}
