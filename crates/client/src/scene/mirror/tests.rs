use glam::{Vec2, Vec3};
use rol_sim::{Movement, PLAYER_SPEED};
use rol_world::Heightmap;

use super::*;

/// Flat ground at height 0 over 129 x 129 m from the origin.
fn flat() -> Heightmap {
    Heightmap::flat(129, 1.0, Vec2::ZERO, 0.0).expect("valid")
}

fn at(x: f32) -> Vec3 {
    Vec3::new(x, 0.0, 13.0)
}

fn standing(tick: u64, x: f32) -> Walk {
    Walk::standing(Tick::new(tick), at(x), PLAYER_SPEED)
}

fn walking(tick: u64, from: f32, to: f32) -> Walk {
    Walk {
        move_goal: Some(Vec2::new(to, 13.0)),
        ..standing(tick, from)
    }
}

/// Mirrors drawn first at tick 8, with the own player 1 standing at x = 9 and player 2 at x = 20.
fn welcomed() -> Mirrors {
    Mirrors::welcome(1, 8.0, [(1, standing(11, 9.0)), (2, standing(11, 20.0))])
}

fn drawn(mirrors: &Mirrors, id: u64) -> Vec3 {
    mirrors.get(id).expect("known").drawn()
}

/// A remote walk is drawn exactly where the server's walking rule puts it at each tick drawn
/// (the same arithmetic, bit for bit), and on the straight line between two ticks.
#[test]
fn a_remote_walk_is_drawn_as_the_server_walks_it() {
    let ground = flat();
    let mut mirrors = welcomed();
    mirrors.walked(2, walking(12, 20.0, 30.0));
    let mut server = Movement::standing(&ground, Vec2::new(20.0, 13.0), PLAYER_SPEED)
        .expect("on the ground")
        .walk_to(Vec2::new(30.0, 13.0));
    // the server stands at tick 11, then takes one stride a tick from tick 12
    mirrors.place(11.0, &ground);
    assert_eq!(drawn(&mirrors, 2), at(20.0));
    for tick in 12..=60 {
        server = server.step(&ground);
        mirrors.place(tick as f64, &ground);
        let bits = |v: Vec3| v.to_array().map(f32::to_bits);
        assert_eq!(
            bits(drawn(&mirrors, 2)),
            bits(server.position()),
            "tick {tick}"
        );
    }
    assert_eq!(drawn(&mirrors, 2), at(30.0));
    // between two ticks, on the line: halfway between ticks 13 and 14
    let mut between = welcomed();
    between.walked(2, walking(12, 20.0, 30.0));
    between.place(13.5, &ground);
    assert_eq!(drawn(&between, 2), at(20.625));
    // the own player stands: the welcome's walk
    assert_eq!(drawn(&between, 1), at(9.0));
}

/// The ground's height where the client has the ground, the server's elsewhere.
#[test]
fn a_mirror_stands_on_the_ground_the_client_has() {
    let ground = Heightmap::flat(65, 1.0, Vec2::ZERO, 3.0).expect("valid");
    let mut mirrors = Mirrors::welcome(
        1,
        10.0,
        [
            (
                1,
                Walk::standing(Tick::new(5), Vec3::new(9.0, 2.5, 13.0), PLAYER_SPEED),
            ),
            (
                2,
                Walk::standing(Tick::new(5), Vec3::new(500.0, 7.0, 13.0), PLAYER_SPEED),
            ),
        ],
    );
    mirrors.place(10.0, &ground);
    assert_eq!(drawn(&mirrors, 1), Vec3::new(9.0, 3.0, 13.0));
    assert_eq!(drawn(&mirrors, 2), Vec3::new(500.0, 7.0, 13.0));
}

/// When nothing arrives for a while (a TCP stall, D6), a mirror keeps following the walk it
/// knows: it neither holds still nor jumps when the messages resume (D1 (ii)).
#[test]
fn a_mirror_keeps_walking_through_a_stall() {
    let mut mirrors = welcomed();
    mirrors.walked(2, walking(12, 20.0, 60.0));
    let mut previous = drawn(&mirrors, 2);
    // 2 seconds of frames at 60 Hz with no message at all
    for frame in 1..=120 {
        let time = 11.0 + f64::from(frame) / 3.0;
        mirrors.place(time, &flat());
        let now = drawn(&mirrors, 2);
        let stride = now.x - previous.x;
        assert!(
            stride > 0.0 && stride <= 0.25 / 3.0 + 1e-4,
            "frame {frame}: {stride}"
        );
        previous = now;
    }
    // tick 51: 40 strides, 10 m walked
    assert_eq!(drawn(&mirrors, 2), at(30.0));
}

/// A stop that arrives after the mirror walked past its point (the walk's word was late) moves
/// where the mirror is at once, but the drawn capsule slides back over a few frames instead of
/// jumping (D4 (ii)).
#[test]
fn a_late_stop_is_corrected() {
    let ground = flat();
    let mut mirrors = welcomed();
    mirrors.walked(2, walking(12, 20.0, 40.0));
    mirrors.place(20.0, &ground);
    // at tick 20: 9 strides walked
    assert_eq!(drawn(&mirrors, 2), at(22.25));
    // the server stopped it at tick 17, at x = 21.25 (from tick 16)
    mirrors.walked(2, standing(17, 21.25));
    assert_eq!(
        drawn(&mirrors, 2),
        at(22.25),
        "not moved before the next frame"
    );
    let mut previous = 22.25;
    let mut time = 20.0;
    for frame in 1..=24 {
        time += 1.0 / 3.0;
        mirrors.place(time, &ground);
        let x = drawn(&mirrors, 2).x;
        assert!(x <= previous, "frame {frame}: it slides back");
        assert!(
            previous - x < 0.5,
            "frame {frame}: never a jump ({previous} to {x})"
        );
        previous = x;
    }
    // 400 ms later the correction has faded to under a millimeter
    let mirror = mirrors.get(2).expect("known");
    assert_eq!(mirror.placed(), at(21.25));
    assert!(
        (mirror.drawn().x - 21.25).abs() < 1e-3,
        "{}",
        mirror.drawn()
    );
}

/// A correction larger than the snapping distance snaps (D4 (ii)).
#[test]
fn a_large_correction_snaps() {
    let mut mirrors = welcomed();
    mirrors.walked(2, walking(12, 20.0, 60.0));
    mirrors.place(40.0, &flat());
    // 29 strides: x = 27.25; the server says it stood at 20 all along
    mirrors.walked(2, standing(12, 20.0));
    mirrors.place(40.0 + 1.0 / 3.0, &flat());
    assert_eq!(drawn(&mirrors, 2), at(20.0));
}

/// A teleport (milestone 13, D17) moves a mirror at once: it never flies across the jump, nor
/// is it smoothed, whatever the time drawn.
#[test]
fn a_teleported_mirror_does_not_fly() {
    let ground = flat();
    let mut mirrors = welcomed();
    mirrors.walked(2, walking(12, 20.0, 60.0));
    mirrors.place(13.5, &ground);
    // teleported 4 km away at tick 14
    let far = Vec3::new(4000.0, 50.0, 13.0);
    mirrors.teleported(2, far, 14);
    for time in [13.5, 13.75, 13.99] {
        mirrors.place(time, &ground);
        let x = drawn(&mirrors, 2).x;
        assert!(x < 21.0, "time {time}: still walking at {x}, never flying");
    }
    for time in [14.0, 14.5, 20.0] {
        mirrors.place(time, &ground);
        assert_eq!(drawn(&mirrors, 2), far, "time {time}");
    }
}

/// A teleport followed by a walk from where it landed, told in the same tick (the walk starting
/// at the teleport's tick) or the next (the same start as the teleport's standing): the mirror
/// walks the walk from where the teleport put it, never flying across the jump nor standing still
/// while the server walks it (the review of milestone 14).
#[test]
fn a_teleport_and_a_walk_after_it_never_fly() {
    let ground = flat();
    let far = Vec3::new(100.0, 0.0, 13.0);
    let from_far = |start: u64| Walk {
        move_goal: Some(Vec2::new(110.0, 13.0)),
        ..Walk::standing(Tick::new(start), far, PLAYER_SPEED)
    };
    for walk_start in [14, 15] {
        let mut mirrors = welcomed();
        mirrors.walked(2, walking(12, 20.0, 60.0));
        mirrors.place(12.5, &ground);
        mirrors.teleported(2, far, 14);
        mirrors.walked(2, from_far(walk_start));
        let mut time = 12.5;
        while time < 13.0 {
            mirrors.place(time, &ground);
            let x = drawn(&mirrors, 2).x;
            assert!(
                x < 21.0,
                "walk at {walk_start}, time {time}: never flying ({x})"
            );
            time += 0.1;
        }
        // from the teleport on, the walk from where it landed, stride by stride
        for tick in walk_start..walk_start + 8 {
            mirrors.place(tick as f64, &ground);
            let strides = (tick + 1 - walk_start) as f32;
            assert_eq!(
                drawn(&mirrors, 2),
                Vec3::new(100.0 + 0.25 * strides, 0.0, 13.0),
                "walk at {walk_start}, tick {tick}"
            );
        }
    }
}

/// A walk of a player never announced is ignored (milestone 13, D7); a player who came into
/// view appears walking its walk, and one who went out of view goes.
#[test]
fn a_walk_of_an_unannounced_player_is_ignored() {
    let mut mirrors = welcomed();
    mirrors.walked(7, walking(12, 1.0, 5.0));
    mirrors.teleported(7, at(3.0), 12);
    assert!(mirrors.get(7).is_none());
    assert_eq!(mirrors.iter().len(), 2);
    mirrors.appeared(7, walking(9, 30.0, 40.0));
    // drawn at tick 8, where its walk stands before its start
    assert_eq!(drawn(&mirrors, 7), at(30.0));
    mirrors.place(10.0, &flat());
    assert_eq!(drawn(&mirrors, 7), at(30.5));
    mirrors.disappeared(7);
    assert!(mirrors.get(7).is_none());
}

#[test]
fn the_own_mirror_aims_the_camera_and_draws_its_capsule() {
    let mut mirrors = welcomed();
    mirrors.walked(1, walking(12, 9.0, 19.0));
    assert_eq!(mirrors.horizontal_at(1, 15.0), Some(Vec2::new(10.0, 13.0)));
    assert_eq!(mirrors.horizontal_at(9, 15.0), None);
    mirrors.place(15.0, &flat());
    let own = mirrors.own().expect("own");
    assert_eq!(own.drawn(), at(10.0));
    assert_eq!(own.aim_point(), own.drawn() + Vec3::Y * AIM_HEIGHT);
    assert_eq!(own.instance().model.w_axis.truncate(), own.drawn());
}
