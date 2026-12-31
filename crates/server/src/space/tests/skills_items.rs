use super::*;
use crate::id::ItemInstanceId;
use crate::item::EquipmentDenial;
use crate::skill::CastDenial;
use crate::space::fight::HitKind;

pub(super) const BURST: Skill = Skill {
    id: 1,
    reach: 8.0,
    cast_ticks: 12,
    cooldown_ticks: 50,
    mana_cost: 0,
    effect: crate::SkillEffect::GroundDamage {
        radius: 2.5,
        damage: 12,
        target_cap: 8,
    },
};

fn step_to(space: &mut Space<Heightmap>, tick: u64) {
    while space.tick().number() < tick {
        space.step();
    }
}

#[test]
fn casting_resolves_once_on_its_due_tick() {
    let simulate = || {
        let mut space = space(4).with_skills([BURST]);
        let caster = space.enter("caster").unwrap();
        let epicenter = SPAWN + Vec2::X * 8.0;
        // A dead center must be removed before the cap. Spawn the boundary first so equal
        // distances must be broken by id, independently of the order candidates are visited.
        let dead = space.spawn_monster(test_monster(), epicenter).unwrap();
        space.hit_monster(
            caster,
            dead,
            60,
            HitKind::Melee { critical: false },
            Tick::ZERO,
        );
        let targets: Vec<_> = (0..9)
            .map(|index| {
                let offset = if index % 2 == 0 { 2.5 } else { -2.5 };
                space
                    .spawn_monster(test_monster(), epicenter + Vec2::new(0.0, offset))
                    .unwrap()
            })
            .collect();
        let outside = space
            .spawn_monster(test_monster(), epicenter + Vec2::Y * 2.51)
            .unwrap();
        let execution = space.cast_at(caster, BURST.id, epicenter).unwrap();
        let cast = space.player(caster).unwrap().cast().unwrap();
        assert_eq!(cast.due, Tick::new(13));
        assert_eq!(
            space.cast_at(caster, BURST.id, epicenter),
            Err(CastDenial::AlreadyCasting)
        );
        assert_eq!(
            space.attack(caster, ActorId::new(outside.number())),
            Err(AttackDenial::Casting)
        );
        assert_eq!(
            space.equip(caster, ItemInstanceId::new(1)),
            Err(EquipmentDenial::Casting)
        );
        step_to(&mut space, 12);
        let mut events = space.take_events();
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, DomainEvent::SkillHit { .. }))
        );
        space.step();
        let hits: Vec<_> = space
            .take_events()
            .into_iter()
            .filter(|event| {
                matches!(
                    event,
                    DomainEvent::SkillHit { .. }
                        | DomainEvent::CastChanged {
                            phase: CastPhase::Completed,
                            ..
                        }
                )
            })
            .collect();
        let expected = [DomainEvent::CastChanged {
            caster,
            cast,
            phase: CastPhase::Completed,
            tick: cast.due,
        }]
        .into_iter()
        .chain(targets[..8].iter().map(|&defender| DomainEvent::SkillHit {
            execution,
            caster,
            defender,
            damage: 12,
            health: 48,
            tick: cast.due,
        }))
        .collect::<Vec<_>>();
        assert_eq!(hits, expected);
        assert_eq!(space.monster(targets[8]).unwrap().health(), 60);
        assert_eq!(space.monster(outside).unwrap().health(), 60);
        assert_eq!(
            space.player(caster).unwrap().cooldown_until(BURST.id),
            Some(Tick::new(63))
        );
        assert_eq!(
            space.cast_at(caster, BURST.id, epicenter),
            Err(CastDenial::CoolingDown)
        );
        space.step();
        assert!(
            !space
                .take_events()
                .iter()
                .any(|event| matches!(event, DomainEvent::SkillHit { .. }))
        );
        events.extend(hits);
        events
    };
    assert_eq!(simulate(), simulate());
}

#[test]
fn a_walk_and_lethal_melee_cancel_due_casts_and_cooldown_survives_respawn() {
    let mut space = space(4).with_skills([BURST]);
    let caster = space.enter("caster").unwrap();
    assert_eq!(
        space.cast_at(caster, BURST.id, SPAWN + Vec2::X * 9.0),
        Err(CastDenial::OutOfReach)
    );
    assert_eq!(
        space.cast_at(caster, BURST.id, Vec2::splat(f32::NAN)),
        Err(CastDenial::InvalidGround)
    );
    space.cast_at(caster, BURST.id, SPAWN).unwrap();
    let cast = space.player(caster).unwrap().cast().unwrap();
    step_to(&mut space, cast.due.number() - 1);
    space.walk_to(caster, SPAWN + Vec2::X).unwrap();
    space.step();
    assert!(space.take_events().contains(&DomainEvent::CastChanged {
        caster,
        cast,
        phase: CastPhase::Cancelled,
        tick: cast.due,
    }));
    assert_eq!(space.player(caster).unwrap().cooldown_until(BURST.id), None);

    space.cast_at(caster, BURST.id, SPAWN).unwrap();
    let cast = space.player(caster).unwrap().cast().unwrap();
    step_to(&mut space, cast.due.number() - 1);
    let now = space.tick();
    space.players.get_mut(&caster).unwrap().take_damage(99, now);
    let threat = MonsterFactory {
        notice_distance: Some(4.0),
        ..test_monster()
    };
    space.spawn_monster(threat, SPAWN + Vec2::X).unwrap();
    space.step();
    assert_eq!(space.player(caster).unwrap().health(), 0);
    assert!(space.take_events().contains(&DomainEvent::CastChanged {
        caster,
        cast,
        phase: CastPhase::Cancelled,
        tick: cast.due,
    }));
    assert_eq!(space.player(caster).unwrap().cooldown_until(BURST.id), None);

    // A longer authored cooldown makes its preservation observable across the death timer.
    let mut empty = self::space(4).with_skills([Skill {
        cooldown_ticks: 200,
        ..BURST
    }]);
    let caster = empty.enter("survivor").unwrap();
    empty.cast_at(caster, BURST.id, SPAWN).unwrap();
    step_to(&mut empty, 13);
    assert!(
        !empty
            .take_events()
            .iter()
            .any(|event| matches!(event, DomainEvent::SkillHit { .. }))
    );
    empty
        .players
        .get_mut(&caster)
        .unwrap()
        .take_damage(100, Tick::new(13));
    step_to(&mut empty, 113);
    let actor = empty.player(caster).unwrap();
    assert_eq!(actor.health(), 100);
    assert_eq!(actor.cooldown_until(BURST.id), Some(Tick::new(213)));
    assert_eq!(
        empty.cast_at(caster, BURST.id, SPAWN),
        Err(CastDenial::CoolingDown)
    );
}

#[test]
fn due_casts_resolve_in_caster_id_order_and_teleport_cancels() {
    let mut space = space(4).with_skills([BURST]);
    let first = space.enter("first").unwrap();
    let second = space.enter("second").unwrap();
    let target = space
        .spawn_monster(test_monster(), SPAWN + Vec2::X)
        .unwrap();
    space.cast_at(second, 1, SPAWN).unwrap();
    space.cast_at(first, 1, SPAWN).unwrap();
    space.teleport(second, SPAWN).unwrap();
    space.cast_at(second, 1, SPAWN).unwrap();
    step_to(&mut space, 13);
    let order: Vec<_> = space
        .take_events()
        .into_iter()
        .filter_map(|event| match event {
            DomainEvent::SkillHit {
                defender, caster, ..
            } if defender == target => Some(caster),
            _ => None,
        })
        .collect();
    assert_eq!(order, [first, second]);
}

fn staff_drop(space: &mut Space<Heightmap>, owner: PlayerId) -> (DropId, ItemInstance) {
    let monster = MonsterFactory {
        equipment: Some(test_weapon(crate::WeaponFamily::Waystaff)),
        ..test_monster()
    };
    let source = space.spawn_monster(monster, SPAWN).unwrap();
    space.hit_monster(
        owner,
        source,
        60,
        HitKind::Melee { critical: false },
        space.tick().next(),
    );
    space
        .drops
        .values()
        .find_map(|drop| match drop.contents {
            DropContents::Equipment(item) if drop.source == source => Some((drop.id, item)),
            _ => None,
        })
        .unwrap()
}

#[test]
fn item_transfers_preserve_unique_ownership() {
    let mut space = space(4);
    let owner = space.enter("looter").unwrap();
    let other = space.enter("observer").unwrap();
    let (drop, staff) = staff_drop(&mut space, owner);
    assert_ne!(drop.number(), staff.id.number());
    assert_eq!(space.pick_up(other, drop), Err(PickupDenial::NotOwner));
    assert_eq!(
        space.equip(other, staff.id),
        Err(EquipmentDenial::ItemNotInBag)
    );
    space.pick_up(owner, drop).unwrap();
    space.step();
    assert!(space.take_events().contains(&DomainEvent::PickupFinished {
        player: owner,
        drop,
        result: Ok(()),
        tick: space.tick(),
    }));
    assert_eq!(space.pick_up(owner, drop), Err(PickupDenial::UnknownDrop));
    space.equip(owner, staff.id).unwrap();
    space.unequip(owner, staff.id).unwrap();
    space.equip(owner, staff.id).unwrap();
    for _ in 0..crate::BAG_SLOTS {
        let (drop, _) = staff_drop(&mut space, owner);
        space.pick_up(owner, drop).unwrap();
        space.step();
    }
    let replaced = space.player(owner).unwrap().inventory().bag[0]
        .unwrap()
        .equipment()
        .unwrap();
    space.equip(owner, replaced.id).unwrap();
    let full = space.player(owner).unwrap().inventory();
    assert_eq!(full.main_hand, Some(replaced));
    assert_eq!(
        full.bag[0].and_then(crate::BagEntry::equipment),
        Some(staff)
    );
    assert_eq!(
        space.unequip(owner, replaced.id),
        Err(EquipmentDenial::BagFull)
    );
    assert_eq!(
        space.unequip(owner, staff.id),
        Err(EquipmentDenial::ItemNotInHand)
    );
    let (overflow, item) = staff_drop(&mut space, owner);
    space.pick_up(owner, overflow).unwrap();
    space.step();
    assert!(space.take_events().contains(&DomainEvent::PickupFinished {
        player: owner,
        drop: overflow,
        result: Err(PickupDenial::BagFull),
        tick: space.tick(),
    }));
    assert_eq!(
        space.drop(overflow).unwrap().contents,
        DropContents::Equipment(item)
    );
    assert_eq!(space.player(owner).unwrap().inventory(), full);

    let expired = space.drop(overflow).unwrap().expires;
    space.leave(owner).unwrap();
    assert!(space.take_events().contains(&DomainEvent::ItemMoved {
        item: replaced,
        from: ItemLocation::MainHand(owner),
        to: ItemLocation::Departed,
        tick: space.tick().next(),
    }));
    step_to(&mut space, expired.number());
    assert!(space.take_events().contains(&DomainEvent::ItemMoved {
        item,
        from: ItemLocation::Ground(overflow),
        to: ItemLocation::Expired,
        tick: expired,
    }));
    assert!(space.drop(overflow).is_none());
}

#[test]
fn each_hand_revision_captures_its_own_stats_and_wounded_health_is_preserved() {
    use crate::{HandStats, WeaponFamily};
    let mut space = space(4);
    let owner = space.enter("owner").unwrap();
    let actor = space.players.get_mut(&owner).unwrap();
    let collect = |actor: &mut Player, id, family| {
        let id = ItemInstanceId::new(id);
        let item = ItemInstance {
            id,
            equipment: test_weapon(family),
        };
        actor.collect_item(item).unwrap();
        item
    };
    let staff = collect(actor, 98, WeaponFamily::Waystaff);
    let blade = collect(actor, 99, WeaponFamily::LightBlade);
    actor.take_damage(22, Tick::new(1));
    space.take_events();
    space.equip(owner, staff.id).unwrap();
    space.equip(owner, blade.id).unwrap();
    let changes: Vec<_> = space
        .take_events()
        .into_iter()
        .filter_map(|event| match event {
            DomainEvent::InventoryChanged {
                player,
                inventory,
                hand,
                tick,
                ..
            } => Some((player, inventory.revision, inventory.main_hand, hand, tick)),
            _ => None,
        })
        .collect();
    assert_eq!(
        changes,
        [
            (
                owner,
                3,
                Some(staff),
                HandStats {
                    attack: 14,
                    interval_ticks: 24,
                    edge_reach: 2.4
                },
                Tick::new(1)
            ),
            (
                owner,
                4,
                Some(blade),
                HandStats {
                    attack: 16,
                    interval_ticks: 16,
                    edge_reach: 1.6
                },
                Tick::new(1)
            ),
        ]
    );
    let actor = space.players.get_mut(&owner).unwrap();
    assert_eq!(actor.health(), 78);
    assert_eq!(
        actor.inventory().bag[1].and_then(crate::BagEntry::equipment),
        Some(staff)
    );

    let mut invalid = test_weapon(WeaponFamily::Waystaff);
    invalid.weapon.attack_bonus = 99;
    let invalid = ItemInstance {
        id: ItemInstanceId::new(100),
        equipment: invalid,
    };
    actor.collect_item(invalid).unwrap();
    let before = actor.clone();
    assert_eq!(
        space.equip(owner, invalid.id),
        Err(EquipmentDenial::InvalidCombatProfile)
    );
    assert_eq!(space.player(owner), Some(&before));
    assert!(space.take_events().is_empty());

    space
        .players
        .get_mut(&owner)
        .unwrap()
        .take_damage(100, Tick::new(1));
    assert_eq!(space.player(owner).unwrap().health(), 0);
    step_to(&mut space, 101);
    let respawned = space.player(owner).unwrap();
    assert_eq!(respawned.health(), 100);
    assert_eq!(respawned.inventory(), before.inventory());
    assert_eq!(respawned.hand_stats(), before.hand_stats());
}

#[test]
fn both_starting_profiles_compose_the_fixture_weapon_stats() {
    use crate::WeaponFamily::{Bow, Crossbow, Launcher, LightBlade, Waystaff};
    for (strength, dexterity, attack) in [
        (12, 9, [16, 20, 15, 15, 17, 21]),
        (8, 11, [14, 18, 16, 16, 18, 20]),
    ] {
        let attributes = PrimaryAttributes {
            strength,
            dexterity,
            concentration: dexterity,
            ..PrimaryAttributes::default()
        };
        let profile = PlayerProfile {
            attributes,
            combat: CombatProfile {
                melee: attributes.melee(10),
                ..combat(100)
            },
        };
        assert_eq!(profile.combat.melee.defence, u32::from(strength / 2));
        let staff = test_weapon(Waystaff).weapon;
        let blade = test_weapon(LightBlade).weapon;
        for ((hand, attack), (period, reach)) in [
            profile.combat.hand(),
            profile.hand_with(staff).unwrap(),
            profile.hand_with(blade).unwrap(),
            profile.hand_with(test_weapon(Bow).weapon).unwrap(),
            profile.hand_with(test_weapon(Crossbow).weapon).unwrap(),
            profile.hand_with(test_weapon(Launcher).weapon).unwrap(),
        ]
        .into_iter()
        .zip(attack)
        .zip([
            (20, 2.0),
            (24, 2.4),
            (16, 1.6),
            (18, 10.0),
            (26, 12.0),
            (32, 8.0),
        ]) {
            assert_eq!(
                (hand.attack, hand.interval_ticks, hand.edge_reach),
                (attack, period, reach)
            );
        }
        assert_eq!(
            profile
                .hand_with(crate::Weapon {
                    speed_index: 84,
                    ..staff
                })
                .unwrap()
                .interval_ticks,
            29
        );
    }
}
