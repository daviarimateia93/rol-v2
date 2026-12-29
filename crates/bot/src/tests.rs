use rol_protocol::{PlayerPresent, PlayerState};

use super::*;

fn at(x: f32) -> Position {
    Position { x, y: 0.0, z: 13.0 }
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

/// What a bot records from the messages it is sent, as the tests read it.
#[test]
fn a_bot_records_what_it_is_told() {
    let mut observed = Observed {
        player: 1,
        ..Observed::default()
    };
    observed.names.insert(1, "me".into());
    observed.apply(
        ServerMessage::PlayerEntered(PlayerPresent {
            id: 2,
            name: "other".into(),
            position: at(9.0),
        }),
        true,
    );
    observed.apply(state(5, &[(1, 9.0), (2, 9.25)]), true);
    observed.apply(state(6, &[(1, 9.0), (2, 9.5), (7, 1.0)]), true);
    assert_eq!(observed.entered, [2]);
    assert_eq!(observed.own_position(), Some(at(9.0)));
    assert_eq!(observed.positions.get(&2), Some(&at(9.5)));
    assert_eq!(
        observed.history.get(&2).map(Vec::as_slice),
        Some([(5, at(9.25)), (6, at(9.5))].as_slice())
    );
    // a player never announced is ignored (D7)
    assert!(!observed.positions.contains_key(&7));
    assert_eq!(
        (observed.states, observed.last_tick, observed.out_of_order),
        (2, Some(6), 0)
    );
    observed.apply(state(8, &[]), false);
    assert_eq!(observed.out_of_order, 1);
    observed.apply(
        ServerMessage::PlayerTeleported {
            id: 2,
            position: at(30.0),
            tick: 9,
        },
        true,
    );
    observed.apply(ServerMessage::PlayerLeft { id: 2 }, true);
    assert_eq!(observed.teleported, [(2, at(30.0), 9)]);
    assert_eq!(observed.left, [2]);
    assert!(!observed.names.contains_key(&2));
    observed.apply(
        ServerMessage::Disconnected {
            reason: DisconnectReason::Kicked,
        },
        true,
    );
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
