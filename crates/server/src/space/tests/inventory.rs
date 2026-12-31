use super::*;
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
