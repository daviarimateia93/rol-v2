use super::*;

const TICK: Duration = Duration::from_millis(50);
const PLAYER: &[u8] = include_bytes!("../../../assets/tables/player.ron");
const MONSTERS: &[u8] = br#"(
    version: 4,
    data: [(
        id: 7, name: "monster-test-name", visual_id: 1, combat: (
            health: 60, base_period_ms: 1500, attack_speed_index: 100,
            attack_range: 2.0, radius: 0.25,
        ),
        melee: (attack: 10, defence: 6, hit: 10, dodge: 10, critical_chance: 0,
                variance_min: -1, variance_max: 2),
        magical_resistance: 3, temperament: Aggressive, notice_distance: 8.0,
        walking_speed: 2.0, chasing_speed: 4.5, leash_distance: 30.0,
        respawn_ms: 15000, drop_table: 11, experience: 30,
    )],
)"#;
const SPAWNS: &[u8] = br#"(
    version: 1,
    data: [(id: 2, center: (50.0, 13.0), radius: 20.0, groups: [(kind: 7, count: 5)])],
)"#;
const DROPS: &[u8] = br#"(
    version: 3,
    data: [(id: 11, coins_min: 4, coins_max: 7)],
)"#;
const BYTES: TableBytes<'_> = TableBytes {
    player: PLAYER,
    monsters: MONSTERS,
    spawns: SPAWNS,
    drops: DROPS,
    skills: include_bytes!("../../../assets/tables/skills.ron"),
    items: include_bytes!("../../../assets/tables/items.ron"),
    progression: include_bytes!("../../../assets/tables/progression.ron"),
    passives: include_bytes!("../../../assets/tables/passives.ron"),
    supplies: include_bytes!("../../../assets/tables/supplies.ron"),
};

#[test]
fn the_initial_combat_tables_load() {
    let bytes = TableBytes {
        player: include_bytes!("../../../assets/tables/player.ron"),
        monsters: include_bytes!("../../../assets/tables/monsters.ron"),
        spawns: include_bytes!("../../../assets/tables/spawns.ron"),
        drops: include_bytes!("../../../assets/tables/drops.ron"),
        ..BYTES
    };
    let tables = Tables::parse(bytes, TICK).unwrap();
    assert_eq!(tables.monsters().len(), 5);
    assert_eq!(
        tables.player().strength,
        PrimaryAttributes {
            strength: 12,
            dexterity: 9,
            intelligence: 10,
            concentration: 9,
            charm: 10,
            sense: 10,
        }
    );
    assert_eq!(
        tables.player().mobility,
        PrimaryAttributes {
            strength: 8,
            dexterity: 11,
            intelligence: 10,
            concentration: 11,
            charm: 10,
            sense: 10,
        }
    );
    assert_eq!(tables.skills()[0].cast_ms, 600);
    assert_eq!(tables.items()[0].id, 1);
    assert_eq!(tables.items()[1].id, 2);
    assert_eq!(tables.drops()[0].item, Some(2));
    assert_eq!(tables.drops()[1].item, Some(1));
    assert_eq!(
        (tables.drops()[0].coins_min, tables.drops()[0].coins_max),
        (1, 5)
    );
}

#[test]
fn consumable_definitions_are_validated_and_hashed() {
    let original = std::str::from_utf8(BYTES.supplies).unwrap();
    for (from, to) in [
        ("interval_ms: 1000", "interval_ms: 0"),
        ("interval_ms: 1000", "interval_ms: 5000"),
        ("minimum_level: 2", "minimum_level: 9"),
        ("percent: 10", "percent: 11"),
        ("Group(group: 1", "Group(group: 0"),
        ("resource: Health", "resource: Stamina"),
    ] {
        let supplies = original.replacen(from, to, 1);
        assert!(
            Tables::parse(
                TableBytes {
                    supplies: supplies.as_bytes(),
                    ..BYTES
                },
                TICK
            )
            .is_err()
        );
    }
    let edited = original.replacen(
        "amount: 4, interval_ms: 1000",
        "amount: 3, interval_ms: 500",
        1,
    );
    let a = Tables::parse(BYTES, TICK).unwrap();
    let b = Tables::parse(
        TableBytes {
            supplies: edited.as_bytes(),
            ..BYTES
        },
        TICK,
    )
    .unwrap();
    assert_ne!(a.hash(), b.hash());
}

#[test]
fn weapon_rows_validate_authored_bounds_and_hash_the_combat_inputs() {
    let items = std::str::from_utf8(BYTES.items).unwrap();
    for (from, to, field) in [
        ("base_attack: 13", "base_attack: 14", "base_attack"),
        ("attack_bonus: 1", "attack_bonus: 3", "attack_bonus"),
        (
            "base_period_ms: 1200",
            "base_period_ms: 799",
            "base_period_ms",
        ),
        ("speed_index: 100", "speed_index: 83", "speed_index"),
        ("edge_reach: 2.4", "edge_reach: 2.5", "edge_reach"),
    ] {
        let changed = items.replacen(from, to, 1);
        let error = Tables::parse(
            TableBytes {
                items: changed.as_bytes(),
                ..BYTES
            },
            TICK,
        )
        .unwrap_err();
        assert!(
            matches!(error, TableError::Invalid { file: ITEMS_FILE, key, .. }
            if key == format!("1.weapon.{field}"))
        );
    }
    let unknown = items.replace("family: Waystaff", "family: Unknown");
    let error = Tables::parse(
        TableBytes {
            items: unknown.as_bytes(),
            ..BYTES
        },
        TICK,
    )
    .unwrap_err();
    assert!(matches!(
        error,
        TableError::Decode {
            file: ITEMS_FILE,
            ..
        }
    ));
    let changed = items.replace("base_attack: 13", "base_attack: 12");
    let original = Tables::parse(BYTES, TICK).unwrap();
    let changed = Tables::parse(
        TableBytes {
            items: changed.as_bytes(),
            ..BYTES
        },
        TICK,
    )
    .unwrap();
    assert_ne!(original.hash(), changed.hash());
}

#[test]
fn the_data_tables_load_and_validate() {
    let tables = Tables::parse(BYTES, TICK).unwrap();
    assert_eq!(tables.player().combat.health, 100);
    assert_eq!(tables.monsters()[0].id, 7);
    assert_eq!(tables.monsters()[0].temperament, Temperament::Aggressive);
    assert_eq!(tables.spawns()[0].groups[0].count, 5);
    assert_eq!(tables.drops()[0].coins_max, 7);
}

#[test]
fn a_bad_table_is_refused_naming_where() {
    let error = Tables::parse(
        TableBytes {
            player: b"(\n version: !!",
            ..BYTES
        },
        TICK,
    )
    .unwrap_err();
    assert!(
        matches!(error, TableError::Decode { file: PLAYER_FILE, source } if source.span.start.line == 2 && source.span.start.col > 1)
    );

    let drops = br#"(version: 3, data: [(id: 12, coins_min: 1, coins_max: 1)])"#;
    let error = Tables::parse(TableBytes { drops, ..BYTES }, TICK).unwrap_err();
    assert!(
        matches!(error, TableError::Invalid { file: MONSTERS_FILE, key, reason: "unknown drop table id" } if key == "7")
    );
}

#[test]
fn unsupported_versions_and_duplicate_ids_are_refused() {
    let drops = br#"(version: 1, data: [])"#;
    let error = Tables::parse(TableBytes { drops, ..BYTES }, TICK).unwrap_err();
    assert!(matches!(error, TableError::Invalid { file: DROPS_FILE, key, .. } if key == "version"));

    let drops = br#"(version: 3, data: [(id: 11, coins_min: 4, coins_max: 7), (id: 11, coins_min: 2, coins_max: 3)])"#;
    let error = Tables::parse(TableBytes { drops, ..BYTES }, TICK).unwrap_err();
    assert!(
        matches!(error, TableError::Invalid { file: DROPS_FILE, key, reason: "duplicate id" } if key == "11")
    );
}

#[test]
fn speed_and_timing_validation_reject_bad_content() {
    let monsters = std::str::from_utf8(MONSTERS)
        .unwrap()
        .replace("walking_speed: 2.0", "walking_speed: 0.0");
    let error = Tables::parse(
        TableBytes {
            monsters: monsters.as_bytes(),
            ..BYTES
        },
        TICK,
    )
    .unwrap_err();
    assert!(
        matches!(error, TableError::Invalid { file: MONSTERS_FILE, key, .. } if key == "7.walking_speed")
    );

    let player = std::str::from_utf8(PLAYER)
        .unwrap()
        .replace("1000", "18446744073709551615");
    let error = Tables::parse(
        TableBytes {
            player: player.as_bytes(),
            ..BYTES
        },
        TICK,
    )
    .unwrap_err();
    assert!(matches!(
        error,
        TableError::Invalid {
            file: PLAYER_FILE,
            reason: "base attack period must be positive and fit the cadence calculation",
            ..
        }
    ));
}

#[test]
fn the_tables_hash_follows_their_bytes() {
    let hash = Tables::parse(BYTES, TICK).unwrap().hash();
    assert_eq!(hash, Tables::parse(BYTES, TICK).unwrap().hash());
    let changed = std::str::from_utf8(PLAYER)
        .unwrap()
        .replace("strength: 12", "strength: 13");
    let changed = Tables::parse(
        TableBytes {
            player: changed.as_bytes(),
            ..BYTES
        },
        TICK,
    )
    .unwrap();
    assert_ne!(hash, changed.hash());
}

#[test]
fn casts_items_and_loot_references_are_validated_and_hashed() {
    let skills = std::str::from_utf8(BYTES.skills).unwrap();
    let off_tick = skills.replace("600", "601");
    assert!(matches!(
        Tables::parse(
            TableBytes {
                skills: off_tick.as_bytes(),
                ..BYTES
            },
            TICK
        ),
        Err(TableError::Invalid {
            file: SKILLS_FILE,
            ..
        })
    ));
    let larger = skills.replace("target_cap: 8", "target_cap: 9");
    assert!(
        Tables::parse(
            TableBytes {
                skills: larger.as_bytes(),
                ..BYTES
            },
            TICK
        )
        .is_err()
    );
    let items = std::str::from_utf8(BYTES.items).unwrap();
    let wrong_slot = items.replace("MainHand", "Head");
    assert!(matches!(
        Tables::parse(
            TableBytes {
                items: wrong_slot.as_bytes(),
                ..BYTES
            },
            TICK
        ),
        Err(TableError::Decode {
            file: ITEMS_FILE,
            ..
        })
    ));
    let drops = br#"(version: 3, data: [(id: 11, coins_min: 1, coins_max: 5, item: Some(999))])"#;
    assert!(matches!(
        Tables::parse(TableBytes { drops, ..BYTES }, TICK),
        Err(TableError::Invalid {
            file: DROPS_FILE,
            ..
        })
    ));
    let hash = Tables::parse(BYTES, TICK).unwrap().hash();
    for bytes in [
        TableBytes {
            skills: skills.replace("damage: 12", "damage: 13").as_bytes(),
            ..BYTES
        },
        TableBytes {
            items: items.replace("icon_id: 1", "icon_id: 2").as_bytes(),
            ..BYTES
        },
    ] {
        assert_ne!(Tables::parse(bytes, TICK).unwrap().hash(), hash);
    }
}

#[test]
fn changed_schemas_report_version_and_row_errors() {
    let text = std::str::from_utf8(PLAYER).unwrap();
    for (edited, key) in [
        (text.replace("version: 4", "version: 3"), "version"),
        (
            text.replace("dexterity: 11", "dexterity: 8"),
            "mobility.dexterity",
        ),
        (text.replace("radius: 0.35", "radius: inf"), "combat.radius"),
        (text.replace("health: 100", "health: 0"), "combat.health"),
    ] {
        assert!(
            matches!(
                Tables::parse(TableBytes { player: edited.as_bytes(), ..BYTES }, TICK),
                Err(TableError::Invalid { file: PLAYER_FILE, key: invalid, .. }) if invalid == key
            ),
            "{edited}"
        );
    }
    for edited in [
        text.replace("charm: 10, ", ""),
        text.replace("strength: 12", "strength: -1"),
    ] {
        assert!(matches!(
            Tables::parse(
                TableBytes {
                    player: edited.as_bytes(),
                    ..BYTES
                },
                TICK
            ),
            Err(TableError::Decode {
                file: PLAYER_FILE,
                ..
            })
        ));
    }
}

#[test]
fn progression_curve_and_class_links_are_validated_and_hashed() {
    let initial = Tables::parse(BYTES, TICK).unwrap();
    let progression = initial.progression();
    assert_eq!(progression.thresholds, [30, 45, 60, 90]);
    assert_eq!(progression.classes.len(), 13);
    assert_eq!(initial.monsters()[0].experience, 30);
    let source = std::str::from_utf8(BYTES.progression).unwrap();
    for (from, to, field) in [
        ("thresholds: [30", "thresholds: [0", "thresholds[1]"),
        ("id: 13", "id: 12", "classes[12].id"),
        (
            "id: 2, name: \"class-soldier\", parent: Some(1)",
            "id: 2, name: \"class-soldier\", parent: Some(6)",
            "classes[2].parent",
        ),
        (
            "minimum_level: 4",
            "minimum_level: 6",
            "classes[6].minimum_level",
        ),
    ] {
        let changed = source.replacen(from, to, 1);
        let error = Tables::parse(
            TableBytes {
                progression: changed.as_bytes(),
                ..BYTES
            },
            TICK,
        )
        .unwrap_err();
        assert!(
            matches!(error, TableError::Invalid { file: PROGRESSION_FILE, key, .. } if key == field)
        );
    }
    let edited = source.replace("thresholds: [30", "thresholds: [31");
    let tables = Tables::parse(
        TableBytes {
            progression: edited.as_bytes(),
            ..BYTES
        },
        TICK,
    )
    .unwrap();
    assert_ne!(tables.hash(), initial.hash());
}

#[test]
fn equipment_requirements_refer_to_known_classes_and_reachable_levels() {
    let source = std::str::from_utf8(BYTES.items).unwrap();
    let item = "icon_id: 1,";
    for (requirements, field) in [
        ("level: Some(6)", "1.requirements.level"),
        ("class: Some(Line(6))", "1.requirements.class"),
        ("class: Some(Exact(29))", "1.requirements.class"),
    ] {
        let changed = source.replacen(item, &format!("{item} requirements: ({requirements}),"), 1);
        let error = Tables::parse(
            TableBytes {
                items: changed.as_bytes(),
                ..BYTES
            },
            TICK,
        )
        .unwrap_err();
        assert!(matches!(error, TableError::Invalid { file: ITEMS_FILE, key, .. } if key == field));
    }
}

#[test]
fn passive_rows_validate_the_catalog_and_are_part_of_the_tables_hash() {
    let original = Tables::parse(BYTES, TICK).unwrap();
    assert_eq!(
        original
            .passives()
            .iter()
            .map(|skill| skill.class_line)
            .collect::<Vec<_>>(),
        [None, Some(2), Some(3), Some(4), Some(5)]
    );
    let source = std::str::from_utf8(BYTES.passives).unwrap();
    for (from, to, field) in [
        ("id: 2", "id: 1", "1.id"),
        ("class_line: Some(2)", "class_line: Some(6)", "3.class_line"),
        ("rank: 2", "rank: 1", "2.ranks[2].rank"),
        ("cost: 1", "cost: 0", "2.ranks[1].cost"),
        ("SpeedTenths(2)", "SpeedTenths(0)", "2.ranks[1].effect"),
    ] {
        let edited = source.replacen(from, to, 1);
        assert!(
            matches!(Tables::parse(TableBytes { passives: edited.as_bytes(), ..BYTES }, TICK),
            Err(TableError::Invalid { file: PASSIVES_FILE, key, .. }) if key == field)
        );
    }
    let edited = source.replacen("SpeedTenths(2)", "SpeedTenths(1)", 1);
    let changed = Tables::parse(
        TableBytes {
            passives: edited.as_bytes(),
            ..BYTES
        },
        TICK,
    )
    .unwrap();
    assert_ne!(changed.hash(), original.hash());
}

#[test]
fn active_skill_definitions_validate_targets_mana_and_effect_deadlines() {
    let original = Tables::parse(BYTES, TICK).unwrap();
    assert_eq!(
        original
            .skills()
            .iter()
            .map(|skill| skill.id)
            .collect::<Vec<_>>(),
        [1, 7, 8, 9]
    );
    assert_eq!(original.player().casting.maximum_mana, 24);
    let rows = std::str::from_utf8(BYTES.skills).unwrap();
    for (from, to, expected) in [
        ("id: 7", "id: 8", "8"),
        ("mana_cost: 8", "mana_cost: 25", "9"),
        ("radius: 2.5", "radius: 0.0", "1"),
        ("duration_ms: 3000", "duration_ms: 3001", "8"),
        ("pulse_ms: 1000", "pulse_ms: 3500", "9"),
    ] {
        let changed = rows.replace(from, to);
        assert!(
            matches!(Tables::parse(TableBytes { skills: changed.as_bytes(), ..BYTES }, TICK),
                Err(TableError::Invalid { file: SKILLS_FILE, key, .. }) if key == expected
            ),
            "{from} -> {to}"
        );
    }
    let changed = rows.replace("poison_damage: 2", "poison_damage: 3");
    assert_ne!(
        original.hash(),
        Tables::parse(
            TableBytes {
                skills: changed.as_bytes(),
                ..BYTES
            },
            TICK
        )
        .unwrap()
        .hash()
    );
}

#[test]
fn ranged_rows_bound_timing_speed_and_reach_independently_of_melee() {
    let tables = Tables::parse(BYTES, TICK).unwrap();
    assert_eq!(
        tables.items()[2..]
            .iter()
            .map(|item| {
                (
                    item.weapon.family,
                    item.visual_id,
                    item.weapon.base_period_ms,
                    item.weapon.edge_reach,
                    item.weapon.projectile_speed,
                )
            })
            .collect::<Vec<_>>(),
        [
            (WeaponFamily::Bow, 3, 900, 10.0, Some(24.0)),
            (WeaponFamily::Crossbow, 4, 1300, 12.0, Some(32.0)),
            (WeaponFamily::Launcher, 5, 1600, 8.0, Some(16.0)),
        ]
    );
    let source = std::str::from_utf8(BYTES.items).unwrap();
    for (from, to, field) in [
        ("Some(24.0)", "Some(0.0)", "projectile_speed"),
        ("Some(24.0)", "None", "projectile_speed"),
        (
            "base_period_ms: 900",
            "base_period_ms: 850",
            "base_period_ms",
        ),
        ("edge_reach: 10.0", "edge_reach: 20.0", "edge_reach"),
    ] {
        let changed = source.replace(from, to);
        assert!(matches!(
            Tables::parse(TableBytes { items: changed.as_bytes(), ..BYTES }, TICK),
            Err(TableError::Invalid { file: ITEMS_FILE, key, .. }) if key == format!("3.weapon.{field}")
        ));
    }
}

#[test]
fn equipment_degree_tables_change_behavior_without_code_changes() {
    let mut bytes = BYTES;
    bytes.monsters = include_bytes!("../../../assets/tables/monsters.ron");
    bytes.spawns = include_bytes!("../../../assets/tables/spawns.ron");
    bytes.drops = include_bytes!("../../../assets/tables/drops.ron");
    let base = Tables::parse(bytes, TICK).unwrap();
    let items = std::str::from_utf8(bytes.items).unwrap();
    let drops = std::str::from_utf8(bytes.drops).unwrap();
    let supplies = std::str::from_utf8(bytes.supplies).unwrap();
    let changed_items = items
        .replace("wear_chance: 5000", "wear_chance: 1750")
        .replace("repair_rate: (1, 6)", "repair_rate: (2, 6)")
        .replace("chance: 8500, downgrade: 1", "chance: 6700, downgrade: 0");
    let changed_drops = drops.replace("(18, 24)", "(15, 20)");
    let changed_supplies = supplies
        .replace("hit: 2, families:", "hit: 4, families:")
        .replace("bow: true,", "bow: false,");
    let changed = Tables::parse(
        TableBytes {
            items: changed_items.as_bytes(),
            drops: changed_drops.as_bytes(),
            supplies: changed_supplies.as_bytes(),
            ..bytes
        },
        TICK,
    )
    .unwrap();
    assert_ne!(base.hash(), changed.hash());
    assert_eq!(changed.items()[0].degree.unwrap().wear_chance, 1750);
    assert_eq!(changed.items()[0].degree.unwrap().repair_rate, [2, 6]);
    assert_eq!(changed.drops()[0].equipment.condition, Some([15, 20]));
    assert_eq!(changed.refinement()[0].steps[1].chance, 6700);
    assert!(matches!(
        changed.supplies().last().unwrap().kind,
        SupplyKind::Gem { hit: 4, families } if !families.allows(WeaponFamily::Bow)
    ));
    for (old, new) in [
        ("repair_rate: (1, 6)", "repair_rate: (1, 0)"),
        ("sockets: 1", "sockets: 2"),
        ("chance: 8500, downgrade: 1", "chance: 8500, downgrade: 2"),
        ("chance: 6500", "chance: 10001"),
        ("definition: 14, quantity: 1", "definition: 15, quantity: 1"),
    ] {
        let changed = items.replacen(old, new, 1);
        assert!(
            Tables::parse(
                TableBytes {
                    items: changed.as_bytes(),
                    ..bytes
                },
                TICK
            )
            .is_err(),
            "{new}"
        );
    }
    let changed = drops.replacen("(18, 24)", "(18, 25)", 1);
    assert!(
        Tables::parse(
            TableBytes {
                drops: changed.as_bytes(),
                ..bytes
            },
            TICK
        )
        .is_err()
    );
}
