use glam::{Vec2, Vec3};
use rol_protocol::{ActorPresent, CommandRefusal, Point, WalkState};

use super::*;

fn at(x: f32) -> Position {
    Position { x, y: 0.0, z: 13.0 }
}

fn walk(tick: u64, from: f32, goal: Option<f32>) -> WalkState {
    WalkState {
        tick,
        from: at(from),
        goal: goal.map(|x| Point { x, z: 13.0 }),
        speed: rol_sim::PLAYER_SPEED,
    }
}

/// What a bot records from the messages it is sent, and where it reckons each player is from
/// the walks it was told (milestone 14, D1 (b)).
#[test]
fn a_bot_records_what_it_is_told() {
    let mut observed = Observed {
        player: 1,
        ..Observed::default()
    };
    observed.names.insert(1, "me".into());
    observed.walked(1, walk_of(walk(1, 9.0, None)));
    observed.apply(ServerMessage::ActorAppeared(ActorPresent {
        id: 2,
        what: ActorKind::Player {
            name: "other".into(),
        },
        walk: walk(5, 9.0, None),
        health: 100,
        maximum_health: 100,
        facing: [0.0, 1.0],
        equipment: None,
    }));
    // from tick 6, player 2 walks 2 m along x: 8 strides of 0.25 m, arriving at tick 13
    observed.apply(ServerMessage::ActorWalked {
        id: 2,
        walk: walk(6, 9.0, Some(11.0)),
    });
    assert_eq!(observed.entered, [2]);
    assert_eq!(observed.horizontal_at(2, 5), Some(Vec2::new(9.0, 13.0)));
    assert_eq!(observed.horizontal_at(2, 6), Some(Vec2::new(9.25, 13.0)));
    assert_eq!(observed.horizontal_at(2, 13), Some(Vec2::new(11.0, 13.0)));
    assert_eq!(observed.horizontal_at(2, 99), Some(Vec2::new(11.0, 13.0)));
    assert_eq!(observed.horizontal_at(1, 99), Some(Vec2::new(9.0, 13.0)));
    assert_eq!(observed.last_tick, 5);
    // a walk of a player never announced is ignored (milestone 13, D7)
    observed.apply(ServerMessage::ActorWalked {
        id: 7,
        walk: walk(6, 1.0, Some(3.0)),
    });
    assert!(!observed.walks.contains_key(&7));
    // a teleport: standing where it landed from its tick on
    observed.apply(ServerMessage::PlayerTeleported {
        id: 2,
        position: at(30.0),
        tick: 20,
    });
    assert_eq!(observed.horizontal_at(2, 19), Some(Vec2::new(11.0, 13.0)));
    assert_eq!(observed.horizontal_at(2, 20), Some(Vec2::new(30.0, 13.0)));
    assert_eq!(
        observed.walk(2),
        Some(Walk::standing(
            Tick::new(21),
            Vec3::new(30.0, 0.0, 13.0),
            rol_sim::PLAYER_SPEED
        ))
    );
    observed.apply(ServerMessage::Acknowledged {
        tagged: 22,
        outcome: CommandOutcome::Applied { tick: 23 },
    });
    observed.apply(ServerMessage::Acknowledged {
        tagged: 24,
        outcome: CommandOutcome::Refused(CommandRefusal::GoalTooFar),
    });
    observed.apply(ServerMessage::Pong {
        id: 1,
        tick: 30,
        into_tick: 120,
    });
    assert_eq!(observed.acknowledged.len(), 2);
    assert_eq!(observed.pongs, [(1, 30, 120)]);
    assert_eq!(observed.last_tick, 30);
    observed.apply(ServerMessage::ActorDisappeared { id: 2 });
    assert_eq!(observed.teleported, [(2, at(30.0), 20)]);
    assert_eq!(observed.left, [2]);
    assert!(!observed.names.contains_key(&2));
    assert_eq!(observed.horizontal_at(2, 30), None);
    observed.apply(ServerMessage::Disconnected {
        reason: DisconnectReason::Kicked,
    });
    assert_eq!(observed.disconnected, Some(DisconnectReason::Kicked));
}

#[test]
fn the_data_hash_is_read_from_the_manifest() {
    let root = std::env::temp_dir().join(format!("rol-bot-manifest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let manifest = rol_world::RegionManifest {
        extent: rol_world::CellRect::new(rol_world::CellCoord::new(0, 0), 1, 1),
        samples_per_side: 3,
        spacing: 1.0,
        step: rol_world::HeightStep::new(-8).expect("a step"),
        source: 0xFEED_BEEF,
        layers: Vec::new(),
        horizon_stride: 1,
        prop_kinds: Vec::new(),
    };
    let path =
        rol_cooked::keys::resolve(&root, &rol_cooked::keys::manifest_key("region")).expect("a key");
    std::fs::create_dir_all(path.parent().expect("a directory")).expect("created");
    std::fs::write(&path, manifest.encode()).expect("written");
    assert_eq!(read_data_hash(&root), Ok(0xFEED_BEEF));
    let missing = read_data_hash(&root.join("nowhere")).expect_err("no manifest");
    assert!(missing.contains("cargo xtask cook"), "{missing}");
}

/// The bot program's ground (D14 (a)): every cell of the cooked region read once, its heights
/// answering as written; a missing cell fails naming its file.
#[test]
fn the_ground_is_loaded_from_the_cooked_region() {
    use rol_cooked::keys::{REGION, cell_key, manifest_key, resolve};
    use rol_world::{Cell, CellCoord, CellRect, HeightStep, RegionManifest};
    let root = std::env::temp_dir().join(format!("rol-bot-ground-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let manifest = RegionManifest {
        extent: CellRect::new(CellCoord::new(0, 0), 2, 1),
        samples_per_side: 9,
        spacing: 1.0,
        step: HeightStep::new(-8).expect("a step"),
        source: 0xB07,
        layers: Vec::new(),
        horizon_stride: 8,
        prop_kinds: Vec::new(),
    };
    let write = |key: &str, bytes: &[u8]| {
        let path = resolve(&root, key).expect("a key");
        std::fs::create_dir_all(path.parent().expect("a directory")).expect("created");
        std::fs::write(path, bytes).expect("written");
    };
    write(&manifest_key(REGION), &manifest.encode());
    let missing = load_ground(&root).expect_err("no cell yet");
    assert!(missing.contains("cargo xtask cook"), "{missing}");
    for coord in manifest.extent.cells() {
        // heights 0.5 m per meter along x, in steps of 1/256 m, with the one-sample border
        let corner = manifest.grid().corner(coord);
        let steps: Vec<i32> = (0..11 * 11)
            .map(|index| ((corner.x + (index % 11) as f32 - 1.0) * 0.5 * 256.0).round() as i32)
            .collect();
        let cell = Cell::from_steps(coord, 9, manifest.step, manifest.source, &steps, None)
            .expect("a valid cell");
        write(&cell_key(REGION, coord.x, coord.z), &cell.encode());
    }
    let ground = load_ground(&root).expect("the ground loads");
    assert_eq!(ground.height(3.0, 4.0), Some(1.5));
    assert_eq!(ground.height(12.0, 4.0), Some(6.0), "the second cell");
    assert_eq!(ground.height(20.0, 4.0), None, "outside the region");
    let _ = std::fs::remove_dir_all(&root);
}

/// A restless wanderer (D10's crowd) waits a seeded number of ticks within its pace between
/// goals; a plain one has no pace.
#[test]
fn a_restless_wanderer_keeps_its_pace() {
    let mut restless = Wanderer::restless(5, (0.0, 0.0), 10.0, (10, 20));
    let waits: Vec<u32> = (0..200).filter_map(|_| restless.next_wait()).collect();
    assert_eq!(waits.len(), 200);
    assert!(waits.iter().all(|wait| (10..=20).contains(wait)));
    assert!(
        waits.contains(&10) && waits.contains(&20),
        "the whole range"
    );
    assert_eq!(Wanderer::new(5, (0.0, 0.0), 10.0).next_wait(), None);
    assert_eq!(restless.center(), (0.0, 0.0));
}
