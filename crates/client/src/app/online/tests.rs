use rol_protocol::{DisconnectReason, PlayerPresent, PlayerState};
use rol_world::Heightmap;

use super::*;
use crate::net::{Script, ScriptedLink};

fn flat() -> Heightmap {
    Heightmap::flat(129, 1.0, Vec2::ZERO, 0.0).expect("valid")
}

fn at(x: f32) -> Position {
    Position { x, y: 0.0, z: 13.0 }
}

fn present(id: u64, name: &str, x: f32) -> PlayerPresent {
    PlayerPresent {
        id,
        name: name.into(),
        position: at(x),
    }
}

/// Online as player 1 at x = 9, welcomed at tick 10 with player 2 at x = 20.
fn joined() -> (Online, Script) {
    let (link, script) = ScriptedLink::new();
    let welcomed = Welcomed {
        player: 1,
        tick: 10,
        players: vec![present(1, "me", 9.0), present(2, "other", 20.0)],
    };
    (
        Online::new(Box::new(link), "127.0.0.1:7777".into(), &welcomed),
        script,
    )
}

fn state(tick: u64, players: &[(u64, f32)]) -> ServerMessage {
    ServerMessage::State {
        tick,
        players: players
            .iter()
            .map(|&(id, x)| PlayerState {
                id,
                position: at(x),
            })
            .collect(),
    }
}

/// One frame of a tick: what arrived is applied, one tick of playback, placed on a state.
fn frame(online: &mut Online) {
    online.receive();
    online.update(1, 0.0, Duration::from_millis(50), &flat());
}

/// Online, the own character is a mirror (D6 (a)): a click sends `WalkTo` and the capsule moves
/// only with the server's states, drawn two ticks behind them.
#[test]
fn the_own_character_follows_the_servers_states() {
    let (mut online, script) = joined();
    online.walk_to(Vec2::new(20.0, 13.0));
    assert_eq!(script.sent(), [ClientMessage::WalkTo { x: 20.0, z: 13.0 }]);
    assert_eq!(online.move_goal(), Some(Vec2::new(20.0, 13.0)));
    // no state yet: it stands where the server last had it
    online.receive();
    online.update(0, 0.5, Duration::ZERO, &flat());
    assert_eq!(
        online.own().expect("own").drawn(),
        Vec3::new(9.0, 0.0, 13.0)
    );
    // the server's states: standing at tick 11, then walking 0.25 m a tick
    script.push(state(11, &[(1, 9.0), (2, 20.0)]));
    frame(&mut online);
    for tick in 12..=16 {
        script.push(state(
            tick,
            &[(1, 9.0 + 0.25 * (tick - 11) as f32), (2, 20.0)],
        ));
        frame(&mut online);
    }
    // newest tick 16, drawn at tick 14: 0.75 m from the spawn
    assert_eq!(online.mirrors.playback(), 14.0);
    assert_eq!(
        online.own().expect("own").drawn(),
        Vec3::new(9.75, 0.0, 13.0)
    );
    // the overlay's line
    let overlay = online.overlay();
    assert_eq!((overlay.tick, overlay.players, overlay.lost), (16, 2, None));
}

/// The goal's marker goes once the own player stands still for a few states.
#[test]
fn the_goal_marker_goes_when_the_own_player_stops() {
    let (mut online, script) = joined();
    online.walk_to(Vec2::new(9.5, 13.0));
    for (tick, x) in [(11, 9.25), (12, 9.5), (13, 9.5), (14, 9.5)] {
        script.push(state(tick, &[(1, x)]));
        frame(&mut online);
    }
    assert_eq!(online.move_goal(), Some(Vec2::new(9.5, 13.0)));
    script.push(state(15, &[(1, 9.5)]));
    frame(&mut online);
    assert_eq!(online.move_goal(), None);
}

/// The server's events become mirrors: a player enters, is teleported (moved at once) and
/// leaves; the `T` key sends a game master's teleport.
#[test]
fn the_servers_events_change_the_mirrors() {
    let (mut online, script) = joined();
    script.push(ServerMessage::PlayerEntered(present(3, "third", 30.0)));
    frame(&mut online);
    assert_eq!(
        online.mirrors.get(3).expect("entered").drawn(),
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
    frame(&mut online);
    assert_eq!(
        online.mirrors.get(3).expect("known").drawn(),
        Vec3::new(100.0, 0.0, 100.0)
    );
    script.push(ServerMessage::PlayerLeft { id: 3 });
    frame(&mut online);
    assert!(online.mirrors.get(3).is_none());
    let mut instances = Vec::new();
    online.instances(&mut instances);
    assert_eq!(instances.len(), 2);
    online.teleport(Vec2::new(40.0, 50.0));
    assert_eq!(
        script.sent(),
        [ClientMessage::GameMaster(GameMasterOrder::TeleportSelf {
            x: 40.0,
            z: 50.0
        })]
    );
}

/// A lost connection is logged (an error) and shown in the overlay; the characters stand still
/// and nothing more is sent.
#[test]
fn a_lost_connection_is_logged_and_shown() {
    let (mut online, script) = joined();
    script.push(state(11, &[(1, 9.0), (2, 20.0)]));
    frame(&mut online);
    let drawn = online.mirrors.get(2).expect("known").drawn();
    script.lose("the server closed the connection");
    frame(&mut online);
    assert_eq!(
        online.state(),
        &ConnectionState::Lost("the server closed the connection".into())
    );
    assert_eq!(
        online.overlay().lost.as_deref(),
        Some("the server closed the connection")
    );
    for _ in 0..10 {
        frame(&mut online);
    }
    assert_eq!(online.mirrors.get(2).expect("kept").drawn(), drawn);
    online.walk_to(Vec2::new(1.0, 1.0));
    assert!(script.sent().is_empty());
    // a disconnection by the server is shown the same way
    let (mut kicked, script) = joined();
    script.push(ServerMessage::Disconnected {
        reason: DisconnectReason::Kicked,
    });
    frame(&mut kicked);
    assert_eq!(
        kicked.overlay().lost.as_deref(),
        Some("disconnected: Kicked")
    );
}
