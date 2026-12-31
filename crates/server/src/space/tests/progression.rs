use super::*;
use crate::space::fight::HitKind;
use crate::{
    Attribute, Class, EquipmentRequirements, ProgressionChange, ProgressionDenial, RequiredClass,
};

pub(super) fn advancing_space() -> Space<Heightmap> {
    let attributes = PrimaryAttributes {
        strength: 12,
        dexterity: 9,
        intelligence: 10,
        concentration: 9,
        charm: 10,
        sense: 10,
    };
    let profile = PlayerProfile {
        attributes,
        combat: CombatProfile {
            melee: attributes.melee(10),
            ..combat(100)
        },
    };
    let rules = ProgressionRules::new(
        1,
        vec![30, 45, 60, 90],
        2,
        1,
        3,
        [
            Class {
                id: 1,
                parent: None,
                minimum_level: 1,
                health_bonus: 0,
                hit_bonus: 0,
            },
            Class {
                id: 2,
                parent: Some(1),
                minimum_level: 2,
                health_bonus: 8,
                hit_bonus: 0,
            },
            Class {
                id: 4,
                parent: Some(1),
                minimum_level: 2,
                health_bonus: 4,
                hit_bonus: 1,
            },
            Class {
                id: 6,
                parent: Some(2),
                minimum_level: 4,
                health_bonus: 16,
                hit_bonus: 0,
            },
        ],
    );
    Space::new(test_ground(), REGION, 4, PlayerFactory::new(SPAWN, profile))
        .unwrap()
        .with_progression(rules)
}

#[test]
fn a_lethal_skill_hit_distributes_xp_once_and_reserves_loot_independently() {
    let mut space = advancing_space();
    let first = entered(&mut space, "one");
    let second = entered(&mut space, "two");
    let monster = space
        .spawn_monster(
            MonsterFactory {
                experience: 30,
                ..test_monster()
            },
            SPAWN + Vec2::X,
        )
        .unwrap();
    let tick = Tick::new(4);
    space.hit_monster(first, monster, 40, super::test_melee_hit(), tick);
    space.hit_monster(second, monster, 100, HitKind::Skill(CastId(90)), tick);
    space.hit_monster(second, monster, 100, HitKind::Skill(CastId(91)), tick);
    let awards: Vec<_> = space
        .take_events()
        .into_iter()
        .filter_map(|event| match event {
            DomainEvent::ProgressionChanged {
                player,
                state,
                change,
                tick: at,
            } => Some((player, state.state.experience, change, at)),
            _ => None,
        })
        .collect();
    assert_eq!(
        awards,
        [
            (
                first,
                20,
                ProgressionChange::Experience {
                    amount: 20,
                    levels: 0
                },
                tick
            ),
            (
                second,
                10,
                ProgressionChange::Experience {
                    amount: 10,
                    levels: 0
                },
                tick
            ),
        ]
    );
    assert!(space.drops.values().all(|drop| drop.owner == first));
}

#[test]
fn allocation_changes_the_next_walk_and_promotion_preserves_health_deficit() {
    let mut space = advancing_space();
    let player = entered(&mut space, "player");
    assert_eq!(
        space.promote(player, 2),
        Err(ProgressionDenial::LevelRequired)
    );
    let actor = space.players.get_mut(&player).unwrap();
    actor.take_damage(28, Tick::ZERO);
    space.award_experience(player, 30, Tick::ZERO);
    assert_eq!(
        (
            space.players[&player].health(),
            space.players[&player].maximum_health()
        ),
        (75, 103)
    );
    space.promote(player, 2).unwrap();
    assert_eq!(
        (
            space.players[&player].health(),
            space.players[&player].maximum_health()
        ),
        (83, 111)
    );
    assert_eq!(
        space.promote(player, 4),
        Err(ProgressionDenial::InvalidPromotion)
    );
    assert_eq!(
        space.allocate(player, Attribute::Charm),
        Err(ProgressionDenial::ReadOnlyAttribute)
    );
    space.walk_to(player, SPAWN + Vec2::X * 8.0).unwrap();
    space.allocate(player, Attribute::Dexterity).unwrap();
    space.take_events();
    space.step();
    let walk = Walk {
        start: Tick::new(1),
        from: Vec3::new(SPAWN.x, 2.0, SPAWN.y),
        move_goal: Some(SPAWN + Vec2::X * 8.0),
        speed: 5.0,
    };
    assert!(
        space
            .take_events()
            .contains(&DomainEvent::WalkChanged { player, walk })
    );
    assert_eq!(space.players[&player].position().x, SPAWN.x + 0.25);
    space.award_experience(player, 105, Tick::new(1));
    let before = space.progression_view(player).unwrap();
    assert_eq!(before.state.level, 4);
    space.promote(player, 6).unwrap();
    let after = space.progression_view(player).unwrap();
    assert_eq!(after.maximum_health, before.maximum_health + 8);
    assert_eq!(after.health, before.health + 8);
}

#[test]
fn a_class_restricted_hand_is_checked_before_a_promotion_commits() {
    let mut space = advancing_space();
    let player = entered(&mut space, "player");
    let item = ItemInstance::new(
        crate::ItemInstanceId::new(90),
        crate::Equipment {
            degree: crate::EquipmentDegree {
                maximum: 1,
                wear_chance: 10_000,
                ..test_weapon(crate::WeaponFamily::Waystaff).degree
            },
            requirements: EquipmentRequirements {
                level: Some(2),
                class: Some(RequiredClass::Exact(2)),
                primaries: [12, 0, 0, 0, 0, 0],
            },
            ..test_weapon(crate::WeaponFamily::Waystaff)
        },
    );
    space
        .players
        .get_mut(&player)
        .unwrap()
        .collect_item(item)
        .unwrap();
    assert_eq!(
        space.equip(player, item.id),
        Err(crate::EquipmentDenial::Requirements)
    );
    space.award_experience(player, 135, Tick::ZERO);
    space.promote(player, 2).unwrap();
    space.equip(player, item.id).unwrap();
    let assert_promotion_denied = |space: &mut Space<Heightmap>| {
        let inventory = space.players[&player].inventory();
        let state = space.progression_view(player);
        space.take_events();
        assert_eq!(
            space.promote(player, 6),
            Err(ProgressionDenial::IneligibleHand)
        );
        assert_eq!(space.players[&player].inventory(), inventory);
        assert_eq!(space.progression_view(player), state);
        assert!(space.take_events().is_empty());
    };
    assert_promotion_denied(&mut space);
    let target = space
        .spawn_monster(test_monster(), SPAWN + Vec2::X)
        .unwrap();
    space.attack(player, ActorId::new(target.number())).unwrap();
    space.step();
    assert!(space.player(player).unwrap().broken_hand());
    assert_promotion_denied(&mut space);
}

#[test]
fn death_preserves_advancement_and_respawns_with_the_effective_maximum() {
    let mut space = advancing_space();
    let player = entered(&mut space, "player");
    space.award_experience(player, 48, Tick::ZERO);
    space.promote(player, 2).unwrap();
    space.allocate(player, Attribute::Concentration).unwrap();
    let state = space.progression_view(player).unwrap().state;
    space
        .players
        .get_mut(&player)
        .unwrap()
        .take_damage(u64::MAX, Tick::new(1));
    assert_eq!(
        space.allocate(player, Attribute::Sense),
        Err(ProgressionDenial::Dead)
    );
    assert_eq!(space.progression_view(player).unwrap().health, 0);
    for _ in 0..101 {
        space.step();
    }
    let after = space.progression_view(player).unwrap();
    assert_eq!(after.state, state);
    assert_eq!((after.health, after.maximum_health), (111, 111));
}

#[test]
fn death_followed_by_respawn_does_not_restore_contribution() {
    let mut space = advancing_space();
    let wounded = entered(&mut space, "wounded");
    let survivor = entered(&mut space, "survivor");
    let monster = space
        .spawn_monster(
            MonsterFactory {
                experience: 30,
                ..test_monster()
            },
            SPAWN + Vec2::X,
        )
        .unwrap();
    space
        .players
        .get_mut(&wounded)
        .unwrap()
        .take_damage(99, Tick::ZERO);
    space.hit_monster(wounded, monster, 25, super::test_melee_hit(), Tick::ZERO);
    space.hit_monster(survivor, monster, 5, super::test_melee_hit(), Tick::ZERO);
    for _ in 0..120 {
        space.step();
    }
    assert!(space.player(wounded).unwrap().health() > 0);
    assert!(space.take_events().iter().any(|event| matches!(event,
        DomainEvent::PlayerRespawned { player, .. } if *player == wounded
    )));
    assert_eq!(
        space.monsters[&monster].contributors().collect::<Vec<_>>(),
        [(survivor, 5)]
    );
    space.hit_monster(survivor, monster, 30, super::test_melee_hit(), space.tick());
    assert_eq!(space.progression_view(wounded).unwrap().state.level, 1);
    assert_eq!(space.progression_view(survivor).unwrap().state.level, 2);
}

#[test]
fn leaving_or_resetting_the_fight_clears_contribution_before_the_next_kill() {
    let mut space = advancing_space();
    let old = entered(&mut space, "old");
    let new = entered(&mut space, "new");
    let monster = space
        .spawn_monster(
            MonsterFactory {
                experience: 30,
                ..test_monster()
            },
            SPAWN + Vec2::X,
        )
        .unwrap();
    let hit = || super::test_melee_hit();
    space.hit_monster(old, monster, 25, hit(), Tick::ZERO);
    space.teleport(old, Vec2::splat(59.0)).unwrap();
    for _ in 0..20 {
        space.step();
    }
    assert_eq!(space.monsters[&monster].health(), 60);
    assert_eq!(space.monsters[&monster].contributors().count(), 0);
    space.hit_monster(old, monster, 30, hit(), space.tick());
    space.leave(old).unwrap();
    space.hit_monster(new, monster, 30, hit(), space.tick());
    assert_eq!(space.progression_view(new).unwrap().state.level, 2);
    assert!(space.drops.values().all(|drop| drop.owner == new));
}

#[test]
fn growing_the_hand_preserves_the_strike_deadline_and_supports_the_reachable_extremes() {
    let mut space = advancing_space();
    let player = entered(&mut space, "player");
    let monster = space
        .spawn_monster(test_monster(), SPAWN + Vec2::X)
        .unwrap();
    let defence = space.monsters[&monster].melee_defence();
    let actor = space.players.get_mut(&player).unwrap();
    let base = actor.attributes();
    let staff = test_weapon(crate::WeaponFamily::Waystaff);
    let id = crate::ItemInstanceId::new(99);
    actor.collect_item(ItemInstance::new(id, staff)).unwrap();
    space.equip(player, id).unwrap();
    assert!(
        space
            .players
            .get_mut(&player)
            .unwrap()
            .strike(1, Tick::new(1), monster, 1.0, defence)
            .is_some()
    );
    space.award_experience(player, 225, Tick::new(1));
    space.promote(player, 2).unwrap();
    space.promote(player, 6).unwrap();
    assert_eq!(space.players[&player].maximum_health(), 128);
    for _ in 0..8 {
        space.allocate(player, Attribute::Strength).unwrap();
    }
    let actor = space.players.get_mut(&player).unwrap();
    assert_eq!(actor.hand_stats().attack, 24);
    assert!(
        actor
            .strike(1, Tick::new(24), monster, 1.0, defence)
            .is_none()
    );
    assert!(
        actor
            .strike(1, Tick::new(25), monster, 1.0, defence)
            .is_some()
    );
    space.unequip(player, id).unwrap();
    assert_eq!(space.players[&player].hand_stats().attack, 20);
    let mobility = PrimaryAttributes {
        strength: 8,
        dexterity: 11,
        concentration: 11,
        ..base
    };
    let profile = PlayerProfile {
        attributes: mobility,
        combat: CombatProfile {
            melee: mobility.melee(10),
            ..combat(100)
        },
    };
    let profile = profile.progressed([0, 8, 0, 0, 0, 0], (12, 0)).unwrap();
    assert_eq!(profile.attributes.movement_speed(), 6.8);
    assert_eq!(
        profile
            .hand_with(test_weapon(crate::WeaponFamily::LightBlade).weapon)
            .unwrap()
            .attack,
        20
    );
}

#[test]
fn buying_a_rank_spends_once_and_the_first_walk_uses_the_new_speed() {
    use crate::{Passive, PassiveEffect, PassiveRank};
    let mut space = advancing_space();
    let trail = Passive {
        id: 2,
        class_line: None,
        weapon: None,
        ranks: [
            PassiveRank {
                minimum_level: 2,
                cost: 1,
                effect: PassiveEffect::SpeedTenths(2),
            },
            PassiveRank {
                minimum_level: 3,
                cost: 2,
                effect: PassiveEffect::SpeedTenths(4),
            },
        ],
    };
    space.progression = space
        .progression
        .take()
        .map(|rules| rules.with_passives([Some(trail), None, None, None, None]));
    let player = entered(&mut space, "visitor");
    assert_eq!(
        space.learn_passive(player, 2, 1),
        Err(ProgressionDenial::LevelRequired)
    );
    assert_eq!(
        space.learn_passive(player, 2, 2),
        Err(ProgressionDenial::InvalidPassiveRank)
    );
    space.award_experience(player, 30, Tick::ZERO);
    let goal = SPAWN + Vec2::X * 8.0;
    space.walk_to(player, goal).unwrap();
    space.take_events();
    space.learn_passive(player, 2, 1).unwrap();
    let state = space.progression_view(player).unwrap();
    assert_eq!(state.state.skill_points, 0);
    assert_eq!(state.speed, 5.0);
    assert_eq!(state.passives[0].unwrap().rank, 1);
    assert!(
        space
            .take_events()
            .contains(&DomainEvent::ProgressionChanged {
                player,
                state,
                change: ProgressionChange::LearnedPassive { skill: 2, rank: 1 },
                tick: Tick::new(1),
            })
    );
    let inventory = space.players[&player].inventory();
    assert_eq!(
        space.learn_passive(player, 2, 1),
        Err(ProgressionDenial::PassiveAlreadyLearned)
    );
    assert_eq!(
        space.learn_passive(player, 2, 2),
        Err(ProgressionDenial::LevelRequired)
    );
    assert_eq!(space.players[&player].inventory(), inventory);
    assert!(space.take_events().is_empty());
    space.step();
    assert!(space.take_events().contains(&DomainEvent::WalkChanged {
        player,
        walk: Walk {
            start: Tick::new(1),
            from: Vec3::new(SPAWN.x, 2.0, SPAWN.y),
            move_goal: Some(goal),
            speed: 5.0,
        },
    }));
    assert_eq!(space.players[&player].position().x, SPAWN.x + 0.25);
    space.award_experience(player, 45, Tick::new(1));
    assert_eq!(
        space.learn_passive(player, 2, 2),
        Err(ProgressionDenial::NoSkillPoints)
    );
    space.award_experience(player, 60, Tick::new(1));
    space.learn_passive(player, 2, 2).unwrap();
    assert_eq!(space.progression_view(player).unwrap().speed, 5.2);
    space.promote(player, 2).unwrap();
    space.promote(player, 6).unwrap();
    space
        .players
        .get_mut(&player)
        .unwrap()
        .take_damage(1000, Tick::new(1));
    assert_eq!(
        space.learn_passive(player, 2, 2),
        Err(ProgressionDenial::Dead)
    );
    for _ in 0..100 {
        space.step();
    }
    let after = space.progression_view(player).unwrap();
    assert_eq!((after.health, after.maximum_health), (125, 125));
    assert_eq!(after.passives[0].unwrap().rank, 2);
    assert_eq!(after.state.skill_points, 0);
}

#[test]
fn learning_changes_the_next_melee_attempt_and_ground_burst_keeps_its_own_damage() {
    use crate::{CastDenial, Passive, PassiveEffect, PassiveRank, WeaponFamily};
    let burst = Skill {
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
    let mut space = advancing_space().with_skills([burst]);
    let grip = Passive {
        id: 3,
        class_line: Some(2),
        weapon: Some(WeaponFamily::Waystaff),
        ranks: [
            PassiveRank {
                minimum_level: 2,
                cost: 1,
                effect: PassiveEffect::FlatAttack(2),
            },
            PassiveRank {
                minimum_level: 3,
                cost: 2,
                effect: PassiveEffect::FlatAttack(4),
            },
        ],
    };
    space.progression = space
        .progression
        .take()
        .map(|rules| rules.with_passives([Some(grip), None, None, None, None]));
    let actor = entered(&mut space, "player");
    let epicenter = SPAWN + Vec2::X;
    let monster = space.spawn_monster(test_monster(), epicenter).unwrap();
    let equipment = ItemInstance::new(
        crate::ItemInstanceId::new(99),
        test_weapon(WeaponFamily::Waystaff),
    );
    space
        .players
        .get_mut(&actor)
        .unwrap()
        .collect_item(equipment)
        .unwrap();
    space.equip(actor, equipment.id).unwrap();
    space.award_experience(actor, 135, Tick::ZERO);
    assert_eq!(
        space.learn_passive(actor, 3, 1),
        Err(ProgressionDenial::PassiveClassRequired)
    );
    space.promote(actor, 2).unwrap();
    let defence = space.monsters[&monster].melee_defence();
    let mut control = space.players[&actor].clone();
    let first = control
        .strike(1, Tick::new(1), monster, 1.0, defence)
        .unwrap();
    assert_eq!(
        space
            .players
            .get_mut(&actor)
            .unwrap()
            .strike(1, Tick::new(1), monster, 1.0, defence),
        Some(first)
    );
    space.learn_passive(actor, 3, 1).unwrap();
    let player = space.players.get_mut(&actor).unwrap();
    assert_eq!(player.hand_stats().attack, 22);
    assert!(
        player
            .strike(1, Tick::new(24), monster, 1.0, defence)
            .is_none()
    );
    let (baseline, buffed) = (
        control
            .strike(1, Tick::new(25), monster, 1.0, defence)
            .unwrap(),
        player
            .strike(1, Tick::new(25), monster, 1.0, defence)
            .unwrap(),
    );
    assert_ne!(baseline, buffed);
    assert_eq!(
        space.cast_at(actor, grip.id, epicenter),
        Err(CastDenial::UnknownSkill)
    );
    let execution = space.cast_at(actor, burst.id, epicenter).unwrap();
    for _ in 0..12 {
        space.step();
    }
    assert_eq!(
        space.learn_passive(actor, 3, 2),
        Err(ProgressionDenial::Casting)
    );
    space.step();
    assert!(space.take_events().contains(&DomainEvent::SkillHit {
        execution,
        caster: actor,
        defender: monster,
        damage: 12,
        health: 48,
        tick: Tick::new(13),
    }));
    assert_eq!(
        space.cast_at(actor, burst.id, epicenter),
        Err(CastDenial::CoolingDown)
    );
    space.learn_passive(actor, 3, 2).unwrap();
    assert_eq!(space.players[&actor].hand_stats().attack, 24);
}

#[test]
fn passive_builds_reach_the_worked_primary_breakpoints_and_fixture_maxima() {
    use crate::{Passive, PassiveEffect, PassiveRank, WeaponFamily};
    let passive = |id, class_line, weapon, effects: [PassiveEffect; 2]| Passive {
        id,
        class_line,
        weapon,
        ranks: std::array::from_fn(|index| PassiveRank {
            minimum_level: 2 + index as u8,
            cost: 1 + index as u16,
            effect: effects[index],
        }),
    };
    use PassiveEffect::{FlatAttack, ScaledAttack, SpeedTenths};
    use WeaponFamily::{LightBlade, Waystaff};
    let catalog = [
        Some(passive(2, None, None, [SpeedTenths(2), SpeedTenths(4)])),
        Some(passive(
            3,
            Some(2),
            Some(Waystaff),
            [FlatAttack(2), FlatAttack(4)],
        )),
        Some(passive(
            4,
            Some(3),
            None,
            [
                ScaledAttack(Attribute::Concentration, 15),
                ScaledAttack(Attribute::Concentration, 25),
            ],
        )),
        Some(passive(
            5,
            Some(4),
            Some(LightBlade),
            [
                ScaledAttack(Attribute::Dexterity, 10),
                ScaledAttack(Attribute::Dexterity, 20),
            ],
        )),
        Some(passive(
            6,
            Some(5),
            Some(LightBlade),
            [SpeedTenths(3), SpeedTenths(6)],
        )),
    ];
    let build = |line, skill, hand, mobility| {
        let attributes = PrimaryAttributes {
            strength: if mobility { 8 } else { 12 },
            dexterity: if mobility { 11 } else { 9 },
            concentration: if mobility { 11 } else { 9 },
            intelligence: 10,
            charm: 10,
            sense: 10,
        };
        let profile = PlayerProfile {
            attributes,
            combat: CombatProfile {
                melee: attributes.melee(10),
                ..combat(100)
            },
        };
        let rules = ProgressionRules::new(
            1,
            vec![30, 45, 60, 90],
            2,
            1,
            3,
            [1, 2, 3, 4, 5].map(|id| Class {
                id,
                parent: (id != 1).then_some(1),
                minimum_level: if id == 1 { 1 } else { 2 },
                health_bonus: 0,
                hit_bonus: 0,
            }),
        )
        .with_passives(catalog);
        let mut space = Space::new(test_ground(), REGION, 4, PlayerFactory::new(SPAWN, profile))
            .unwrap()
            .with_progression(rules);
        let actor = entered(&mut space, "player");
        space.award_experience(actor, 225, Tick::ZERO);
        space.promote(actor, line).unwrap();
        space.learn_passive(actor, skill, 1).unwrap();
        space.learn_passive(actor, skill, 2).unwrap();
        let item = crate::ItemInstanceId::new(40);
        space
            .players
            .get_mut(&actor)
            .unwrap()
            .collect_item(ItemInstance::new(item, test_weapon(hand)))
            .unwrap();
        space.equip(actor, item).unwrap();
        (space, actor, item)
    };
    use WeaponFamily::{Bow, Crossbow, Launcher};
    for (mobility, entry, maxima) in [
        (false, [15, 17, 21], [21, 23, 27]),
        (true, [16, 18, 20], [23, 25, 26]),
    ] {
        for (index, weapon) in [Bow, Crossbow, Launcher].into_iter().enumerate() {
            let (mut ranged, actor, _) = build(3, 4, weapon, mobility);
            assert_eq!(ranged.players[&actor].hand_stats().attack, entry[index] + 2);
            if index == 2 {
                for _ in 0..8 {
                    ranged.allocate(actor, Attribute::Concentration).unwrap();
                }
            } else {
                if mobility {
                    ranged.allocate(actor, Attribute::Concentration).unwrap();
                }
                for _ in 0..(8 - usize::from(mobility)) {
                    ranged.allocate(actor, Attribute::Dexterity).unwrap();
                }
            }
            assert_eq!(ranged.players[&actor].hand_stats().attack, maxima[index]);
        }
    }
    let (soldier_with_bow, actor, _) = build(2, 3, Bow, false);
    assert_eq!(soldier_with_bow.players[&actor].hand_stats().attack, 15);

    let (mut soldier, actor, _) = build(2, 3, Waystaff, false);
    for _ in 0..8 {
        soldier.allocate(actor, Attribute::Strength).unwrap();
    }
    assert_eq!(soldier.players[&actor].hand_stats().attack, 28);

    let (mut muse, actor, _) = build(3, 4, LightBlade, true);
    assert_eq!(muse.players[&actor].hand_stats().attack, 18);
    muse.allocate(actor, Attribute::Concentration).unwrap();
    assert_eq!(muse.players[&actor].hand_stats().attack, 19);
    for _ in 0..7 {
        muse.allocate(actor, Attribute::Dexterity).unwrap();
    }
    assert_eq!(muse.players[&actor].hand_stats().attack, 23);

    let (mut hawker, actor, _) = build(4, 5, LightBlade, true);
    let mut attack = Vec::new();
    for _ in 0..8 {
        hawker.allocate(actor, Attribute::Dexterity).unwrap();
        attack.push(hawker.players[&actor].hand_stats().attack);
    }
    assert_eq!((attack[2], attack[3], attack[7]), (20, 21, 23));

    let (mut dealer, actor, item) = build(5, 6, LightBlade, true);
    for _ in 0..8 {
        dealer.allocate(actor, Attribute::Dexterity).unwrap();
    }
    let goal = SPAWN + Vec2::X * 8.0;
    dealer.walk_to(actor, goal).unwrap();
    dealer.step();
    assert_eq!(dealer.players[&actor].speed(), 7.4);
    let first = dealer.players[&actor].position();
    assert!((first.x - SPAWN.x - 7.4 / 20.0).abs() < 1.0e-5);
    dealer.unequip(actor, item).unwrap();
    assert_eq!(dealer.players[&actor].speed(), 6.8);
    dealer.step();
    assert!((dealer.players[&actor].position().x - first.x - 6.8 / 20.0).abs() < 1.0e-5);
    dealer.equip(actor, item).unwrap();
    assert_eq!(dealer.players[&actor].speed(), 7.4);

    use super::active_skills::WIND;
    let mut dealer = dealer.with_skills([WIND]);
    dealer
        .cast_skill(actor, WIND.id, crate::CastTarget::SelfTarget)
        .unwrap();
    for _ in 0..=WIND.cast_ticks {
        dealer.step();
    }
    dealer.walk_to(actor, goal).unwrap();
    dealer.step();
    assert!((dealer.players[&actor].speed() - 8.14).abs() < 1.0e-5);

    dealer.learn_passive(actor, 2, 1).unwrap();
    let before_rank = dealer.players[&actor].position();
    dealer.step();
    let after_rank = dealer.players[&actor].position();
    let ranked_speed = 7.6 * 1.1;
    assert!((after_rank.x - before_rank.x - ranked_speed / 20.0).abs() < 1.0e-5);

    dealer.unequip(actor, item).unwrap();
    dealer.take_events();
    dealer.step();
    let after_unequip = dealer.players[&actor].position();
    let unarmed_speed = 7.0 * 1.1;
    assert!((after_unequip.x - after_rank.x - unarmed_speed / 20.0).abs() < 1.0e-5);
    assert!(dealer.take_events().iter().any(|event| matches!(
        event, DomainEvent::WalkChanged { player, walk }
        if *player == actor && walk.start == dealer.tick() && (walk.speed - unarmed_speed).abs() < 1.0e-5
    )));
}
