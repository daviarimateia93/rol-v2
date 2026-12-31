use super::*;
use crate::ItemInstanceId;
use crate::{
    EquipmentAction, EquipmentDegree, EquipmentDenial, EquipmentDrop, EquipmentOutcome, Gem,
    GradeBonus, RefinementStep, Socket, StackDefinition, StackKind, WeaponFamily,
};

const RESIN: u16 = 14;
const GEM: u16 = 15;

fn weapon(family: WeaponFamily, maximum: u16, wear_chance: u16) -> crate::Equipment {
    crate::Equipment {
        degree: EquipmentDegree {
            maximum,
            wear_chance,
            wear_loss: 1,
            schedule: 1,
            repair_rate: [1, 6],
        },
        ..test_weapon(family)
    }
}

fn schedule() -> Vec<RefinementStep> {
    [(2, 0, 1, 10_000, 0), (4, 1, 2, 10_000, 1), (6, 2, 3, 0, 1)]
        .map(|(attack, hit, cost, chance, downgrade)| RefinementStep {
            bonus: GradeBonus { attack, hit },
            material: Some((RESIN, cost)),
            coins: 0,
            chance,
            downgrade,
        })
        .into()
}

fn collect_fixture(
    space: &mut Space<Heightmap>,
    player: PlayerId,
    id: u64,
    equipment: crate::Equipment,
    parameters: EquipmentDrop,
) -> ItemInstanceId {
    let id = ItemInstanceId::new(id);
    let item = ItemInstance::from_drop(id, equipment, parameters, 12, Tick::new(1));
    space
        .players
        .get_mut(&player)
        .unwrap()
        .collect_item(item)
        .unwrap();
    id
}

fn owned(space: &Space<Heightmap>, player: PlayerId, id: ItemInstanceId) -> ItemInstance {
    space.player(player).unwrap().owned_equipment(id).unwrap()
}

#[test]
fn equipment_instance_state_survives_inventory_moves() {
    let mut space = space(1);
    let player = entered(&mut space, "smith");
    let weapon = weapon(WeaponFamily::Waystaff, 24, 10_000);
    let first = collect_fixture(
        &mut space,
        player,
        90,
        weapon,
        EquipmentDrop {
            condition: Some([18, 18]),
            socket_chance: 10_000,
        },
    );
    let other = collect_fixture(&mut space, player, 91, weapon, EquipmentDrop::default());
    let original = owned(&space, player, first);
    assert_eq!(
        (original.condition(), original.socket()),
        (18, Socket::Empty)
    );
    let unmodified = owned(&space, player, other);
    assert_eq!(
        (unmodified.condition(), unmodified.socket()),
        (24, Socket::Absent)
    );
    space.equip(player, first).unwrap();
    space.equip(player, other).unwrap();
    space.unequip(player, other).unwrap();
    assert_eq!(owned(&space, player, first), original);
    assert_eq!(owned(&space, player, other), unmodified);
    space.equip(player, first).unwrap();
    let death = space.tick().next();
    space
        .players
        .get_mut(&player)
        .unwrap()
        .take_damage(1, death);
    assert_eq!(owned(&space, player, first).condition(), 18);
    space
        .players
        .get_mut(&player)
        .unwrap()
        .take_damage(500, death);
    for _ in 0..=5 * rol_sim::TICKS_PER_SECOND {
        space.step();
    }
    assert!(space.player(player).unwrap().health() > 0);
    assert_eq!(owned(&space, player, first), original);
}

#[test]
fn item_upgrades_and_repair_are_atomic() {
    let mut space = space(1).with_refinement([(1, schedule())]);
    let player = entered(&mut space, "smith");
    let id = collect_fixture(
        &mut space,
        player,
        90,
        weapon(WeaponFamily::Waystaff, 24, 0),
        EquipmentDrop {
            condition: Some([18, 18]),
            socket_chance: 10_000,
        },
    );
    let actor = space.players.get_mut(&player).unwrap();
    actor.credit_drop(3).unwrap();
    actor
        .collect_stack(
            ItemStack::new(
                StackDefinition {
                    id: RESIN,
                    limit: 50,
                    kind: StackKind::Material,
                },
                10,
            )
            .unwrap(),
        )
        .unwrap();
    actor
        .collect_stack(
            ItemStack::new(
                StackDefinition {
                    id: GEM,
                    limit: 10,
                    kind: StackKind::Gem(Gem {
                        hit: 2,
                        families: [true, false, true, true, false],
                    }),
                },
                1,
            )
            .unwrap(),
        )
        .unwrap();
    space.equip(player, id).unwrap();
    let gem_slot = space
        .player(player)
        .unwrap()
        .inventory()
        .bag
        .iter()
        .position(|slot| {
            slot.and_then(crate::BagEntry::stack)
                .is_some_and(|stack| stack.definition.id == GEM)
        })
        .unwrap();
    assert_eq!(
        space.modify_equipment(
            player,
            id,
            EquipmentAction::Socket {
                slot: gem_slot,
                definition: GEM
            }
        ),
        Ok(EquipmentOutcome::Socketed)
    );
    let base_attack = space.player(player).unwrap().hand_stats().attack;
    for grade in 0..2 {
        assert_eq!(
            space.modify_equipment(player, id, EquipmentAction::Refine { grade }),
            Ok(EquipmentOutcome::Refined)
        );
    }
    let before = owned(&space, player, id);
    assert_eq!(before.grade(), 2);
    assert_eq!(
        space.player(player).unwrap().hand_stats().attack,
        base_attack + 4
    );
    let revision = space.player(player).unwrap().inventory().revision;
    let _ = space.take_events();
    assert_eq!(
        space.modify_equipment(player, id, EquipmentAction::Refine { grade: 1 }),
        Err(EquipmentDenial::StaleEquipment)
    );
    assert!(space.take_events().is_empty());
    assert_eq!(space.next_refinement, 2);
    assert_eq!(
        space.modify_equipment(player, id, EquipmentAction::Refine { grade: 2 }),
        Ok(EquipmentOutcome::RefinementFailed)
    );
    let after = owned(&space, player, id);
    assert_eq!(after.grade(), 1);
    assert_eq!(after.condition(), before.condition());
    assert_eq!(after.socket(), before.socket());
    assert_eq!(
        space.player(player).unwrap().hand_stats().attack,
        base_attack + 2
    );
    assert_eq!(
        space.player(player).unwrap().inventory().revision,
        revision + 1
    );
    assert!(
        space
            .take_events()
            .contains(&DomainEvent::EquipmentModified {
                player,
                change: Box::new(crate::EquipmentChange {
                    outcome: EquipmentOutcome::RefinementFailed,
                    attempted_grade: Some(3),
                    before,
                    after,
                    material: Some((RESIN, 3)),
                    coins: 0,
                }),
                money: 3,
                tick: space.tick().next(),
            })
    );
    assert_eq!(
        space.modify_equipment(player, id, EquipmentAction::Repair { quote: 2 }),
        Err(EquipmentDenial::StaleEquipment)
    );
    assert_eq!(
        space.modify_equipment(player, id, EquipmentAction::Repair { quote: 1 }),
        Ok(EquipmentOutcome::Repaired)
    );
    let repaired = owned(&space, player, id);
    assert_eq!(
        (repaired.condition(), repaired.grade(), repaired.socket()),
        (24, 1, before.socket())
    );
    assert_eq!(space.player(player).unwrap().money(), 2);
    assert!(space.take_events().iter().any(|event| matches!(
        event,
        DomainEvent::InventoryChanged {
            wallet: Some(2),
            ..
        }
    )));

    let row = &mut space.refinement.get_mut(&1).unwrap()[1];
    row.chance = 0;
    assert_eq!(
        space.modify_equipment(player, id, EquipmentAction::Refine { grade: 1 }),
        Ok(EquipmentOutcome::RefinementFailed)
    );
    assert_eq!(owned(&space, player, id).grade(), 0);
    assert_eq!(
        space.player(player).unwrap().hand_stats().attack,
        base_attack
    );
}

#[test]
fn accepted_attempts_spend_equipment_wear_once() {
    let mut space = space(1);
    let player = entered(&mut space, "smith");
    let id = collect_fixture(
        &mut space,
        player,
        90,
        weapon(WeaponFamily::Waystaff, 1, 10_000),
        EquipmentDrop::default(),
    );
    space.equip(player, id).unwrap();
    let target = space
        .spawn_monster(
            MonsterFactory {
                combat: combat(1),
                ..test_monster()
            },
            SPAWN + Vec2::X,
        )
        .unwrap();
    let target = ActorId::new(target.number());
    space.attack(player, target).unwrap();
    space.step();
    let state = space.player(player).unwrap().inventory();
    assert_eq!(state.main_hand.unwrap().condition(), 0);
    assert_eq!(space.player(player).unwrap().equipment_visual(), Some(1));
    assert_eq!(space.player(player).unwrap().attack_target(), None);
    assert_eq!(
        space.attack(player, target),
        Err(AttackDenial::BrokenWeapon)
    );
    assert!(space.take_events().iter().any(|event| matches!(event, DomainEvent::Strike {
        attacker, presentation, .. } if attacker.number() == player.number() && presentation.visual == Some(1)
        && presentation.interval_ticks == 24)));
    space.unequip(player, id).unwrap();
    assert_eq!(space.equip(player, id), Err(EquipmentDenial::Broken));
    space
        .players
        .get_mut(&player)
        .unwrap()
        .credit_drop(1)
        .unwrap();
    space
        .modify_equipment(player, id, EquipmentAction::Repair { quote: 1 })
        .unwrap();
    space.equip(player, id).unwrap();
    assert_eq!(owned(&space, player, id).condition(), 1);
}

#[test]
fn a_last_round_and_break_share_one_owner_revision() {
    let mut space = space(1);
    let player = entered(&mut space, "archer");
    let item = collect_fixture(
        &mut space,
        player,
        90,
        weapon(WeaponFamily::Bow, 1, 10_000),
        EquipmentDrop::default(),
    );
    let actor = space.players.get_mut(&player).unwrap();
    actor
        .collect_stack(
            ItemStack::new(
                StackDefinition {
                    id: 41,
                    limit: 99,
                    kind: StackKind::Ammunition {
                        category: AmmoCategory::Arrow,
                        quality: 0,
                    },
                },
                1,
            )
            .unwrap(),
        )
        .unwrap();
    space.load_ammunition(player, 1, 41).unwrap();
    space.equip(player, item).unwrap();
    let before = space.player(player).unwrap().inventory().revision;
    let enemy = space
        .spawn_monster(test_monster(), SPAWN + Vec2::X * 5.0)
        .unwrap();
    let _ = space.take_events();
    space.attack(player, ActorId::new(enemy.number())).unwrap();
    space.step();
    let state = space.player(player).unwrap().inventory();
    assert_eq!(state.revision, before + 1);
    assert_eq!(state.main_hand.unwrap().condition(), 0);
    assert_eq!(state.loaded, [None; 2]);
    let events = space.take_events();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, DomainEvent::AmmunitionSpent { .. }))
    );
    let launch = events
        .iter()
        .find_map(|event| match event {
            DomainEvent::ProjectileLaunched(shot) => Some(*shot),
            _ => None,
        })
        .unwrap();
    while space.tick() < launch.due {
        space.step();
    }
    assert!(space.take_events().iter().any(|event| matches!(event,
        DomainEvent::ProjectileEnded(end) if end.id == launch.id && matches!(end.result, ProjectileResult::Attack(_)))));
}

#[test]
fn equipment_degree_composes_with_eligibility_and_modifiers() {
    use crate::{CastTarget, Passive, PassiveEffect, PassiveRank};

    let wind = super::active_skills::WIND;
    let mut space = super::progression::advancing_space()
        .with_refinement([(1, schedule())])
        .with_skills([wind]);
    let rules = space.progression.take().unwrap().with_passives([
        Some(Passive {
            id: 2,
            class_line: None,
            weapon: Some(WeaponFamily::Waystaff),
            ranks: [
                PassiveRank {
                    minimum_level: 2,
                    cost: 1,
                    effect: PassiveEffect::SpeedTenths(5),
                },
                PassiveRank {
                    minimum_level: 3,
                    cost: 2,
                    effect: PassiveEffect::SpeedTenths(7),
                },
            ],
        }),
        None,
        None,
        None,
        None,
    ]);
    let mut space = space.with_progression(rules);
    let player = entered(&mut space, "fighter");
    space.award_experience(player, 30, Tick::ZERO);
    space.learn_passive(player, 2, 1).unwrap();
    let staff = collect_fixture(
        &mut space,
        player,
        90,
        weapon(WeaponFamily::Waystaff, 1, 10_000),
        EquipmentDrop {
            condition: None,
            socket_chance: 10_000,
        },
    );
    let actor = space.players.get_mut(&player).unwrap();
    for (definition, quantity) in [
        (
            StackDefinition {
                id: RESIN,
                limit: 10,
                kind: StackKind::Material,
            },
            10,
        ),
        (
            StackDefinition {
                id: GEM,
                limit: 10,
                kind: StackKind::Gem(Gem {
                    hit: 2,
                    families: [true, false, false, false, false],
                }),
            },
            1,
        ),
    ] {
        actor
            .collect_stack(ItemStack::new(definition, quantity).unwrap())
            .unwrap();
    }
    let base = space.progression_view(player).unwrap();
    space.equip(player, staff).unwrap();
    let plain = space.progression_view(player).unwrap().melee;
    space
        .modify_equipment(
            player,
            staff,
            EquipmentAction::Socket {
                slot: 2,
                definition: GEM,
            },
        )
        .unwrap();
    let socketed = space.progression_view(player).unwrap().melee;
    assert_eq!(socketed.hit, plain.hit + 2);
    let mut defender = combat(100);
    defender.melee.dodge = plain.hit;
    let defence = crate::combat::Combat::new(defender).defence();
    // Hit chances at this dodge are 85% and 87%, both outside the clamps.
    assert!((0..512).any(|seed| {
        let rolled = |stats: crate::combat::MeleeStats| {
            stats.resolve_seeded(defence, seed, player.number(), 91, Tick::new(12))
        };
        rolled(plain) == crate::combat::Strike::Miss
            && matches!(rolled(socketed), crate::combat::Strike::Landed { .. })
    }));
    for grade in 0..2 {
        space
            .modify_equipment(player, staff, EquipmentAction::Refine { grade })
            .unwrap();
    }
    let graded = space.progression_view(player).unwrap();
    assert_eq!(graded.melee.hit, base.melee.hit + 3);
    assert_eq!(graded.melee.attack, 24);
    assert!(graded.passives[0].unwrap().active);
    assert!((graded.speed - (base.speed + 0.5)).abs() < 0.001);
    space
        .modify_equipment(player, staff, EquipmentAction::Refine { grade: 2 })
        .unwrap();
    let downgraded = space.progression_view(player).unwrap();
    assert_eq!(downgraded.melee.hit, base.melee.hit + 2);
    assert_eq!(downgraded.melee.attack, 22);
    space
        .cast_skill(player, wind.id, CastTarget::SelfTarget)
        .unwrap();
    for _ in 0..=wind.cast_ticks {
        space.step();
    }
    assert_eq!(owned(&space, player, staff).condition(), 1);
    assert!((space.player(player).unwrap().speed() - downgraded.speed * 1.1).abs() < 0.001);
    let target = space
        .spawn_monster(test_monster(), SPAWN + Vec2::X)
        .unwrap();
    space.attack(player, ActorId::new(target.number())).unwrap();
    space.step();
    assert!(space.player(player).unwrap().broken_hand());
    let broken = space.progression_view(player).unwrap();
    assert_eq!(broken.melee.hit, base.melee.hit);
    assert_eq!(broken.melee.attack, base.melee.attack);
    assert!(!broken.passives[0].unwrap().active);
    assert_eq!(broken.passives[0].unwrap().rank, 1);
    assert!((space.player(player).unwrap().speed() - base.speed * 1.1).abs() < 0.001);
    space
        .players
        .get_mut(&player)
        .unwrap()
        .credit_drop(1)
        .unwrap();
    space
        .modify_equipment(player, staff, EquipmentAction::Repair { quote: 1 })
        .unwrap();
    let repaired = space.progression_view(player).unwrap();
    assert_eq!(repaired.melee, downgraded.melee);
    assert!(repaired.passives[0].unwrap().active);
    assert!((space.player(player).unwrap().speed() - downgraded.speed * 1.1).abs() < 0.001);
}

#[test]
fn ordered_refine_rolls_keep_same_tick_attempts_distinct() {
    let roll =
        |seed, attempt| crate::random::inclusive(seed, 90, 1, 0x4445_4704_u64 ^ attempt, 0, 9_999);
    let seed = (0..100)
        .find(|&seed| roll(seed, 0) > roll(seed, 1))
        .unwrap();
    let chance = roll(seed, 0) as u16;
    let play = |with_refusal| {
        let mut steps = schedule();
        steps[0].chance = chance;
        let mut space = space(1).with_refinement([(1, steps)]);
        space.seed = seed;
        let player = entered(&mut space, "smith");
        let id = collect_fixture(
            &mut space,
            player,
            90,
            weapon(WeaponFamily::Waystaff, 24, 0),
            EquipmentDrop::default(),
        );
        space
            .players
            .get_mut(&player)
            .unwrap()
            .collect_stack(
                ItemStack::new(
                    StackDefinition {
                        id: RESIN,
                        limit: 10,
                        kind: StackKind::Material,
                    },
                    2,
                )
                .unwrap(),
            )
            .unwrap();
        assert_eq!(
            space.modify_equipment(player, id, EquipmentAction::Refine { grade: 0 }),
            Ok(EquipmentOutcome::RefinementFailed)
        );
        if with_refusal {
            assert_eq!(
                space.modify_equipment(player, id, EquipmentAction::Refine { grade: 2 }),
                Err(EquipmentDenial::StaleEquipment)
            );
        }
        assert_eq!(
            space.modify_equipment(player, id, EquipmentAction::Refine { grade: 0 }),
            Ok(EquipmentOutcome::Refined)
        );
        assert_eq!(owned(&space, player, id).grade(), 1);
        assert_eq!(space.next_refinement, 2);
    };
    play(false);
    play(true);
}

#[test]
fn configured_wear_keeps_the_same_melee_outcome_including_last_miss() {
    fn attempt(seed: u64, chance: u16, condition: u16) -> (MeleeOutcome, u16) {
        let mut space = space(1);
        space.seed = seed;
        let player = entered(&mut space, "smith");
        let id = collect_fixture(
            &mut space,
            player,
            90,
            weapon(WeaponFamily::Waystaff, condition, chance),
            EquipmentDrop::default(),
        );
        space.equip(player, id).unwrap();
        let mut enemy = test_monster();
        enemy.combat.melee.dodge = 100;
        let target = space.spawn_monster(enemy, SPAWN + Vec2::X).unwrap();
        space.attack(player, ActorId::new(target.number())).unwrap();
        space.step();
        let outcome = space
            .take_events()
            .into_iter()
            .find_map(|event| match event {
                DomainEvent::Strike {
                    attacker, outcome, ..
                } if attacker.number() == player.number() => Some(outcome),
                _ => None,
            })
            .unwrap();
        (outcome, owned(&space, player, id).condition())
    }

    let mut varied = [false; 2];
    let mut saw_last_miss = false;
    for seed in 0..16 {
        let (normal, _) = attempt(seed, 0, 3);
        let (intermediate, remaining) = attempt(seed, 5_000, 3);
        assert_eq!(normal, intermediate);
        varied[usize::from(remaining == 2)] = true;
        let (last, broken) = attempt(seed, 10_000, 1);
        assert_eq!(last, normal);
        assert_eq!(broken, 0);
        saw_last_miss |= last == MeleeOutcome::Miss;
    }
    assert_eq!(varied, [true; 2]);
    assert!(saw_last_miss);
}
