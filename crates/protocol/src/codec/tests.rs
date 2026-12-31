use super::*;
use crate::messages::*;
use crate::preamble::Preamble;

/// A seeded hash for the tests (the same sequence for the same seed), as `rol-sim`'s tests have
/// their own: `rand` would be a dependency for a few lines.
struct Hash(u32);

impl Hash {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9);
        let mut x = self.0;
        x ^= x >> 16;
        x = x.wrapping_mul(0x7FEB_352D);
        x ^= x >> 15;
        x = x.wrapping_mul(0x846C_A68B);
        x ^ (x >> 16)
    }

    fn below(&mut self, n: usize) -> usize {
        self.next() as usize % n.max(1)
    }
}

const LONGEST_NAME: &str = "abcdefghijklmnopqrstuvwx";

fn position(x: f32, y: f32, z: f32) -> Position {
    Position { x, y, z }
}

fn walk(tick: u64, from: Position, goal: Option<Point>, speed: f32) -> WalkState {
    WalkState {
        tick,
        from,
        goal,
        speed,
    }
}

fn client_messages() -> Vec<ClientMessage> {
    vec![
        ClientMessage::Hello {
            data_hash: 0,
            tables_hash: 0,
            rules_version: 0,
            name: "a".into(),
        },
        ClientMessage::Hello {
            data_hash: u64::MAX,
            tables_hash: u64::MAX,
            rules_version: u64::MAX,
            name: LONGEST_NAME.into(),
        },
        ClientMessage::Hello {
            data_hash: 0x1234_5678_9ABC_DEF0,
            tables_hash: 0x8FE3,
            rules_version: 0x6448_6099_D0DB_5542,
            name: String::new(),
        },
        ClientMessage::WalkTo {
            tick: 0,
            x: 9.0,
            z: 13.0,
        },
        ClientMessage::WalkTo {
            tick: 7_000_000,
            x: -4096.0,
            z: 4096.0,
        },
        ClientMessage::WalkTo {
            tick: u64::MAX,
            x: f32::MAX,
            z: f32::MIN_POSITIVE,
        },
        ClientMessage::GameMaster(GameMasterOrder::TeleportSelf {
            x: -1234.5,
            z: 4095.75,
        }),
        ClientMessage::KeepAlive,
        ClientMessage::Ping { id: 0 },
        ClientMessage::Ping { id: u32::MAX },
        ClientMessage::Action {
            tick: u64::MAX,
            request: u64::MAX,
            action: crate::Action::Attack { target: u64::MAX },
        },
        ClientMessage::Action {
            tick: 8,
            request: 10,
            action: crate::Action::Cast {
                skill: u16::MAX,
                at: Point { x: -3.0, z: 4.0 },
            },
        },
        ClientMessage::Action {
            tick: 8,
            request: 11,
            action: crate::Action::CancelCast,
        },
        ClientMessage::Action {
            tick: 8,
            request: 12,
            action: crate::Action::CancelApproach,
        },
        ClientMessage::Action {
            tick: 8,
            request: 13,
            action: crate::Action::PickUp { drop: u64::MAX },
        },
        ClientMessage::Action {
            tick: 8,
            request: 14,
            action: crate::Action::Equip { item: u64::MAX },
        },
        ClientMessage::Action {
            tick: 8,
            request: 15,
            action: crate::Action::Unequip { item: u64::MAX },
        },
        ClientMessage::Action {
            tick: 8,
            request: 87,
            action: crate::Action::ModifyEquipment {
                item: u64::MAX,
                action: crate::EquipmentAction::Repair { quote: u64::MAX },
            },
        },
    ]
}

fn server_messages() -> Vec<ServerMessage> {
    let (release, end) = projectile_example();
    let standing = walk(0, position(9.0, 0.0, 13.0), None, 5.0);
    let walking = walk(
        u64::MAX,
        position(f32::MAX, f32::MIN, -0.0),
        Some(Point {
            x: -4096.0,
            z: f32::MIN_POSITIVE,
        }),
        f32::MAX,
    );
    let present = |id, name: &str, walk| ActorPresent {
        id,
        what: crate::ActorKind::Player { name: name.into() },
        walk,
        health: 100,
        maximum_health: 100,
        facing: [0.0, 1.0],
        equipment: None,
    };
    vec![
        ServerMessage::Welcome {
            player: 1,
            tick: 0,
            area_of_interest: 150.0,
            actors: vec![present(1, "a", standing)],
        },
        ServerMessage::Welcome {
            player: u64::MAX,
            tick: u64::MAX,
            area_of_interest: f32::MAX,
            actors: (0..500)
                .map(|id| present(id, LONGEST_NAME, walking))
                .collect(),
        },
        ServerMessage::Rejected {
            reason: RejectReason::DataMismatch {
                server_data_hash: u64::MAX,
            },
        },
        ServerMessage::Rejected {
            reason: RejectReason::ServerFull,
        },
        ServerMessage::Rejected {
            reason: RejectReason::NameTaken,
        },
        ServerMessage::Rejected {
            reason: RejectReason::InvalidName,
        },
        ServerMessage::Rejected {
            reason: RejectReason::RulesMismatch {
                server_rules_version: u64::MAX,
            },
        },
        ServerMessage::Rejected {
            reason: RejectReason::TablesMismatch {
                server_tables_hash: u64::MAX,
            },
        },
        ServerMessage::ActorAppeared(present(7, LONGEST_NAME, walking)),
        ServerMessage::ActorAppeared(ActorPresent {
            id: 8,
            what: crate::ActorKind::Monster { kind: u16::MAX },
            walk: walking,
            health: u32::MAX,
            maximum_health: u32::MAX,
            facing: [0.0, 1.0],
            equipment: None,
        }),
        ServerMessage::ActorDisappeared { id: 0 },
        ServerMessage::ActorDisappeared { id: u64::MAX },
        ServerMessage::ActorTurned {
            id: u64::MAX,
            facing: [-1.0, 0.0],
            tick: u64::MAX,
        },
        ServerMessage::ActorWalked {
            id: 3,
            walk: standing,
        },
        ServerMessage::ActorWalked {
            id: u64::MAX,
            walk: walking,
        },
        ServerMessage::PlayerTeleported {
            id: 3,
            position: position(-4096.0, -64.0, 4096.0),
            tick: u64::MAX,
        },
        ServerMessage::Acknowledged {
            tagged: 0,
            outcome: CommandOutcome::Applied { tick: 0 },
        },
        ServerMessage::Acknowledged {
            tagged: u64::MAX,
            outcome: CommandOutcome::Applied { tick: u64::MAX },
        },
        ServerMessage::Acknowledged {
            tagged: 12,
            outcome: CommandOutcome::Refused(CommandRefusal::GoalOutsideRegion),
        },
        ServerMessage::Acknowledged {
            tagged: 13,
            outcome: CommandOutcome::Refused(CommandRefusal::GoalWithoutGround),
        },
        ServerMessage::Acknowledged {
            tagged: 14,
            outcome: CommandOutcome::Refused(CommandRefusal::GoalTooFar),
        },
        ServerMessage::Acknowledged {
            tagged: 15,
            outcome: CommandOutcome::Refused(CommandRefusal::TickTooFarAhead),
        },
        ServerMessage::Pong {
            id: 0,
            tick: 0,
            into_tick: 0,
        },
        ServerMessage::Pong {
            id: u32::MAX,
            tick: u64::MAX,
            into_tick: u32::MAX,
        },
        ServerMessage::ApproachChanged {
            active: true,
            tick: u64::MAX,
        },
        ServerMessage::Strike {
            attacker: u64::MAX,
            defender: 1,
            presentation: crate::MeleePresentation {
                visual: None,
                interval_ticks: 24,
            },
            outcome: MeleeOutcome::Hit {
                damage: u32::MAX,
                health: 0,
            },
            tick: u64::MAX,
        },
        ServerMessage::Strike {
            attacker: 7,
            defender: 8,
            presentation: crate::MeleePresentation {
                visual: None,
                interval_ticks: 24,
            },
            outcome: MeleeOutcome::Miss,
            tick: 129,
        },
        ServerMessage::Strike {
            attacker: 7,
            defender: 8,
            presentation: crate::MeleePresentation {
                visual: None,
                interval_ticks: 24,
            },
            outcome: MeleeOutcome::Critical {
                damage: 17,
                health: 43,
            },
            tick: 129,
        },
        ServerMessage::HealthRestored {
            actor: 7,
            health: 60,
            tick: 102,
        },
        ServerMessage::Death {
            actor: u64::MAX,
            position: position(9.0, 1.0, 13.0),
            tick: u64::MAX,
        },
        ServerMessage::Disconnected {
            reason: DisconnectReason::Kicked,
        },
        ServerMessage::PlayerRespawned {
            player: u64::MAX,
            position: position(9.0, 1.0, 13.0),
            health: u32::MAX,
            tick: u64::MAX,
        },
        ServerMessage::DropAppeared {
            id: u64::MAX,
            position: position(9.0, 1.0, 13.0),
            tick: u64::MAX,
            equipment: None,
        },
        ServerMessage::DropDisappeared {
            id: u64::MAX,
            tick: u64::MAX,
        },
        ServerMessage::MoneyChanged {
            money: u64::MAX,
            tick: u64::MAX,
        },
        ServerMessage::Disconnected {
            reason: DisconnectReason::MalformedMessage,
        },
        ServerMessage::Disconnected {
            reason: DisconnectReason::UnexpectedMessage,
        },
        ServerMessage::Disconnected {
            reason: DisconnectReason::TooManyMessages,
        },
        ServerMessage::Disconnected {
            reason: DisconnectReason::HandshakeTimedOut,
        },
        ServerMessage::Disconnected {
            reason: DisconnectReason::Idle,
        },
        ServerMessage::Disconnected {
            reason: DisconnectReason::NotAGameMaster,
        },
        ServerMessage::Disconnected {
            reason: DisconnectReason::AbsurdTick,
        },
        ServerMessage::ProjectileLaunched(release),
        ServerMessage::ProjectileEnded(end),
        ServerMessage::RangedAttackBlocked {
            defender: 3,
            tick: 4,
        },
        ServerMessage::EquipmentWorn {
            revision: u64::MAX,
            wear: crate::EquipmentWear {
                condition: 2,
                repair_quote: u64::MAX,
            },
        },
        ServerMessage::AmmunitionSpent {
            revision: 17,
            category: crate::AmmoCategory::Arrow,
            quantity: 0,
            attack: 14,
            wear: Some(crate::EquipmentWear {
                condition: 1,
                repair_quote: 4,
            }),
        },
        ServerMessage::ActionResult {
            request: 87,
            outcome: CommandOutcome::Equipment {
                tick: 8,
                outcome: crate::EquipmentOutcome::RefinementFailed,
            },
        },
    ]
}

/// Encoded and read back through a reader, every message is itself (its floats compared bit for
/// bit through `PartialEq`, which `-0.0` and the extremes pass because they are not NaN).
#[test]
fn every_message_round_trips() {
    let mut reader = MessageReader::new(u32::MAX);
    for message in client_messages() {
        reader.push(&encode_to_vec(&message));
        assert_eq!(reader.read_message::<ClientMessage>(), Ok(Some(message)));
    }
    for message in server_messages() {
        reader.push(&encode_to_vec(&message));
        assert_eq!(reader.read_message::<ServerMessage>(), Ok(Some(message)));
    }
    assert_eq!(reader.buffered(), 0);
    assert_eq!(reader.read_message::<ServerMessage>(), Ok(None));
}

/// The bytes of the preamble and of a few messages, recorded: a round trip cannot see a change
/// of format (both directions change together), so a `postcard` update that changes it, or a
/// message reordered by mistake, fails here (D2). Updating these bytes is a protocol change:
/// bump `PROTOCOL_VERSION`.
#[test]
fn messages_encode_to_their_recorded_bytes() {
    assert_eq!(
        Preamble::ours().encode(),
        [b'R', b'O', b'L', b'N', 14, 0, 0, 0]
    );
    let cases: [(Vec<u8>, &[u8]); 11] = [
        (
            encode_to_vec(&ClientMessage::Action {
                tick: 9,
                request: 3,
                action: crate::Action::CastOn {
                    skill: 7,
                    target: Some(8),
                },
            }),
            &[7, 0, 0, 0, 5, 9, 3, 10, 7, 1, 8],
        ),
        (
            encode_to_vec(&ServerMessage::EffectChanged {
                actor: 8,
                effect: crate::EffectState {
                    kind: crate::EffectKind::Poison,
                    source: 7,
                    start: 21,
                    expiry: 91,
                },
                active: true,
                tick: 21,
            }),
            &[8, 0, 0, 0, 29, 8, 2, 7, 21, 91, 1, 21],
        ),
        (
            encode_to_vec(&ClientMessage::Hello {
                data_hash: 300,
                tables_hash: 129,
                rules_version: 1,
                name: "Ab_1".into(),
            }),
            &[11, 0, 0, 0, 0, 172, 2, 129, 1, 1, 4, b'A', b'b', b'_', b'1'],
        ),
        (
            encode_to_vec(&ClientMessage::WalkTo {
                tick: 129,
                x: 9.0,
                z: -13.5,
            }),
            &[11, 0, 0, 0, 1, 129, 1, 0, 0, 16, 65, 0, 0, 88, 193],
        ),
        (
            encode_to_vec(&ClientMessage::GameMaster(GameMasterOrder::TeleportSelf {
                x: 1.0,
                z: 2.0,
            })),
            &[10, 0, 0, 0, 2, 0, 0, 0, 128, 63, 0, 0, 0, 64],
        ),
        (encode_to_vec(&ClientMessage::KeepAlive), &[1, 0, 0, 0, 3]),
        (
            encode_to_vec(&ClientMessage::Ping { id: 300 }),
            &[3, 0, 0, 0, 4, 172, 2],
        ),
        (
            encode_to_vec(&ServerMessage::ActorWalked {
                id: 5,
                walk: walk(
                    129,
                    position(0.5, -1.0, 256.0),
                    Some(Point { x: 1.0, z: 2.0 }),
                    5.0,
                ),
            }),
            &[
                29, 0, 0, 0, 4, 5, 129, 1, 0, 0, 0, 63, 0, 0, 128, 191, 0, 0, 128, 67, 1, 0, 0,
                128, 63, 0, 0, 0, 64, 0, 0, 160, 64,
            ],
        ),
        (
            encode_to_vec(&ServerMessage::Rejected {
                reason: RejectReason::DataMismatch {
                    server_data_hash: 1,
                },
            }),
            &[3, 0, 0, 0, 1, 0, 1],
        ),
        (
            encode_to_vec(&ServerMessage::Acknowledged {
                tagged: 129,
                outcome: CommandOutcome::Applied { tick: 130 },
            }),
            &[6, 0, 0, 0, 6, 129, 1, 0, 130, 1],
        ),
        (
            encode_to_vec(&ServerMessage::Pong {
                id: 1,
                tick: 2,
                into_tick: 300,
            }),
            &[5, 0, 0, 0, 7, 1, 2, 172, 2],
        ),
    ];
    for (index, (encoded, recorded)) in cases.iter().enumerate() {
        assert_eq!(encoded.as_slice(), *recorded, "case {index}");
    }
}

#[test]
fn actor_facing_round_trips() {
    let turn = ServerMessage::ActorTurned {
        id: 7,
        facing: [1.0, 0.0],
        tick: 129,
    };
    let appears = ServerMessage::ActorAppeared(ActorPresent {
        id: 7,
        what: crate::ActorKind::Player { name: "A".into() },
        walk: walk(1, position(0.0, 0.0, 0.0), None, 0.0),
        health: 1,
        maximum_health: 1,
        facing: [0.0, 1.0],
        equipment: None,
    });
    for (message, record) in [
        (
            turn,
            &[12, 0, 0, 0, 17, 7, 0, 0, 128, 63, 0, 0, 0, 0, 129, 1][..],
        ),
        (
            appears,
            &[
                34, 0, 0, 0, 2, 7, 0, 1, b'A', 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 1, 1, 0, 0, 0, 0, 0, 0, 128, 63, 0,
            ][..],
        ),
    ] {
        assert_eq!(encode_to_vec(&message), record);
        let mut reader = MessageReader::new(1024);
        reader.push(record);
        assert_eq!(reader.read_message::<ServerMessage>(), Ok(Some(message)));
    }
}

/// Whole messages come out the same whatever the split of the reads: everything at once, one
/// byte at a time, and seeded random chunks, with preamble first.
#[test]
fn messages_come_out_whole_across_any_split() {
    let messages = server_messages();
    let mut stream = Preamble::ours().encode().to_vec();
    for message in &messages {
        encode(message, &mut stream);
    }
    let mut hash = Hash(11);
    let splits: Vec<Vec<usize>> = vec![
        vec![stream.len()],
        vec![1; stream.len()],
        (0..64).map(|_| 1 + hash.below(700)).collect(),
    ];
    for (case, sizes) in splits.iter().enumerate() {
        let mut reader = MessageReader::new(u32::MAX);
        let mut preamble = None;
        let mut read = Vec::new();
        let mut offset = 0;
        let mut size = sizes.iter().cycle();
        while offset < stream.len() {
            let end = (offset + size.next().expect("cycles")).min(stream.len());
            reader.push(&stream[offset..end]);
            offset = end;
            if preamble.is_none() {
                preamble = reader.read_preamble().expect("a valid preamble");
                if preamble.is_none() {
                    continue;
                }
            }
            while let Some(message) = reader
                .read_message::<ServerMessage>()
                .expect("valid messages")
            {
                read.push(message);
            }
        }
        assert_eq!(preamble, Some(Preamble::ours()), "split {case}");
        assert_eq!(read, messages, "split {case}");
        assert_eq!(reader.buffered(), 0, "split {case}");
    }
}

/// A length over the limit is refused from its prefix alone: the body never arrived, and the
/// reader does not wait for it.
#[test]
fn an_oversized_message_is_refused_unread() {
    let mut reader = MessageReader::new(1024);
    reader.push(&1025_u32.to_le_bytes());
    assert_eq!(
        reader.read_message::<ClientMessage>(),
        Err(ReadError::TooLong {
            length: 1025,
            max: 1024
        })
    );
    let mut reader = MessageReader::new(1024);
    reader.push(&u32::MAX.to_le_bytes());
    assert!(matches!(
        reader.read_message::<ClientMessage>(),
        Err(ReadError::TooLong { .. })
    ));
    // exactly the limit is accepted: a Hello of 1 024 bytes
    let mut reader = MessageReader::new(1024);
    let hello = ClientMessage::Hello {
        data_hash: 1,
        tables_hash: 1,
        rules_version: 1,
        name: "x".repeat(1024 - 6),
    };
    let encoded = encode_to_vec(&hello);
    assert_eq!(encoded.len(), LENGTH_PREFIX_SIZE + 1024);
    reader.push(&encoded);
    assert_eq!(reader.read_message::<ClientMessage>(), Ok(Some(hello)));
}

/// Bytes after a message, inside its length, are refused (`postcard::from_bytes` would ignore
/// them).
#[test]
fn bytes_left_after_a_message_are_refused() {
    let mut body = encode_to_vec(&ClientMessage::KeepAlive);
    body.push(0);
    body[0] = 2;
    let mut reader = MessageReader::new(1024);
    reader.push(&body);
    assert_eq!(
        reader.read_message::<ClientMessage>(),
        Err(ReadError::TrailingBytes { left: 1 })
    );
}

/// A string or a list declaring more elements than the bytes left is refused, without
/// allocating what it declares.
#[test]
fn a_declared_length_larger_than_the_bytes_left_is_refused() {
    // Hello: variant 0, data hash 0, a name declaring 1 000 000 bytes (varint), then 3 bytes
    let body = [0, 0, 0xC0, 0x84, 0x3D, b'a', b'b', b'c'];
    let mut reader = MessageReader::new(1024);
    reader.push(&(body.len() as u32).to_le_bytes());
    reader.push(&body);
    assert!(matches!(
        reader.read_message::<ClientMessage>(),
        Err(ReadError::Malformed(_))
    ));
    // Welcome: variant 0, player 0, tick 0, a radius, a list declaring 2^35 actors, then
    // nothing
    let body = [
        0, 0, 0, 0, 0, 0x16, 0x43, 0x80, 0x80, 0x80, 0x80, 0x80, 0x01,
    ];
    let mut reader = MessageReader::new(1024);
    reader.push(&(body.len() as u32).to_le_bytes());
    reader.push(&body);
    assert!(matches!(
        reader.read_message::<ServerMessage>(),
        Err(ReadError::Malformed(_))
    ));
}

/// Reads `stream` as one side would, returning how many messages decoded before the stream
/// ended or failed; it must never panic.
fn read_everything<T: serde::de::DeserializeOwned>(stream: &[u8], max_length: u32) -> usize {
    let mut reader = MessageReader::new(max_length);
    reader.push(stream);
    let mut count = 0;
    while let Ok(Some(_)) = reader.read_message::<T>() {
        count += 1;
    }
    count
}

/// The decoder's fuzzing (D2 (i)): thousands of seeded cases of random bytes, and of valid
/// streams mutated (bits flipped, bytes cut, added or overwritten, length prefixes changed),
/// read as client and as server messages. Each must give messages or an error, never a panic
/// (a panic fails the test). Deterministic, so a failure is reproduced by its seed.
#[test]
fn decoding_arbitrary_bytes_never_panics() {
    let mut hash = Hash(2026);
    let mut valid = Vec::new();
    for message in client_messages() {
        encode(&message, &mut valid);
    }
    let mut valid_server = Vec::new();
    for message in server_messages()
        .into_iter()
        .filter(|message| encode_to_vec(message).len() < 1024)
    {
        encode(&message, &mut valid_server);
    }
    let mut decoded = 0;
    for case in 0..6000 {
        let stream: Vec<u8> = if case % 3 == 0 {
            let length = hash.below(64);
            (0..length).map(|_| hash.next() as u8).collect()
        } else {
            let mut stream = if case % 3 == 1 {
                valid.clone()
            } else {
                valid_server.clone()
            };
            for _ in 0..1 + hash.below(4) {
                let at = hash.below(stream.len());
                match hash.below(5) {
                    0 => stream[at] ^= 1 << hash.below(8),
                    1 => stream.truncate(at),
                    2 => stream.insert(at, hash.next() as u8),
                    3 => stream[at] = hash.next() as u8,
                    _ => {
                        // a length prefix at a random place, small or huge
                        let length = if hash.below(2) == 0 {
                            hash.below(32) as u32
                        } else {
                            hash.next()
                        };
                        let end = (at + LENGTH_PREFIX_SIZE).min(stream.len());
                        stream.splice(at..end, length.to_le_bytes());
                    }
                }
                if stream.is_empty() {
                    break;
                }
            }
            stream
        };
        decoded += read_everything::<ClientMessage>(&stream, 1024);
        decoded += read_everything::<ServerMessage>(&stream, 1 << 16);
    }
    // the mutated streams still hold whole messages before the first mutation
    assert!(decoded > 1000, "only {decoded} messages decoded");
}

#[test]
fn cast_phases_owner_inventory_and_appearance_round_trip_within_bounds() {
    let cast = crate::CastState {
        execution: u64::MAX,
        caster: u64::MAX,
        skill: u16::MAX,
        epicenter: position(5.0, 8.0, -2.0),
        start: 9,
        due: 21,
    };
    let item = Some(crate::ItemState {
        instance: u64::MAX,
        definition: u16::MAX,
        condition: 24,
        ..Default::default()
    });
    let inventory = crate::InventoryState {
        wallet: None,
        revision: u64::MAX,
        bag: [item.map(crate::BagEntry::Equipment); crate::BAG_SLOTS],
        loaded: [Some(crate::StackState {
            definition: u16::MAX,
            quantity: 999,
            ready: u64::MAX,
        }); 2],
        main_hand: item,
        progression: Some(crate::ProgressionState {
            level: 4,
            class: 8,
            experience: 76,
            threshold: Some(90),
            attribute_points: 6,
            skill_points: 3,
            attributes: [12, 9, 10, 9, 10, 10],
            destinations: [None; 4],
            maximum_health: 109,
            defence: 6,
            hit: 9,
            dodge: 9,
            critical_chance: 7,
            speed: 4.8,
            passives: [Some(crate::PassiveState {
                skill: u16::MAX,
                rank: 2,
                active: true,
                can_buy: false,
            }); crate::PASSIVE_SLOTS],
        }),
        hand: crate::HandStats {
            attack: 20,
            interval_ticks: 24,
            edge_reach: 2.4,
        },
    };
    let last = ServerMessage::Inventory(Box::new(inventory));
    assert!(encode_to_vec(&last).len() < 1024);
    let samples = [
        ServerMessage::CastCue {
            cast,
            phase: crate::CastPhase::Started,
            tick: 9,
        },
        ServerMessage::CastCue {
            cast,
            phase: crate::CastPhase::Cancelled,
            tick: 12,
        },
        ServerMessage::CastCue {
            cast,
            phase: crate::CastPhase::Completed,
            tick: 21,
        },
        ServerMessage::SkillHit {
            execution: cast.execution,
            caster: cast.caster,
            defender: 99,
            damage: 12,
            health: 48,
            tick: 21,
        },
        ServerMessage::ActionResult {
            request: u64::MAX,
            outcome: CommandOutcome::Refused(CommandRefusal::BagFull),
        },
        ServerMessage::EquipmentChanged {
            actor: cast.caster,
            visual: Some(u16::MAX),
            tick: 22,
        },
        ServerMessage::SkillState(crate::SkillState {
            mana: 18,
            maximum_mana: 24,
            global_ready: 26,
            cooldowns: [Some(crate::SkillCooldown {
                skill: u16::MAX,
                ready: u64::MAX,
            }); crate::ACTIVE_SKILL_SLOTS],
        }),
        ServerMessage::CastFinished {
            request: u64::MAX,
            execution: cast.execution,
            tick: 21,
            outcome: crate::CastOutcome::Failed(CommandRefusal::TargetInvulnerable),
        },
        ServerMessage::SkillHeal {
            execution: cast.execution,
            caster: cast.caster,
            target: 20,
            applied: 16,
            health: 97,
            tick: 21,
        },
        ServerMessage::PoisonPulse {
            source: cast.caster,
            target: 99,
            damage: 2,
            health: 46,
            tick: 41,
        },
        ServerMessage::EffectChanged {
            actor: 99,
            effect: crate::EffectState {
                kind: crate::EffectKind::Poison,
                source: cast.caster,
                start: 21,
                expiry: 91,
            },
            active: false,
            tick: 91,
        },
        last,
    ];
    for message in samples {
        let bytes = encode_to_vec(&message);
        let mut reader = MessageReader::new(1024);
        reader.push(&bytes);
        assert_eq!(reader.read_message::<ServerMessage>(), Ok(Some(message)));
    }
}

#[test]
fn melee_outcomes_encode_to_their_recorded_bytes() {
    for (outcome, bytes) in [
        (
            MeleeOutcome::Miss,
            &[9, 0, 0, 0, 10, 7, 8, 0, 1, 2, 24, 129, 1][..],
        ),
        (
            MeleeOutcome::Hit {
                damage: 11,
                health: 49,
            },
            &[11, 0, 0, 0, 10, 7, 8, 1, 11, 49, 1, 2, 24, 129, 1][..],
        ),
        (
            MeleeOutcome::Critical {
                damage: 17,
                health: 43,
            },
            &[11, 0, 0, 0, 10, 7, 8, 2, 17, 43, 1, 2, 24, 129, 1][..],
        ),
    ] {
        let message = ServerMessage::Strike {
            attacker: 7,
            defender: 8,
            presentation: crate::MeleePresentation {
                visual: Some(2),
                interval_ticks: 24,
            },
            outcome,
            tick: 129,
        };
        assert_eq!(encode_to_vec(&message), bytes);
        let mut reader = MessageReader::new(1024);
        reader.push(bytes);
        assert_eq!(reader.read_message::<ServerMessage>(), Ok(Some(message)));
    }
}

#[test]
fn an_equipped_owner_snapshot_encodes_to_its_recorded_bytes() {
    let message = ServerMessage::Inventory(Box::new(crate::InventoryState {
        revision: 3,
        main_hand: Some(crate::ItemState {
            instance: 123,
            definition: 2,
            condition: 24,
            ..Default::default()
        }),
        hand: crate::HandStats {
            attack: 15,
            interval_ticks: 16,
            edge_reach: 1.6,
        },
        ..Default::default()
    }));
    let bytes = [
        35, 0, 0, 0, 21, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 123, 2, 24, 0, 0, 0,
        15, 16, 205, 204, 204, 63, 0, 0, 0, 0,
    ];
    assert_eq!(encode_to_vec(&message), bytes);
    let mut reader = MessageReader::new(1024);
    reader.push(&bytes);
    assert_eq!(reader.read_message::<ServerMessage>(), Ok(Some(message)));
}

#[test]
fn stack_commands_and_ammunition_delta_round_trip() {
    use crate::{Action, AmmoCategory, BagEntryIdentity, InventoryState, StackState};
    for action in [
        Action::UseConsumable {
            slot: 15,
            definition: 7,
        },
        Action::LoadAmmunition {
            slot: 14,
            definition: 11,
        },
        Action::UnloadAmmunition {
            category: AmmoCategory::Shell,
            definition: 13,
        },
        Action::Discard {
            slot: 2,
            entry: BagEntryIdentity::Stack {
                definition: 11,
                quantity: 999,
            },
        },
    ] {
        let message = ClientMessage::Action {
            request: 3,
            tick: 7,
            action,
        };
        let mut reader = MessageReader::new(1024);
        reader.push(&encode_to_vec(&message));
        assert_eq!(reader.read_message::<ClientMessage>(), Ok(Some(message)));
    }
    let delta = ServerMessage::AmmunitionSpent {
        wear: None,
        revision: 5,
        category: AmmoCategory::Arrow,
        quantity: 0,
        attack: 16,
    };
    let mut reader = MessageReader::new(1024);
    reader.push(&encode_to_vec(&delta));
    assert_eq!(reader.read_message::<ServerMessage>(), Ok(Some(delta)));
    let mut snapshot = InventoryState {
        revision: 4,
        loaded: [
            Some(StackState {
                definition: 11,
                quantity: 1,
                ready: 0,
            }),
            None,
        ],
        ..InventoryState::default()
    };
    assert!(!snapshot.ammunition_spent(6, AmmoCategory::Arrow, 0, 16, None));
    assert!(snapshot.ammunition_spent(5, AmmoCategory::Arrow, 0, 16, None));
    assert_eq!(
        (snapshot.loaded, snapshot.revision, snapshot.hand.attack),
        ([None; 2], 5, 16)
    );
}

#[test]
fn inventory_messages_fit_the_wire_limit() {
    use crate::{BagEntry, InventoryState, ItemState, StackState};
    let stack = StackState {
        definition: u16::MAX,
        quantity: 999,
        ready: u64::MAX,
    };
    let equipment = ItemState {
        instance: u64::MAX,
        definition: u16::MAX,
        condition: u16::MAX,
        repair_quote: u64::MAX,
        grade: u8::MAX,
        socket: crate::SocketState::Filled(u16::MAX),
    };
    for entry in [BagEntry::Stack(stack), BagEntry::Equipment(equipment)] {
        let message = ServerMessage::Inventory(Box::new(InventoryState {
            wallet: Some(u64::MAX),
            revision: u64::MAX,
            bag: [Some(entry); crate::BAG_SLOTS],
            main_hand: Some(equipment),
            loaded: [Some(stack); 2],
            progression: Some(crate::ProgressionState {
                level: u8::MAX,
                class: u16::MAX,
                experience: u32::MAX,
                threshold: Some(u32::MAX),
                attribute_points: u16::MAX,
                skill_points: u16::MAX,
                attributes: [u16::MAX; 6],
                destinations: [Some(u16::MAX); 4],
                maximum_health: u32::MAX,
                defence: u32::MAX,
                hit: u16::MAX,
                dodge: u16::MAX,
                critical_chance: u8::MAX,
                speed: f32::MAX,
                passives: [Some(crate::PassiveState {
                    skill: u16::MAX,
                    rank: u8::MAX,
                    active: true,
                    can_buy: true,
                }); crate::PASSIVE_SLOTS],
            }),
            hand: crate::HandStats {
                attack: u32::MAX,
                edge_reach: f32::MAX,
                interval_ticks: u64::MAX,
            },
        }));
        let bytes = encode_to_vec(&message);
        assert!(bytes.len() < 1024);
        let mut reader = MessageReader::new(1024);
        reader.push(&bytes);
        assert_eq!(reader.read_message::<ServerMessage>(), Ok(Some(message)));
    }
}

#[test]
fn progression_intents_and_vitality_encode_to_recorded_bytes() {
    let allocate = ClientMessage::Action {
        tick: 7,
        request: 8,
        action: crate::Action::Allocate {
            attribute: crate::Attribute::Dexterity,
        },
    };
    let promote = ClientMessage::Action {
        tick: 7,
        request: 8,
        action: crate::Action::Promote { class: 6 },
    };
    for (message, bytes) in [
        (allocate, [5, 0, 0, 0, 5, 7, 8, 7, 1]),
        (promote, [5, 0, 0, 0, 5, 7, 8, 8, 6]),
    ] {
        assert_eq!(encode_to_vec(&message), bytes);
        let mut reader = MessageReader::new(1024);
        reader.push(&bytes);
        assert_eq!(reader.read_message::<ClientMessage>(), Ok(Some(message)));
    }
    let message = ServerMessage::VitalityChanged {
        actor: 1,
        health: 42,
        maximum_health: 103,
        tick: 200,
    };
    let bytes = [6, 0, 0, 0, 24, 1, 42, 103, 200, 1];
    assert_eq!(encode_to_vec(&message), bytes);
    let mut reader = MessageReader::new(1024);
    reader.push(&bytes);
    assert_eq!(reader.read_message::<ServerMessage>(), Ok(Some(message)));
}

#[test]
fn a_passive_purchase_encodes_to_its_recorded_bytes() {
    let message = ClientMessage::Action {
        tick: 7,
        request: 8,
        action: crate::Action::LearnPassive { skill: 6, rank: 2 },
    };
    let bytes = [6, 0, 0, 0, 5, 7, 8, 9, 6, 2];
    assert_eq!(encode_to_vec(&message), bytes);
    let mut reader = MessageReader::new(1024);
    reader.push(&bytes);
    assert_eq!(reader.read_message::<ClientMessage>(), Ok(Some(message)));
}

fn projectile_example() -> (crate::ProjectileLaunch, crate::ProjectileEnd) {
    let point = Position {
        x: 0.0,
        y: 1.0,
        z: 0.0,
    };
    let release = crate::ProjectileLaunch {
        id: 1,
        attacker: 2,
        defender: 3,
        origin: point,
        aim: point,
        release: 4,
        due: 10,
        visual: 3,
        interval_ticks: 18,
    };
    let end = crate::ProjectileEnd {
        id: 1,
        attacker: 2,
        defender: 3,
        position: point,
        tick: 10,
        result: crate::ProjectileResult::Attack(MeleeOutcome::Hit {
            damage: 5,
            health: 55,
        }),
    };
    (release, end)
}

#[test]
fn projectile_messages_pin_the_wire_and_round_trip() {
    let (release, end) = projectile_example();
    assert_eq!(
        encode_to_vec(&ServerMessage::ProjectileLaunched(release)),
        [
            32, 0, 0, 0, 30, 1, 2, 3, 0, 0, 0, 0, 0, 0, 128, 63, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128,
            63, 0, 0, 0, 0, 4, 10, 3, 18
        ],
    );
    assert_eq!(
        encode_to_vec(&ServerMessage::ProjectileEnded(end)),
        [
            21, 0, 0, 0, 31, 1, 2, 3, 0, 0, 0, 0, 0, 0, 128, 63, 0, 0, 0, 0, 10, 0, 1, 5, 55
        ],
    );
    let mut reader = MessageReader::new(u32::MAX);
    for message in [
        ServerMessage::ProjectileLaunched(release),
        ServerMessage::ProjectileEnded(end),
        ServerMessage::ProjectileEnded(crate::ProjectileEnd {
            result: crate::ProjectileResult::Blocked,
            ..end
        }),
        ServerMessage::ProjectileEnded(crate::ProjectileEnd {
            result: crate::ProjectileResult::Cancelled,
            ..end
        }),
        ServerMessage::RangedAttackBlocked {
            defender: 3,
            tick: 4,
        },
    ] {
        reader.push(&encode_to_vec(&message));
        assert_eq!(reader.read_message::<ServerMessage>(), Ok(Some(message)));
    }
}

#[test]
fn equipment_state_round_trips_with_one_owner_revision() {
    use crate::{
        Action, AmmoCategory, EquipmentAction, EquipmentOutcome, EquipmentWear, InventoryState,
        ItemState, StackState,
    };

    for action in [
        EquipmentAction::Refine { grade: 2 },
        EquipmentAction::Socket {
            slot: 8,
            definition: 15,
        },
        EquipmentAction::Repair { quote: 4 },
    ] {
        let message = ClientMessage::Action {
            tick: 200,
            request: 54,
            action: Action::ModifyEquipment { item: 702, action },
        };
        let mut reader = MessageReader::new(1024);
        reader.push(&encode_to_vec(&message));
        assert_eq!(reader.read_message::<ClientMessage>(), Ok(Some(message)));
    }
    let wear = EquipmentWear {
        condition: 5,
        repair_quote: 3,
    };
    for message in [
        ServerMessage::ActionResult {
            request: 54,
            outcome: CommandOutcome::Equipment {
                tick: 200,
                outcome: EquipmentOutcome::RefinementFailed,
            },
        },
        ServerMessage::EquipmentWorn { revision: 96, wear },
        ServerMessage::AmmunitionSpent {
            revision: 96,
            category: AmmoCategory::Arrow,
            quantity: 0,
            attack: 21,
            wear: Some(wear),
        },
        ServerMessage::ActionResult {
            request: 54,
            outcome: CommandOutcome::Refused(CommandRefusal::StaleEquipment),
        },
    ] {
        let mut reader = MessageReader::new(1024);
        reader.push(&encode_to_vec(&message));
        assert_eq!(reader.read_message::<ServerMessage>(), Ok(Some(message)));
    }

    let mut state = InventoryState {
        revision: 95,
        main_hand: Some(ItemState {
            instance: 702,
            condition: 6,
            repair_quote: 3,
            ..Default::default()
        }),
        loaded: [
            Some(StackState {
                definition: 11,
                quantity: 1,
                ready: 0,
            }),
            None,
        ],
        ..Default::default()
    };
    let before = state;
    let invalid = EquipmentWear {
        condition: 0,
        repair_quote: 4,
    };
    assert!(!state.ammunition_spent(96, AmmoCategory::Arrow, 0, 21, Some(invalid)));
    assert_eq!(state, before);
    assert!(state.ammunition_spent(96, AmmoCategory::Arrow, 0, 21, Some(wear)));
    assert_eq!(state.loaded, [None; 2]);
    assert_eq!(state.main_hand.unwrap().condition, 5);
    assert_eq!(state.revision, 96);
    assert!(!state.equipment_worn(
        96,
        EquipmentWear {
            condition: 3,
            repair_quote: 4
        }
    ));
    assert_eq!(state.main_hand.unwrap().condition, 5);
}
