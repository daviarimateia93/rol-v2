use rol_protocol::{CommandRefusal, DisconnectReason, PlayerPresent, Point};
use rol_world::Heightmap;

use super::*;
use crate::net::{Script, ScriptedLink};

fn flat() -> Heightmap {
    Heightmap::flat(129, 1.0, Vec2::ZERO, 0.0).expect("valid")
}

const MS: Duration = Duration::from_millis(1);

fn at(x: f32) -> Position {
    Position { x, y: 0.0, z: 13.0 }
}

fn standing(tick: u64, x: f32) -> WalkState {
    WalkState {
        tick,
        from: at(x),
        goal: None,
        speed: rol_sim::PLAYER_SPEED,
    }
}

fn walking(tick: u64, from: f32, to: f32) -> WalkState {
    WalkState {
        goal: Some(Point { x: to, z: 13.0 }),
        ..standing(tick, from)
    }
}

fn present(id: u64, name: &str, walk: WalkState) -> PlayerPresent {
    PlayerPresent {
        id,
        name: name.into(),
        walk,
    }
}

/// Online as player 1 standing at x = 9, welcomed at tick 10 with player 2 at x = 20.
fn joined() -> (Online, Script) {
    let (link, script) = ScriptedLink::new();
    let welcomed = Welcomed {
        player: 1,
        tick: 10,
        area_of_interest: 150.0,
        players: vec![
            present(1, "me", standing(11, 9.0)),
            present(2, "other", standing(11, 20.0)),
        ],
    };
    (
        Online::new(Box::new(link), "127.0.0.1:7777".into(), &welcomed),
        script,
    )
}

/// One frame of `time`: what arrived is applied, then the update.
fn frame(online: &mut Online, time: Duration) {
    online.receive(time);
    online.update(time, &flat());
}

/// The walks the client sent, pings left out.
fn walks_sent(script: &Script) -> Vec<ClientMessage> {
    script
        .sent()
        .into_iter()
        .filter(|message| matches!(message, ClientMessage::WalkTo { .. }))
        .collect()
}

/// Online, the own character is still a mirror in build step 1: a click sends `WalkTo` tagged
/// with the next tick, at the tick's boundary, and the capsule follows the server's walk once it
/// is told, drawn on the client's clock minus the mirrors' delay (D1 (ii)).
#[test]
fn the_own_character_follows_the_servers_walks() {
    let (mut online, script) = joined();
    online.walk_to(Vec2::new(20.0, 13.0), &flat());
    assert_eq!(walks_sent(&script), [], "it waits for the tick's boundary");
    assert_eq!(online.move_goal(), None);
    // 50 ms: the clock reaches tick 11, and the click goes tagged for tick 12
    frame(&mut online, MS * 50);
    assert_eq!(
        walks_sent(&script),
        [ClientMessage::WalkTo {
            tick: 12,
            x: 20.0,
            z: 13.0
        }]
    );
    assert_eq!(online.move_goal(), Some(Vec2::new(20.0, 13.0)));
    // the server applies it at tick 12 and tells the walk
    script.push(ServerMessage::PlayerWalked {
        id: 1,
        walk: walking(12, 9.0, 20.0),
    });
    // drawn 1.5 ticks behind the clock (no pong yet: no latency measured): at 1 s, tick 30,
    // drawn at 28.5, 17.5 strides from tick 11
    for _ in 0..19 {
        frame(&mut online, MS * 50);
    }
    assert_eq!(online.server_tick(), 30);
    let drawn = online.own().expect("own").drawn();
    assert!((drawn.x - (9.0 + 17.5 * 0.25)).abs() < 1e-4, "{drawn}");
    // the streaming's center is where the server has it now: tick 30, 19 strides
    assert_eq!(online.own_now(), Some(Vec2::new(9.0 + 19.0 * 0.25, 13.0)));
    let overlay = online.overlay();
    assert_eq!((overlay.tick, overlay.players, overlay.lost), (30, 2, None));
}

/// At most one `WalkTo` leaves the client a tick, the last click of the tick (D12 (a)); clicks
/// in two ticks are two walks with consecutive tags.
#[test]
fn at_most_one_walk_to_a_tick() {
    let (mut online, script) = joined();
    for x in [12.0, 14.0, 16.0] {
        online.walk_to(Vec2::new(x, 13.0), &flat());
        frame(&mut online, MS * 10);
    }
    assert_eq!(walks_sent(&script), []);
    frame(&mut online, MS * 20);
    online.walk_to(Vec2::new(18.0, 13.0), &flat());
    frame(&mut online, MS * 50);
    online.walk_to(Vec2::new(19.0, 13.0), &flat());
    frame(&mut online, MS * 10);
    frame(&mut online, MS * 40);
    let tags: Vec<(u64, f32)> = walks_sent(&script)
        .into_iter()
        .map(|message| match message {
            ClientMessage::WalkTo { tick, x, .. } => (tick, x),
            _ => unreachable!("only walks"),
        })
        .collect();
    assert_eq!(tags, [(12, 16.0), (13, 18.0), (14, 19.0)]);
}

/// The client checks a goal with the rule the server checks (D7), on its own ground, before
/// sending it: a goal without ground or not a point is never sent; a goal on steep ground is.
#[test]
fn the_client_refuses_the_goals_the_server_refuses() {
    let (mut online, script) = joined();
    let steep = Heightmap::new(
        129,
        129,
        1.0,
        Vec2::ZERO,
        (0..129 * 129)
            .map(|index| 3.0 * (index % 129).max(60) as f32)
            .collect(),
    )
    .expect("valid");
    for goal in [Vec2::new(500.0, 13.0), Vec2::new(f32::NAN, 13.0)] {
        online.walk_to(goal, &steep);
        frame(&mut online, MS * 50);
    }
    assert_eq!(walks_sent(&script), []);
    // the server checks the same rule: rol_sim::check_goal, which accepts steep ground
    for goal in [Vec2::new(500.0, 13.0), Vec2::new(f32::NAN, 13.0)] {
        assert!(rol_sim::check_goal(&steep, Vec2::new(9.0, 13.0), goal).is_err());
    }
    online.walk_to(Vec2::new(100.0, 13.0), &steep);
    frame(&mut online, MS * 50);
    assert_eq!(walks_sent(&script).len(), 1, "steep ground is a goal");
}

/// The goal's marker goes once the own player stands on its goal, or the server refused the
/// walk or stopped it short.
#[test]
fn the_goal_marker_goes_when_the_own_player_stops() {
    let (mut online, script) = joined();
    online.walk_to(Vec2::new(10.0, 13.0), &flat());
    frame(&mut online, MS * 50);
    script.push(ServerMessage::PlayerWalked {
        id: 1,
        walk: walking(12, 9.0, 10.0),
    });
    frame(&mut online, MS * 50);
    assert_eq!(online.move_goal(), Some(Vec2::new(10.0, 13.0)));
    // 4 strides from tick 12: there at tick 15, drawn there 1.5 ticks later
    for _ in 0..6 {
        frame(&mut online, MS * 50);
    }
    assert_eq!(online.move_goal(), None);
    // refused: the marker goes
    online.walk_to(Vec2::new(30.0, 13.0), &flat());
    frame(&mut online, MS * 50);
    let Some(ClientMessage::WalkTo { tick, .. }) = walks_sent(&script).last().cloned() else {
        panic!("sent");
    };
    assert_eq!(online.move_goal(), Some(Vec2::new(30.0, 13.0)));
    script.push(ServerMessage::Acknowledged {
        tagged: tick,
        outcome: CommandOutcome::Refused(CommandRefusal::GoalWithoutGround),
    });
    frame(&mut online, MS * 50);
    assert_eq!(online.move_goal(), None);
    // stopped short by the server: the marker goes
    online.walk_to(Vec2::new(40.0, 13.0), &flat());
    frame(&mut online, MS * 50);
    let Some(ClientMessage::WalkTo { tick, .. }) = walks_sent(&script).last().cloned() else {
        panic!("sent");
    };
    script.push(ServerMessage::PlayerWalked {
        id: 1,
        walk: walking(tick, 10.0, 40.0),
    });
    script.push(ServerMessage::PlayerWalked {
        id: 1,
        walk: standing(tick + 3, 10.5),
    });
    for _ in 0..8 {
        frame(&mut online, MS * 50);
    }
    assert_eq!(online.move_goal(), None);
}

/// The server's events become mirrors: a player comes into view walking, is teleported (moved
/// at once) and goes out of view; the `T` key sends a game master's teleport.
#[test]
fn the_servers_events_change_the_mirrors() {
    let (mut online, script) = joined();
    script.push(ServerMessage::PlayerAppeared(present(
        3,
        "third",
        walking(11, 30.0, 40.0),
    )));
    frame(&mut online, MS * 50);
    // the clock at tick 11, drawn at 9.5: standing at its walk's start
    assert_eq!(
        online.mirrors.get(3).expect("appeared").drawn(),
        Vec3::new(30.0, 0.0, 13.0)
    );
    let far = Position {
        x: 100.0,
        y: 5.0,
        z: 100.0,
    };
    script.push(ServerMessage::PlayerTeleported {
        id: 3,
        position: far,
        tick: 12,
    });
    for _ in 0..3 {
        frame(&mut online, MS * 50);
    }
    // drawn at 12.5, past the teleport's tick: there, on the client's ground
    assert_eq!(
        online.mirrors.get(3).expect("known").drawn(),
        Vec3::new(100.0, 0.0, 100.0)
    );
    script.push(ServerMessage::PlayerDisappeared { id: 3 });
    frame(&mut online, MS * 50);
    assert!(online.mirrors.get(3).is_none());
    let mut instances = Vec::new();
    online.instances(&mut instances);
    assert_eq!(instances.len(), 2);
    online.teleport(Vec2::new(40.0, 50.0));
    assert_eq!(
        script.sent().last(),
        Some(&ClientMessage::GameMaster(GameMasterOrder::TeleportSelf {
            x: 40.0,
            z: 50.0
        }))
    );
}

/// The client pings at once, then often, and the pongs measure the round trip and set its clock
/// to the server's tick (D3): a pong naming tick 30, 20 ms into it, 150 ms after its ping.
#[test]
fn pings_measure_the_round_trip_and_the_servers_tick() {
    let (mut online, script) = joined();
    frame(&mut online, Duration::ZERO);
    assert_eq!(script.sent(), [ClientMessage::Ping { id: 0 }]);
    frame(&mut online, MS * 150);
    script.push(ServerMessage::Pong {
        id: 0,
        tick: 30,
        into_tick: 20_000,
    });
    frame(&mut online, Duration::ZERO);
    let overlay = online.overlay();
    assert_eq!(overlay.round_trip, Some(MS * 150));
    // 20 ms into tick 30 and 75 ms on the way: tick 31.9, snapped to at once
    assert_eq!(online.server_tick(), 31);
    assert!((overlay.lead - (1.5 + rol_sim::LEAD_MARGIN)).abs() < 1e-9);
    // the next pings: every 100 ms at first, then every 500 ms
    let pings = |script: &Script| {
        script
            .sent()
            .iter()
            .filter(|message| matches!(message, ClientMessage::Ping { .. }))
            .count()
    };
    for _ in 0..100 {
        frame(&mut online, MS * 10);
    }
    // 0 at once and 1 at 150 ms, before the pong; 2 to 4 every 100 ms; 5 at 950 ms
    assert_eq!(pings(&script), 6, "after 1.15 s");
}

/// A lost connection is logged (an error) and shown in the overlay; the characters stand still
/// and nothing more is sent.
#[test]
fn a_lost_connection_is_logged_and_shown() {
    let (mut online, script) = joined();
    script.push(ServerMessage::PlayerWalked {
        id: 2,
        walk: walking(11, 20.0, 40.0),
    });
    frame(&mut online, MS * 200);
    let drawn = online.mirrors.get(2).expect("known").drawn();
    script.lose("the server closed the connection");
    frame(&mut online, MS * 50);
    assert_eq!(
        online.state(),
        &ConnectionState::Lost("the server closed the connection".into())
    );
    assert_eq!(
        online.overlay().lost.as_deref(),
        Some("the server closed the connection")
    );
    let sent = script.sent().len();
    for _ in 0..10 {
        frame(&mut online, MS * 50);
    }
    assert_eq!(online.mirrors.get(2).expect("kept").drawn(), drawn);
    online.walk_to(Vec2::new(1.0, 1.0), &flat());
    frame(&mut online, MS * 50);
    assert_eq!(script.sent().len(), sent);
    // a disconnection by the server is shown the same way
    let (mut kicked, script) = joined();
    script.push(ServerMessage::Disconnected {
        reason: DisconnectReason::Kicked,
    });
    frame(&mut kicked, MS * 50);
    assert_eq!(
        kicked.overlay().lost.as_deref(),
        Some("disconnected: Kicked")
    );
}
