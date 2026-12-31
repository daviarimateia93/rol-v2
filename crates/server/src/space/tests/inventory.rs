use super::*;
use crate::space::fight::HitKind;
use crate::{
    AmmoCategory, Consumable, ConsumableEffect, InventoryDenial, ItemCooldown, ItemStack, Resource,
    StackDefinition, StackKind, WeaponFamily,
};

fn add(
    space: &mut Space<Heightmap>,
    player: PlayerId,
    definition: StackDefinition,
    quantity: u16,
) -> usize {
    let actor = space.players.get_mut(&player).unwrap();
    actor
        .collect_stack(ItemStack::new(definition, quantity).unwrap())
        .unwrap();
    actor
        .inventory()
        .bag
        .iter()
        .position(|entry| {
            entry
                .and_then(crate::BagEntry::stack)
                .is_some_and(|stack| stack.definition == definition)
        })
        .unwrap()
}

fn consumable(id: u16, effect: ConsumableEffect, cooldown: ItemCooldown) -> StackDefinition {
    StackDefinition {
        id,
        limit: 10,
        kind: StackKind::Consumable(Consumable {
            minimum_level: 0,
            effect,
            cooldown,
        }),
    }
}

#[test]
fn stack_loot_preserves_reservation_and_equipment_identity() {
    let mut space = space(3);
    let owner = entered(&mut space, "looter");
    let observer = entered(&mut space, "observer");
    let corner = Vec2::splat(0.1);
    space.teleport(owner, corner).unwrap();
    let definition = StackDefinition {
        id: 41,
        limit: 10,
        kind: StackKind::Material,
    };
    let stack = ItemStack::new(definition, 2).unwrap();
    let source = space
        .spawn_monster(
            MonsterFactory {
                supplies: [
                    Some(stack),
                    ItemStack::new(
                        StackDefinition {
                            id: 42,
                            ..definition
                        },
                        3,
                    ),
                ],
                equipment: Some(test_weapon(WeaponFamily::Waystaff)),
                ..test_monster()
            },
            corner,
        )
        .unwrap();
    space.hit_monster(
        owner,
        source,
        60,
        HitKind::Melee { critical: false },
        space.tick().next(),
    );
    let drops: Vec<_> = space
        .drops
        .values()
        .filter(|drop| drop.source == source)
        .copied()
        .collect();
    assert_eq!(drops.len(), 4);
    for (index, item) in drops.iter().enumerate() {
        assert!(
            drops[..index]
                .iter()
                .all(|other| item.position.distance(other.position) > 0.5)
        );
    }
    let drop = drops
        .iter()
        .find(|drop| drop.contents == DropContents::Stack(stack))
        .unwrap()
        .id;
    let (equipment_drop, weapon) = drops
        .iter()
        .find_map(|drop| match drop.contents {
            DropContents::Equipment(item) => Some((drop.id, item)),
            _ => None,
        })
        .unwrap();
    let _ = space.take_events();
    assert_eq!(space.pick_up(observer, drop), Err(PickupDenial::NotOwner));
    assert!(space.take_events().is_empty());
    space.pick_up(owner, drop).unwrap();
    space.step();
    assert!(space.take_events().contains(&DomainEvent::StackPickedUp {
        drop,
        source,
        player: owner,
        stack,
        tick: space.tick(),
    }));
    assert_eq!(space.pick_up(owner, drop), Err(PickupDenial::UnknownDrop));
    space.pick_up(owner, equipment_drop).unwrap();
    space.step();
    assert!(space.take_events().contains(&DomainEvent::ItemMoved {
        item: weapon,
        from: ItemLocation::Ground(equipment_drop),
        to: ItemLocation::Bag(owner),
        tick: space.tick(),
    }));
}

#[test]
fn confirmed_discard_records_the_exact_removal_from_a_full_bag() {
    let mut space = space(2);
    let player = entered(&mut space, "carrier");
    let material = |id| StackDefinition {
        id,
        limit: 10,
        kind: StackKind::Material,
    };
    for id in 40..40 + crate::BAG_SLOTS as u16 {
        add(&mut space, player, material(id), 2);
    }
    let before = space.player(player).unwrap().inventory();
    let _ = space.take_events();
    let identity = |quantity| crate::BagEntryIdentity::Stack {
        definition: 40,
        quantity,
    };
    assert_eq!(
        space.discard_bag_entry(player, 0, identity(1)),
        Err(InventoryDenial::StaleEntry)
    );
    assert!(space.take_events().is_empty());
    assert_eq!(space.player(player).unwrap().inventory(), before);
    space.discard_bag_entry(player, 0, identity(2)).unwrap();
    assert!(space.take_events().contains(&DomainEvent::StackDiscarded {
        player,
        stack: ItemStack::new(material(40), 2).unwrap(),
        tick: space.tick().next(),
    }));
    assert!(space.drops.is_empty());
    let after = space.player(player).unwrap().inventory();
    assert_eq!(after.bag[0], None);
    assert_eq!(after.bag[1..], before.bag[1..]);
    assert_eq!(after.revision, before.revision + 1);
}

#[test]
fn food_channels_coexist_and_pulse_after_a_due_cast() {
    let wind = super::active_skills::WIND;
    let mut space = space(2).with_skills([wind]);
    let player = entered(&mut space, "caster");
    for (id, resource) in [(41, Resource::Health), (42, Resource::Mana)] {
        let food = consumable(
            id,
            ConsumableEffect::Recover {
                resource,
                amount: 2,
                interval: 20,
                duration: 22,
            },
            ItemCooldown::None,
        );
        let slot = add(&mut space, player, food, 1);
        space.use_consumable(player, slot, id).unwrap();
    }
    space
        .players
        .get_mut(&player)
        .unwrap()
        .take_damage(20, Tick::new(0));
    for _ in 0..16 {
        space.step();
    }
    space
        .cast_skill(player, wind.id, crate::CastTarget::SelfTarget)
        .unwrap();
    for _ in 0..4 {
        space.step();
    }
    assert_eq!(
        (
            space.player(player).unwrap().health(),
            space.player(player).unwrap().mana()
        ),
        (80, 24)
    );
    let _ = space.take_events();
    space.step();
    assert_eq!(
        (
            space.player(player).unwrap().health(),
            space.player(player).unwrap().mana()
        ),
        (82, 23)
    );
    let events = space.take_events();
    let cast = events
        .iter()
        .position(|event| {
            matches!(
                event,
                DomainEvent::CastChanged {
                    phase: CastPhase::Completed,
                    ..
                }
            )
        })
        .unwrap();
    let pulse = events
        .iter()
        .position(|event| matches!(event, DomainEvent::HealthRestored { health: 82, .. }))
        .unwrap();
    assert!(cast < pulse);
    while space.tick().number() < 40 {
        space.step();
    }
    assert_eq!(space.player(player).unwrap().mana(), 23);
    space.step();
    assert_eq!(space.player(player).unwrap().mana(), 24);
}

#[test]
fn casting_allows_reload_and_refuses_consumables_through_the_due_tick() {
    let wind = super::active_skills::WIND;
    let mut space = space(2).with_skills([wind]);
    let player = entered(&mut space, "caster");
    let tonic = StackDefinition {
        id: 41,
        limit: 10,
        kind: StackKind::Consumable(Consumable {
            minimum_level: 2,
            effect: ConsumableEffect::Haste {
                percent: 10,
                duration: 60,
            },
            cooldown: ItemCooldown::Individual { ticks: 200 },
        }),
    };
    let slot = add(&mut space, player, tonic, 1);
    assert_eq!(
        space.use_consumable(player, slot, 41),
        Err(InventoryDenial::LevelTooLow)
    );
    let ammunition = StackDefinition {
        id: 42,
        limit: 999,
        kind: StackKind::Ammunition {
            category: AmmoCategory::Arrow,
            quality: 0,
        },
    };
    let ammo_slot = add(&mut space, player, ammunition, 1);
    let execution = space
        .cast_skill(player, wind.id, crate::CastTarget::SelfTarget)
        .unwrap();
    for _ in 0..4 {
        space.step();
    }
    let before = space.player(player).unwrap().inventory();
    assert_eq!(
        space.use_consumable(player, slot, 41),
        Err(InventoryDenial::Casting)
    );
    assert_eq!(space.player(player).unwrap().inventory(), before);
    space.load_ammunition(player, ammo_slot, 42).unwrap();
    space
        .unload_ammunition(player, AmmoCategory::Arrow, 42)
        .unwrap();
    space.step();
    assert!(
        space
            .take_events()
            .iter()
            .any(|event| matches!(event, DomainEvent::CastChanged {
        cast, phase: CastPhase::Completed, .. } if cast.execution == execution))
    );
}

#[test]
fn death_clears_food_but_preserves_item_cooldowns() {
    let mut space = space(2);
    let player = entered(&mut space, "survivor");
    let group = ItemCooldown::Group {
        group: 1,
        ticks: 200,
    };
    let healing = consumable(
        41,
        ConsumableEffect::Restore {
            resource: Resource::Health,
            amount: 2,
        },
        group,
    );
    let food = consumable(
        42,
        ConsumableEffect::Recover {
            resource: Resource::Health,
            amount: 4,
            interval: 10,
            duration: 300,
        },
        ItemCooldown::None,
    );
    let medicine = add(&mut space, player, healing, 2);
    let old_food = add(&mut space, player, food, 1);
    space
        .players
        .get_mut(&player)
        .unwrap()
        .take_damage(10, Tick::new(0));
    space.use_consumable(player, medicine, 41).unwrap();
    space.use_consumable(player, old_food, 42).unwrap();
    space
        .players
        .get_mut(&player)
        .unwrap()
        .take_damage(100, Tick::new(0));
    for _ in 0..100 {
        space.step();
    }
    assert_eq!(space.player(player).unwrap().health(), 100);
    assert_eq!(
        space.player(player).unwrap().inventory().ready[medicine],
        201
    );
    assert_eq!(
        space.use_consumable(player, medicine, 41),
        Err(InventoryDenial::Cooldown)
    );
    let new_food = add(&mut space, player, food, 1);
    space.use_consumable(player, new_food, 42).unwrap();
}

#[test]
fn consumable_use_is_atomic_and_has_independent_cooldowns() {
    let mut space = space(2);
    let player = entered(&mut space, "drinker");
    let group = ItemCooldown::Group { group: 1, ticks: 4 };
    let item = |id, amount| {
        consumable(
            id,
            ConsumableEffect::Restore {
                resource: Resource::Health,
                amount,
            },
            group,
        )
    };
    let first = add(&mut space, player, item(41, 4), 2);
    let second = add(&mut space, player, item(42, 8), 2);
    let haste = add(
        &mut space,
        player,
        consumable(
            43,
            ConsumableEffect::Haste {
                percent: 10,
                duration: 3,
            },
            ItemCooldown::Individual { ticks: 8 },
        ),
        2,
    );
    let before = space.player(player).unwrap().inventory();
    assert_eq!(
        space.use_consumable(player, first, 41),
        Err(InventoryDenial::ResourceFull)
    );
    assert_eq!(space.player(player).unwrap().inventory(), before);
    let initial = space.player(player).unwrap().health();
    space
        .players
        .get_mut(&player)
        .unwrap()
        .take_damage(20, Tick::new(0));
    space.use_consumable(player, first, 41).unwrap();
    assert_eq!(space.player(player).unwrap().health(), initial - 16);
    assert_eq!(space.player(player).unwrap().inventory().ready[second], 5);
    assert_eq!(
        space.use_consumable(player, second, 42),
        Err(InventoryDenial::Cooldown)
    );
    space.use_consumable(player, haste, 43).unwrap();
    for _ in 0..4 {
        space.step();
    }
    space.use_consumable(player, second, 42).unwrap();
    assert_eq!(space.player(player).unwrap().health(), initial - 8);
    assert_eq!(
        space.use_consumable(player, haste, 43),
        Err(InventoryDenial::Cooldown)
    );
}

#[test]
fn authored_food_pulses_until_expiry() {
    let mut space = space(2);
    let player = entered(&mut space, "eater");
    let food = |id, amount, interval| {
        consumable(
            id,
            ConsumableEffect::Recover {
                resource: Resource::Health,
                amount,
                interval,
                duration: 5,
            },
            ItemCooldown::None,
        )
    };
    let first = add(&mut space, player, food(41, 4, 2), 1);
    let second = add(&mut space, player, food(42, 2, 1), 1);
    space.use_consumable(player, first, 41).unwrap();
    space
        .players
        .get_mut(&player)
        .unwrap()
        .take_damage(20, Tick::new(0));
    let initial = space.player(player).unwrap().health();
    assert_eq!(
        space.use_consumable(player, second, 42),
        Err(InventoryDenial::AlreadyRecovering)
    );
    let mut observed = [0; 5];
    for health in &mut observed {
        space.step();
        *health = space.player(player).unwrap().health();
    }
    assert_eq!(
        observed,
        [initial, initial, initial + 4, initial + 4, initial + 8]
    );
    space.use_consumable(player, second, 42).unwrap();
    space.step();
    assert_eq!(space.player(player).unwrap().health(), initial + 8);
    space.step();
    assert_eq!(space.player(player).unwrap().health(), initial + 10);
    space.step();
    assert_eq!(space.player(player).unwrap().health(), initial + 12);
}

#[test]
fn ranged_release_spends_one_round() {
    let mut space = space(2);
    let player = entered(&mut space, "archer");
    let weapon = crate::ItemInstance {
        id: crate::ItemInstanceId::new(80),
        equipment: test_weapon(WeaponFamily::Bow),
    };
    space
        .players
        .get_mut(&player)
        .unwrap()
        .collect_item(weapon)
        .unwrap();
    space.equip(player, weapon.id).unwrap();
    let arrow = StackDefinition {
        id: 41,
        limit: 10,
        kind: StackKind::Ammunition {
            category: AmmoCategory::Arrow,
            quality: 2,
        },
    };
    let shell = StackDefinition {
        id: 42,
        kind: StackKind::Ammunition {
            category: AmmoCategory::Shell,
            quality: 1,
        },
        ..arrow
    };
    let arrows = add(&mut space, player, arrow, 1);
    let shells = add(&mut space, player, shell, 2);
    space.load_ammunition(player, shells, 42).unwrap();
    space.load_ammunition(player, arrows, 41).unwrap();
    let target = space
        .spawn_monster(test_monster(), SPAWN + Vec2::X * 5.0)
        .unwrap();
    assert_eq!(space.player(player).unwrap().hand_stats().attack, 19);
    space.attack(player, ActorId::new(target.number())).unwrap();
    space.step();
    let state = space.player(player).unwrap().inventory();
    assert_eq!(state.loaded[0], None);
    assert_eq!(state.loaded[1].unwrap().quantity(), 2);
    assert_eq!(space.player(player).unwrap().hand_stats().attack, 16);
    let events = space.take_events();
    assert!(events.contains(&DomainEvent::AmmunitionSpent {
        player,
        category: AmmoCategory::Arrow,
        quantity: 0,
        attack: 16,
        revision: state.revision,
    }));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, DomainEvent::ProjectileLaunched(_)))
    );
    for _ in 0..24 {
        space.step();
    }
    let events = space.take_events();
    assert!(events.contains(&DomainEvent::RangedAttackEmpty {
        attacker: player,
        tick: Tick::new(19)
    }));
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, DomainEvent::ProjectileLaunched(_)))
    );
}

#[test]
fn ranged_attack_captures_loaded_ammunition_quality() {
    let resolve = |quality, reload| {
        let mut space = space(2);
        let player = entered(&mut space, "archer");
        let weapon = crate::ItemInstance {
            id: crate::ItemInstanceId::new(80),
            equipment: test_weapon(WeaponFamily::Bow),
        };
        space
            .players
            .get_mut(&player)
            .unwrap()
            .collect_item(weapon)
            .unwrap();
        space.equip(player, weapon.id).unwrap();
        let arrow = StackDefinition {
            id: 41,
            limit: 10,
            kind: StackKind::Ammunition {
                category: AmmoCategory::Arrow,
                quality,
            },
        };
        let slot = add(&mut space, player, arrow, 1);
        space.load_ammunition(player, slot, arrow.id).unwrap();
        let target = space
            .spawn_monster(test_monster(), SPAWN + Vec2::X * 6.0)
            .unwrap();
        space.attack(player, ActorId::new(target.number())).unwrap();
        space.step();
        assert!(space.player(player).unwrap().inventory().loaded[0].is_none());
        if reload {
            let alternate = StackDefinition {
                id: 42,
                kind: StackKind::Ammunition {
                    category: AmmoCategory::Arrow,
                    quality: 0,
                },
                ..arrow
            };
            let slot = add(&mut space, player, alternate, 1);
            space.load_ammunition(player, slot, alternate.id).unwrap();
        }
        for _ in 0..8 {
            space.step();
        }
        space
            .take_events()
            .into_iter()
            .find_map(|event| match event {
                DomainEvent::ProjectileEnded(shot) => Some(shot.result),
                _ => None,
            })
            .expect("the only released shot resolves before the next attempt")
    };
    assert_eq!(resolve(2, true), resolve(2, false));
    assert_ne!(resolve(2, true), resolve(0, false));
}

#[test]
fn ammunition_quality_uses_the_attribute_at_release() {
    let outcomes = |buy_attribute| {
        let mut space = super::progression::advancing_space();
        let player = entered(&mut space, "launcher");
        space.award_experience(player, 30, Tick::ZERO);
        let weapon = crate::ItemInstance {
            id: crate::ItemInstanceId::new(80),
            equipment: test_weapon(WeaponFamily::Launcher),
        };
        space
            .players
            .get_mut(&player)
            .unwrap()
            .collect_item(weapon)
            .unwrap();
        space.equip(player, weapon.id).unwrap();
        let shell = StackDefinition {
            id: 41,
            limit: 10,
            kind: StackKind::Ammunition {
                category: AmmoCategory::Shell,
                quality: 1,
            },
        };
        let slot = add(&mut space, player, shell, 3);
        space.load_ammunition(player, slot, shell.id).unwrap();
        let target = space
            .spawn_monster(test_monster(), SPAWN + Vec2::X * 6.0)
            .unwrap();
        space.attack(player, ActorId::new(target.number())).unwrap();
        space.step();
        assert_eq!(space.projectiles.len(), 1);
        let before = space.players[&player].inventory();
        assert_eq!(space.players[&player].hand_stats().attack, 22);
        if buy_attribute {
            space
                .allocate(player, crate::Attribute::Concentration)
                .unwrap();
            assert_eq!(
                space.players[&player].inventory().revision,
                before.revision + 1
            );
            assert_eq!(space.players[&player].hand_stats().attack, 23);
        }
        for _ in 0..42 {
            space.step();
        }
        let damage: Vec<_> = space
            .take_events()
            .into_iter()
            .filter_map(|event| {
                let DomainEvent::ProjectileEnded(shot) = event else {
                    return None;
                };
                match shot.result {
                    ProjectileResult::Attack(crate::MeleeOutcome::Hit { damage, .. }) => {
                        Some(damage)
                    }
                    other => panic!("expected a landed shot, got {other:?}"),
                }
            })
            .collect();
        <[u32; 2]>::try_from(damage).expect("exactly two shots resolve")
    };
    let before = outcomes(false);
    assert_eq!(outcomes(true), [before[0], before[1] + 1]);
}
