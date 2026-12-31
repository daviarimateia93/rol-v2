use super::*;
use crate::space::fight::HitKind;
use crate::{ItemInstanceId, WeaponFamily};

fn arm(space: &mut Space<Heightmap>, shooter: PlayerId, family: WeaponFamily, instance: u64) {
    let projectile_weapon = ItemInstance {
        id: ItemInstanceId::new(instance),
        equipment: test_weapon(family),
    };
    space
        .players
        .get_mut(&shooter)
        .unwrap()
        .collect_item(projectile_weapon)
        .unwrap();
    space.equip(shooter, projectile_weapon.id).unwrap();
    let category = crate::AmmoCategory::for_family(family).unwrap();
    let definition = crate::StackDefinition {
        id: 100 + category.index() as u16,
        limit: 999,
        kind: crate::StackKind::Ammunition {
            category,
            quality: 0,
        },
    };
    let player = space.players.get_mut(&shooter).unwrap();
    if player.inventory().loaded[category.index()].is_none() {
        player
            .collect_stack(crate::ItemStack::new(definition, 50).unwrap())
            .unwrap();
        let slot = player
            .inventory()
            .bag
            .iter()
            .position(|entry| {
                entry
                    .and_then(crate::BagEntry::stack)
                    .is_some_and(|stack| stack.definition == definition)
            })
            .unwrap();
        space.load_ammunition(shooter, slot, definition.id).unwrap();
    }
}

fn launch(events: Vec<DomainEvent>) -> ProjectileLaunch {
    events
        .into_iter()
        .find_map(|event| match event {
            DomainEvent::ProjectileLaunched(shot) => Some(shot),
            _ => None,
        })
        .expect("a projectile was released")
}

fn run_until(space: &mut Space<Heightmap>, tick: Tick) {
    while space.tick() < tick {
        space.step();
    }
}

#[test]
fn projectile_resolves_once_at_due_tick_with_stable_authority() {
    fn encounter() -> (ProjectileLaunch, Vec<DomainEvent>) {
        let mut space = space(2);
        let shooter = entered(&mut space, "shooter");
        let monster = space
            .spawn_monster(test_monster(), SPAWN + Vec2::X * 6.4)
            .unwrap();
        arm(&mut space, shooter, WeaponFamily::Bow, 50);
        arm(&mut space, shooter, WeaponFamily::Launcher, 51);
        space.take_events();
        space
            .attack(shooter, ActorId::new(monster.number()))
            .unwrap();
        space.step();
        let shot = launch(space.take_events());
        assert_eq!(shot.release, Tick::new(1));
        assert_eq!(shot.due, Tick::new(9));
        assert_eq!((shot.visual, shot.interval_ticks), (5, 32));
        assert_eq!(
            space.player(shooter).unwrap().attack_target(),
            Some(monster)
        );

        space.equip(shooter, ItemInstanceId::new(50)).unwrap();
        run_until(&mut space, Tick::new(8));
        assert_eq!(space.monster(monster).unwrap().health(), 60);
        assert!(
            !space
                .take_events()
                .iter()
                .any(|event| matches!(event, DomainEvent::ProjectileEnded(_)))
        );
        space.step();
        let events = space.take_events();
        let results: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                DomainEvent::ProjectileEnded(end) => Some(*end),
                _ => None,
            })
            .collect();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, shot.id);
        assert_eq!(results[0].tick, shot.due);
        assert_eq!(results[0].attacker, shooter);
        assert_eq!(results[0].defender, monster);
        if let ProjectileResult::Attack(MeleeOutcome::Hit { damage, health }) = results[0].result {
            assert!((14..=18).contains(&damage));
            assert_eq!(health, 60 - damage);
        } else {
            panic!("expected physical damage, got {:?}", results[0].result);
        }
        run_until(&mut space, Tick::new(32));
        assert!(!space.take_events().iter().any(|event| matches!(
            event,
            DomainEvent::ProjectileLaunched(_) | DomainEvent::ProjectileEnded(_)
        )));
        space.step();
        let next = launch(space.take_events());
        assert_eq!((next.visual, next.release), (3, Tick::new(33)));
        (shot, events)
    }

    assert_eq!(encounter(), encounter());
}

#[test]
fn ranged_approach_uses_edge_reach_and_reports_terrain_cover() {
    let terrain = ground(65, |x, _| if x == 14.0 { 5.0 } else { 2.0 });
    let mut blocked = Space::new(
        terrain,
        REGION,
        1,
        PlayerFactory::new(SPAWN, player_profile(100)),
    )
    .unwrap();
    let shooter = entered(&mut blocked, "shooter");
    let target = blocked
        .spawn_monster(test_monster(), SPAWN + Vec2::X * 9.0)
        .unwrap();
    arm(&mut blocked, shooter, WeaponFamily::Bow, 50);
    blocked
        .attack(shooter, ActorId::new(target.number()))
        .unwrap();
    blocked.step();
    let events = blocked.take_events();
    assert!(events.contains(&DomainEvent::RangedAttackBlocked {
        attacker: shooter,
        defender: target,
        tick: Tick::new(1),
    }));
    assert_eq!(blocked.player(shooter).unwrap().attack_target(), None);
    assert!(blocked.projectiles.is_empty());
    let category = crate::AmmoCategory::Arrow;
    let rounds = blocked.players[&shooter].inventory().loaded[category.index()].unwrap();
    assert_eq!(rounds.quantity(), 50);
    blocked
        .unload_ammunition(shooter, category, rounds.definition.id)
        .unwrap();
    let empty = blocked.players[&shooter].inventory();
    blocked.take_events();
    blocked
        .attack(shooter, ActorId::new(target.number()))
        .unwrap();
    blocked.step();
    let events = blocked.take_events();
    assert!(events.contains(&DomainEvent::RangedAttackBlocked {
        attacker: shooter,
        defender: target,
        tick: Tick::new(2),
    }));
    assert!(!events.iter().any(|event| matches!(
        event,
        DomainEvent::RangedAttackEmpty { .. } | DomainEvent::AmmunitionSpent { .. }
    )));
    assert_eq!(blocked.players[&shooter].inventory(), empty);
    let slot = empty
        .bag
        .iter()
        .position(|entry| entry.and_then(crate::BagEntry::stack) == Some(rounds))
        .unwrap();
    blocked
        .load_ammunition(shooter, slot, rounds.definition.id)
        .unwrap();
    blocked.teleport(shooter, SPAWN + Vec2::X * 7.0).unwrap();
    blocked
        .attack(shooter, ActorId::new(target.number()))
        .unwrap();
    blocked.step();
    assert_eq!(launch(blocked.take_events()).release, Tick::new(3));

    let mut clear = space(1);
    let shooter = entered(&mut clear, "shooter");
    let boundary = f32::from_bits((SPAWN.x + 10.7f32).to_bits() - 1);
    let target = clear
        .spawn_monster(test_monster(), Vec2::new(boundary, SPAWN.y))
        .unwrap();
    arm(&mut clear, shooter, WeaponFamily::Bow, 50);
    clear
        .attack(shooter, ActorId::new(target.number()))
        .unwrap();
    clear.step();
    assert_eq!(launch(clear.take_events()).release, Tick::new(1));
    assert!(clear.player(shooter).unwrap().move_goal().is_none());
    run_until(&mut clear, Tick::new(18));
    let start = SPAWN - Vec2::X * 3.0;
    clear.teleport(shooter, start).unwrap();
    clear
        .attack(shooter, ActorId::new(target.number()))
        .unwrap();
    clear.step();
    assert!(clear.player(shooter).unwrap().move_goal().is_some());
    assert!(clear.projectiles.is_empty());
    let approached = (0..25)
        .find_map(|_| {
            clear.step();
            clear
                .take_events()
                .into_iter()
                .find_map(|event| match event {
                    DomainEvent::ProjectileLaunched(shot) => Some(shot),
                    _ => None,
                })
        })
        .expect("the approach closes to firing distance");
    assert!(approached.origin.x > start.x);
    assert!(horizontal(approached.origin).distance(horizontal(approached.aim)) <= 10.7);
}

#[test]
fn a_target_that_walks_behind_a_ridge_blocks_the_arrival() {
    let terrain = ground(65, |x, _| 2.0 + (2.0 - 0.75 * (x - 17.0).abs()).max(0.0));
    let mut space = Space::new(
        terrain,
        REGION,
        2,
        PlayerFactory::new(SPAWN, player_profile(100)),
    )
    .unwrap();
    let shooter = entered(&mut space, "shooter");
    let other = entered(&mut space, "other");
    space.teleport(other, Vec2::new(24.0, SPAWN.y)).unwrap();
    let target = space
        .spawn_monster(
            MonsterFactory {
                chasing_speed: 6.0,
                ..test_monster()
            },
            Vec2::new(16.8, SPAWN.y),
        )
        .unwrap();
    arm(&mut space, shooter, WeaponFamily::Launcher, 50);
    space
        .attack(shooter, ActorId::new(target.number()))
        .unwrap();
    space.step();
    let shot = launch(space.take_events());
    assert!(shot.aim.x < 17.0);

    space.hit_monster(
        other,
        target,
        1,
        HitKind::Melee { critical: false },
        space.tick(),
    );
    run_until(&mut space, shot.due);
    let monster = space.monster(target).unwrap();
    assert!(monster.position().x > 17.0);
    assert_eq!(monster.health(), 59);
    let ends: Vec<_> = space
        .take_events()
        .into_iter()
        .filter_map(|event| match event {
            DomainEvent::ProjectileEnded(end) => Some(end),
            _ => None,
        })
        .collect();
    assert_eq!(ends.len(), 1);
    assert_eq!(
        (ends[0].id, ends[0].tick, ends[0].result),
        (shot.id, shot.due, ProjectileResult::Blocked)
    );
    assert!((15.0..17.0).contains(&ends[0].position.x));
}

#[test]
fn source_teleport_and_death_each_cancel_once_including_death_on_the_due_tick() {
    for death in [false, true] {
        let mut space = Space::new(
            test_ground(),
            REGION,
            1,
            PlayerFactory::new(SPAWN, player_profile(1)),
        )
        .unwrap();
        let shooter = entered(&mut space, "shooter");
        let target = space
            .spawn_monster(test_monster(), SPAWN + Vec2::X * 9.0)
            .unwrap();
        arm(&mut space, shooter, WeaponFamily::Bow, 50);
        space
            .attack(shooter, ActorId::new(target.number()))
            .unwrap();
        space.step();
        let shot = launch(space.take_events());
        let cancellation = if death {
            run_until(&mut space, Tick::new(shot.due.number() - 1));
            space
                .spawn_monster(
                    MonsterFactory {
                        notice_distance: Some(3.0),
                        ..test_monster()
                    },
                    SPAWN + Vec2::X,
                )
                .unwrap();
            shot.due
        } else {
            space.teleport(shooter, SPAWN - Vec2::X).unwrap();
            Tick::new(2)
        };
        run_until(&mut space, shot.due);
        if death {
            assert_eq!(space.player(shooter).unwrap().health(), 0);
        }
        assert_eq!(space.monster(target).unwrap().health(), 60);
        let events = space.take_events();
        let ends: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                DomainEvent::ProjectileEnded(end) => Some(*end),
                _ => None,
            })
            .collect();
        assert_eq!(ends.len(), 1);
        assert_eq!(ends[0].id, shot.id);
        assert_eq!(ends[0].tick, cancellation);
        assert_eq!(ends[0].result, ProjectileResult::Cancelled);
    }
}

#[test]
fn physical_projectiles_report_miss_normal_and_critical_against_the_defender() {
    let mut saw = [false; 3];
    for seed in 0..32 {
        let attributes = PrimaryAttributes {
            sense: 50,
            concentration: 10,
            ..player_profile(100).attributes
        };
        let profile = PlayerProfile {
            attributes,
            combat: CombatProfile {
                melee: attributes.melee(10),
                ..combat(100)
            },
        };
        let mut space =
            Space::new(test_ground(), REGION, 1, PlayerFactory::new(SPAWN, profile)).unwrap();
        space.seed = seed;
        let shooter = entered(&mut space, "shooter");
        let target = space
            .spawn_monster(test_monster(), SPAWN + Vec2::X * 8.0)
            .unwrap();
        arm(&mut space, shooter, WeaponFamily::Bow, 50);
        space
            .attack(shooter, ActorId::new(target.number()))
            .unwrap();
        space.step();
        let shot = launch(space.take_events());
        run_until(&mut space, shot.due);
        let result = space
            .take_events()
            .into_iter()
            .find_map(|event| match event {
                DomainEvent::ProjectileEnded(end) if end.id == shot.id => Some(end.result),
                _ => None,
            })
            .unwrap();
        let monster = space.monster(target).unwrap();
        let health = monster.health();
        match result {
            ProjectileResult::Attack(MeleeOutcome::Miss) => {
                saw[0] = true;
                assert_eq!(health, 60);
                assert_eq!(monster.melee_target(), None);
            }
            ProjectileResult::Attack(MeleeOutcome::Hit {
                damage,
                health: shown,
            }) => {
                saw[1] = true;
                assert_eq!((health, shown), (60 - damage, health));
                assert_eq!(monster.melee_target(), Some(shooter));
            }
            ProjectileResult::Attack(MeleeOutcome::Critical {
                damage,
                health: shown,
            }) => {
                saw[2] = true;
                assert_eq!((health, shown), (60 - damage, health));
                assert_eq!(monster.melee_target(), Some(shooter));
            }
            other => panic!("expected a physical outcome, got {other:?}"),
        }
    }
    assert_eq!(saw, [true; 3]);
}

#[test]
fn same_tick_projectiles_resolve_in_id_order_and_award_a_single_kill() {
    let mut space = super::progression::advancing_space();
    let first = entered(&mut space, "first");
    let second = entered(&mut space, "second");
    let monster = space
        .spawn_monster(
            MonsterFactory {
                combat: combat(1),
                experience: 15,
                ..test_monster()
            },
            SPAWN + Vec2::X * 8.0,
        )
        .unwrap();
    for (player, item) in [(first, 50), (second, 51)] {
        arm(&mut space, player, WeaponFamily::Bow, item);
        space
            .attack(player, ActorId::new(monster.number()))
            .unwrap();
    }
    space.step();
    let released: Vec<_> = space
        .take_events()
        .into_iter()
        .filter_map(|event| match event {
            DomainEvent::ProjectileLaunched(shot) => Some(shot),
            _ => None,
        })
        .collect();
    assert_eq!(released.len(), 2);
    assert_eq!(released[0].due, released[1].due);
    run_until(&mut space, released[0].due);
    let events = space.take_events();
    let ends: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            DomainEvent::ProjectileEnded(shot) => Some(*shot),
            _ => None,
        })
        .collect();
    assert_eq!(ends[0].id, released[0].id);
    assert_eq!(
        ends[0].result,
        ProjectileResult::Attack(MeleeOutcome::Hit {
            damage: 1,
            health: 0
        })
    );
    assert_eq!(ends[1].id, released[1].id);
    assert_eq!(ends[1].result, ProjectileResult::Cancelled);
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, DomainEvent::Death { .. }))
            .count(),
        1
    );
    assert_eq!(space.drops.len(), 1);
    assert_eq!(space.drops.values().next().unwrap().owner, first);
    assert_eq!(space.progression_view(first).unwrap().state.experience, 15);
    assert_eq!(space.progression_view(second).unwrap().state.experience, 0);
    run_until(&mut space, Tick::new(released[0].due.number() + 60));
    assert!(space.monster(monster).is_none());
    assert!(!space.take_events().iter().any(|event| matches!(event,
        DomainEvent::ProjectileEnded(end) if end.defender == monster
    )));
}

#[test]
fn casting_after_release_keeps_the_pending_shot() {
    let burst = super::skills_items::BURST;
    let mut space = space(1).with_skills([burst]);
    let shooter = entered(&mut space, "shooter");
    let target = space
        .spawn_monster(test_monster(), SPAWN + Vec2::X * 8.0)
        .unwrap();
    arm(&mut space, shooter, WeaponFamily::Bow, 50);
    space
        .attack(shooter, ActorId::new(target.number()))
        .unwrap();
    space.step();
    let shot = launch(space.take_events());
    let cast = space
        .cast_at(shooter, burst.id, SPAWN + Vec2::Y * 4.0)
        .unwrap();
    assert_eq!(space.player(shooter).unwrap().attack_target(), None);
    run_until(&mut space, shot.due);
    assert_eq!(
        space.player(shooter).unwrap().cast().unwrap().execution,
        cast
    );
    assert!(space.take_events().iter().any(|event| matches!(event,
        DomainEvent::ProjectileEnded(end) if end.id == shot.id && matches!(end.result, ProjectileResult::Attack(_))
    )));
}

#[test]
fn flights_end_immediately_when_the_attacker_leaves_or_the_monster_starts_evading() {
    for leaving in [true, false] {
        let mut space = space(2);
        let shooter = entered(&mut space, "shooter");
        let other = entered(&mut space, "other");
        let target = space
            .spawn_monster(test_monster(), SPAWN + Vec2::X * 8.0)
            .unwrap();
        arm(&mut space, shooter, WeaponFamily::Bow, 50);
        space.hit_monster(
            other,
            target,
            1,
            HitKind::Melee { critical: false },
            Tick::ZERO,
        );
        space
            .attack(shooter, ActorId::new(target.number()))
            .unwrap();
        space.step();
        let shot = launch(space.take_events());
        if leaving {
            space.leave(shooter).unwrap();
        } else {
            space.teleport(other, Vec2::new(9.0, 62.0)).unwrap();
        }
        space.step();
        assert!(space.projectiles.is_empty());
        let events = space.take_events();
        assert!(events.iter().any(|event| matches!(event,
            DomainEvent::ProjectileEnded(end) if end.id == shot.id && end.tick == Tick::new(2)
                && end.result == ProjectileResult::Cancelled
        )));
    }
}
