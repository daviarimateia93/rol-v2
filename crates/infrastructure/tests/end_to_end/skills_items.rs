use std::collections::BTreeMap;

use rol_protocol::{Action, CastPhase, CommandRefusal, HandStats, InventoryState, Point};

use super::*;

fn send_action(test: &TestServer, bot: &Bot, tick: u64, request: u64, action: Action) {
    test.send(
        bot,
        ClientMessage::Action {
            tick,
            request,
            action,
        },
    );
}

fn wait_action(
    test: &TestServer,
    bot: &Bot,
    peers: &[&Bot],
    request: u64,
    action: Action,
) -> CommandOutcome {
    let tick = test.server.tick() + 2;
    send_action(test, bot, tick, request, action);
    test.settle(peers);
    test.step_until("a private action result", || {
        test.settle(peers);
        bot.observed().actions.iter().any(|&(id, _)| id == request)
    });
    test.settle(peers);
    bot.observed()
        .actions
        .iter()
        .find(|&&(id, _)| id == request)
        .unwrap()
        .1
}

const STARTING_PROGRESSION: rol_protocol::ProgressionState = rol_protocol::ProgressionState {
    level: 1,
    class: 1,
    experience: 0,
    threshold: Some(30),
    attribute_points: 0,
    skill_points: 0,
    attributes: [12, 9, 10, 9, 10, 10],
    destinations: [Some(2), Some(3), Some(4), Some(5)],
    maximum_health: 100,
    defence: 6,
    hit: 9,
    dodge: 9,
    critical_chance: 7,
    speed: 4.8,
    passives: [
        starting_passive(2),
        starting_passive(3),
        starting_passive(4),
        starting_passive(5),
        starting_passive(6),
    ],
};

const fn starting_passive(skill: u16) -> Option<rol_protocol::PassiveState> {
    Some(rol_protocol::PassiveState {
        skill,
        rank: 0,
        active: false,
        can_buy: false,
    })
}

const STRENGTH_UNARMED: HandStats = HandStats {
    attack: 16,
    interval_ticks: 20,
    edge_reach: 2.0,
};

#[test]
fn same_tick_swaps_keep_private_comparison_revisions_and_public_strike_binding() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/tables");
    let tables = rol_data::Tables::read_with(TICK, |file| {
        if file == "items.ron" {
            return std::fs::read_to_string(root.join(file)).map(|data| {
                data.replace("wear_chance: 5000", "wear_chance: 10000")
                    .into_bytes()
            });
        }
        std::fs::read(root.join(file))
    })
    .unwrap();
    let test = TestServer::start_on_with_tables(
        "weapon-comparison",
        TestRegion::wide(),
        |_, _| 0.0,
        false,
        |config| {
            config.game_masters = vec!["owner".into(), "observer".into()];
            config.test_profiles = vec!["owner=Mobility".into()];
        },
        Some(tables),
    );
    let owner = test.join("owner");
    let owner_id = owner.id();
    let observer = test.join("observer");
    let peers = [&owner, &observer];
    test.settle(&peers);
    let unarmed = HandStats {
        attack: 14,
        interval_ticks: 20,
        edge_reach: 2.0,
    };
    assert_eq!(owner.observed().inventory[0].hand, unarmed);
    let spawn = |kind| {
        let answer = console(&test, &format!("spawn {kind} 10 13"));
        assert!(answer.starts_with("spawned monster"), "{answer}");
        answer
            .split_whitespace()
            .nth(2)
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    for (index, (kind, visual)) in [(1, 1), (2, 2)].into_iter().enumerate() {
        let target = spawn(kind);
        let request = (2 * index + 1) as u64;
        assert!(matches!(
            wait_action(&test, &owner, &peers, request, Action::Attack { target }),
            CommandOutcome::Applied { .. }
        ));
        test.step_until_seen(&owner, "the matching weapon drops", |seen| {
            seen.equipment_drops.values().any(|&item| item == visual)
        });
        let drop = owner
            .observed()
            .equipment_drops
            .iter()
            .find_map(|(&id, &item)| (item == visual).then_some(id))
            .unwrap();
        assert!(matches!(
            wait_action(&test, &owner, &peers, request + 1, Action::PickUp { drop }),
            CommandOutcome::Applied { .. }
        ));
        assert!(console(&test, "heal owner").starts_with("healed"));
    }
    let collected = *owner.observed().inventory.last().unwrap();
    let staff = collected.bag[0]
        .and_then(rol_protocol::BagEntry::equipment)
        .unwrap();
    let blade = collected.bag[1]
        .and_then(rol_protocol::BagEntry::equipment)
        .unwrap();
    assert_eq!((staff.definition, blade.definition), (1, 2));
    teleport(&test, &owner, &peers, SPAWN.x, SPAWN.y);
    teleport(&test, &observer, &peers, 205.0, 205.0);
    assert!(!observer.observed().names.contains_key(&owner_id));
    for _ in 0..20 {
        test.step();
    }
    test.settle(&peers);
    let target = spawn(1);
    let tick = test.server.tick() + 3;
    for (request, action) in [
        (
            5,
            Action::Equip {
                item: staff.instance,
            },
        ),
        (
            6,
            Action::Equip {
                item: blade.instance,
            },
        ),
        (7, Action::Attack { target }),
    ] {
        send_action(&test, &owner, tick, request, action);
    }
    test.settle(&peers);
    while test.server.tick() + 1 < tick {
        test.step();
    }
    teleport(&test, &observer, &peers, SPAWN.x, SPAWN.y);
    assert_eq!(test.server.tick(), tick);
    test.step_until_seen(&owner, "the equipped player strikes", |seen| {
        seen.melee_attempts
            .iter()
            .any(|attempt| attempt.attacker == owner_id && attempt.defender == target)
    });
    test.settle(&peers);
    let attempt_for_target = |bot: &Bot| {
        bot.observed()
            .melee_attempts
            .iter()
            .copied()
            .find(|attempt| attempt.attacker == owner_id && attempt.defender == target)
            .unwrap()
    };
    let strike = attempt_for_target(&owner);
    assert_eq!(strike, attempt_for_target(&observer));
    assert_eq!(strike.tick, tick);
    assert!(observer.observed().names.contains_key(&owner_id));
    assert_eq!(
        strike.presentation,
        rol_protocol::MeleePresentation {
            visual: Some(2),
            interval_ticks: 16
        }
    );
    let after = owner.observed().inventory.clone();
    let with_staff = after
        .iter()
        .find(|state| state.revision == collected.revision + 1)
        .unwrap();
    let with_blade = after
        .iter()
        .find(|state| state.revision == collected.revision + 2)
        .unwrap();
    let last = after.last().unwrap();
    assert_eq!(last.revision, with_blade.revision + 1);
    let worn = last.main_hand.unwrap();
    assert_eq!(worn.instance, blade.instance);
    assert_eq!(worn.condition, blade.condition - 1);
    assert_eq!(with_staff.revision, collected.revision + 1);
    assert_eq!(with_staff.main_hand, Some(staff));
    assert_eq!(
        with_staff.hand,
        HandStats {
            attack: 18,
            interval_ticks: 24,
            edge_reach: 2.4
        }
    );
    assert_eq!(with_blade.revision, collected.revision + 2);
    assert_eq!(with_blade.main_hand, Some(blade));
    assert_eq!(
        with_blade.bag[1].and_then(rol_protocol::BagEntry::equipment),
        Some(staff)
    );
    assert_eq!(
        with_blade.hand,
        HandStats {
            attack: 16,
            interval_ticks: 16,
            edge_reach: 1.6
        }
    );
    assert_eq!(observer.observed().inventory.len(), 1);
    assert_eq!(observer.observed().equipment.get(&owner_id), Some(&2));
    for request in 5..=7 {
        assert!(
            owner
                .observed()
                .actions
                .contains(&(request, CommandOutcome::Applied { tick }))
        );
    }

    let newcomer = test.join("newcomer");
    test.settle(&[&owner, &observer, &newcomer]);
    assert_eq!(newcomer.observed().equipment.get(&owner_id), Some(&2));
    assert_eq!(newcomer.observed().inventory[0].hand, STRENGTH_UNARMED);
}

#[test]
fn skill_and_equipment_follow_authoritative_state() {
    let test = TestServer::start_wide("skill-and-equipment", |config| {
        config.game_masters = vec!["caster".into(), "observer".into()];
    });
    let owner = test.join("caster");
    let owner_id = owner.id();
    let observer = test.join("observer");
    let peers = [&owner, &observer];
    test.settle(&peers);
    assert_eq!(
        owner.observed().inventory,
        [InventoryState {
            hand: STRENGTH_UNARMED,
            progression: Some(STARTING_PROGRESSION),
            ..InventoryState::default()
        }]
    );
    teleport(&test, &observer, &peers, 205.0, 205.0);
    assert!(console(&test, "spawn 1 15 13").starts_with("spawned monster"));
    test.settle(&peers);
    let monster = *owner.observed().monsters.keys().next().unwrap();
    let cast_action = Action::Cast {
        skill: 1,
        at: Point { x: 15.0, z: 13.0 },
    };
    let tick = test.server.tick() + 2;
    send_action(&test, &owner, tick, 1, cast_action);
    test.settle(&peers);
    while test.server.tick() < tick {
        test.step();
    }
    test.settle(&peers);
    let (cast, _, _) = owner.observed().casts[0];
    assert_eq!(cast.due, tick + 12);
    assert_eq!(
        owner.observed().actions,
        [(1, CommandOutcome::Applied { tick })]
    );
    assert!(observer.observed().casts.is_empty());
    teleport(&test, &observer, &peers, SPAWN.x, SPAWN.y);
    assert_eq!(
        observer.observed().casts,
        [(cast, CastPhase::Started, tick)]
    );
    while test.server.tick() < cast.due {
        test.step();
    }
    test.settle(&peers);
    for bot in peers {
        let seen = bot.observed();
        assert_eq!(
            seen.casts,
            [
                (cast, CastPhase::Started, tick),
                (cast, CastPhase::Completed, cast.due)
            ]
        );
        assert_eq!(
            seen.skill_hits,
            [rol_bot::Hit {
                attacker: owner_id,
                defender: monster,
                damage: 12,
                health: 48,
                tick: cast.due,
            }]
        );
    }
    assert_eq!(
        wait_action(&test, &owner, &peers, 2, cast_action),
        CommandOutcome::Refused(CommandRefusal::CoolingDown)
    );
    assert!(matches!(
        wait_action(&test, &owner, &peers, 3, Action::Attack { target: monster }),
        CommandOutcome::Applied { .. }
    ));
    test.step_until_seen(&owner, "the monster drops the waystaff", |seen| {
        !seen.equipment_drops.is_empty()
    });
    test.settle(&peers);
    let drop = *owner.observed().equipment_drops.keys().next().unwrap();
    assert_eq!(
        wait_action(&test, &observer, &peers, 41, Action::PickUp { drop }),
        CommandOutcome::Refused(CommandRefusal::NotDropOwner)
    );
    let requested = test.server.tick() + 2;
    assert!(
        matches!(wait_action(&test, &owner, &peers, 4, Action::PickUp { drop }),
        CommandOutcome::Applied { tick } if tick >= requested)
    );
    let inventory = *owner.observed().inventory.last().unwrap();
    let staff = inventory.bag[0]
        .and_then(rol_protocol::BagEntry::equipment)
        .unwrap();
    assert_eq!(staff.definition, 1);
    assert_ne!(staff.instance, drop);
    assert!(matches!(
        wait_action(
            &test,
            &owner,
            &peers,
            5,
            Action::Equip {
                item: staff.instance
            }
        ),
        CommandOutcome::Applied { .. }
    ));
    assert_eq!(
        owner.observed().inventory.last().unwrap().main_hand,
        Some(staff)
    );
    assert_eq!(observer.observed().equipment.get(&owner.id()), Some(&1));
    teleport(&test, &observer, &peers, 205.0, 205.0);
    assert!(!observer.observed().equipment.contains_key(&owner.id()));
    teleport(&test, &observer, &peers, SPAWN.x, SPAWN.y);
    assert_eq!(observer.observed().equipment.get(&owner.id()), Some(&1));
    assert!(matches!(
        wait_action(
            &test,
            &owner,
            &peers,
            6,
            Action::Unequip {
                item: staff.instance
            }
        ),
        CommandOutcome::Applied { .. }
    ));
    assert_eq!(
        owner.observed().inventory.last().unwrap().bag[0]
            .and_then(rol_protocol::BagEntry::equipment),
        Some(staff)
    );
    assert!(!observer.observed().equipment.contains_key(&owner.id()));
    assert_eq!(
        observer.observed().inventory,
        [InventoryState {
            progression: Some(STARTING_PROGRESSION),
            hand: STRENGTH_UNARMED,
            ..InventoryState::default()
        }]
    );
    assert_eq!(
        observer.observed().actions,
        [(41, CommandOutcome::Refused(CommandRefusal::NotDropOwner))]
    );

    assert!(matches!(
        wait_action(&test, &owner, &peers, 7, cast_action),
        CommandOutcome::Applied { .. }
    ));
    assert!(matches!(
        wait_action(&test, &owner, &peers, 8, Action::CancelCast),
        CommandOutcome::Applied { .. }
    ));
    assert_eq!(
        observer.observed().casts.last().unwrap().1,
        CastPhase::Cancelled
    );
    assert!(!owner.observed().closed && !observer.observed().closed);
}

#[test]
fn action_admission_refusals_are_private_and_do_not_replace_the_walk() {
    let test = TestServer::start("action-admission", |_| {});
    let player = test.join("player");
    let peer = test.join("peer");
    let peers = [&player, &peer];
    let tick = test.server.tick() + 4;
    for request in 1..=9 {
        send_action(&test, &player, tick, request, Action::CancelCast);
    }
    send_action(&test, &player, tick + 30, 10, Action::CancelCast);
    test.send(
        &player,
        ClientMessage::WalkTo {
            tick,
            x: 15.0,
            z: 13.0,
        },
    );
    test.settle(&peers);
    while test.server.tick() < tick {
        test.step();
    }
    test.settle(&peers);
    let seen = player.observed();
    assert_eq!(
        seen.actions.iter().copied().collect::<BTreeMap<_, _>>(),
        (1..=10)
            .map(|request| {
                let reason = match request {
                    9 => CommandRefusal::ActionQueueFull,
                    10 => CommandRefusal::TickTooFarAhead,
                    _ => CommandRefusal::NoCast,
                };
                (request, CommandOutcome::Refused(reason))
            })
            .collect()
    );
    assert_eq!(
        seen.acknowledged,
        [(tick, CommandOutcome::Applied { tick })]
    );
    assert!(peer.observed().actions.is_empty());
    assert!(!seen.closed);
}

#[test]
fn active_skills_keep_private_state_and_restore_public_effects_on_entry() {
    use rol_protocol::{CastOutcome, EffectKind};

    let test = TestServer::start_wide("active-skills-audience", |config| {
        config.game_masters = vec!["caster".into(), "recipient".into(), "observer".into()];
        config.area_of_interest.radius = 8.0;
        config.area_of_interest.hysteresis = 2.0;
    });
    let caster = test.join("caster");
    let ally = test.join("recipient");
    let observer = test.join("observer");
    let peers = [&caster, &ally, &observer];
    teleport(&test, &ally, &peers, 15.0, 13.0);
    teleport(&test, &observer, &peers, 40.0, 13.0);
    teleport(&test, &observer, &peers, 18.0, 13.0);
    let go = |until| {
        while test.server.tick() < until {
            test.step();
        }
        test.settle(&peers);
    };
    let move_on_next_tick = |x| {
        test.send(
            &observer,
            ClientMessage::GameMaster(rol_protocol::GameMasterOrder::TeleportSelf { x, z: 13.0 }),
        );
        test.settle(&peers);
        test.step();
        test.settle(&peers);
    };
    assert!(observer.observed().names.contains_key(&ally.id()));
    assert!(!observer.observed().names.contains_key(&caster.id()));
    let observer_private = observer.observed().bytes_by_kind["skill state"];
    let start = test.server.tick() + 2;
    send_action(
        &test,
        &caster,
        start,
        1,
        Action::CastOn {
            skill: 7,
            target: Some(ally.id()),
        },
    );
    test.settle(&peers);
    go(start + 8);
    let result = caster.observed().clone();
    let recovery_on_completion = (start + 8 - result.welcome_tick).is_multiple_of(20);
    assert_eq!(
        result.skill_state.unwrap().mana,
        18 + 2 * u16::from(recovery_on_completion)
    );
    assert_eq!(
        result.cast_results,
        [(
            1,
            result.casts[0].0.execution,
            CastOutcome::Completed,
            start + 8
        )]
    );
    assert_eq!(result.skill_heals, observer.observed().skill_heals);
    assert_eq!(result.skill_heals[0].target, ally.id());
    assert!(observer.observed().casts.is_empty());
    assert!(observer.observed().cast_results.is_empty());
    assert_eq!(
        observer.observed().bytes_by_kind["skill state"],
        observer_private
    );

    let shared = start + 9;
    send_action(
        &test,
        &caster,
        shared,
        2,
        Action::CastOn {
            skill: 8,
            target: None,
        },
    );
    test.settle(&peers);
    go(shared);
    assert!(
        caster
            .observed()
            .actions
            .contains(&(2, CommandOutcome::Refused(CommandRefusal::GlobalCooldown)))
    );

    let answer = console(&test, "spawn 1 16.5 13");
    let monster = answer.split_whitespace().nth(2).unwrap().parse().unwrap();
    test.settle(&peers);
    let start = test.server.tick().max(shared + 4) + 2;
    send_action(
        &test,
        &caster,
        start,
        3,
        Action::CastOn {
            skill: 9,
            target: Some(monster),
        },
    );
    test.settle(&peers);
    go(start + 1);
    teleport(&test, &observer, &peers, 40.0, 13.0);
    let due = start + 8;
    go(due - 1);
    move_on_next_tick(18.0);
    let entered = observer.observed().clone();
    assert_eq!(entered.skill_hits[0].damage, 8);
    assert!(entered.casts.is_empty());
    assert_eq!(
        entered
            .effect_changes
            .iter()
            .filter(|&&(actor, _, active, tick)| { actor == monster && active && tick == due })
            .count(),
        2
    );
    go(due + 20);
    assert_eq!(
        observer.observed().poison_hits,
        caster.observed().poison_hits
    );
    assert_eq!(observer.observed().poison_hits[0].damage, 2);

    teleport(&test, &observer, &peers, 40.0, 13.0);
    go(due + 59);
    move_on_next_tick(18.0);
    let at_expiry = observer.observed();
    assert_eq!(
        at_expiry
            .effect_changes
            .iter()
            .filter(|&&(actor, _, active, tick)| { actor == monster && active && tick == due + 60 })
            .map(|(_, effect, _, _)| effect.kind)
            .collect::<Vec<_>>(),
        [EffectKind::Poison]
    );
    assert!(at_expiry.cast_results.is_empty());
    assert_eq!(at_expiry.bytes_by_kind["skill state"], observer_private);
}

const CROWD_PLAYERS: u32 = 100;
const TRACE_TICKS: u64 = 400;

fn trace_bots(test: &TestServer, conditions: Option<rol_protocol::Conditions>) -> Vec<Bot> {
    use std::sync::Arc;
    let ground: rol_bot::SharedGround = Arc::new(load_region(&test.root).unwrap().cells);
    let clock: Arc<dyn rol_bot::Clock> = Arc::new(TestClock(test.clock.clone()));
    let mut bots = Vec::new();
    for index in 0..CROWD_PLAYERS {
        let name = format!("bot{index}");
        let hello = rol_protocol::hello(
            &name,
            test.data_hash,
            test.tables_hash,
            rol_sim::RULES_VERSION,
        );
        let expected = test.server.traffic_totals().0 + hello.len() as u64;
        let setup = rol_bot::Setup {
            conditions: conditions.map(|conditions| conditions.with_seed(2026 + u64::from(index))),
            ground: Some(ground.clone()),
            clock: clock.clone(),
            ..rol_bot::Setup::direct()
        };
        let (addr, hash, tables_hash) = (test.addr(), test.data_hash, test.tables_hash);
        let joining = test
            .runtime
            .spawn(async move { Bot::join_with(addr, &name, hash, tables_hash, setup).await });
        let deadline = std::time::Instant::now() + DEADLINE;
        while test.server.traffic_totals().0 < expected {
            assert!(
                std::time::Instant::now() < deadline,
                "waiting for the fixed Hello"
            );
            std::thread::yield_now();
        }
        test.step();
        bots.push(test.runtime.block_on(joining).unwrap().unwrap());
        test.settle(&bots.iter().collect::<Vec<_>>());
    }
    bots
}

#[derive(Debug, PartialEq)]
struct TraceResult {
    hits: Vec<rol_bot::Hit>,
    heals: Vec<rol_bot::Heal>,
    pulses: Vec<rol_bot::Hit>,
    effects: Vec<(u64, rol_protocol::EffectState, bool, u64)>,
    speed_walks: Vec<rol_sim::Walk>,
    armed_attempts: Vec<rol_bot::MeleeAttempt>,
    actions: Vec<Vec<(u64, CommandOutcome)>>,
    items: Vec<InventoryState>,
}

fn station(index: usize) -> Point {
    Point {
        x: 18.0 + (index % 10) as f32 * 9.0,
        z: 18.0 + (index / 10) as f32 * 9.0,
    }
}

fn issue_trace_actions(test: &TestServer, bots: &[Bot], offset: u64) {
    for (index, bot) in bots.iter().enumerate() {
        let Point { x, z } = station(index);
        let action = match offset {
            0 | 63 | 126 | 189 | 252 => Action::Cast {
                skill: 1,
                at: Point { x: x + 2.0, z },
            },
            28 => Action::CastOn {
                skill: 8,
                target: None,
            },
            94 => Action::CastOn {
                skill: 7,
                target: None,
            },
            288 => {
                let seen = bot.observed();
                let drop = seen
                    .equipment_drops
                    .iter()
                    .find(|&(drop, visual)| {
                        let position = seen.drops[drop];
                        *visual == if index % 2 == 0 { 1 } else { 2 }
                            && (position.x - (x + 2.8)).abs() < 1.0
                            && (position.z - z).abs() < 1.0
                    })
                    .map(|(&drop, _)| drop)
                    .expect("the corresponding monster dropped its weapon");
                Action::PickUp { drop }
            }
            300 if index % 2 == 1 => Action::Promote { class: 4 },
            310 if index % 2 == 1 => Action::Allocate {
                attribute: rol_protocol::Attribute::Dexterity,
            },
            315 if index % 2 == 1 => Action::LearnPassive { skill: 5, rank: 1 },
            325 => Action::Equip {
                item: bot.observed().inventory.last().unwrap().bag[0]
                    .and_then(rol_protocol::BagEntry::equipment)
                    .unwrap()
                    .instance,
            },
            365 => Action::Unequip {
                item: bot
                    .observed()
                    .inventory
                    .last()
                    .unwrap()
                    .main_hand
                    .unwrap()
                    .instance,
            },
            _ => continue,
        };
        send_action(test, bot, test.server.tick() + 9, offset + 1, action);
    }
}

fn place_trace_actors(test: &TestServer, bots: &[Bot], kind: impl Fn(usize) -> u16) -> Vec<u64> {
    let mut replies = Vec::new();
    for (index, bot) in bots.iter().enumerate() {
        let Point { x, z } = station(index);
        let teleport = format!("teleport {} {x} {z}", bot.name());
        let spawn = format!("spawn {} {} {z}", kind(index), x + 2.0);
        replies.push([
            test.server.console(parse(&teleport).unwrap().unwrap()),
            test.server.console(parse(&spawn).unwrap().unwrap()),
        ]);
    }
    test.step();
    let monsters = replies
        .into_iter()
        .map(|[teleport, spawn]| {
            assert!(
                teleport
                    .recv_timeout(DEADLINE)
                    .unwrap()
                    .starts_with("teleported")
            );
            let answer = spawn.recv_timeout(DEADLINE).unwrap();
            assert!(answer.starts_with("spawned monster"));
            answer.split_whitespace().nth(2).unwrap().parse().unwrap()
        })
        .collect();
    run_crowd(test, bots, 14);
    monsters
}

fn run_cast_trace(
    name: &str,
    conditions: Option<rol_protocol::Conditions>,
) -> (TraceResult, String) {
    use std::fmt::Write as _;

    let test = TestServer::start_wide(name, |config| {
        config.limits.messages_per_second = 100_000;
        config.limits.message_burst = 100_000;
    });
    let bots = trace_bots(&test, conditions);
    place_trace_actors(&test, &bots, |index| if index % 2 == 0 { 1 } else { 2 });
    let baseline: Vec<_> = bots.iter().map(|bot| bot.observed().clone()).collect();
    assert!(
        baseline
            .iter()
            .all(|seen| seen.monsters.len() == CROWD_PLAYERS as usize)
    );
    let mut previous: Vec<_> = bots.iter().map(|bot| bot.traffic().1).collect();
    let bytes_before = previous.clone();
    let mut peaks = [0; CROWD_PLAYERS as usize];
    let start = test.server.tick();
    let mut weapon_targets = Vec::new();
    let mut thorn_target = None;
    for offset in 0..TRACE_TICKS {
        issue_trace_actions(&test, &bots, offset);
        let thorn_reply = (offset == 299).then(|| {
            let at = station(2);
            let command = format!("spawn 1 {} {}", at.x + 2.0, at.z);
            test.server.console(parse(&command).unwrap().unwrap())
        });
        if offset == 300 {
            send_action(
                &test,
                &bots[2],
                test.server.tick() + 9,
                301,
                Action::CastOn {
                    skill: 9,
                    target: thorn_target,
                },
            );
        }
        let spawn_replies: Vec<_> = if offset == 342 {
            (0..2)
                .map(|index| {
                    let at = station(index);
                    let command = format!("spawn 1 {} {}", at.x + 1.0, at.z);
                    test.server.console(parse(&command).unwrap().unwrap())
                })
                .collect()
        } else {
            Vec::new()
        };
        if offset == 343 {
            for (bot, &target) in bots.iter().zip(&weapon_targets) {
                send_action(
                    &test,
                    bot,
                    test.server.tick() + 9,
                    344,
                    Action::Attack { target },
                );
            }
        }
        run_crowd(&test, &bots, 1);
        if let Some(reply) = thorn_reply {
            let answer = reply.recv_timeout(DEADLINE).unwrap();
            assert!(answer.starts_with("spawned monster"), "{answer}");
            thorn_target = Some(answer.split_whitespace().nth(2).unwrap().parse().unwrap());
        }
        for reply in spawn_replies {
            let answer = reply.recv_timeout(DEADLINE).unwrap();
            assert!(answer.starts_with("spawned monster"), "{answer}");
            weapon_targets.push(answer.split_whitespace().nth(2).unwrap().parse().unwrap());
        }
        for (index, bot) in bots.iter().enumerate() {
            let now = bot.traffic().1;
            peaks[index] = peaks[index].max(now - previous[index]);
            previous[index] = now;
        }
    }
    assert_eq!(test.server.tick() - start, TRACE_TICKS);
    let seconds = TICK.as_secs_f64() * TRACE_TICKS as f64;
    let mut maximum = 0.0_f64;
    let mut report = format!(
        "{name}: {CROWD_PLAYERS} players, {CROWD_PLAYERS} opening monsters, {seconds:.0} s\n"
    );
    let mut result = TraceResult {
        hits: Vec::new(),
        heals: Vec::new(),
        pulses: Vec::new(),
        effects: Vec::new(),
        speed_walks: Vec::new(),
        armed_attempts: Vec::new(),
        actions: Vec::new(),
        items: Vec::new(),
    };
    for (index, bot) in bots.iter().enumerate() {
        let seen = bot.observed();
        let before = &baseline[index];
        let payload = previous[index] - bytes_before[index];
        let late = seen
            .cast_lateness
            .iter()
            .skip(before.cast_lateness.len())
            .filter(|&&delay| delay > 0.0)
            .count();
        let expired = seen.expired_cast_cues - before.expired_cast_cues;
        maximum = maximum.max(payload as f64 / seconds);
        writeln!(
            report,
            "{}: {:.0} B/s, peak {} B/tick, {late} late and {expired} expired cues",
            bot.name(),
            payload as f64 / seconds,
            peaks[index]
        )
        .unwrap();
        for (kind, bytes) in &seen.bytes_by_kind {
            let observed = bytes - before.bytes_by_kind.get(kind).copied().unwrap_or(0);
            writeln!(report, "  {kind}: {observed} B").unwrap();
        }
        assert_eq!(
            seen.actions.len(),
            10 + usize::from(index < 3) + 3 * usize::from(index % 2 == 1),
            "{} action results",
            bot.name()
        );
        assert!(
            seen.actions
                .iter()
                .all(|(_, outcome)| matches!(outcome, CommandOutcome::Applied { .. }))
        );
        assert_eq!(seen.skill_hits.len(), 5 * CROWD_PLAYERS as usize + 1);
        assert_eq!(seen.skill_heals.len(), CROWD_PLAYERS as usize);
        assert_eq!(seen.poison_hits.len(), 3);
        let own_walks = &seen.walks[&seen.player];
        let speed = before.walk(seen.player).unwrap().speed;
        let buff_step = start + 42;
        let restored_step = start + 101;
        for (first_step, expected) in [(buff_step, speed * 1.1), (restored_step, speed)] {
            let walk = own_walks
                .iter()
                .find(|walk| walk.start.number() == first_step)
                .unwrap();
            assert!(
                (walk.speed - expected).abs() < 0.001,
                "{} tick {first_step}: {} instead of {expected}",
                bot.name(),
                walk.speed
            );
            result.speed_walks.push(*walk);
        }
        let equipped = seen
            .inventory
            .iter()
            .find(|state| state.main_hand.is_some())
            .unwrap();
        let (definition, hand) = if index % 2 == 0 {
            (
                1,
                HandStats {
                    attack: 20,
                    interval_ticks: 24,
                    edge_reach: 2.4,
                },
            )
        } else {
            (
                2,
                HandStats {
                    attack: 17,
                    interval_ticks: 16,
                    edge_reach: 1.6,
                },
            )
        };
        assert_eq!(equipped.main_hand.unwrap().definition, definition);
        assert_eq!(equipped.hand, hand);
        if index % 2 == 1 {
            let learned = equipped.progression.unwrap().passives[3].unwrap();
            assert_eq!((learned.skill, learned.rank, learned.active), (5, 1, true));
        }
        if let Some(&target) = weapon_targets.get(index) {
            let attempts: Vec<_> = seen
                .melee_attempts
                .iter()
                .copied()
                .filter(|attempt| {
                    attempt.attacker == seen.player
                        && attempt.defender == target
                        && attempt.presentation.visual.is_some()
                })
                .collect();
            assert!(
                !attempts.is_empty(),
                "{} attacks with an equipped weapon",
                bot.name()
            );
            assert!(attempts.iter().all(|attempt| {
                attempt.presentation.visual == Some(definition)
                    && attempt.presentation.interval_ticks == hand.interval_ticks
            }));
            result.armed_attempts.extend(attempts);
        }
        assert!(
            seen.inventory
                .last()
                .is_some_and(|state| state.main_hand.is_none() && state.bag[0].is_some())
        );
        if index == 0 {
            result.hits = seen.skill_hits.clone();
            result.heals = seen.skill_heals.clone();
            result.pulses = seen.poison_hits.clone();
            result.effects = seen.effect_changes.clone();
        }
        result.actions.push(seen.actions.clone());
        result.items.push(*seen.inventory.last().unwrap());
    }
    writeln!(
        report,
        "{} equipped attempts, {} heals, {} poison pulses and {} effect changes\nMaximum length-prefixed payload per client: {maximum:.0} B/s",
        result.armed_attempts.len(), result.heals.len(), result.pulses.len(), result.effects.len()
    )
    .unwrap();
    assert!(
        maximum < 10_000.0,
        "length-prefixed payload reached {maximum} B/s"
    );
    (result, report)
}

#[test]
fn cast_crowd_trace_reports_traffic_and_matching_authoritative_results() {
    let (direct, direct_report) = run_cast_trace("cast-trace-direct", None);
    let (conditioned, conditioned_report) =
        run_cast_trace("cast-trace-conditioned", Some(fight_conditions()));
    assert_eq!(conditioned, direct);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/end-to-end");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("cast-traffic.txt"),
        format!("{direct_report}\n{conditioned_report}"),
    )
    .unwrap();
}

#[derive(Debug, PartialEq, Eq)]
struct MeleeTrace {
    attempts: Vec<rol_bot::MeleeAttempt>,
    deaths: Vec<(u64, u64)>,
    drops: Vec<u64>,
    applied: Vec<(u64, CommandOutcome)>,
}

fn run_melee_trace(
    name: &str,
    conditions: Option<rol_protocol::Conditions>,
) -> (MeleeTrace, String) {
    use rol_protocol::MeleeOutcome;
    use std::fmt::Write as _;

    let test = TestServer::start_wide(name, |config| {
        config.test_profiles = (0..CROWD_PLAYERS)
            .step_by(2)
            .map(|index| format!("bot{index}=Mobility"))
            .collect();
    });
    let bots = trace_bots(&test, conditions);
    let monsters = place_trace_actors(&test, &bots, |_| 1);
    let initial: Vec<_> = bots.iter().map(|bot| bot.traffic().1).collect();
    let first_tick = test.server.tick();
    let tagged = first_tick + 9;
    for (bot, target) in bots.iter().zip(monsters) {
        send_action(&test, bot, tagged, 1, Action::Attack { target });
    }
    run_crowd(&test, &bots, TRACE_TICKS as u32);
    assert_eq!(test.server.tick(), first_tick + TRACE_TICKS);

    let seconds = TICK.as_secs_f64() * TRACE_TICKS as f64;
    let mut report = format!(
        "{name}: {CROWD_PLAYERS} players, {CROWD_PLAYERS} monsters, {seconds:.0} s
"
    );
    let mut peak = 0.0_f64;
    let mut applied = Vec::new();
    let mut expected = None;
    for (bot, before) in bots.iter().zip(initial) {
        let seen = bot.observed();
        assert!(!seen.closed);
        assert_eq!(
            seen.actions,
            [(1, CommandOutcome::Applied { tick: tagged })]
        );
        let mut counts = [0; 3];
        for attempt in &seen.melee_attempts {
            counts[match attempt.outcome {
                MeleeOutcome::Miss => 0,
                MeleeOutcome::Hit { .. } => 1,
                MeleeOutcome::Critical { .. } => 2,
            }] += 1;
        }
        let [misses, hits, criticals] = counts;
        assert!(counts.iter().all(|&count| count > 0), "{counts:?}");
        let rate = (bot.traffic().1 - before) as f64 / seconds;
        peak = peak.max(rate);
        writeln!(
            report,
            "{}: {rate:.0} B/s, {} attempts ({misses} missed, {hits} hits, {criticals} critical)",
            bot.name(),
            counts.into_iter().sum::<usize>()
        )
        .unwrap();
        applied.extend(seen.actions.iter().copied());
        let trace = (
            seen.melee_attempts.clone(),
            seen.deaths.clone(),
            seen.drops.keys().copied().collect(),
        );
        if let Some(expected) = &expected {
            assert_eq!(&trace, expected, "same authority in each client's view");
        } else {
            expected = Some(trace);
        }
    }
    let (attempts, deaths, drops) = expected.unwrap();
    writeln!(
        report,
        "Maximum length-prefixed payload per client: {peak:.0} B/s"
    )
    .unwrap();
    assert!(peak <= 10_000.0, "{report}");
    (
        MeleeTrace {
            attempts,
            deaths,
            drops,
            applied,
        },
        report,
    )
}

#[test]
fn melee_crowd_trace_reports_traffic_and_matching_authoritative_outcomes() {
    let (direct, direct_report) = run_melee_trace("melee-direct", None);
    let (conditioned, conditioned_report) =
        run_melee_trace("melee-conditioned", Some(fight_conditions()));
    assert_eq!(conditioned, direct);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/end-to-end");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("melee-traffic.txt"),
        format!(
            "{direct_report}
{conditioned_report}"
        ),
    )
    .unwrap();
}

#[test]
fn progression_and_hand_share_revisions_and_only_vitality_is_public() {
    use rol_protocol::Attribute;

    let test = TestServer::start_wide("progression", |config| {
        config.game_masters = vec!["owner".into(), "observer".into()];
        config.test_profiles = vec!["owner=Mobility".into()];
    });
    let owner = test.join("owner");
    let observer = test.join("observer");
    let peers = [&owner, &observer];
    test.settle(&peers);
    let id = owner.id();
    let mut request = 1;
    let act = |request: &mut u64, action| {
        let result = wait_action(&test, &owner, &peers, *request, action);
        *request += 1;
        result
    };
    assert_eq!(
        act(&mut request, Action::Promote { class: 2 }),
        CommandOutcome::Refused(CommandRefusal::LevelRequired)
    );
    assert_eq!(
        act(
            &mut request,
            Action::Allocate {
                attribute: Attribute::Dexterity
            }
        ),
        CommandOutcome::Refused(CommandRefusal::NoAttributePoints)
    );
    assert_eq!(owner.observed().inventory.len(), 1);
    let kill = |request: &mut u64| {
        let answer = console(&test, "spawn 2 10 13");
        let target = answer.split_whitespace().nth(2).unwrap().parse().unwrap();
        assert!(matches!(
            act(request, Action::Attack { target }),
            CommandOutcome::Applied { .. }
        ));
        test.step_until_seen(&owner, "a progression monster death", |seen| {
            seen.deaths.iter().any(|&(actor, _)| actor == target)
        });
        test.settle(&peers);
        assert!(console(&test, "heal owner").starts_with("healed"));
    };
    kill(&mut request);
    let level_two = owner
        .observed()
        .inventory
        .last()
        .unwrap()
        .progression
        .unwrap();
    assert_eq!(
        (
            level_two.level,
            level_two.attribute_points,
            level_two.skill_points
        ),
        (2, 2, 1)
    );
    assert!(matches!(
        act(&mut request, Action::Promote { class: 2 }),
        CommandOutcome::Applied { .. }
    ));
    assert_eq!(observer.observed().maximum_health[&id], 111);
    let weapon_drop = *owner.observed().equipment_drops.keys().next().unwrap();
    assert!(matches!(
        act(&mut request, Action::PickUp { drop: weapon_drop }),
        CommandOutcome::Applied { .. }
    ));
    let picked_up = *owner.observed().inventory.last().unwrap();
    let blade = picked_up.bag[0]
        .and_then(rol_protocol::BagEntry::equipment)
        .unwrap();
    let tick = test.server.tick() + 2;
    send_action(
        &test,
        &owner,
        tick,
        request,
        Action::Equip {
            item: blade.instance,
        },
    );
    send_action(
        &test,
        &owner,
        tick,
        request + 1,
        Action::Allocate {
            attribute: Attribute::Dexterity,
        },
    );
    let allocated = request + 1;
    request += 2;
    test.settle(&peers);
    test.step_until_seen(&owner, "same-tick allocation reply", |seen| {
        seen.actions
            .contains(&(allocated, CommandOutcome::Applied { tick }))
    });
    test.settle(&peers);
    let owner_view = owner.observed();
    let equipped = owner_view.inventory[owner_view.inventory.len() - 2];
    let improved = *owner_view.inventory.last().unwrap();
    assert_eq!(
        (equipped.revision, improved.revision),
        (picked_up.revision + 1, picked_up.revision + 2)
    );
    assert_eq!(equipped.main_hand, improved.main_hand);
    assert_eq!((equipped.hand.attack, improved.hand.attack), (16, 17));
    assert_eq!(improved.progression.unwrap().attributes[1], 12);
    assert_eq!(owner_view.walk(id).unwrap().speed, 5.4);
    drop(owner_view);
    assert_eq!(observer.observed().walk(id).unwrap().speed, 5.4);
    for _ in 0..4 {
        kill(&mut request);
    }
    assert_eq!(
        owner
            .observed()
            .inventory
            .last()
            .unwrap()
            .progression
            .unwrap()
            .level,
        4
    );
    assert!(matches!(
        act(&mut request, Action::Promote { class: 6 }),
        CommandOutcome::Applied { .. }
    ));
    assert_eq!(observer.observed().maximum_health[&id], 125);
    assert_eq!(observer.observed().inventory.len(), 1);
    assert!(observer.observed().progression_cues.is_empty());
    assert!(observer.observed().actions.is_empty());
    teleport(&test, &observer, &peers, 205.0, 205.0);
    teleport(&test, &observer, &peers, SPAWN.x, SPAWN.y);
    assert_eq!(observer.observed().maximum_health[&id], 125);
}

#[test]
fn passive_and_hand_updates_share_every_revision_with_a_conditioned_observer() {
    let test = TestServer::start_wide("passive-book", |config| {
        config.test_profiles = vec!["owner=Mobility".into()];
        config.game_masters = vec!["owner".into(), "fighter".into()];
    });
    let owner = test.join("owner");
    let observer = join_fighter(&test, Some(fight_conditions()));
    let peers = [&owner, &observer];
    test.settle(&peers);
    let observe = |what, condition: &dyn Fn(&Observed) -> bool| {
        test.step_until(what, || {
            test.settle(&peers);
            test.runtime.block_on(observer.pump()).unwrap();
            condition(&observer.observed())
        });
    };
    let id = owner.id();
    let latest = || *owner.observed().inventory.last().unwrap();
    let quick_step = |view: InventoryState| view.progression.unwrap().passives[4].unwrap();
    let mut request = 1;
    let act = |request: &mut u64, action| {
        let result = wait_action(&test, &owner, &peers, *request, action);
        *request += 1;
        assert!(
            matches!(result, CommandOutcome::Applied { .. }),
            "{action:?}: {result:?}"
        );
    };
    let kill = |request: &mut u64| {
        let answer = console(&test, "spawn 2 10 13");
        let target = answer.split_whitespace().nth(2).unwrap().parse().unwrap();
        act(request, Action::Attack { target });
        test.step_until_seen(&owner, "a passive playtest monster death", |seen| {
            seen.deaths.iter().any(|&(actor, _)| actor == target)
        });
        test.settle(&peers);
        assert!(console(&test, "heal owner").starts_with("healed"));
    };
    kill(&mut request);
    act(&mut request, Action::Promote { class: 5 });
    let drop = *owner.observed().equipment_drops.keys().next().unwrap();
    act(&mut request, Action::PickUp { drop });
    let blade = latest().bag[0]
        .and_then(rol_protocol::BagEntry::equipment)
        .unwrap();
    let equip = Action::Equip {
        item: blade.instance,
    };
    let pair = |request: &mut u64, first, second| {
        let before = latest().revision;
        let tick = test.server.tick() + 2;
        let here = owner.observed().walk(id).unwrap().horizontal_at(tick - 1);
        for action in [first, second] {
            send_action(&test, &owner, tick, *request, action);
            *request += 1;
        }
        test.send(
            &owner,
            ClientMessage::WalkTo {
                tick,
                x: here.x + 3.0,
                z: here.y,
            },
        );
        test.settle(&peers);
        test.step_until_seen(&owner, "both passive and equipment results", |seen| {
            seen.actions
                .contains(&(*request - 1, CommandOutcome::Applied { tick }))
        });
        let seen = owner.observed();
        assert!(
            seen.actions
                .contains(&(*request - 2, CommandOutcome::Applied { tick }))
        );
        let revisions = &seen.inventory[seen.inventory.len() - 2..];
        assert_eq!(
            (revisions[0].revision, revisions[1].revision),
            (before + 1, before + 2)
        );
        (tick, revisions[0], revisions[1])
    };
    let (tick, bought, armed) = pair(
        &mut request,
        Action::LearnPassive { skill: 6, rank: 1 },
        equip,
    );
    assert_eq!(
        (
            bought.main_hand,
            quick_step(bought).rank,
            quick_step(bought).active
        ),
        (None, 1, false)
    );
    assert_eq!(
        (
            armed.main_hand,
            quick_step(armed).rank,
            quick_step(armed).active
        ),
        (Some(blade), 1, true)
    );
    assert_eq!(bought.progression.unwrap().speed, 5.2);
    assert_eq!(armed.progression.unwrap().speed, 5.5);
    observe("the faster public walk", &|seen| {
        seen.walk(id)
            .is_some_and(|walk| walk.start.number() == tick && walk.speed == 5.5)
    });
    assert_eq!(owner.observed().walk(id), observer.observed().walk(id));
    let first_walk = observer.observed().walk(id).unwrap();
    let stride = first_walk.horizontal_at(tick).x - first_walk.from.x;
    assert!((stride - 5.5 / 20.0).abs() < 1.0e-5);
    let before = latest();
    assert_eq!(
        wait_action(
            &test,
            &owner,
            &peers,
            request,
            Action::LearnPassive { skill: 6, rank: 1 }
        ),
        CommandOutcome::Refused(CommandRefusal::PassiveAlreadyLearned)
    );
    request += 1;
    assert_eq!(latest(), before);

    teleport(&test, &owner, &peers, SPAWN.x, SPAWN.y);
    for _ in 0..4 {
        kill(&mut request);
    }
    let worn = latest().main_hand.unwrap();
    assert_eq!(worn.instance, blade.instance);
    assert!(worn.condition <= blade.condition);
    act(
        &mut request,
        Action::Unequip {
            item: blade.instance,
        },
    );
    let (tick, equipped, ranked) = pair(
        &mut request,
        equip,
        Action::LearnPassive { skill: 6, rank: 2 },
    );
    assert_eq!((quick_step(equipped).rank, quick_step(ranked).rank), (1, 2));
    assert_eq!(
        (equipped.main_hand, ranked.main_hand),
        (Some(worn), Some(worn))
    );
    assert_eq!(
        (
            equipped.progression.unwrap().speed,
            ranked.progression.unwrap().speed
        ),
        (5.5, 5.8)
    );
    observe("the ranked public walk", &|seen| {
        seen.walk(id)
            .is_some_and(|walk| walk.start.number() == tick && walk.speed == 5.8)
    });
    act(
        &mut request,
        Action::Allocate {
            attribute: rol_protocol::Attribute::Dexterity,
        },
    );
    assert_eq!(latest().progression.unwrap().speed, 6.0);
    assert!(console(&test, "teleport fighter 205 205").starts_with("teleported"));
    observe("owner leaves the observer's area", &|seen| {
        !seen.names.contains_key(&id)
    });
    assert!(console(&test, "teleport fighter 9 13").starts_with("teleported"));
    observe("the current public speed on re-entry", &|seen| {
        seen.walk(id).is_some_and(|walk| walk.speed == 6.0)
    });
    let observer_view = observer.observed();
    assert_eq!(observer_view.inventory.len(), 1);
    assert!(observer_view.actions.is_empty());
    assert!(observer_view.progression_cues.is_empty());
}

fn positioned_monster(test: &TestServer, kind: u16, x: f32, z: f32) -> u64 {
    let answer = console(test, &format!("spawn {kind} {x} {z}"));
    assert!(answer.starts_with("spawned monster"), "{answer}");
    answer.split_whitespace().nth(2).unwrap().parse().unwrap()
}

fn equip_dropped_ranged_weapons(test: &TestServer, bots: &[Bot]) {
    let kinds = |index: usize| 3 + (index % 3) as u16;
    let monsters = place_trace_actors(test, bots, kinds);
    let tick = test.server.tick() + 9;
    for (index, bot) in bots.iter().enumerate() {
        let Point { x, z } = station(index);
        send_action(
            test,
            bot,
            tick,
            1,
            Action::Cast {
                skill: 1,
                at: Point { x: x + 2.0, z },
            },
        );
    }
    run_crowd(test, bots, 18);
    for (bot, target) in bots.iter().zip(monsters) {
        send_action(test, bot, tick + 18, 2, Action::Attack { target });
    }
    run_crowd(test, bots, 262);
    let tick = test.server.tick() + 9;
    for (index, bot) in bots.iter().enumerate() {
        let Point { x, z } = station(index);
        let seen = bot.observed();
        let drop = seen
            .equipment_drops
            .iter()
            .find_map(|(drop, visual)| {
                let at = seen.drops[drop];
                (*visual == kinds(index)
                    && (at.x - (x + 2.8)).abs() < 1.0
                    && (at.z - z).abs() < 1.0)
                    .then_some(*drop)
            })
            .unwrap_or_else(|| panic!("{} has a reserved ranged weapon drop", bot.name()));
        send_action(test, bot, tick, 3, Action::PickUp { drop });
    }
    run_crowd(test, bots, 36);
    let tick = test.server.tick() + 9;
    for (index, bot) in bots.iter().enumerate() {
        let item = bot
            .observed()
            .inventory
            .last()
            .unwrap()
            .bag
            .iter()
            .filter_map(|entry| entry.and_then(rol_protocol::BagEntry::equipment))
            .find(|item| item.definition == kinds(index))
            .unwrap_or_else(|| panic!("{} collected their earned weapon", bot.name()));
        send_action(
            test,
            bot,
            tick,
            4,
            Action::Equip {
                item: item.instance,
            },
        );
    }
    run_crowd(test, bots, 44);
    for (index, bot) in bots.iter().enumerate() {
        let seen = bot.observed();
        assert_eq!(
            seen.inventory.last().unwrap().main_hand.unwrap().definition,
            kinds(index)
        );
    }
}

fn stack_slot(seen: &rol_bot::Observed, definition: u16) -> Option<u8> {
    seen.inventory
        .last()?
        .bag
        .iter()
        .position(|slot| {
            matches!(
                slot, Some(rol_protocol::BagEntry::Stack(stack)) if stack.definition == definition
            )
        })
        .map(|slot| slot as u8)
}

#[test]
fn stacked_inventory_and_consumable_results_over_tcp() {
    let test = TestServer::start_wide("stacked-inventory", |_| {});
    let bots = [test.join("drinker"), test.join("witness")];
    let [owner, observer] = &bots;
    let peers = [owner, observer];
    let player = owner.id();
    let target = positioned_monster(&test, 1, 11.0, 13.0);
    assert!(matches!(
        wait_action(&test, owner, &peers, 1, Action::Attack { target }),
        CommandOutcome::Applied { .. }
    ));
    run_crowd(&test, &bots, 220);
    for (request, definition) in [(2, 6), (3, 8)] {
        let drop = nearby_stack(&owner.observed(), definition, Point { x: 9.0, z: 13.0 });
        assert_eq!(
            wait_action(&test, observer, &peers, request, Action::PickUp { drop }),
            CommandOutcome::Refused(CommandRefusal::NotDropOwner),
        );
        assert!(matches!(
            wait_action(&test, owner, &peers, request, Action::PickUp { drop }),
            CommandOutcome::Applied { .. }
        ));
    }
    let old_health = owner.observed().health[&player];
    let medicine = stack_slot(&owner.observed(), 6).unwrap();
    assert!(matches!(
        wait_action(
            &test,
            owner,
            &peers,
            4,
            Action::UseConsumable {
                slot: medicine,
                definition: 6
            }
        ),
        CommandOutcome::Applied { .. },
    ));
    let recovered_health = owner.observed().health[&player];
    assert!(recovered_health > old_health);
    let state = *owner.observed().inventory.last().unwrap();
    let Some(rol_protocol::BagEntry::Stack(stack)) = state.bag[usize::from(medicine)] else {
        panic!("one medicine remains")
    };
    assert_eq!(stack.quantity, 1);
    assert!(stack.ready > test.server.tick());
    assert_eq!(observer.observed().health[&player], recovered_health);
    assert_eq!(observer.observed().inventory.len(), 1);
    assert!(matches!(
        wait_action(
            &test,
            owner,
            &peers,
            5,
            Action::UseConsumable {
                slot: 250,
                definition: 6
            }
        ),
        CommandOutcome::Refused(CommandRefusal::StaleBagEntry),
    ));
    assert_eq!(*owner.observed().inventory.last().unwrap(), state);
}

fn nearby_stack(seen: &rol_bot::Observed, definition: u16, center: Point) -> u64 {
    seen.stack_drops
        .iter()
        .find_map(|(&drop, &(id, _))| {
            let at = seen.drops[&drop];
            (id == definition && (at.x - center.x).abs() <= 3.0 && (at.z - center.z).abs() <= 2.0)
                .then_some(drop)
        })
        .expect("the monster dropped the expected stack")
}

fn load_dropped_ammunition(test: &TestServer, bots: &[Bot]) {
    let tick = test.server.tick() + 9;
    for (index, bot) in bots.iter().enumerate() {
        let drop = nearby_stack(&bot.observed(), 11 + (index % 3) as u16, station(index));
        send_action(test, bot, tick, 5, Action::PickUp { drop });
    }
    run_crowd(test, bots, 30);
    let tick = test.server.tick() + 9;
    for (index, bot) in bots.iter().enumerate() {
        let definition = 11 + (index % 3) as u16;
        let slot = stack_slot(&bot.observed(), definition).unwrap();
        send_action(
            test,
            bot,
            tick,
            6,
            Action::LoadAmmunition { slot, definition },
        );
    }
    run_crowd(test, bots, 16);
}

fn fill_ranged_trace_bags(test: &TestServer, bots: &[Bot]) {
    let tick = test.server.tick() + 9;
    for (index, bot) in bots.iter().enumerate() {
        let drop = nearby_stack(&bot.observed(), 14, station(index));
        send_action(test, bot, tick, 7, Action::PickUp { drop });
    }
    run_crowd(test, bots, 30);
    for (index, bot) in bots.iter().enumerate() {
        let seen = bot.observed();
        let state = seen.inventory.last().unwrap();
        assert!(state.bag.iter().all(Option::is_some));
        assert_eq!(
            state.loaded[usize::from(index % 3 == 2)].unwrap().quantity,
            24
        );
    }
}

#[test]
fn both_origins_can_pick_up_and_equip_every_ranged_weapon() {
    let test = TestServer::start_wide("ranged-pickup", |config| {
        config.test_profiles = (3..6).map(|index| format!("bot{index}=Mobility")).collect();
    });
    let bots: Vec<_> = (0..6)
        .map(|index| test.join(&format!("bot{index}")))
        .collect();
    equip_dropped_ranged_weapons(&test, &bots);
    for (bot, attack) in bots.iter().zip([15, 17, 21, 16, 18, 20]) {
        assert_eq!(bot.observed().inventory.last().unwrap().hand.attack, attack);
    }
    load_dropped_ammunition(&test, &bots);
    for (bot, attack) in bots.iter().zip([15, 19, 22, 16, 21, 22]) {
        assert_eq!(bot.observed().inventory.last().unwrap().hand.attack, attack);
    }
}

#[test]
fn projectile_protocol_round_trips_and_respects_viewers() {
    use rol_protocol::{MeleeOutcome, ProjectileResult};
    let test = TestServer::start_on(
        "ranged-audience",
        TestRegion {
            extent: rol_world::CellRect::new(rol_world::CellCoord::new(0, 0), 7, 7),
            ..TestRegion::small()
        },
        |x, _| if x == 32.0 { 4.0 } else { 0.0 },
        false,
        |_| {},
    );
    let bots = [
        test.join("shooter"),
        test.join("observer"),
        test.join("outside"),
    ];
    let [shooter, observer, outside] = &bots;
    assert!(console(&test, "teleport outside 214 13").starts_with("teleported"));
    let source = positioned_monster(&test, 3, 11.0, 13.0);
    let peers: Vec<_> = bots.iter().collect();
    assert!(matches!(
        wait_action(&test, shooter, &peers, 1, Action::Attack { target: source }),
        CommandOutcome::Applied { .. }
    ));
    run_crowd(&test, &bots, 240);
    let drop = shooter
        .observed()
        .equipment_drops
        .iter()
        .find_map(|(&id, &visual)| (visual == 3).then_some(id))
        .unwrap();
    wait_action(&test, shooter, &peers, 2, Action::PickUp { drop });
    run_crowd(&test, &bots, 20);
    let item = shooter.observed().inventory.last().unwrap().bag[0]
        .and_then(rol_protocol::BagEntry::equipment)
        .unwrap();
    wait_action(
        &test,
        shooter,
        &peers,
        3,
        Action::Equip {
            item: item.instance,
        },
    );
    let drop = nearby_stack(&shooter.observed(), 11, Point { x: 9.0, z: 13.0 });
    wait_action(&test, shooter, &peers, 9, Action::PickUp { drop });
    let slot = stack_slot(&shooter.observed(), 11).unwrap();
    assert!(matches!(
        wait_action(
            &test,
            shooter,
            &peers,
            10,
            Action::LoadAmmunition {
                slot,
                definition: 11
            }
        ),
        CommandOutcome::Applied { .. },
    ));
    assert!(console(&test, "teleport shooter 28 13").starts_with("teleported"));
    let blocked = positioned_monster(&test, 1, 35.0, 13.0);
    wait_action(
        &test,
        shooter,
        &peers,
        4,
        Action::Attack { target: blocked },
    );
    run_crowd(&test, &bots, 4);
    assert_eq!(shooter.observed().ranged_blocks.len(), 1);
    assert_eq!(shooter.observed().ranged_blocks[0].0, blocked);
    assert!(observer.observed().ranged_blocks.is_empty());
    assert!(shooter.observed().projectile_launches.is_empty());
    assert!(console(&test, "teleport shooter 34 13").starts_with("teleported"));
    wait_action(
        &test,
        shooter,
        &peers,
        5,
        Action::Attack { target: blocked },
    );
    run_crowd(&test, &bots, 12);
    let own = shooter.observed().clone();
    let witness = observer.observed().clone();
    assert_eq!(own.projectile_launches, witness.projectile_launches);
    assert_eq!(own.projectile_ends, witness.projectile_ends);
    assert_eq!(own.projectile_launches.len(), 1);
    let shot = own.projectile_launches[0];
    assert_eq!(
        (shot.attacker, shot.defender, shot.visual),
        (own.player, blocked, 3)
    );
    assert_eq!(own.projectile_ends[0].id, shot.id);
    assert_eq!(own.projectile_ends[0].tick, shot.due);
    assert!(matches!(
        own.projectile_ends[0].result,
        ProjectileResult::Attack(
            MeleeOutcome::Miss | MeleeOutcome::Hit { .. } | MeleeOutcome::Critical { .. }
        )
    ));
    assert!(
        witness.inventory.is_empty() || witness.inventory.iter().all(|bag| bag.main_hand.is_none())
    );
    assert!(outside.observed().projectile_launches.is_empty());
    assert!(outside.observed().projectile_ends.is_empty());

    assert!(console(&test, "teleport shooter 33 20").starts_with("teleported"));
    let distant = positioned_monster(&test, 1, 42.0, 20.0);
    wait_action(
        &test,
        shooter,
        &peers,
        6,
        Action::Attack { target: distant },
    );
    test.step_until("the release for a target nine meters away", || {
        test.settle(&peers);
        shooter
            .observed()
            .projectile_launches
            .iter()
            .any(|shot| shot.defender == distant)
    });
    let id = shooter
        .observed()
        .projectile_launches
        .iter()
        .find(|shot| shot.defender == distant)
        .unwrap()
        .id;
    assert!(
        observer
            .observed()
            .projectile_launches
            .iter()
            .any(|shot| shot.id == id)
    );
    let gone = test
        .server
        .console(parse("teleport observer 214 13").unwrap().unwrap());
    let came = test
        .server
        .console(parse("teleport outside 37 13").unwrap().unwrap());
    test.step();
    assert!(
        gone.recv_timeout(DEADLINE)
            .unwrap()
            .starts_with("teleported")
    );
    assert!(
        came.recv_timeout(DEADLINE)
            .unwrap()
            .starts_with("teleported")
    );
    run_crowd(&test, &bots, 12);
    assert!(
        !observer
            .observed()
            .projectile_ends
            .iter()
            .any(|shot| shot.id == id)
    );
    assert!(
        !outside
            .observed()
            .projectile_launches
            .iter()
            .any(|shot| shot.id == id)
    );
    assert!(
        outside
            .observed()
            .projectile_ends
            .iter()
            .any(|shot| shot.id == id)
    );
    assert!(shooter.observed().bytes_by_kind["ammunition"] > 0);
    assert!(!observer.observed().bytes_by_kind.contains_key("ammunition"));
    assert!(!outside.observed().bytes_by_kind.contains_key("ammunition"));
}

#[derive(Debug, PartialEq)]
struct RangedTrace {
    launches: Vec<rol_protocol::ProjectileLaunch>,
    ends: Vec<rol_protocol::ProjectileEnd>,
    actions: Vec<Vec<(u64, CommandOutcome)>>,
    inventory: Vec<InventoryState>,
}

fn heal_ranged_bots(test: &TestServer, bots: &[Bot]) {
    let replies: Vec<_> = bots
        .iter()
        .map(|bot| {
            test.server
                .console(parse(&format!("heal {}", bot.name())).unwrap().unwrap())
        })
        .collect();
    test.step();
    for reply in replies {
        let answer = reply.recv_timeout(DEADLINE).unwrap();
        assert!(answer.starts_with("healed"), "{answer}");
    }
}

fn run_ranged_trace(
    name: &str,
    conditions: Option<rol_protocol::Conditions>,
) -> (RangedTrace, String) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/tables");
    let tables = rol_data::Tables::read_with(TICK, |file| {
        if file == "items.ron" {
            return std::fs::read_to_string(root.join(file)).map(|items| {
                items.replace("maximum: 24, wear_chance: 5000", "maximum: 100, wear_chance: 10000")
                    .into_bytes()
            });
        }
        let fixture = match file {
            "spawns.ron" => "(version: 1, data: [])",
            "drops.ron" => "(version: 3, data: [
                (id:1, coins_min:1, coins_max:5, item:Some(2)),
                (id:2, coins_min:1, coins_max:5, item:Some(1)),
                (id:3, coins_min:1, coins_max:5, item:Some(3), supplies:[(definition:11, quantity:24),(definition:14, quantity:16)]),
                (id:4, coins_min:1, coins_max:5, item:Some(4), supplies:[(definition:12, quantity:24),(definition:14, quantity:16)]),
                (id:5, coins_min:1, coins_max:5, item:Some(5), supplies:[(definition:13, quantity:24),(definition:14, quantity:16)]),
            ])",
            "supplies.ron" => "(version: 2, data: [
                (id:11, name:\"item-reed-arrow\", limit:999, kind:Ammunition(category:Arrow, quality:0)),
                (id:12, name:\"item-iron-tip-arrow\", limit:999, kind:Ammunition(category:Arrow, quality:0)),
                (id:13, name:\"item-clay-shell\", limit:999, kind:Ammunition(category:Shell, quality:0)),
                (id:14, name:\"item-resin\", limit:1, kind:Material),
            ])",
            _ => return std::fs::read(root.join(file)),
        };
        Ok(fixture.as_bytes().to_vec())
    }).unwrap();
    let test = TestServer::start_on_with_tables(
        name,
        TestRegion::wide(),
        |_, _| 0.0,
        false,
        |config| {
            config.limits.messages_per_second = 100_000;
            config.limits.message_burst = 100_000;
        },
        Some(tables),
    );
    let bots = trace_bots(&test, conditions);
    equip_dropped_ranged_weapons(&test, &bots);
    load_dropped_ammunition(&test, &bots);
    fill_ranged_trace_bags(&test, &bots);
    heal_ranged_bots(&test, &bots);
    let mut targets = place_trace_actors(&test, &bots, |_| 1);
    let start = test.server.tick();
    let baseline: Vec<_> = bots.iter().map(|bot| bot.traffic().1).collect();
    let private_bytes = |bot: &Bot| {
        let seen = bot.observed();
        seen.bytes_by_kind.get("ammunition").copied().unwrap_or(0)
            + seen
                .bytes_by_kind
                .get("equipment wear")
                .copied()
                .unwrap_or(0)
    };
    let private_baseline: Vec<_> = bots.iter().map(private_bytes).collect();
    let rounds_before: Vec<_> = bots
        .iter()
        .map(|bot| {
            let seen = bot.observed();
            let state = seen.inventory.last().unwrap();
            (loaded_rounds(state), state.main_hand.unwrap().condition)
        })
        .collect();
    for wave in 0..4 {
        if wave != 0 {
            heal_ranged_bots(&test, &bots);
            targets = place_trace_actors(&test, &bots, |_| 1);
        }
        let tagged = test.server.tick() + 9;
        for (bot, &target) in bots.iter().zip(&targets) {
            send_action(&test, bot, tagged, 10 + wave, Action::Attack { target });
        }
        let remaining = start + (wave + 1) * 100 - test.server.tick();
        run_crowd(&test, &bots, remaining as u32);
    }
    assert_eq!(test.server.tick(), start + TRACE_TICKS);
    let peak = bots
        .iter()
        .zip(baseline)
        .map(|(bot, bytes)| bot.traffic().1 - bytes)
        .max()
        .unwrap();
    let peak_private = bots
        .iter()
        .zip(private_baseline)
        .map(|(bot, before)| private_bytes(bot) - before)
        .max()
        .unwrap();
    let per_second = peak as f64 / (TRACE_TICKS as f64 * TICK.as_secs_f64());
    assert!(per_second <= 10_000.0, "{name} reached {per_second:.0} B/s");
    // Stop auto-attacks on the first tick after measurement so draining the link
    // delivers the final inventory without spending more rounds.
    let stops: Vec<_> = bots
        .iter()
        .enumerate()
        .map(|(index, bot)| {
            let Point { x, z } = station(index);
            test.server
                .console(rol_infrastructure::console::ConsoleCommand::Teleport {
                    name: bot.name().to_owned(),
                    x,
                    z,
                })
        })
        .collect();
    run_crowd(&test, &bots, 16);
    for stop in stops {
        assert!(
            stop.recv_timeout(DEADLINE)
                .unwrap()
                .starts_with("teleported")
        );
    }
    let seen = bots[0].observed().clone();
    let launches: Vec<_> = seen
        .projectile_launches
        .iter()
        .copied()
        .filter(|shot| shot.release <= start + TRACE_TICKS)
        .collect();
    let ends: Vec<_> = seen
        .projectile_ends
        .iter()
        .copied()
        .filter(|shot| shot.tick <= start + TRACE_TICKS)
        .collect();
    assert_eq!(launches.len(), 1_539);
    assert_eq!(ends.len(), launches.len());
    let inventory = bots
        .iter()
        .zip(rounds_before)
        .map(|(bot, (before, condition))| {
            let seen = bot.observed();
            let releases = seen
                .projectile_launches
                .iter()
                .filter(|shot| shot.attacker == seen.player)
                .count();
            let state = *seen.inventory.last().unwrap();
            let remaining = loaded_rounds(&state);
            assert!(remaining > 0, "{} ran out of ammunition", bot.name());
            assert_eq!(
                usize::from(before),
                usize::from(remaining) + releases,
                "{}",
                bot.name()
            );
            assert_eq!(
                usize::from(state.main_hand.unwrap().condition) + releases,
                usize::from(condition),
                "{} equipment wear matches release count",
                bot.name()
            );
            state
        })
        .collect();
    let actions = bots
        .iter()
        .map(|bot| {
            bot.observed()
                .actions
                .iter()
                .copied()
                .filter(|(request, _)| (10..14).contains(request))
                .collect()
        })
        .collect();
    let report = format!(
        "{name}: {} launches, {} terminal results, {per_second:.0} B/s peak average length-prefixed payload over 20 s (milestone 25: 9,843 B/s), peak combined ammunition and wear delta payload {peak_private} B per client",
        launches.len(),
        ends.len()
    );
    (
        RangedTrace {
            launches,
            ends,
            actions,
            inventory,
        },
        report,
    )
}

fn loaded_rounds(inventory: &InventoryState) -> u16 {
    inventory
        .loaded
        .iter()
        .flatten()
        .map(|stack| stack.quantity)
        .sum()
}

#[test]
fn equipment_wear_preserves_the_ranged_trace_budget() {
    let (direct, report) = run_ranged_trace("ranged-direct", None);
    let (conditioned, conditioned_report) =
        run_ranged_trace("ranged-conditioned", Some(fight_conditions()));
    assert_eq!(conditioned, direct);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/end-to-end");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("ranged-traffic.txt"),
        format!("{report}\n{conditioned_report}\n"),
    )
    .unwrap();
}

fn run_equipment_degree_loop(
    name: &str,
    conditions: Option<rol_protocol::Conditions>,
    alternate: bool,
) -> InventoryState {
    use rol_protocol::{EquipmentAction, EquipmentOutcome, SocketState};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/tables");
    let tables = rol_data::Tables::read_with(TICK, |file| {
        if file == "spawns.ron" {
            return Ok(b"(version: 1, data: [])".to_vec());
        }
        std::fs::read_to_string(root.join(file)).map(|data| {
            let data = match file {
                "items.ron" => data
                    .replace("wear_chance: 5000", "wear_chance: 10000")
                    .replace("chance: 8500", "chance: 0"),
                "drops.ron" => data
                    .replace(
                        "Some((18, 24))",
                        if alternate {
                            "Some((2, 2))"
                        } else {
                            "Some((1, 1))"
                        },
                    )
                    .replace("socket_chance: 5000", "socket_chance: 10000")
                    .replace("definition: 15, quantity: 1", "definition: 15, quantity: 2")
                    .replace("coins_min: 1", "coins_min: 5"),
                "supplies.ron" if alternate => data
                    .replace("hit: 2, families:", "hit: 4, families:")
                    .replace("bow: true,", "bow: false,"),
                _ => data,
            };
            let data = if alternate && file == "items.ron" {
                data.replace("maximum: 24", "maximum: 30")
                    .replace("wear_loss: 1", "wear_loss: 2")
                    .replace("repair_rate: (1, 6)", "repair_rate: (1, 10)")
                    .replace("chance: 0, downgrade: 1", "chance: 0, downgrade: 0")
            } else {
                data
            };
            data.into_bytes()
        })
    })
    .unwrap();
    let test = TestServer::start_on_with_tables(
        name,
        TestRegion::wide(),
        |_, _| 0.0,
        false,
        |config| {
            // The manual clock accelerates play and its pings beyond the real-time limiter.
            config.limits.messages_per_second = 100_000;
            config.limits.message_burst = 100_000;
        },
        Some(tables),
    );
    let bots = [join_fighter(&test, conditions), test.join("witness")];
    let [owner, observer] = &bots;
    let wait = |reason: &str, predicate: &dyn Fn(&rol_bot::Observed) -> bool| {
        for _ in 0..600 {
            if predicate(&owner.observed()) {
                return;
            }
            run_crowd(&test, &bots, 1);
        }
        panic!("timed out waiting for {reason}");
    };
    let mut request = 0;
    let mut act = |action| {
        request += 1;
        send_action(&test, owner, test.server.tick() + 9, request, action);
        wait("the equipment action", &|seen| {
            seen.actions.iter().any(|(id, _)| *id == request)
        });
        owner
            .observed()
            .actions
            .iter()
            .find(|(id, _)| *id == request)
            .unwrap()
            .1
    };

    for kind in [1, 3, 4] {
        let target = positioned_monster(&test, kind, 11.0, 13.0);
        assert!(matches!(
            act(Action::Attack { target }),
            CommandOutcome::Applied { .. }
        ));
        wait("equipment encounter kill", &|seen| {
            seen.deaths.iter().any(|(id, _)| *id == target)
        });
        run_crowd(&test, &bots, 4);
        let loot = {
            let seen = owner.observed();
            match kind {
                1 => seen
                    .equipment_drops
                    .iter()
                    .find_map(|(id, visual)| (*visual == 1).then_some(*id))
                    .unwrap(),
                3 => nearby_stack(&seen, 14, Point { x: 11.0, z: 13.0 }),
                _ => nearby_stack(&seen, 15, Point { x: 11.0, z: 13.0 }),
            }
        };
        assert!(matches!(
            act(Action::PickUp { drop: loot }),
            CommandOutcome::Applied { .. }
        ));
        assert!(console(&test, "heal fighter").starts_with("healed"));
    }
    let coin_drop = {
        let seen = owner.observed();
        *seen
            .drops
            .keys()
            .find(|id| !seen.equipment_drops.contains_key(id) && !seen.stack_drops.contains_key(id))
            .unwrap()
    };
    assert!(matches!(
        act(Action::PickUp { drop: coin_drop }),
        CommandOutcome::Applied { .. }
    ));

    let item = owner
        .observed()
        .inventory
        .last()
        .unwrap()
        .bag
        .iter()
        .flatten()
        .find_map(|entry| entry.equipment())
        .unwrap()
        .instance;
    let gem = stack_slot(&owner.observed(), 15).unwrap();
    let bow_drop = owner
        .observed()
        .equipment_drops
        .iter()
        .find_map(|(id, visual)| (*visual == 3).then_some(*id))
        .unwrap();
    assert!(matches!(
        act(Action::PickUp { drop: bow_drop }),
        CommandOutcome::Applied { .. }
    ));
    let before = *owner.observed().inventory.last().unwrap();
    let bow = before
        .bag
        .iter()
        .flatten()
        .filter_map(|entry| entry.equipment())
        .find(|item| item.definition == 3)
        .unwrap();
    let bow_result = act(Action::ModifyEquipment {
        item: bow.instance,
        action: EquipmentAction::Socket {
            slot: gem,
            definition: 15,
        },
    });
    if alternate {
        assert_eq!(
            bow_result,
            CommandOutcome::Refused(CommandRefusal::IncompatibleGem)
        );
        assert_eq!(*owner.observed().inventory.last().unwrap(), before);
    } else {
        assert!(matches!(
            bow_result,
            CommandOutcome::Equipment {
                outcome: EquipmentOutcome::Socketed,
                ..
            }
        ));
    }
    let socket = Action::ModifyEquipment {
        item,
        action: EquipmentAction::Socket {
            slot: gem,
            definition: 15,
        },
    };
    assert!(matches!(
        act(socket),
        CommandOutcome::Equipment {
            outcome: EquipmentOutcome::Socketed,
            ..
        }
    ));
    assert!(matches!(
        act(Action::ModifyEquipment {
            item,
            action: EquipmentAction::Refine { grade: 0 }
        }),
        CommandOutcome::Equipment {
            outcome: EquipmentOutcome::Refined,
            ..
        }
    ));
    assert!(matches!(
        act(Action::ModifyEquipment {
            item,
            action: EquipmentAction::Refine { grade: 1 }
        }),
        CommandOutcome::Equipment {
            outcome: EquipmentOutcome::RefinementFailed,
            ..
        }
    ));
    assert!(matches!(
        act(Action::Equip { item }),
        CommandOutcome::Applied { .. }
    ));
    let equipped = owner
        .observed()
        .inventory
        .last()
        .unwrap()
        .main_hand
        .unwrap();
    assert_eq!(
        (equipped.condition, equipped.grade, equipped.socket),
        if alternate {
            (2, 1, SocketState::Filled(15))
        } else {
            (1, 0, SocketState::Filled(15))
        }
    );

    let target = positioned_monster(&test, 1, 11.0, 13.0);
    assert!(matches!(
        act(Action::Attack { target }),
        CommandOutcome::Applied { .. }
    ));
    wait("the last strike breaks the weapon", &|seen| {
        seen.inventory
            .last()
            .and_then(|state| state.main_hand)
            .is_some_and(|item| item.condition == 0)
    });
    run_crowd(&test, &bots, 8);
    assert!(observer.observed().melee_attempts.iter().any(|attempt| {
        attempt.attacker == owner.id()
            && attempt.defender == target
            && attempt.presentation.visual == Some(1)
    }));
    assert_eq!(observer.observed().inventory.len(), 1);
    assert_eq!(
        act(Action::Attack { target }),
        CommandOutcome::Refused(CommandRefusal::BrokenWeapon)
    );
    let quote = if alternate { 3 } else { 4 };
    assert!(matches!(
        act(Action::ModifyEquipment {
            item,
            action: EquipmentAction::Repair { quote }
        }),
        CommandOutcome::Equipment {
            outcome: EquipmentOutcome::Repaired,
            ..
        }
    ));
    let result = *owner.observed().inventory.last().unwrap();
    let restored = result.main_hand.unwrap();
    assert_eq!(
        (restored.instance, restored.condition, restored.socket),
        (
            item,
            if alternate { 30 } else { 24 },
            SocketState::Filled(15)
        )
    );
    assert_eq!(result.wallet, Some(5 - quote));
    result
}

#[test]
fn equipment_degree_loop_over_tcp() {
    let direct = run_equipment_degree_loop("degree-tcp", None, false);
    assert_eq!(
        direct,
        run_equipment_degree_loop("degree-replay", Some(fight_conditions()), false)
    );
    let alternate = run_equipment_degree_loop("degree-alternate-tables", None, true);
    assert_eq!(
        alternate.progression.unwrap().hit,
        direct.progression.unwrap().hit + 2
    );
    assert_eq!(alternate.hand.attack, direct.hand.attack + 2);
}
