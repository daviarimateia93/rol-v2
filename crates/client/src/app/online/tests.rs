use rol_protocol::{ActorPresent, CommandRefusal, DisconnectReason, Point};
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

fn present(id: u64, name: &str, walk: WalkState) -> ActorPresent {
    ActorPresent {
        id,
        what: rol_protocol::ActorKind::Player { name: name.into() },
        walk,
        health: 100,
        maximum_health: 100,
        facing: [0.0, 1.0],
        equipment: None,
    }
}

/// Online as player 1 standing at x = 9, welcomed at tick 10 with player 2 at x = 20.
fn joined() -> (Online, Script) {
    let (link, script) = ScriptedLink::new();
    let welcomed = Welcomed {
        player: 1,
        tick: 10,
        area_of_interest: 150.0,
        actors: vec![
            present(1, "me", standing(11, 9.0)),
            present(2, "other", standing(11, 20.0)),
        ],
    };
    (
        Online::new(Box::new(link), "127.0.0.1:7777".into(), &welcomed),
        script,
    )
}

#[test]
fn selecting_an_actor_uses_the_nearest_hit_and_its_drawn_position() {
    let (mut online, _) = joined();
    online.apply(ServerMessage::ActorAppeared(present(
        3,
        "nearer",
        standing(11, 15.0),
    )));
    let eye = Vec3::new(10.0, 0.9, 13.0);
    let clicked = online.pointed_entity(eye, Vec3::X, 30.0);
    assert_eq!(clicked, Some(3));
    assert_eq!(online.pointed_entity(eye, Vec3::X, 2.0), None);
    online.select(clicked);
    let target = online.selected_target().expect("selected actor");
    assert_eq!(
        (target.name, target.health, target.maximum),
        ("nearer", 100, 100)
    );
    let ring = online.selected_ring().expect("selection ring");
    assert_eq!(ring.center, Vec2::new(15.0, 13.0));
    assert_eq!(ring.radius, crate::scene::character::CHARACTER_RADIUS);
    online.apply(ServerMessage::ActorDisappeared { id: 3 });
    assert!(online.selected_target().is_none());
    assert!(online.selected_ring().is_none());
}

/// One frame of `time`: what arrived is applied, then the update.
fn frame(online: &mut Online, time: Duration) {
    online.receive(time);
    online.update(time, &flat(), &|_| true);
}

/// The walks the client sent, pings left out.
fn walks_sent(script: &Script) -> Vec<ClientMessage> {
    script
        .sent()
        .into_iter()
        .filter(|message| matches!(message, ClientMessage::WalkTo { .. }))
        .collect()
}

/// A click moves the own character at once (milestone 14, D4): within two ticks of the click,
/// whatever the latency (no answer from the server at all here), tagged with the tick the
/// prediction applies it at; when the server's word agrees, nothing is corrected.
#[test]
fn a_click_moves_the_own_character_at_once() {
    let (mut online, script) = joined();
    frame(&mut online, MS * 10);
    let start = online.own_drawn();
    online.walk_to(Vec2::new(20.0, 13.0), &flat());
    // two ticks of frames at 60 Hz
    for _ in 0..6 {
        frame(&mut online, MS * 50 / 3);
    }
    let drawn = online.own_drawn();
    assert!(
        drawn.x > start.x,
        "moved within two ticks: {start} to {drawn}"
    );
    let Some(ClientMessage::WalkTo { tick, x, z }) = walks_sent(&script).first().cloned() else {
        panic!("a walk sent");
    };
    assert_eq!((x, z), (20.0, 13.0));
    assert_eq!(online.move_goal(), Some(Vec2::new(20.0, 13.0)));
    // the server applies it at its tick: the same walk, nothing corrected
    script.push(ServerMessage::ActorWalked {
        id: 1,
        walk: walking(tick, 9.0, 20.0),
    });
    script.push(ServerMessage::Acknowledged {
        tagged: tick,
        outcome: CommandOutcome::Applied { tick },
    });
    for _ in 0..30 {
        frame(&mut online, MS * 50 / 3);
    }
    assert_eq!(online.overlay().corrections, 0);
    // the streaming's center is the prediction, ahead of what is drawn
    assert!(online.own_now().x >= online.own_drawn().x);
}

/// A walk the server applied late is corrected: the prediction replays the server's word, the
/// correction is counted and shown.
#[test]
fn a_late_walk_is_corrected_and_counted() {
    let (mut online, script) = joined();
    frame(&mut online, MS * 10);
    online.walk_to(Vec2::new(20.0, 13.0), &flat());
    for _ in 0..3 {
        frame(&mut online, MS * 50);
    }
    let Some(ClientMessage::WalkTo { tick, .. }) = walks_sent(&script).first().cloned() else {
        panic!("a walk sent");
    };
    script.push(ServerMessage::ActorWalked {
        id: 1,
        walk: walking(tick + 3, 9.0, 20.0),
    });
    script.push(ServerMessage::Acknowledged {
        tagged: tick,
        outcome: CommandOutcome::Applied { tick: tick + 3 },
    });
    frame(&mut online, MS * 50);
    assert_eq!(online.overlay().corrections, 1);
    let predicted = online.predicted().prediction();
    let expected = (predicted.tick() + 1 - (tick + 3)) as f32 * 0.25;
    assert_eq!(online.own_now(), Vec2::new(9.0 + expected, 13.0));
}

/// At most one `WalkTo` leaves the client a tick, the last click of the tick (D12 (a)), tagged
/// with the tick the prediction applies it at; clicks in successive ticks are walks with
/// consecutive tags.
#[test]
fn at_most_one_walk_to_a_tick() {
    let (mut online, script) = joined();
    for x in [12.0, 14.0, 16.0] {
        online.walk_to(Vec2::new(x, 13.0), &flat());
        frame(&mut online, MS * 10);
    }
    // the first click of the first frame went at once; the next two wait for the next tick
    assert_eq!(walks_sent(&script).len(), 1);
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
    // the first click goes at once (the prediction is a tick behind its target: the lead), each
    // later one at the next tick's boundary, the last click of its tick
    assert_eq!(tags, [(11, 12.0), (12, 16.0), (13, 18.0), (14, 19.0)]);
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
    script.push(ServerMessage::ActorWalked {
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
    script.push(ServerMessage::ActorWalked {
        id: 1,
        walk: walking(tick, 10.0, 40.0),
    });
    script.push(ServerMessage::ActorWalked {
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
    script.push(ServerMessage::ActorAppeared(present(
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
    script.push(ServerMessage::ActorDisappeared { id: 3 });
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
    script.push(ServerMessage::ActorWalked {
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

/// A server that only answers pings: its tick 0 ran at `offset` on the client's clock, its clock
/// runs `rate` times as fast, and each pong arrives a `round_trip` after its ping.
struct PingServer {
    round_trip: Duration,
    offset: Duration,
    rate: f64,
    answered: usize,
    in_flight: Vec<(Duration, ServerMessage)>,
}

impl PingServer {
    fn new(round_trip: Duration, offset: Duration, rate: f64) -> Self {
        Self {
            round_trip,
            offset,
            rate,
            answered: 0,
            in_flight: Vec::new(),
        }
    }

    /// The server's time at `local`, in ticks.
    fn ticks(&self, local: Duration) -> f64 {
        local.saturating_sub(self.offset).as_secs_f64() * self.rate / rol_sim::TICK.as_secs_f64()
    }

    /// After a frame ending at `local`: answers the new pings (sent at `local`), and hands the
    /// script the pongs arriving by then.
    fn serve(&mut self, script: &Script, local: Duration) {
        let sent = script.sent();
        for message in &sent[self.answered..] {
            if let ClientMessage::Ping { id } = message {
                let at_server = self.ticks(local + self.round_trip / 2);
                let tick = at_server.floor();
                let into = rol_sim::TICK.mul_f64(at_server - tick);
                self.in_flight.push((
                    local + self.round_trip,
                    ServerMessage::Pong {
                        id: *id,
                        tick: tick as u64,
                        into_tick: into.as_micros() as u32,
                    },
                ));
            }
        }
        self.answered = sent.len();
        let (arrived, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.in_flight)
            .into_iter()
            .partition(|(arrives, _)| *arrives <= local);
        self.in_flight = waiting;
        for (_, pong) in arrived {
            script.push(pong);
        }
    }
}

/// Runs `frames` frames of `frame_time` against `server`, from `local`; returns the new local.
fn run(
    online: &mut Online,
    script: &Script,
    server: &mut PingServer,
    mut local: Duration,
    frames: u32,
    frame_time: Duration,
    mut each: impl FnMut(&Online, Duration),
) -> Duration {
    for _ in 0..frames {
        local += frame_time;
        frame(online, frame_time);
        server.serve(script, local);
        each(online, local);
    }
    local
}

/// The client's clock converges on the server's tick through 150 ms of round trip, and its own
/// character is predicted ahead of it by its lead (D3): the one-way latency and a margin.
#[test]
fn the_clock_runs_ahead_of_the_server_by_its_lead() {
    let (mut online, script) = joined();
    // the server's tick 0 ran at the client's start: tick 10, the welcome's, is 0.5 s away
    let mut server = PingServer::new(MS * 150, Duration::ZERO, 1.0);
    let local = run(
        &mut online,
        &script,
        &mut server,
        Duration::ZERO,
        300,
        MS * 10,
        |_, _| {},
    );
    let now = server.ticks(local);
    let estimate = online.server_tick() as f64;
    assert!(
        (estimate - now.floor()).abs() <= 1.0,
        "{estimate} for {now}"
    );
    let lead = online.overlay().lead;
    assert!((2.4..=3.5).contains(&lead), "the lead: {lead}");
    let predicted = online.predicted().prediction().tick() as f64;
    assert!(
        predicted >= now + lead - 1.5 && predicted <= now + lead + 0.5,
        "predicted tick {predicted}, the server at {now}, lead {lead}"
    );
}

/// A server whose clock runs 2% fast: the client's clock follows it by running a little fast
/// itself, never jumping once it has settled (D3 (iii)).
#[test]
fn the_clock_follows_a_drift() {
    let (mut online, script) = joined();
    let mut server = PingServer::new(MS * 100, Duration::ZERO, 1.02);
    let local = run(
        &mut online,
        &script,
        &mut server,
        Duration::ZERO,
        300,
        MS * 10,
        |_, _| {},
    );
    let mut previous = online.server_tick();
    let local = run(
        &mut online,
        &script,
        &mut server,
        local,
        2000,
        MS * 10,
        |online, _| {
            let tick = online.server_tick();
            assert!(tick - previous <= 1, "a jump from {previous} to {tick}");
            previous = tick;
        },
    );
    // following a drift keeps a steady error of a fraction of a tick (the clock runs fast in
    // proportion to it, and the best pong ages between pings)
    let error = online.clock_now() - server.ticks(local);
    assert!(error.abs() <= 1.0, "{error} ticks off after 20 s");
}

/// A frame stalled for two seconds, far beyond the fixed step's cap of 5 ticks a frame: the clock
/// is where the server is right after it, and the prediction steps all the ticks at once
/// (milestone 6's note: dropping time becomes resynchronizing with the server's tick).
#[test]
fn a_stall_resynchronizes_the_clock() {
    let (mut online, script) = joined();
    let mut server = PingServer::new(MS * 100, Duration::ZERO, 1.0);
    let local = run(
        &mut online,
        &script,
        &mut server,
        Duration::ZERO,
        200,
        MS * 10,
        |_, _| {},
    );
    let before = online.predicted().prediction().tick();
    let local = run(
        &mut online,
        &script,
        &mut server,
        local,
        1,
        MS * 2000,
        |_, _| {},
    );
    let after = online.predicted().prediction().tick();
    assert!(after - before >= 39, "stepped {} ticks", after - before);
    let error = online.clock_now() - server.ticks(local);
    assert!(error.abs() <= 1.0, "{error} ticks off");
}

/// Prediction never steps onto ground the client has not loaded (D4 (α)): it holds there, and the
/// capsule is drawn where the own mirror follows the server's walk.
#[test]
fn prediction_holds_at_unloaded_ground() {
    let (mut online, script) = joined();
    let loaded = |at: Vec2| at.x < 15.0;
    let frame = |online: &mut Online, time: Duration| {
        online.receive(time);
        online.update(time, &flat(), &loaded);
    };
    frame(&mut online, MS * 10);
    online.walk_to(Vec2::new(30.0, 13.0), &flat());
    frame(&mut online, MS * 50);
    let Some(ClientMessage::WalkTo { tick, .. }) = walks_sent(&script).first().cloned() else {
        panic!("a walk sent");
    };
    script.push(ServerMessage::ActorWalked {
        id: 1,
        walk: walking(tick, 9.0, 30.0),
    });
    for _ in 0..80 {
        frame(&mut online, MS * 50);
    }
    let predicted = online.predicted();
    assert!(predicted.prediction().held());
    assert!(online.own_now().x < 15.0, "{}", online.own_now());
    let mirror = online.mirrors.get(1).expect("the own mirror").drawn();
    assert!(mirror.x > 15.0, "the server walked on: {mirror}");
    assert_eq!(online.own_drawn(), mirror);
}

/// A teleport of the own player is never predicted (D4): the prediction restarts where the
/// server put it, drawn there at once without flying, the walk before it dropped.
#[test]
fn a_teleport_of_the_own_player_resets_the_prediction() {
    let (mut online, script) = joined();
    frame(&mut online, MS * 10);
    online.walk_to(Vec2::new(30.0, 13.0), &flat());
    for _ in 0..5 {
        frame(&mut online, MS * 50);
    }
    assert!(online.own_now().x > 9.0);
    let tick = online.predicted().prediction().tick();
    script.push(ServerMessage::PlayerTeleported {
        id: 1,
        position: Position {
            x: 100.0,
            y: 0.0,
            z: 100.0,
        },
        tick,
    });
    frame(&mut online, MS * 10);
    assert_eq!(online.own_now(), Vec2::new(100.0, 100.0));
    assert_eq!(online.own_drawn(), Vec3::new(100.0, 0.0, 100.0));
    assert_eq!(online.move_goal(), None);
    assert_eq!(online.predicted().prediction().pending().len(), 0);
    for _ in 0..10 {
        frame(&mut online, MS * 50);
    }
    assert_eq!(
        online.own_drawn(),
        Vec3::new(100.0, 0.0, 100.0),
        "it stands there"
    );
}

#[test]
fn events_show_at_their_subjects_drawn_time() {
    let (mut online, _) = joined();
    online.select(Some(2));
    online.apply(ServerMessage::ApproachChanged {
        active: true,
        tick: 11,
    });
    online.apply(ServerMessage::Strike {
        attacker: 1,
        defender: 2,
        presentation: rol_protocol::MeleePresentation {
            visual: None,
            interval_ticks: 15,
        },
        outcome: rol_protocol::MeleeOutcome::Hit {
            damage: 100,
            health: 0,
        },
        tick: 12,
    });
    online.apply(ServerMessage::Death {
        actor: 2,
        position: at(20.0),
        tick: 12,
    });
    online.apply(ServerMessage::DropAppeared {
        id: 3,
        position: at(20.0),
        tick: 12,
        equipment: None,
    });
    online.show_fight_through(11.9, 15.0);
    assert!(online.following);
    assert_eq!(online.selected_target().unwrap().health, 100);
    assert_eq!(online.damage_numbers().count(), 0);
    assert!(online.drops.is_empty());

    online.show_fight_through(12.0, 15.0);
    assert_eq!(online.selected_target().unwrap().health, 0);
    assert_eq!(online.damage_numbers().next().unwrap().1, 100);
    assert_eq!(online.drops.get(&3), Some(&vec3(at(20.0))));
}

#[test]
fn projectile_terminal_and_death_share_the_defenders_clock() {
    let (mut online, _) = joined();
    online.select(Some(2));
    let death = at(21.0);
    let end = ProjectileEnd {
        id: 1,
        attacker: 1,
        defender: 2,
        position: death,
        tick: 12,
        result: ProjectileResult::Attack(MeleeOutcome::Hit {
            damage: 100,
            health: 0,
        }),
    };
    online.apply(ServerMessage::ProjectileEnded(end));
    online.apply(ServerMessage::Death {
        actor: 2,
        position: death,
        tick: 12,
    });
    online.show_fight_through(11.9, 15.0);
    assert_eq!(online.selected_target().unwrap().health, 100);
    assert!(online.projectile_impacts().is_empty());
    assert_eq!(online.mirrors.get(2).unwrap().walk().from, vec3(at(20.0)));

    online.show_fight_through(12.0, 15.0);
    assert_eq!(online.selected_target().unwrap().health, 0);
    assert_eq!(online.projectile_impacts(), &[end]);
    assert_eq!(online.damage_numbers().next().unwrap().1, 100);
    assert_eq!(online.mirrors.get(2).unwrap().walk().from, vec3(death));
}

#[test]
fn clicking_a_drop_selects_it_then_requests_pickup() {
    let (mut online, script) = joined();
    online.apply(ServerMessage::DropAppeared {
        id: 3,
        position: at(14.0),
        tick: 10,
        equipment: None,
    });
    frame(&mut online, MS * 100);
    let eye = Vec3::new(14.0, 1.0, 13.0);
    assert_eq!(online.pointed_entity(eye, Vec3::NEG_Y, 1.0), Some(3));
    online.click_entity(3);
    frame(&mut online, MS * 50);
    assert!(online.selected_target().is_some());
    assert!(
        script
            .sent()
            .iter()
            .all(|message| matches!(message, ClientMessage::Ping { .. }))
    );
    online.click_entity(3);
    frame(&mut online, MS * 50);
    assert!(script.sent().iter().any(|message| matches!(
        message,
        ClientMessage::Action {
            action: rol_protocol::Action::PickUp { drop: 3 },
            ..
        }
    )));

    online.apply(ServerMessage::MoneyChanged { money: 4, tick: 14 });
    online.apply(ServerMessage::DropDisappeared { id: 3, tick: 14 });
    online.show_fight_through(14.0, 15.0);
    assert!(online.selected_target().is_none());
    assert_eq!(online.player_status().coins, "4");
}

#[test]
fn a_respawn_resets_the_prediction() {
    let (mut online, script) = joined();
    online.walk_to(Vec2::new(30.0, 13.0), &flat());
    frame(&mut online, MS * 200);
    assert!(online.own_now().x > 9.0);
    script.push(ServerMessage::Strike {
        attacker: 2,
        defender: 1,
        presentation: rol_protocol::MeleePresentation {
            visual: None,
            interval_ticks: 15,
        },
        outcome: rol_protocol::MeleeOutcome::Hit {
            damage: 100,
            health: 0,
        },
        tick: 14,
    });
    script.push(ServerMessage::Death {
        actor: 1,
        position: at(10.0),
        tick: 14,
    });
    frame(&mut online, MS * 50);
    assert_eq!(online.player_status().vitality.health, 0);
    assert_eq!(online.own_now().x, 10.0);
    online.walk_to(Vec2::new(40.0, 13.0), &flat());
    frame(&mut online, MS * 50);
    assert_eq!(walks_sent(&script).len(), 1);
    assert_eq!(online.own_drawn(), vec3(at(10.0)));

    script.push(ServerMessage::PlayerRespawned {
        player: 1,
        position: at(9.0),
        health: 100,
        tick: 114,
    });
    frame(&mut online, MS * 5100);
    assert_eq!(online.own_drawn(), vec3(at(9.0)));
    assert_eq!(online.player_status().vitality.health, 100);
    assert_eq!(online.predicted().prediction().movement().move_goal(), None);
}

#[test]
fn changing_targets_cancels_an_attack_still_in_flight() {
    let (mut online, script) = joined();
    online.apply(ServerMessage::ActorAppeared(ActorPresent {
        id: 3,
        what: ActorKind::Monster { kind: 1 },
        walk: standing(11, 16.0),
        health: 60,
        maximum_health: 60,
        facing: [0.0, 1.0],
        equipment: None,
    }));
    online.click_entity(3);
    online.click_entity(3);
    frame(&mut online, MS * 50);
    online.click_entity(2);
    frame(&mut online, MS * 50);
    let commands: Vec<_> = script
        .sent()
        .into_iter()
        .filter(|message| !matches!(message, ClientMessage::Ping { .. }))
        .collect();
    assert!(matches!(commands.as_slice(), [
        ClientMessage::Action { tick: attack, request: 1, action: rol_protocol::Action::Attack { target: 3 } },
        ClientMessage::Action { tick: cancel, request: 2, action: rol_protocol::Action::CancelApproach },
    ] if cancel > attack));
}

#[test]
fn explicit_actions_keep_their_order_with_the_surviving_walk() {
    let (mut online, script) = joined();
    online.apply(ServerMessage::ActorAppeared(ActorPresent {
        id: 3,
        what: ActorKind::Monster { kind: 1 },
        walk: standing(11, 16.0),
        health: 60,
        maximum_health: 60,
        facing: [0.0, 1.0],
        equipment: None,
    }));
    online.walk_to(Vec2::new(30.0, 13.0), &flat());
    online.click_entity(3);
    online.click_entity(3);
    online.walk_to(Vec2::new(32.0, 13.0), &flat());
    online.click_entity(2);
    frame(&mut online, MS * 10);
    let commands: Vec<_> = script
        .sent()
        .into_iter()
        .filter(|message| !matches!(message, ClientMessage::Ping { .. }))
        .collect();
    assert!(matches!(commands.as_slice(), [
        ClientMessage::Action { tick: attack, request: 1, action: Action::Attack { target: 3 } },
        ClientMessage::WalkTo { tick: walk, x: 32.0, z: 13.0 },
        ClientMessage::Action { tick: cancel, request: 2, action: Action::CancelApproach },
    ] if attack == walk && walk == cancel));
}

#[test]
fn the_own_character_during_a_chase_follows_the_rule() {
    let (mut online, script) = joined();
    script.push(ServerMessage::ApproachChanged {
        active: true,
        tick: 10,
    });
    script.push(ServerMessage::ActorWalked {
        id: 1,
        walk: walking(11, 9.0, 25.0),
    });
    script.push(ServerMessage::ActorWalked {
        id: 2,
        walk: walking(11, 20.0, 30.0),
    });
    for _ in 0..16 {
        frame(&mut online, MS * 50);
    }
    assert_eq!(online.own_drawn(), online.mirrors.own().unwrap().drawn());
    assert!(online.own_now().x > online.own_drawn().x);
    let mirror_time = online.mirrors.time();
    let expected = 20.0 + (mirror_time as f32 - 10.0) * 0.25;
    assert!((online.mirrors.get(2).unwrap().drawn().x - expected).abs() < 1e-4);
    online.walk_to(Vec2::new(4.0, 13.0), &flat());
    frame(&mut online, MS * 50);
    assert!(!online.following);
    assert_eq!(
        online.predicted().prediction().movement().move_goal(),
        Some(Vec2::new(4.0, 13.0))
    );
}

#[test]
fn the_hud_texts_come_from_the_language() {
    let (mut online, _) = joined();
    let root = crate::app::assets::asset_root();
    let tables = rol_data::Tables::read_with(rol_sim::TICK, |file| {
        std::fs::read(root.join("tables").join(file))
    })
    .unwrap();
    let catalogs = Catalogs::parse(
        &std::fs::read_to_string(root.join("text/en.ftl")).unwrap(),
        &std::fs::read_to_string(root.join("text/pt-BR.ftl")).unwrap(),
    )
    .unwrap();
    for (language, health, money, drop) in [
        (Language::English, "Health", "Coins", "Coin drop"),
        (
            Language::BrazilianPortuguese,
            "Vida",
            "Moedas",
            "Moedas no chão",
        ),
    ] {
        online
            .set_combat_presentation(&tables, &catalogs, language)
            .unwrap();
        online.drops.insert(3, vec3(at(12.0)));
        online.select(Some(3));
        assert_eq!(online.selected_target().unwrap().name, drop);
        let status = online.player_status();
        assert_eq!(
            (
                status.vitality.name,
                status.vitality.health,
                status.coins_label
            ),
            (health, 100, money)
        );
    }
}

#[test]
fn a_skill_request_waits_for_authority_and_shows_localized_denials() {
    let (mut online, script) = joined();
    let root = crate::app::assets::asset_root();
    let tables = rol_data::Tables::read_with(rol_sim::TICK, |file| {
        std::fs::read(root.join("tables").join(file))
    })
    .unwrap();
    let catalogs = Catalogs::parse(
        &std::fs::read_to_string(root.join("text/en.ftl")).unwrap(),
        &std::fs::read_to_string(root.join("text/pt-BR.ftl")).unwrap(),
    )
    .unwrap();
    online
        .set_combat_presentation(&tables, &catalogs, Language::BrazilianPortuguese)
        .unwrap();
    assert_eq!(online.skill_view(true).unwrap().status, "Mire no chão");
    online.confirm_cast(Vec2::new(9.0, 13.0));
    assert_eq!(
        online.skill_view(false).unwrap().status,
        "Aguardando servidor"
    );
    frame(&mut online, MS * 50);
    let request = script
        .sent()
        .iter()
        .find_map(|message| match message {
            ClientMessage::Action {
                request,
                action: Action::Cast { skill: 1, .. },
                ..
            } => Some(*request),
            _ => None,
        })
        .unwrap();
    assert!(online.own_cast().is_none());
    script.push(ServerMessage::ActionResult {
        request,
        outcome: CommandOutcome::Refused(CommandRefusal::CastOutOfReach),
    });
    frame(&mut online, MS * 50);
    let skill = online.skill_view(false).unwrap();
    assert_eq!(skill.status, "Pronta");
    assert_eq!(skill.refusal, Some("Fora de alcance"));
}

#[test]
fn facing_survives_walking_idle_and_late_entry() {
    let (mut online, script) = joined();
    script.push(ServerMessage::ActorWalked {
        id: 2,
        walk: walking(11, 20.0, 24.0),
    });
    frame(&mut online, MS * 200);
    assert_eq!(online.mirrors.get(2).unwrap().facing(), Vec2::X);
    script.push(ServerMessage::ActorWalked {
        id: 2,
        walk: standing(15, 24.0),
    });
    frame(&mut online, MS * 200);
    assert_eq!(online.mirrors.get(2).unwrap().facing(), Vec2::X);
    // The defender is outside this observer's area of interest.
    script.push(ServerMessage::ActorTurned {
        id: 2,
        tick: 17,
        facing: [-1.0, 0.0],
    });
    script.push(ServerMessage::Strike {
        attacker: 2,
        defender: 99,
        tick: 17,
        presentation: rol_protocol::MeleePresentation {
            visual: None,
            interval_ticks: 15,
        },
        outcome: rol_protocol::MeleeOutcome::Hit {
            damage: 5,
            health: 90,
        },
    });
    frame(&mut online, Duration::ZERO);
    assert_eq!(online.mirrors.get(2).unwrap().facing(), Vec2::X);
    assert!(
        online
            .motion_events()
            .iter()
            .all(|event| !matches!(event, MotionEvent::Contact { .. }))
    );
    frame(&mut online, MS * 100);
    assert_eq!(online.mirrors.get(2).unwrap().facing(), Vec2::NEG_X);
    assert!(online.motion_events().iter().any(|event| matches!(
        event,
        MotionEvent::Contact {
            attacker: 2,
            defender: 99,
            tick: 17,
            ..
        }
    )));
    let (anchor, damage, _) = online.damage_numbers().next().unwrap();
    assert_eq!(damage, 5);
    assert_eq!(anchor.x, online.mirrors.get(2).unwrap().drawn().x);

    script.push(ServerMessage::ActorDisappeared { id: 2 });
    script.push(ServerMessage::ActorAppeared(ActorPresent {
        facing: [-1.0, 0.0],
        ..present(2, "other", standing(21, 24.0))
    }));
    frame(&mut online, Duration::ZERO);
    assert_eq!(online.mirrors.get(2).unwrap().facing(), Vec2::NEG_X);
}

#[test]
fn a_predicted_defenders_hit_applies_the_turn_without_advancing_the_attacker() {
    let (mut online, script) = joined();
    script.push(ServerMessage::ActorWalked {
        id: 2,
        walk: walking(11, 20.0, 23.0),
    });
    script.push(ServerMessage::ActorTurned {
        id: 2,
        tick: 11,
        facing: [-1.0, 0.0],
    });
    script.push(ServerMessage::Strike {
        attacker: 2,
        defender: 1,
        tick: 11,
        presentation: rol_protocol::MeleePresentation {
            visual: None,
            interval_ticks: 15,
        },
        outcome: rol_protocol::MeleeOutcome::Hit {
            damage: 5,
            health: 95,
        },
    });

    frame(&mut online, MS * 100);
    assert!(online.mirrors.time() < 11.0);
    assert_eq!(online.damage_numbers().count(), 1);
    assert_eq!(online.own_health(), 95);
    let attacker = online.mirrors.get(2).unwrap();
    assert_eq!(attacker.facing(), Vec2::NEG_X);
    assert!(attacker.drawn().x < 20.25);
}

#[test]
fn a_predicted_hit_waits_for_the_defenders_pending_respawn() {
    let (mut online, script) = joined();
    online.actors.get_mut(&1).unwrap().1 = 0;
    script.push(ServerMessage::PlayerRespawned {
        player: 1,
        position: at(9.0),
        health: 100,
        tick: 11,
    });
    script.push(ServerMessage::Strike {
        attacker: 2,
        defender: 1,
        tick: 11,
        presentation: rol_protocol::MeleePresentation {
            visual: None,
            interval_ticks: 15,
        },
        outcome: rol_protocol::MeleeOutcome::Hit {
            damage: 5,
            health: 95,
        },
    });

    frame(&mut online, MS * 100);
    assert!(online.visual_time(Duration::ZERO).own_vitality_tick >= 11.0);
    assert_eq!(online.own_health(), 0);
    assert_eq!(online.damage_numbers().count(), 0);
    frame(&mut online, MS * 100);
    assert_eq!(online.own_health(), 95);
    assert_eq!(online.damage_numbers().count(), 1);
}

#[test]
fn an_animated_strike_presents_each_authoritative_hit_once() {
    use rol_cooked::character::Role;
    use rol_protocol::{Conditioner, Conditions};

    use crate::render::MeshId;
    use crate::scene::animated_actors::AnimatedActors;
    use crate::scene::animation::{
        CharacterAssets, CharacterVisual, MeshParts, tests::test_character,
    };

    let replay = |animate| {
        let (mut online, script) = joined();
        online.select(Some(2));
        let attack = |tick, health| ServerMessage::Strike {
            attacker: 1,
            defender: 2,
            tick,
            presentation: rol_protocol::MeleePresentation {
                visual: None,
                interval_ticks: 15,
            },
            outcome: rol_protocol::MeleeOutcome::Hit { damage: 50, health },
        };
        // One contact arrives before its mirror's tick. Loss delays the lethal strike and
        // the following death and drop behind it on the same ordered stream.
        let mut wire = Conditioner::new(Conditions::new(MS * 120, MS * 20, 0.2, 3));
        for (sent, message) in [
            (MS * 100, attack(12, 50)),
            (MS * 300, attack(16, 0)),
            (
                MS * 300,
                ServerMessage::Death {
                    actor: 2,
                    position: at(20.0),
                    tick: 16,
                },
            ),
            (
                MS * 300,
                ServerMessage::DropAppeared {
                    id: 99,
                    position: at(20.0),
                    tick: 16,
                    equipment: None,
                },
            ),
        ] {
            wire.send(sent, message);
        }
        assert!(wire.losses() > 0);

        let body = || {
            CharacterVisual::new(
                test_character(),
                MeshParts {
                    mesh: MeshId::from_index(0),
                    materials: Vec::new(),
                },
            )
        };
        let mut visuals = bool::then(animate, || {
            AnimatedActors::new(CharacterAssets {
                player: body(),
                monsters: [body(), body()],
                held: BTreeMap::new(),
            })
        });
        let step = MS * 5;
        let mut messages = Vec::new();
        let mut inputs = Vec::new();
        let mut timeline = Vec::new();
        let mut late = false;
        let mut early = false;
        let mut hits = 0;
        for index in 1..=180 {
            wire.receive(step * index, &mut messages);
            for message in messages.drain(..) {
                script.push(message);
            }
            frame(&mut online, step);

            let time = online.visual_time(step);
            for event in online.motion_events() {
                if let MotionEvent::Swing { tick, .. } = *event {
                    let is_late = time.remote_tick > tick as f64;
                    late |= is_late;
                    early |= !is_late;
                }
            }
            if let Some(visuals) = &mut visuals {
                inputs.clear();
                online.visual_inputs(&mut inputs);
                visuals.update(&inputs, online.motion_events(), time, 8.0);
                if online
                    .motion_events()
                    .iter()
                    .any(|event| matches!(event, MotionEvent::Contact { .. }))
                {
                    assert_eq!(visuals.playback(1), Some((Role::Attack, 0.5)));
                }
            }
            online.clear_motion_events();
            let strikes = online.damage_numbers().count();
            if strikes != hits {
                assert_eq!(strikes, hits + 1);
                hits = strikes;
                timeline.push((index, online.actors[&2].1, online.drops.get(&99).copied()));
            }
        }
        assert!(early && late);
        assert_eq!(hits, 2);
        assert_eq!(timeline[0].1, 50);
        assert_eq!(timeline[0].2, None);
        assert_eq!(timeline[1].1, 0);
        assert_eq!(timeline[1].2, Some(vec3(at(20.0))));
        if let Some(visuals) = &visuals {
            assert!(matches!(visuals.playback(2), Some((Role::Death, _))));
        }
        timeline
    };
    assert_eq!(replay(true), replay(false));
}

#[test]
fn a_melee_contact_presents_one_effect_per_hit() {
    use crate::render::Viewpoint;
    use crate::scene::effects::{EffectCatalog, Effects};
    use crate::scene::lod::Frustum;

    let (mut online, script) = joined();
    let catalog = EffectCatalog::decode(
        "catalog.ron",
        include_bytes!("../../../../../assets/effects/catalog.ron"),
    )
    .unwrap_or_else(|error| panic!("{error}"));
    let mut effects = Effects::default();
    let view = Viewpoint {
        eye: Vec3::new(14.5, 1.0, 24.0),
        forward: Vec3::NEG_Z,
        vertical_fov: 0.95,
    };
    let size = Vec2::new(800.0, 480.0);
    let frustum = Frustum::of_view(&view, size.x / size.y);
    let hand = Vec3::new(9.3, 1.0, 13.2);
    let show_frame = |online: &mut Online, effects: &mut Effects, time: f64| {
        effects.contacts(
            &catalog.melee,
            online.motion_events(),
            time,
            |defender| online.effect_feet(defender, &frustum),
            |attacker| (attacker == 1).then_some(hand),
        );
        online.clear_motion_events();
        effects.extract(time, &view, size, &frustum, online.effect_audience());
    };
    let strike = |attacker, defender, tick| ServerMessage::Strike {
        attacker,
        defender,
        tick,
        presentation: rol_protocol::MeleePresentation {
            visual: None,
            interval_ticks: 15,
        },
        outcome: rol_protocol::MeleeOutcome::Hit {
            damage: 10,
            health: 90,
        },
    };

    // One strike reaches the client before its presentation tick.
    script.push(strike(1, 2, 13));
    frame(&mut online, MS);
    show_frame(&mut online, &mut effects, 0.001);
    assert!(effects.emitters().is_empty());
    assert_eq!(online.damage_numbers().count(), 0);
    frame(&mut online, MS * 350);
    show_frame(&mut online, &mut effects, 0.351);
    assert_eq!(effects.stats().visible_effects, 1);
    assert_eq!(
        effects.emitters()[0].position,
        Vec3::new(20.0, catalog.melee.defender_height, 13.0)
    );
    assert_eq!(effects.emitters()[0].age, 0.0);
    assert_eq!(online.damage_numbers().count(), 1);

    // The same drained frame emits nothing a second time.
    show_frame(&mut online, &mut effects, 0.351);
    assert_eq!(effects.stats().visible_effects, 1);

    // Late contacts in one update: the missing attacker uses the defender, the
    // missing defender uses the hand, and a hit with no visible anchors is omitted.
    script.push(strike(99, 2, 14));
    script.push(strike(1, 99, 14));
    script.push(strike(99, 98, 14));
    frame(&mut online, MS * 500);
    show_frame(&mut online, &mut effects, 0.851);
    assert_eq!(effects.stats().visible_effects, 2);
    assert_eq!(
        effects
            .emitters()
            .iter()
            .filter(|burst| burst.age == 0.0)
            .count(),
        2
    );
    assert!(
        effects
            .emitters()
            .iter()
            .any(|burst| burst.position == hand)
    );
    assert!(
        effects
            .emitters()
            .iter()
            .any(|burst| burst.position.x == 20.0)
    );
}

#[test]
fn misses_release_each_swing_once_and_critical_damage_waits_for_the_drawn_tick() {
    use crate::ui::CombatFeedback;
    use rol_protocol::MeleeOutcome;

    let (mut online, script) = joined();
    online.select(Some(2));
    for (tick, outcome) in [
        (11, MeleeOutcome::Miss),
        (31, MeleeOutcome::Miss),
        (
            51,
            MeleeOutcome::Critical {
                damage: 17,
                health: 83,
            },
        ),
    ] {
        script.push(ServerMessage::Strike {
            attacker: 1,
            defender: 2,
            presentation: rol_protocol::MeleePresentation {
                visual: None,
                interval_ticks: 15,
            },
            outcome,
            tick,
        });
    }
    frame(&mut online, Duration::ZERO);
    assert_eq!(online.combat_feedback().count(), 0);
    for (tick, feedback, health) in [
        (11, CombatFeedback::Miss, 100),
        (31, CombatFeedback::Miss, 100),
        (51, CombatFeedback::Critical(17), 83),
    ] {
        online.motion_events.clear();
        online.show_fight_through(tick as f64 - 0.1, tick as f64);
        assert!(online.motion_events.is_empty());
        online.show_fight_through(tick as f64, tick as f64);
        assert_eq!(online.selected_target().unwrap().health, health);
        assert_eq!(online.combat_feedback().last().unwrap().1, feedback);
        match feedback {
            CombatFeedback::Miss => assert!(matches!(&online.motion_events[..],
                [MotionEvent::Miss { attacker: 1, tick: released, .. }] if *released == tick
            )),
            _ => assert!(matches!(&online.motion_events[..],
                [MotionEvent::Contact { attacker: 1, defender: 2, tick: contact, .. }] if *contact == tick
            )),
        }
        online.show_fight_through(tick as f64, tick as f64);
        assert_eq!(online.motion_events.len(), 1);
    }

    frame(&mut online, MS * 400);
    online.motion_events.clear();
    script.push(ServerMessage::Strike {
        attacker: 2,
        defender: 99,
        tick: 11,
        presentation: rol_protocol::MeleePresentation {
            visual: None,
            interval_ticks: 15,
        },
        outcome: MeleeOutcome::Miss,
    });
    frame(&mut online, Duration::ZERO);
    let (anchor, outcome, _) = online.combat_feedback().last().unwrap();
    assert_eq!(outcome, CombatFeedback::Miss);
    assert_eq!(anchor.x, online.mirrors.get(2).unwrap().drawn().x);
    assert!(online.motion_events().iter().any(|event| matches!(
        event,
        MotionEvent::Miss {
            attacker: 2,
            tick: 11,
            ..
        }
    )));
    assert!(
        !online
            .motion_events()
            .iter()
            .any(|event| matches!(event, MotionEvent::Contact { .. }))
    );
}

#[test]
fn the_hud_uses_authoritative_maximums_and_localized_feedback() {
    use crate::ui::{Catalogs, CombatFeedback, Language, draw_combat_feedback};

    let (mut online, _) = joined();
    let root = crate::app::assets::asset_root();
    let tables = rol_data::Tables::read_with(rol_sim::TICK, |file| {
        std::fs::read(root.join("tables").join(file))
    })
    .unwrap();
    let catalogs = Catalogs::parse(
        &std::fs::read_to_string(root.join("text/en.ftl")).unwrap(),
        &std::fs::read_to_string(root.join("text/pt-BR.ftl")).unwrap(),
    )
    .unwrap();
    online.apply(ServerMessage::ActorAppeared(ActorPresent {
        health: 75,
        maximum_health: 150,
        ..present(2, "other", standing(11, 20.0))
    }));
    online.select(Some(2));
    let catalog = crate::scene::effects::EffectCatalog::decode(
        "effects/catalog.ron",
        include_bytes!("../../../../../assets/effects/catalog.ron"),
    )
    .unwrap();
    online.apply(ServerMessage::Inventory(Box::new(InventoryState {
        revision: 4,
        main_hand: Some(rol_protocol::ItemState {
            instance: 5,
            definition: 2,
            condition: 24,
            ..Default::default()
        }),
        hand: rol_protocol::HandStats {
            attack: 15,
            interval_ticks: 16,
            edge_reach: 1.6,
        },
        ..InventoryState::default()
    })));
    online.apply(ServerMessage::Inventory(Box::new(InventoryState {
        revision: 3,
        ..InventoryState::default()
    })));
    for (language, miss, critical, item, comparison) in [
        (
            Language::English,
            "Miss",
            "Critical",
            "Light blade",
            "ATK 15  INT 0.80s  RNG 1.6m",
        ),
        (
            Language::BrazilianPortuguese,
            "Errou",
            "Crítico",
            "Lâmina leve",
            "ATQ 15  INT 0,80s  ALC 1,6m",
        ),
    ] {
        online
            .set_combat_presentation(&tables, &catalogs, language)
            .unwrap();
        assert_eq!(online.combat_labels(), (miss, critical));
        let inventory = online.inventory_view(&catalog).unwrap();
        assert_eq!(inventory.hand.name, item);
        assert_eq!(inventory.hand_stats, comparison);
        let target = online.selected_target().unwrap();
        assert_eq!((target.health, target.maximum), (75, 150));
        for (outcome, expected) in [
            (CombatFeedback::Miss, miss.to_owned()),
            (CombatFeedback::Critical(17), format!("17{critical}")),
        ] {
            let mut glyphs = Vec::new();
            draw_combat_feedback(Vec2::ZERO, outcome, miss, critical, 0.0, &mut glyphs);
            let expected: Vec<_> = expected
                .chars()
                .map(crate::render::text::glyph_index)
                .collect();
            assert_eq!(
                glyphs.iter().map(|glyph| glyph.glyph).collect::<Vec<_>>(),
                expected
            );
        }
    }
}

#[test]
fn older_fight_events_cannot_replace_the_state_from_reentry() {
    let (mut online, _) = joined();
    let tick = 110;
    online.apply(ServerMessage::ActorAppeared(rol_protocol::ActorPresent {
        id: 2,
        what: rol_protocol::ActorKind::Player {
            name: "observer".into(),
        },
        walk: rol_protocol::WalkState {
            tick: tick + 1,
            from: rol_protocol::Position {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            goal: None,
            speed: 5.0,
        },
        health: 83,
        maximum_health: 111,
        facing: [1.0, 0.0],
        equipment: None,
    }));
    online.apply(ServerMessage::Strike {
        attacker: 1,
        defender: 2,
        tick,
        outcome: rol_protocol::MeleeOutcome::Hit {
            damage: 20,
            health: 72,
        },
        presentation: rol_protocol::MeleePresentation {
            visual: None,
            interval_ticks: 20,
        },
    });
    online.apply(ServerMessage::PlayerRespawned {
        player: 2,
        tick,
        health: 100,
        position: rol_protocol::Position {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
    });
    online.apply(ServerMessage::EquipmentChanged {
        actor: 2,
        visual: Some(1),
        tick,
    });
    online.show_fight_through(tick as f64, tick as f64);
    assert_eq!(online.equipment.get(&2), None);
    assert_eq!((online.actors[&2].1, online.actors[&2].2), (83, 111));
    online.apply(ServerMessage::VitalityChanged {
        actor: 2,
        tick: tick + 1,
        health: 91,
        maximum_health: 119,
    });
    online.show_fight_through((tick + 1) as f64, (tick + 1) as f64);
    assert_eq!((online.actors[&2].1, online.actors[&2].2), (91, 119));
}

#[test]
fn teleport_cancels_an_unsent_progression_request_without_blocking_the_next() {
    let (mut online, script) = joined();
    online.character_action(Action::Promote { class: 2 });
    online.teleport(Vec2::new(4.0, 4.0));
    online.character_action(Action::Allocate {
        attribute: rol_protocol::Attribute::Dexterity,
    });
    frame(&mut online, MS * 50);
    let actions: Vec<_> = script
        .sent()
        .into_iter()
        .filter_map(|message| match message {
            ClientMessage::Action { action, .. } => Some(action),
            _ => None,
        })
        .collect();
    assert_eq!(
        actions,
        [Action::Allocate {
            attribute: rol_protocol::Attribute::Dexterity
        }]
    );
}

#[test]
fn passive_book_clicks_keep_the_accepted_revision_through_private_denials() {
    let (mut online, script) = joined();
    let tables = rol_data::Tables::read_with(rol_sim::TICK, |file| {
        std::fs::read(crate::app::assets::asset_root().join("tables").join(file))
    })
    .unwrap();
    let catalogs = Catalogs::parse(
        include_str!("../../../../../assets/text/en.ftl"),
        include_str!("../../../../../assets/text/pt-BR.ftl"),
    )
    .unwrap();
    let state = rol_protocol::ProgressionState {
        level: 2,
        class: 1,
        experience: 0,
        threshold: Some(45),
        attribute_points: 2,
        skill_points: 1,
        attributes: [12, 9, 10, 9, 10, 10],
        destinations: [Some(2), Some(3), Some(4), Some(5)],
        maximum_health: 103,
        defence: 6,
        hit: 9,
        dodge: 9,
        critical_chance: 7,
        speed: 4.8,
        passives: std::array::from_fn(|slot| {
            Some(rol_protocol::PassiveState {
                skill: slot as u16 + 2,
                rank: 0,
                active: false,
                can_buy: slot == 0,
            })
        }),
    };
    let snapshot = InventoryState {
        revision: 3,
        progression: Some(state),
        ..InventoryState::default()
    };
    online.apply(ServerMessage::Inventory(Box::new(snapshot)));
    let size = Vec2::new(768.0, 480.0);
    assert_eq!(
        crate::ui::skill_book_hit(Vec2::new(200.0, 74.0), size, state),
        Some(None)
    );
    assert_eq!(
        crate::ui::skill_book_hit(Vec2::new(200.0, 168.0), size, state),
        Some(None)
    );
    assert_eq!(
        crate::ui::skill_book_hit(Vec2::new(size.x - 20.0, 168.0), size, state),
        None
    );
    let action = crate::ui::skill_book_hit(Vec2::new(200.0, 110.0), size, state)
        .unwrap()
        .unwrap();
    assert_eq!(action, Action::LearnPassive { skill: 2, rank: 1 });
    for (language, reason, explanation) in [
        (
            Language::English,
            CommandRefusal::Casting,
            "Finish or cancel your cast first",
        ),
        (
            Language::BrazilianPortuguese,
            CommandRefusal::Dead,
            "Aprenda depois de ressurgir",
        ),
    ] {
        online
            .set_combat_presentation(&tables, &catalogs, language)
            .unwrap();
        online.passive_action(action);
        frame(&mut online, MS * 50);
        let request = script
            .sent()
            .into_iter()
            .rev()
            .find_map(|message| match message {
                ClientMessage::Action {
                    request,
                    action: actual,
                    ..
                } if actual == action => Some(request),
                _ => None,
            })
            .unwrap();
        online.apply(ServerMessage::ActionResult {
            request: request + 1,
            outcome: CommandOutcome::Refused(reason),
        });
        assert_eq!(online.skill_book_view().unwrap().feedback, None);
        online.apply(ServerMessage::ActionResult {
            request,
            outcome: CommandOutcome::Refused(reason),
        });
        let view = online.skill_book_view().unwrap();
        assert_eq!(view.denial, Some(explanation));
        assert_eq!(view.state, state);
        assert_eq!(online.inventory, snapshot);
    }
}

#[test]
fn a_promotion_and_level_gain_in_one_tick_both_display_their_cues() {
    let (mut online, _) = joined();
    let catalogs = Catalogs::parse(
        include_str!("../../../../../assets/text/en.ftl"),
        include_str!("../../../../../assets/text/pt-BR.ftl"),
    )
    .unwrap();
    online.character_labels =
        Some(crate::ui::CharacterLabels::read(&catalogs, Language::English).unwrap());
    online.classes.insert(
        2,
        ClassDisplay {
            name: "Soldier".into(),
            promotion: "Soldier Lv2".into(),
        },
    );
    online.apply(ServerMessage::ProgressionCue {
        level: None,
        class: Some(2),
        tick: 100,
    });
    online.apply(ServerMessage::ProgressionCue {
        level: Some(3),
        class: None,
        tick: 100,
    });
    assert_eq!(online.progression_notice(), Some("Promoted to Soldier"));
    frame(&mut online, Duration::from_secs(2));
    assert_eq!(online.progression_notice(), Some("Level reached 3"));
}

#[test]
fn active_skill_slots_use_the_selected_target_and_ignore_expired_effects() {
    let (mut online, script) = joined();
    let root = crate::app::assets::asset_root();
    let tables = rol_data::Tables::read_with(rol_sim::TICK, |file| {
        std::fs::read(root.join("tables").join(file))
    })
    .unwrap();
    let texts = Catalogs::parse(
        &std::fs::read_to_string(root.join("text/en.ftl")).unwrap(),
        &std::fs::read_to_string(root.join("text/pt-BR.ftl")).unwrap(),
    )
    .unwrap();
    online
        .set_combat_presentation(&tables, &texts, Language::BrazilianPortuguese)
        .unwrap();
    online.cast_slot(1);
    online.select(Some(2));
    online.cast_slot(1);
    online.cast_slot(2);
    online.cast_slot(3);
    frame(&mut online, MS * 50);
    let actions: Vec<_> = script
        .sent()
        .into_iter()
        .filter_map(|message| {
            if let ClientMessage::Action { action, .. } = message {
                Some(action)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        actions,
        [
            Action::CastOn {
                skill: 7,
                target: None
            },
            Action::CastOn {
                skill: 7,
                target: Some(2)
            },
            Action::CastOn {
                skill: 8,
                target: None
            },
            Action::CastOn {
                skill: 9,
                target: Some(2)
            },
        ]
    );
    script.push(ServerMessage::SkillState(rol_protocol::SkillState {
        mana: 16,
        maximum_mana: 24,
        global_ready: online.server_tick() + 25,
        ..Default::default()
    }));
    script.push(ServerMessage::CastFinished {
        request: 4,
        execution: 10,
        outcome: rol_protocol::CastOutcome::Failed(CommandRefusal::InvalidSkillTarget),
        tick: 11,
    });
    script.push(ServerMessage::EffectChanged {
        actor: 2,
        effect: rol_protocol::EffectState {
            kind: rol_protocol::EffectKind::Poison,
            source: 1,
            start: 3,
            expiry: 8,
        },
        active: true,
        tick: 3,
    });
    frame(&mut online, MS * 200);
    let view = online.skill_view(false).unwrap();
    assert_eq!(view.status, "Recarga compartilhada");
    assert_eq!(view.mana, Some(("Mana", 16, 24)));
    assert_eq!(view.refusal, Some("Alvo incompatível"));
    assert!(online.selected_effects().iter().all(Option::is_none));
}

#[test]
fn ranged_hand_stats_and_cover_feedback_are_localized_and_private() {
    let root = crate::app::assets::asset_root();
    let tables = rol_data::Tables::read_with(rol_sim::TICK, |file| {
        std::fs::read(root.join("tables").join(file))
    })
    .unwrap();
    let catalogs = Catalogs::parse(
        &std::fs::read_to_string(root.join("text/en.ftl")).unwrap(),
        &std::fs::read_to_string(root.join("text/pt-BR.ftl")).unwrap(),
    )
    .unwrap();
    for (language, denial, reach) in [
        (Language::English, "Terrain blocks the shot", "8.0m"),
        (
            Language::BrazilianPortuguese,
            "O terreno bloqueia o disparo",
            "8,0m",
        ),
    ] {
        let (mut shooter, _) = joined();
        let (mut viewer, _) = joined();
        for peer in [&mut shooter, &mut viewer] {
            peer.set_combat_presentation(&tables, &catalogs, language)
                .unwrap();
        }
        shooter.apply(ServerMessage::Inventory(Box::new(InventoryState {
            revision: 2,
            hand: rol_protocol::HandStats {
                attack: 21,
                interval_ticks: 32,
                edge_reach: 8.0,
            },
            ..Default::default()
        })));
        shooter.apply(ServerMessage::Inventory(Box::new(InventoryState {
            revision: 1,
            ..Default::default()
        })));
        shooter.apply(ServerMessage::RangedAttackBlocked {
            defender: 2,
            tick: 12,
        });
        assert!(shooter.hand_stats.contains(reach));
        assert_eq!(shooter.inventory.revision, 2);
        assert_eq!(shooter.skill_view(false).unwrap().refusal, Some(denial));
        assert_eq!(viewer.skill_view(false).unwrap().refusal, None);
        assert!(viewer.hand_stats.is_empty());
        let shot = ProjectileLaunch {
            id: 1,
            attacker: 2,
            defender: 3,
            origin: at(13.0),
            aim: at(20.0),
            release: 13,
            due: 20,
            visual: 5,
            interval_ticks: 32,
        };
        shooter.apply(ServerMessage::ProjectileLaunched(shot));
        assert_eq!(shooter.skill_view(false).unwrap().refusal, Some(denial));
        shooter.apply(ServerMessage::ProjectileLaunched(ProjectileLaunch {
            id: 2,
            attacker: shooter.own_id(),
            ..shot
        }));
        assert_eq!(shooter.skill_view(false).unwrap().refusal, None);
    }
}

#[test]
fn equipment_actions_follow_the_displayed_item_and_quote() {
    use crate::ui::{Catalogs, EquipmentSlot, Language, UpgradeButton};
    use rol_protocol::{EquipmentAction, EquipmentOutcome, EquipmentWear, ItemState, SocketState};

    let assets = crate::app::assets::asset_root();
    let data = rol_data::Tables::read_with(rol_sim::TICK, |file| {
        std::fs::read(assets.join("tables").join(file))
    })
    .unwrap();
    let text = Catalogs::parse(
        &std::fs::read_to_string(assets.join("text/en.ftl")).unwrap(),
        &std::fs::read_to_string(assets.join("text/pt-BR.ftl")).unwrap(),
    )
    .unwrap();
    for language in [Language::English, Language::BrazilianPortuguese] {
        let (mut online, _) = joined();
        online
            .set_combat_presentation(&data, &text, language)
            .unwrap();
        let item = ItemState {
            instance: 77,
            definition: 1,
            condition: 12,
            repair_quote: 2,
            grade: 1,
            socket: SocketState::Empty,
        };
        online.apply(ServerMessage::Inventory(Box::new(InventoryState {
            revision: 2,
            main_hand: Some(item),
            ..Default::default()
        })));
        let point = |slot| crate::ui::inventory_slot_center(slot, Vec2::new(980.0, 610.0));
        let inspect = EquipmentSlot::InspectHand;
        assert_eq!(
            crate::ui::inventory_hit(point(inspect), Vec2::new(980.0, 610.0)),
            Some(Some(inspect))
        );
        online.apply_inventory_click(online.inventory_click(inspect).unwrap());
        let refine = EquipmentSlot::Upgrade(UpgradeButton::Refine);
        online.apply_inventory_click(online.inventory_click(refine).unwrap());
        let prompt = online.degree.view().unwrap().prompt.unwrap();
        assert!(prompt[0].contains("85%") && prompt[2].contains("+0"));
        assert!(prompt[2].contains(match language {
            Language::English => "Fail",
            Language::BrazilianPortuguese => "Falha",
        }));
        let confirmation = online
            .inventory_click(EquipmentSlot::ConfirmUpgrade)
            .unwrap();
        online.apply(ServerMessage::EquipmentWorn {
            revision: 3,
            wear: EquipmentWear {
                condition: 11,
                repair_quote: 3,
            },
        });
        online.apply_inventory_click(confirmation);
        assert_eq!(online.intents.len(), 1);
        let request = online.degree.pending.unwrap();
        assert!(online.inventory_click(refine).is_none());
        online.apply(ServerMessage::Inventory(Box::new(InventoryState {
            revision: 4,
            main_hand: Some(ItemState {
                grade: 0,
                condition: 11,
                repair_quote: 3,
                ..item
            }),
            ..Default::default()
        })));
        online.apply(ServerMessage::ActionResult {
            request,
            outcome: CommandOutcome::Equipment {
                tick: 14,
                outcome: EquipmentOutcome::RefinementFailed,
            },
        });
        assert!(
            online
                .inventory_click(EquipmentSlot::ConfirmUpgrade)
                .is_none()
        );
        let repair = EquipmentSlot::Upgrade(UpgradeButton::Repair);
        online.apply_inventory_click(online.inventory_click(repair).unwrap());
        assert!(matches!(
            online.inventory_click(EquipmentSlot::ConfirmUpgrade),
            Some(InventoryClick::ConfirmEquipment(Action::ModifyEquipment {
                action: EquipmentAction::Repair { quote: 3 },
                ..
            }))
        ));
        let stale = online
            .inventory_click(EquipmentSlot::ConfirmUpgrade)
            .unwrap();
        online.apply(ServerMessage::MoneyChanged { money: 5, tick: 14 });
        online.apply(ServerMessage::Inventory(Box::new(InventoryState {
            revision: 5,
            wallet: Some(2),
            main_hand: Some(ItemState {
                condition: 24,
                repair_quote: 0,
                ..item
            }),
            ..Default::default()
        })));
        online.apply_inventory_click(stale);
        online.show_fight_through(14.0, 15.0);
        assert_eq!(online.intents.len(), 1);
        assert_eq!(online.player_status().coins, "2");
    }
}
