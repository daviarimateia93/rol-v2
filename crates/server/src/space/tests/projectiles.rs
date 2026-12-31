use super::*;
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
    blocked.teleport(shooter, SPAWN + Vec2::X * 7.0).unwrap();
    blocked
        .attack(shooter, ActorId::new(target.number()))
        .unwrap();
    blocked.step();
    assert_eq!(launch(blocked.take_events()).release, Tick::new(2));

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
    clear.teleport(shooter, SPAWN - Vec2::X * 3.0).unwrap();
    clear
        .attack(shooter, ActorId::new(target.number()))
        .unwrap();
    clear.step();
    assert!(clear.player(shooter).unwrap().move_goal().is_some());
}

#[test]
fn source_teleport_and_an_obstructed_arrival_each_end_the_flight_once() {
    for teleport in [false, true] {
        let mut space = space(1);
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
        if teleport {
            space.teleport(shooter, SPAWN - Vec2::X).unwrap();
        } else {
            space.ground = ground(65, |x, _| if x == 14.0 { 5.0 } else { 2.0 });
        }
        run_until(&mut space, shot.due);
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
        if teleport {
            assert_eq!(ends[0].tick, Tick::new(2));
            assert_eq!(ends[0].result, ProjectileResult::Cancelled);
        } else {
            assert_eq!(ends[0].tick, shot.due);
            assert_eq!(ends[0].result, ProjectileResult::Blocked);
            assert!((13.0..14.0).contains(&ends[0].position.x));
        }
    }
}

#[test]
fn same_tick_projectiles_resolve_in_id_order_and_award_a_single_kill() {
    let mut space = space(2);
    let first = entered(&mut space, "first");
    let second = entered(&mut space, "second");
    let monster = space
        .spawn_monster(
            MonsterFactory {
                combat: combat(1),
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
    use crate::space::fight::HitKind;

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
