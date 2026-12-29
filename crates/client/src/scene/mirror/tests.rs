use glam::{Vec2, Vec3};
use rol_world::Heightmap;

use super::*;

/// Flat ground at height 0 over 129 x 129 m from the origin.
fn flat() -> Heightmap {
    Heightmap::flat(129, 1.0, Vec2::ZERO, 0.0).expect("valid")
}

fn at(x: f32) -> Vec3 {
    Vec3::new(x, 0.0, 13.0)
}

/// Mirrors welcomed at tick 10 with the own player 1 at x = 9 and player 2 at x = 20.
fn welcomed() -> Mirrors {
    Mirrors::welcome(1, 10, [(1, at(9.0)), (2, at(20.0))])
}

/// The client's frames: `ticks` ticks of the fixed step, then a placement at `alpha`.
fn frame(mirrors: &mut Mirrors, ticks: u32, alpha: f32) {
    mirrors.advance(ticks);
    mirrors.place(alpha, &flat());
}

/// A mirror is drawn 2 ticks behind the newest state, between the two states around that
/// time, exactly on a state when the time drawn falls on it.
#[test]
fn a_mirror_is_drawn_between_the_states_around_its_delay() {
    let mut mirrors = welcomed();
    assert_eq!(mirrors.playback(), 8.0);
    // ticks 11 to 14: player 2 walks 0.25 m a tick
    for tick in 11..=14 {
        mirrors.state(
            tick,
            [(1, at(9.0)), (2, at(20.0 + 0.25 * (tick - 10) as f32))],
        );
        frame(&mut mirrors, 1, 0.0);
    }
    // newest 14, drawn at 12: exactly the state of tick 12
    assert_eq!(mirrors.playback(), 12.0);
    let remote = mirrors.get(2).expect("known");
    assert_eq!(remote.drawn(), at(20.5));
    assert_eq!(remote.newest(), at(21.0));
    // a third of the way to tick 13
    mirrors.place(1.0 / 3.0, &flat());
    let drawn = mirrors.get(2).expect("known").drawn();
    assert!((drawn.x - (20.5 + 0.25 / 3.0)).abs() < 1e-5, "{drawn}");
    // halfway, exactly
    mirrors.place(0.5, &flat());
    assert_eq!(mirrors.get(2).expect("known").drawn(), at(20.625));
    // before its first state a mirror stands on it; after its last, it holds it
    let early = welcomed();
    assert_eq!(early.get(2).expect("known").drawn(), at(20.0));
}

/// The ground's height where the client has the ground, the server's elsewhere.
#[test]
fn a_mirror_stands_on_the_ground_the_client_has() {
    let ground = Heightmap::flat(65, 1.0, Vec2::ZERO, 3.0).expect("valid");
    let mut mirrors = Mirrors::welcome(
        1,
        10,
        [
            (1, Vec3::new(9.0, 2.5, 13.0)),
            (2, Vec3::new(500.0, 7.0, 13.0)),
        ],
    );
    mirrors.place(0.0, &ground);
    assert_eq!(
        mirrors.get(1).expect("known").drawn(),
        Vec3::new(9.0, 3.0, 13.0)
    );
    assert_eq!(
        mirrors.get(2).expect("known").drawn(),
        Vec3::new(500.0, 7.0, 13.0)
    );
}

/// When states stop and resume, or the client's clock drifts, the playback snaps back to
/// "newest minus 2 ticks" once it leaves the window of one tick around it.
#[test]
fn a_drifting_playback_snaps_back() {
    let mut mirrors = welcomed();
    // the client runs ticks while no state arrives: within the window it keeps going
    frame(&mut mirrors, 1, 0.0);
    assert_eq!(mirrors.playback(), 9.0);
    // one more is 2 ticks past "10 - 2": snapped back to 8
    frame(&mut mirrors, 1, 0.0);
    assert_eq!(mirrors.playback(), 8.0);
    // states resume in a burst up to tick 20: the playback is far behind and snaps to 18
    for tick in 11..=20 {
        mirrors.state(tick, [(2, at(20.0 + (tick - 10) as f32))]);
    }
    frame(&mut mirrors, 1, 0.0);
    assert_eq!(mirrors.playback(), 18.0);
    assert_eq!(mirrors.get(2).expect("known").drawn(), at(28.0));
    // within the window nothing snaps: one tick ahead of the target
    mirrors.state(21, [(2, at(31.0))]);
    frame(&mut mirrors, 2, 0.0);
    assert_eq!(mirrors.playback(), 20.0);
}

/// A teleport (D17) moves a mirror at once: it never flies across the jump, whatever the time
/// drawn.
#[test]
fn a_teleported_mirror_does_not_fly() {
    let mut mirrors = welcomed();
    for tick in 11..=13 {
        mirrors.state(tick, [(2, at(20.0))]);
        frame(&mut mirrors, 1, 0.0);
    }
    // teleported 4 km away at tick 14, then states there
    let far = Vec3::new(4000.0, 50.0, 13.0);
    mirrors.teleported(2, far, 14);
    mirrors.state(14, [(2, far)]);
    for alpha in [0.0, 0.25, 0.5, 0.75, 1.0] {
        mirrors.place(alpha, &flat());
        assert_eq!(mirrors.get(2).expect("known").drawn(), far, "alpha {alpha}");
    }
    frame(&mut mirrors, 1, 0.5);
    assert_eq!(mirrors.get(2).expect("known").drawn(), far);
}

/// State about a player never announced by `PlayerEntered` is ignored (D7); a player who
/// entered appears, and one who left goes.
#[test]
fn state_of_an_unannounced_player_is_ignored() {
    let mut mirrors = welcomed();
    mirrors.state(11, [(7, at(1.0)), (2, at(21.0))]);
    assert!(mirrors.get(7).is_none());
    assert_eq!(mirrors.iter().len(), 2);
    mirrors.entered(7, at(30.0));
    assert_eq!(mirrors.get(7).expect("entered").drawn(), at(30.0));
    mirrors.state(12, [(7, at(31.0))]);
    assert_eq!(mirrors.get(7).expect("entered").newest(), at(31.0));
    mirrors.left(7);
    assert!(mirrors.get(7).is_none());
    // older or repeated states change nothing
    mirrors.state(11, [(2, at(99.0))]);
    assert_eq!(mirrors.get(2).expect("known").newest(), at(21.0));
}

#[test]
fn the_own_mirror_is_the_streaming_center() {
    let mut mirrors = welcomed();
    assert_eq!(mirrors.own_id(), 1);
    assert_eq!(mirrors.own_newest(), Some(Vec2::new(9.0, 13.0)));
    mirrors.state(11, [(1, at(9.25))]);
    assert_eq!(mirrors.own_newest(), Some(Vec2::new(9.25, 13.0)));
    assert_eq!(mirrors.newest_tick(), 11);
    let own = mirrors.own().expect("own");
    assert_eq!(own.aim_point(), own.drawn() + Vec3::Y * AIM_HEIGHT);
    assert_eq!(own.instance().model.w_axis.truncate(), own.drawn());
}
