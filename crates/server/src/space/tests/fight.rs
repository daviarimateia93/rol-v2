use super::*;

fn spawn_near(
    space: &mut Space<Heightmap>,
    center: Vec2,
    notice: Option<f32>,
    health: u32,
) -> MonsterId {
    let id = MonsterId::new(space.next_id);
    let mut factory = test_monster();
    factory.center = center;
    factory.radius = 0.1;
    factory.notice_distance = notice;
    factory.combat.health = health;
    space.populate_monsters([(factory, 1)], 11).unwrap();
    id
}

fn step_until(
    space: &mut Space<Heightmap>,
    ticks: usize,
    condition: impl Fn(&Space<Heightmap>) -> bool,
) {
    for _ in 0..ticks {
        if condition(space) {
            return;
        }
        space.step();
    }
    assert!(condition(space), "condition unmet at {:?}", space.tick());
}

#[test]
fn a_miss_spends_the_attempt_without_starting_retaliation_or_contributing_damage() {
    let mut space = space(2);
    let attributes = PrimaryAttributes {
        strength: 12,
        dexterity: 9,
        concentration: 9,
        sense: 10,
        ..PrimaryAttributes::default()
    };
    let player = space
        .enter_with_profile(
            "fighter",
            Some(PlayerProfile {
                attributes,
                combat: CombatProfile {
                    melee: attributes.melee(10),
                    ..combat(100)
                },
            }),
        )
        .unwrap();
    space.populate_monsters([], 338).unwrap();
    let monster = space
        .spawn_monster(
            MonsterFactory {
                combat: CombatProfile {
                    radius: 0.25,
                    interval_ticks: 30,
                    melee: MeleeStats {
                        attack: 10,
                        defence: 6,
                        hit: 10,
                        dodge: 10,
                        critical_chance: 0,
                        variance: [-1, 2],
                    },
                    ..combat(60)
                },
                ..test_monster()
            },
            SPAWN + Vec2::X,
        )
        .unwrap();
    let attacker = ActorId::new(player.number());
    let defender = ActorId::new(monster.number());
    space.attack(player, defender).unwrap();
    space.step();
    assert!(space.take_events().contains(&DomainEvent::Strike {
        attacker,
        defender,
        outcome: MeleeOutcome::Miss,
        presentation: crate::MeleePresentation {
            visual: None,
            interval_ticks: 20
        },
        tick: Tick::new(1),
    }));
    let passive = space.monster(monster).unwrap();
    assert_eq!(passive.health(), 60);
    assert_eq!(passive.melee_target(), None);
    assert_eq!(passive.top_contributor(), None);
    for _ in 2..=20 {
        space.step();
    }
    assert!(
        !space
            .take_events()
            .iter()
            .any(|event| matches!(event, DomainEvent::Strike { .. }))
    );
    space.step();
    assert!(space.take_events().contains(&DomainEvent::Strike {
        attacker,
        defender,
        outcome: MeleeOutcome::Critical {
            damage: 18,
            health: 42
        },
        presentation: crate::MeleePresentation {
            visual: None,
            interval_ticks: 20
        },
        tick: Tick::new(21),
    }));
    let retaliating = space.monster(monster).unwrap();
    assert_eq!(retaliating.melee_target(), Some(player));
    assert_eq!(retaliating.top_contributor(), Some(player));
}

#[test]
fn an_aggressive_monster_notices_a_player() {
    let mut space = space(2);
    let player = entered(&mut space, "fighter");
    let monster = spawn_near(&mut space, SPAWN + Vec2::X * 7.0, Some(8.0), 60);
    space.step();
    assert_eq!(space.monster(monster).unwrap().melee_target(), Some(player));
    step_until(&mut space, 60, |space| {
        space.player(player).unwrap().health() < 100
    });
    assert!(space.take_events().iter().any(|event| matches!(event,
        DomainEvent::Strike { attacker, defender, outcome: MeleeOutcome::Hit { damage: 8..=12, health: 88..=92 }, .. }
            if attacker.number() == monster.number() && defender.number() == player.number()
    )));
}

#[test]
fn a_retaliating_monster_fights_only_when_hit() {
    let mut space = space(2);
    let player = entered(&mut space, "fighter");
    let monster = spawn_near(&mut space, SPAWN + Vec2::X, None, 60);
    for _ in 0..80 {
        space.step();
    }
    assert_eq!(space.monster(monster).unwrap().melee_target(), None);
    assert_eq!(space.player(player).unwrap().health(), 100);
    space
        .attack(player, ActorId::new(monster.number()))
        .unwrap();
    step_until(&mut space, 3, |space| {
        space.player(player).unwrap().health() < 100
    });
}

#[test]
fn a_leashed_monster_returns_home() {
    let mut space = space(2);
    let player = entered(&mut space, "fighter");
    let monster = spawn_near(&mut space, SPAWN, None, 60);
    let target = ActorId::new(monster.number());
    let home = space.monster(monster).unwrap().position();
    space.attack(player, target).unwrap();
    space.step();
    assert!(space.monster(monster).unwrap().health() < 60);
    space.walk_to(player, SPAWN + Vec2::Y * 35.0).unwrap();
    step_until(&mut space, 150, |space| {
        !space.monster(monster).unwrap().is_vulnerable()
    });
    let health = space.monster(monster).unwrap().health();
    let returning = space.monster(monster).unwrap().position();
    space.teleport(player, horizontal(returning)).unwrap();
    space.attack(player, target).unwrap();
    space.step();
    assert_eq!(space.monster(monster).unwrap().health(), health);
    space.cancel_approach(player).unwrap();
    step_until(&mut space, 400, |space| {
        space.monster(monster).unwrap().is_vulnerable()
    });
    assert_eq!(space.monster(monster).unwrap().position(), home);
    assert_eq!(space.monster(monster).unwrap().health(), 60);
    assert!(space.take_events().contains(&DomainEvent::HealthRestored {
        actor: target,
        health: 60,
        tick: space.tick(),
    }));
}

#[test]
fn a_dead_player_respawns() {
    let mut space = space(2);
    let player = entered(&mut space, "fighter");
    let spot = SPAWN + Vec2::Y * 10.0;
    space.teleport(player, spot).unwrap();
    let monster = spawn_near(&mut space, spot + Vec2::X, None, 200);
    let target = ActorId::new(monster.number());
    space.attack(player, target).unwrap();
    step_until(&mut space, 300, |space| {
        space.player(player).unwrap().health() == 0
    });
    let death = space.tick();
    assert_eq!(space.attack(player, target), Err(AttackDenial::Dead));
    assert_eq!(space.walk_to(player, SPAWN), Err(WalkToDenial::Dead));
    assert_eq!(
        space.pick_up(player, DropId::new(99)),
        Err(PickupDenial::Dead)
    );
    assert_eq!(space.monster(monster).unwrap().top_contributor(), None);
    for _ in 0..99 {
        space.step();
        assert_eq!(space.player(player).unwrap().health(), 0);
        assert_eq!(horizontal(space.player(player).unwrap().position()), spot);
    }
    assert_eq!(space.monster(monster).unwrap().melee_target(), None);
    space.step();
    assert_eq!(space.tick().number(), death.number() + 100);
    assert_eq!(space.player(player).unwrap().health(), 100);
    assert!(space.take_events().contains(&DomainEvent::PlayerRespawned {
        player,
        position: Vec3::new(SPAWN.x, 2.0, SPAWN.y),
        health: 100,
        tick: space.tick(),
    }));
}

fn two_players_kill_a_monster() -> (Space<Heightmap>, PlayerId, PlayerId, GroundDrop) {
    let mut space = space(2);
    let owner = entered(&mut space, "owner");
    let finisher = entered(&mut space, "finisher");
    let monster = spawn_near(&mut space, SPAWN + Vec2::X, None, 25);
    let target = ActorId::new(monster.number());
    space.attack(owner, target).unwrap();
    for _ in 0..21 {
        space.step();
    }
    space.cancel_approach(owner).unwrap();
    space.attack(finisher, target).unwrap();
    space.step();
    assert_eq!(
        space.attack(finisher, target),
        Err(AttackDenial::TargetDead)
    );
    assert_eq!(space.player(finisher).unwrap().attack_target(), None);
    let drop = *space.drops.values().next().expect("the kill dropped coins");
    assert_eq!(drop.owner, owner);
    assert_eq!(drop.source, monster);
    assert_eq!(drop.born, space.tick());
    let DropContents::Coins(coins) = drop.contents else {
        panic!("expected coins")
    };
    assert!((1..=5).contains(&coins));
    assert!(
        space
            .take_events()
            .contains(&DomainEvent::DropCreated { drop })
    );
    (space, owner, finisher, drop)
}

#[test]
fn a_drop_is_picked_up_by_whom_it_belongs_to() {
    let (mut space, owner, finisher, drop) = two_players_kill_a_monster();
    assert_eq!(space.player(owner).unwrap().money(), 0);
    assert_eq!(space.player(finisher).unwrap().money(), 0);
    assert_eq!(
        space.pick_up(finisher, drop.id),
        Err(PickupDenial::NotOwner)
    );
    space.teleport(owner, SPAWN + Vec2::Y * 7.0).unwrap();
    space.pick_up(owner, drop.id).unwrap();
    space.step();
    assert_eq!(space.player(owner).unwrap().money(), 0);
    step_until(&mut space, 60, |space| space.drop(drop.id).is_none());
    let player = space.player(owner).unwrap();
    assert!(horizontal(player.position()).distance(horizontal(drop.position)) <= 2.0);
    let DropContents::Coins(coins) = drop.contents else {
        panic!("expected coins")
    };
    assert_eq!(player.money(), coins);
    assert!(space.take_events().contains(&DomainEvent::CoinsPickedUp {
        drop: drop.id,
        player: owner,
        source: drop.source,
        coins,
        money: coins,
        tick: space.tick(),
    }));
    assert_eq!(
        space.pick_up(owner, drop.id),
        Err(PickupDenial::UnknownDrop)
    );
}

#[test]
fn a_dead_monster_respawns_after_its_time() {
    let (mut space, _, _, drop) = two_players_kill_a_monster();
    for _ in 0..59 {
        space.step();
    }
    assert_eq!(space.monster(drop.source).unwrap().health(), 0);
    space.step();
    assert!(space.monster(drop.source).is_none());
    while space.tick().number() < drop.born.number() + 299 {
        space.step();
    }
    assert!(space.monsters.is_empty());
    space.step();
    let monster = space.monsters.values().next().unwrap();
    assert_eq!(monster.health(), 25);
    assert_ne!(monster.id(), drop.source);
    let spawned = DomainEvent::MonsterSpawned {
        monster: monster.id(),
        kind: monster.kind(),
        position: monster.position(),
    };
    assert!(space.take_events().contains(&spawned));
}

#[test]
fn a_drop_vanishes_after_its_time() {
    let (mut space, owner, _, drop) = two_players_kill_a_monster();
    while space.tick().next() < drop.expires {
        space.step();
    }
    assert!(space.drop(drop.id).is_some());
    space.step();
    assert_eq!(space.tick(), drop.expires);
    assert!(space.drop(drop.id).is_none());
    assert_eq!(space.player(owner).unwrap().money(), 0);
    assert!(space.take_events().contains(&DomainEvent::DropExpired {
        drop: drop.id,
        tick: space.tick(),
    }));
}

#[test]
fn a_dead_actor_does_not_strike() {
    let mut space = space(2);
    let player = entered(&mut space, "fighter");
    let monster = spawn_near(&mut space, SPAWN + Vec2::X, Some(8.0), 1);
    space
        .attack(player, ActorId::new(monster.number()))
        .unwrap();
    space.take_events();
    space.step();
    let strikes: Vec<_> = space
        .take_events()
        .into_iter()
        .filter(|event| matches!(event, DomainEvent::Strike { .. }))
        .collect();
    assert_eq!(
        strikes,
        [DomainEvent::Strike {
            attacker: ActorId::new(player.number()),
            defender: ActorId::new(monster.number()),
            outcome: MeleeOutcome::Hit {
                damage: 1,
                health: 0
            },
            presentation: crate::MeleePresentation {
                visual: None,
                interval_ticks: 20
            },
            tick: Tick::new(1),
        }]
    );
}

#[test]
fn a_monster_walks_around_a_cliff_to_its_target() {
    let cliff = ground(65, |x, z| {
        if x == 29.0 && (11.0..=21.0).contains(&z) {
            4.0
        } else {
            0.0
        }
    });
    let mut space = Space::new(
        cliff,
        REGION,
        2,
        PlayerFactory::new(Vec2::new(36.0, 16.0), player_profile(100)),
    )
    .unwrap();
    let player = entered(&mut space, "fighter");
    let monster = spawn_near(&mut space, Vec2::new(23.0, 16.0), Some(15.0), 60);
    let mut legs = Vec::new();
    let mut hit = None;
    for _ in 0..200 {
        space.step();
        for event in space.take_events() {
            match event {
                DomainEvent::MonsterWalkChanged { monster: id, walk } if id == monster => {
                    legs.push(walk);
                }
                DomainEvent::Strike {
                    attacker, defender, ..
                } if attacker.number() == monster.number()
                    && defender.number() == player.number() =>
                {
                    hit = Some(event);
                }
                _ => {}
            }
        }
        if hit.is_some() {
            break;
        }
    }
    assert!(hit.is_some(), "monster never reached melee range: {legs:?}");
    assert!(legs.len() >= 2, "{legs:?}");
    assert!(
        legs.iter()
            .filter_map(|walk| walk.move_goal)
            .any(|goal| goal.y < 10.0 || goal.y >= 22.0)
    );
    assert!(space.monster(monster).unwrap().position().x > 29.0);
}

#[test]
fn attacking_a_target_too_far_is_denied() {
    let area = Area {
        min: Vec2::ZERO,
        max: Vec2::splat(256.0),
    };
    let mut space = Space::new(
        ground(257, |_, _| 0.0),
        area,
        2,
        PlayerFactory::new(SPAWN, player_profile(100)),
    )
    .unwrap();
    let player = entered(&mut space, "fighter");
    let monster = spawn_near(&mut space, SPAWN + Vec2::Y * 175.0, None, 60);
    assert_eq!(
        space.attack(player, ActorId::new(monster.number())),
        Err(AttackDenial::TargetTooFar)
    );
    assert_eq!(space.player(player).unwrap().attack_target(), None);
}

#[test]
fn a_chase_stopped_by_the_ground_ends() {
    let mut space = space(2);
    let player = entered(&mut space, "fighter");
    space.teleport(player, Vec2::new(39.0, 15.0)).unwrap();
    let monster = spawn_near(&mut space, Vec2::new(52.0, 15.0), None, 60);
    space
        .attack(player, ActorId::new(monster.number()))
        .unwrap();
    let mut stopped = None;
    for _ in 0..40 {
        space.step();
        let events = space.take_events();
        let event = DomainEvent::ApproachChanged {
            player,
            active: false,
            tick: space.tick(),
        };
        if events.contains(&event) {
            stopped = Some(space.tick());
            break;
        }
    }
    assert!(stopped.is_some());
    assert_eq!(space.player(player).unwrap().attack_target(), None);
    assert_eq!(space.player(player).unwrap().move_goal(), None);
    for _ in 0..8 {
        space.step();
    }
    assert!(space.take_events().is_empty());
}

#[test]
fn a_monster_gives_up_when_its_target_cannot_be_reached() {
    let cliff = ground(65, |x, _| if x == 29.0 { 4.0 } else { 0.0 });
    let mut space = Space::new(
        cliff,
        REGION,
        2,
        PlayerFactory::new(Vec2::new(36.0, 16.0), player_profile(100)),
    )
    .unwrap();
    let player = entered(&mut space, "fighter");
    let monster = spawn_near(&mut space, Vec2::new(23.0, 16.0), Some(15.0), 60);
    let home = space.monster(monster).unwrap().position();
    for _ in 0..10 {
        space.step();
        let monster = space.monster(monster).unwrap();
        assert_eq!(monster.position(), home);
        assert_eq!(monster.melee_target(), None);
        assert_eq!(space.player(player).unwrap().health(), 100);
    }
}

#[test]
fn a_game_masters_monster_follows_its_rule() {
    let mut space = space(2);
    let player = entered(&mut space, "fighter");
    let at = SPAWN + Vec2::X;
    let mut kind = test_monster();
    kind.combat.health = 1;
    assert_eq!(
        space.spawn_monster(kind, Vec2::new(45.0, 13.0)),
        Err(SpawnMonsterDenial::NoWalkablePoint)
    );
    let id = space.spawn_monster(kind, at).unwrap();
    let monster = space.monster(id).unwrap();
    assert_eq!(horizontal(monster.position()), at);
    assert_eq!(monster.home().center, at);
    assert!(monster.within_leash(at + Vec2::X * 30.0));
    assert!(!monster.within_leash(at - Vec2::X * 30.1));
    space.attack(player, ActorId::new(id.number())).unwrap();
    for _ in 0..320 {
        space.step();
    }
    assert!(
        space.monsters.is_empty(),
        "a console monster has only one life"
    );
}

#[test]
fn combat_is_deterministic() {
    let run = |seed| {
        let mut space = space(2);
        let fighter = entered(&mut space, "fighter");
        let mut kind = test_monster();
        kind.center = SPAWN + Vec2::X * 5.0;
        kind.radius = 0.1;
        space.populate_monsters([(kind, 1)], seed).unwrap();
        space.attack(fighter, ActorId::new(2)).unwrap();
        let mut history = Vec::new();
        for time in 0..180 {
            space.step();
            if let Some(&drop) = space.drops.keys().next() {
                space.pick_up(fighter, drop).unwrap();
            }
            if time == 155 {
                space.walk_to(fighter, SPAWN + Vec2::Y).unwrap();
            }
            history.extend(space.take_events());
        }
        let player = space.player(fighter).unwrap();
        (
            history,
            player.position().to_array().map(f32::to_bits),
            player.money(),
        )
    };
    let recorded = run(7);
    assert_eq!(run(7), recorded);
    assert_ne!(run(8), recorded);
    let credits: u64 = recorded
        .0
        .iter()
        .filter_map(|event| match event {
            DomainEvent::CoinsPickedUp { coins, .. } => Some(*coins),
            _ => None,
        })
        .sum();
    assert!((1..=5).contains(&credits));
    assert_eq!(credits, recorded.2);
}

#[test]
fn actions_resolve_in_their_order() {
    let mut space = space(2);
    let first = entered(&mut space, "first");
    let enemy = spawn_near(&mut space, SPAWN + Vec2::X, Some(5.0), 60);
    let last = entered(&mut space, "last");
    let target = ActorId::new(enemy.number());
    space.attack(last, target).unwrap();
    space.attack(first, target).unwrap();
    space.step();
    let attackers: Vec<_> = space
        .take_events()
        .iter()
        .filter_map(|event| match event {
            DomainEvent::Strike { attacker, .. } => Some(attacker.number()),
            _ => None,
        })
        .collect();
    assert_eq!(attackers, [first.number(), enemy.number(), last.number()]);
}

#[test]
fn switching_targets_and_walking_preserve_the_next_strike_tick() {
    let mut space = space(2);
    let fighter = entered(&mut space, "fighter");
    let first = ActorId::new(spawn_near(&mut space, SPAWN + Vec2::X, None, 60).number());
    let second = ActorId::new(spawn_near(&mut space, SPAWN + Vec2::Y, None, 60).number());
    let strikes = |space: &mut Space<Heightmap>| {
        space
            .take_events()
            .into_iter()
            .filter_map(|event| match event {
                DomainEvent::Strike {
                    attacker,
                    defender,
                    tick,
                    presentation,
                    ..
                } if attacker.number() == fighter.number() => {
                    Some((defender, tick.number(), presentation))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    space.attack(fighter, first).unwrap();
    space.step();
    let unarmed = crate::MeleePresentation {
        visual: None,
        interval_ticks: 20,
    };
    assert_eq!(strikes(&mut space), [(first, 1, unarmed)]);
    space.attack(fighter, second).unwrap();
    space.step();
    assert!(strikes(&mut space).is_empty());
    space.walk_to(fighter, SPAWN + Vec2::X).unwrap();
    space.step();
    assert_eq!(space.player(fighter).unwrap().attack_target(), None);
    for _ in 4..=20 {
        space.attack(fighter, second).unwrap();
        space.step();
    }
    assert!(strikes(&mut space).is_empty());
    let id = crate::ItemInstanceId::new(501);
    space
        .players
        .get_mut(&fighter)
        .unwrap()
        .collect_item(ItemInstance {
            id,
            equipment: test_weapon(crate::WeaponFamily::LightBlade),
        })
        .unwrap();
    space.equip(fighter, id).unwrap();
    assert_eq!(
        space.player(fighter).unwrap().attack_target(),
        Some(MonsterId::new(second.number()))
    );
    space.step();
    let blade = crate::MeleePresentation {
        visual: Some(2),
        interval_ticks: 16,
    };
    assert_eq!(strikes(&mut space), [(second, 21, blade)]);
    for _ in 22..37 {
        space.step();
    }
    assert!(strikes(&mut space).is_empty());
    space.step();
    assert_eq!(strikes(&mut space), [(second, 37, blade)]);
}

#[test]
fn a_changed_reach_replans_a_stationary_melee_target_in_either_direction() {
    use crate::{ItemInstanceId, WeaponFamily};
    let mut space = space(2);
    let id = entered(&mut space, "fighter");
    let player = space.players.get_mut(&id).unwrap();
    let target = SPAWN + Vec2::X * 5.0;
    let monster = MonsterId::new(10);
    let staff = ItemInstanceId::new(11);
    let blade = ItemInstanceId::new(12);
    for (id, family) in [
        (staff, WeaponFamily::Waystaff),
        (blade, WeaponFamily::LightBlade),
    ] {
        player
            .collect_item(ItemInstance {
                id,
                equipment: test_weapon(family),
            })
            .unwrap();
    }
    player.attack(monster);
    assert!(player.approach(Tick::new(1), target, 0.25));
    let unarmed_goal = player.move_goal().unwrap();
    player.equip(staff, None).unwrap();
    assert!(player.approach(Tick::new(2), target, 0.25));
    let staff_goal = player.move_goal().unwrap();
    player.equip(blade, None).unwrap();
    assert!(player.approach(Tick::new(3), target, 0.25));
    let blade_goal = player.move_goal().unwrap();
    assert!(staff_goal.x < unarmed_goal.x);
    assert!(blade_goal.x > unarmed_goal.x);
    assert_eq!(player.attack_target(), Some(monster));
}
