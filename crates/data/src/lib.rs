//! Combat tables shared by the server adapter, client and bots (milestone 15, D8).
//!
//! Callers read the files. The reader validates their contents and computes the
//! compatibility hash without opening files or knowing the game domain.

use std::collections::BTreeSet;
use std::fmt;
use std::time::Duration;

use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};

mod equipment;
mod passive;
pub use equipment::{
    EquipmentDegree, EquipmentDrop, GemFamilies, RefinementSchedule, RefinementStep,
};
mod progression;
mod supplies;
pub use passive::{Passive, PassiveEffect, PassiveRank, ScalingPrimary};
pub use progression::{Class, EquipmentRequirements, MinimumPrimaries, Progression, RequiredClass};
pub use supplies::{
    AmmoCategory, ItemCooldown, RecoveryEffect, Resource, Supply, SupplyDrop, SupplyKind,
};

const PROGRESSION_FILE: &str = "progression.ron";
const PLAYER_FILE: &str = "player.ron";
const MONSTERS_FILE: &str = "monsters.ron";
const SPAWNS_FILE: &str = "spawns.ron";
const DROPS_FILE: &str = "drops.ron";
const SKILLS_FILE: &str = "skills.ron";
const ITEMS_FILE: &str = "items.ron";
const PASSIVES_FILE: &str = "passives.ron";
const SUPPLIES_FILE: &str = "supplies.ron";

fn schema_version(file: &str) -> u16 {
    match file {
        PLAYER_FILE | MONSTERS_FILE => 4,
        ITEMS_FILE => 6,
        DROPS_FILE => 3,
        SKILLS_FILE | SUPPLIES_FILE => 2,
        _ => 1,
    }
}

/// Original bytes of each file, in the order used for the tables hash.
#[derive(Clone, Copy)]
pub struct TableBytes<'a> {
    pub player: &'a [u8],
    pub monsters: &'a [u8],
    pub spawns: &'a [u8],
    pub drops: &'a [u8],
    pub skills: &'a [u8],
    pub items: &'a [u8],
    pub progression: &'a [u8],
    pub passives: &'a [u8],
    pub supplies: &'a [u8],
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Versioned<T> {
    version: u16,
    data: T,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Combat {
    pub health: u32,
    pub base_period_ms: u64,
    pub attack_speed_index: u16,
    pub attack_range: f32,
    pub radius: f32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Player {
    pub casting: Casting,
    pub combat: Combat,
    pub unarmed_base_attack: u16,
    pub strength: PrimaryAttributes,
    pub mobility: PrimaryAttributes,
}

impl Player {
    pub fn profile(&self, name: &str) -> Option<PrimaryAttributes> {
        if name.eq_ignore_ascii_case("strength") {
            Some(self.strength)
        } else if name.eq_ignore_ascii_case("mobility") {
            Some(self.mobility)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PrimaryAttributes {
    pub strength: u16,
    pub dexterity: u16,
    pub intelligence: u16,
    pub concentration: u16,
    pub charm: u16,
    pub sense: u16,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MonsterMelee {
    pub attack: u32,
    pub defence: u32,
    pub hit: u16,
    pub dodge: u16,
    pub critical_chance: u8,
    pub variance_min: i16,
    pub variance_max: i16,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum Temperament {
    Retaliating,
    Aggressive,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MonsterKind {
    pub id: u16,
    pub name: String,
    pub visual_id: u16,
    pub combat: Combat,
    pub melee: MonsterMelee,
    pub magical_resistance: u16,
    pub temperament: Temperament,
    pub notice_distance: f32,
    pub walking_speed: f32,
    pub chasing_speed: f32,
    pub leash_distance: f32,
    pub respawn_ms: u64,
    pub drop_table: u16,
    pub experience: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnGroup {
    pub kind: u16,
    pub count: u16,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpawnArea {
    pub id: u16,
    pub center: [f32; 2],
    pub radius: f32,
    pub groups: Vec<SpawnGroup>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DropTable {
    pub id: u16,
    pub coins_min: u64,
    pub coins_max: u64,
    #[serde(default)]
    pub item: Option<u16>,
    #[serde(default)]
    pub equipment: EquipmentDrop,
    #[serde(default)]
    pub supplies: Vec<SupplyDrop>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Casting {
    pub maximum_mana: u16,
    pub mana_recovery: u16,
    pub recovery_ms: u64,
    pub global_cooldown_ms: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skill {
    pub id: u16,
    pub name: String,
    pub range: f32,
    pub cast_ms: u64,
    pub cooldown_ms: u64,
    pub mana_cost: u16,
    pub effect: SkillEffect,
}

#[derive(Debug, Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub enum SkillEffect {
    GroundDamage {
        radius: f32,
        damage: u32,
        target_cap: u8,
    },
    Heal {
        health: u32,
    },
    Haste {
        percent: u8,
        duration_ms: u64,
    },
    Binding {
        damage: u32,
        slow_percent: u8,
        slow_ms: u64,
        poison_damage: u32,
        poison_ms: u64,
        pulse_ms: u64,
    },
}

#[derive(Debug, Deserialize)]
pub enum EquipmentSlot {
    MainHand,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum WeaponFamily {
    Waystaff,
    LightBlade,
    Bow,
    Crossbow,
    Launcher,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weapon {
    pub family: WeaponFamily,
    pub base_attack: u32,
    pub attack_bonus: u32,
    pub base_period_ms: u64,
    pub speed_index: u16,
    pub edge_reach: f32,
    #[serde(default)]
    pub projectile_speed: Option<f32>,
    #[serde(default)]
    pub ammunition: Option<AmmoCategory>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub id: u16,
    pub name: String,
    pub slot: EquipmentSlot,
    pub visual_id: u16,
    pub icon_id: u16,
    pub weapon: Weapon,
    #[serde(default)]
    pub requirements: EquipmentRequirements,
    pub degree: Option<EquipmentDegree>,
}

#[derive(Debug)]
pub enum TableError {
    Read {
        file: &'static str,
        source: std::io::Error,
    },
    Decode {
        file: &'static str,
        source: ron::error::SpannedError,
    },
    Invalid {
        file: &'static str,
        key: String,
        reason: &'static str,
    },
}

impl fmt::Display for TableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { file, source } => write!(f, "{file}: {source}"),
            Self::Decode { file, source } => write!(f, "{file}: {source}"),
            Self::Invalid { file, key, reason } => write!(f, "{file}: {key}: {reason}"),
        }
    }
}

impl std::error::Error for TableError {}

/// Validated tables. The hash describes the original file bytes.
#[derive(Debug)]
pub struct Tables {
    player: Player,
    monsters: Vec<MonsterKind>,
    spawns: Vec<SpawnArea>,
    drops: Vec<DropTable>,
    skills: Vec<Skill>,
    items: Vec<Item>,
    refinement: Vec<RefinementSchedule>,
    progression: Progression,
    passives: Vec<Passive>,
    supplies: Vec<Supply>,
    hash: u64,
}

impl Tables {
    /// Load the required files through the caller's reader, then validate them as one set.
    pub fn read_with(
        tick: Duration,
        mut read: impl FnMut(&str) -> std::io::Result<Vec<u8>>,
    ) -> Result<Self, TableError> {
        let mut required = |file| read(file).map_err(|source| TableError::Read { file, source });
        Self::parse(
            TableBytes {
                player: &required(PLAYER_FILE)?,
                monsters: &required(MONSTERS_FILE)?,
                spawns: &required(SPAWNS_FILE)?,
                drops: &required(DROPS_FILE)?,
                skills: &required(SKILLS_FILE)?,
                items: &required(ITEMS_FILE)?,
                progression: &required(PROGRESSION_FILE)?,
                passives: &required(PASSIVES_FILE)?,
                supplies: &required(SUPPLIES_FILE)?,
            },
            tick,
        )
    }

    /// Loads each table at its schema version and validates references across the set.
    pub fn parse(bytes: TableBytes<'_>, tick: Duration) -> Result<Self, TableError> {
        let player: Player = parse_file(PLAYER_FILE, bytes.player)?;
        validate_combat(PLAYER_FILE, "combat", &player.combat)?;
        require(
            PLAYER_FILE,
            "unarmed_base_attack",
            (9..=13).contains(&player.unarmed_base_attack),
            "base attack must be in 9..=13",
        )?;
        validate_hand_timing(
            PLAYER_FILE,
            "combat",
            ("base_period_ms", player.combat.base_period_ms),
            ("attack_speed_index", player.combat.attack_speed_index),
            ("attack_range", player.combat.attack_range),
        )?;
        for (name, profile, dexterity) in [
            ("strength", player.strength, 9),
            ("mobility", player.mobility, 11),
        ] {
            require(
                PLAYER_FILE,
                &format!("{name}.dexterity"),
                profile.dexterity == dexterity,
                "unsupported dexterity for the fixture speed",
            )?;
        }
        let casting = &player.casting;
        require(
            PLAYER_FILE,
            "casting",
            casting.maximum_mana > 0
                && (1..=casting.maximum_mana).contains(&casting.mana_recovery)
                && bounded_interval(casting.recovery_ms, tick)
                && bounded_interval(casting.global_cooldown_ms, tick),
            "invalid mana capacity, recovery or global cooldown",
        )?;
        let skills: Vec<Skill> = parse_file(SKILLS_FILE, bytes.skills)?;
        validate_ids(SKILLS_FILE, skills.iter().map(|skill| skill.id))?;
        require(
            SKILLS_FILE,
            "data",
            skills.len() == 4,
            "expected four active skills",
        )?;
        for skill in &skills {
            validate_skill(skill, casting.maximum_mana, tick)?;
        }
        let progression: Progression = parse_file(PROGRESSION_FILE, bytes.progression)?;
        progression.validate(&player)?;
        let equipment::ItemTable {
            version,
            data: items,
            refinement,
        } = ron::de::from_bytes(bytes.items).map_err(|source| TableError::Decode {
            file: ITEMS_FILE,
            source,
        })?;
        require(
            ITEMS_FILE,
            "version",
            version == schema_version(ITEMS_FILE),
            "unsupported table version",
        )?;
        let item_ids = validate_ids(ITEMS_FILE, items.iter().map(|item| item.id))?;
        for item in &items {
            validate_item(item)?;
            progression.validate_equipment(item)?;
            let expected = match item.weapon.family {
                WeaponFamily::Bow | WeaponFamily::Crossbow => Some(AmmoCategory::Arrow),
                WeaponFamily::Launcher => Some(AmmoCategory::Shell),
                _ => None,
            };
            require(
                ITEMS_FILE,
                &format!("{}.weapon.ammunition", item.id),
                item.weapon.ammunition == expected,
                "ammunition category disagrees with weapon family",
            )?;
        }
        let supplies: Vec<Supply> = parse_file(SUPPLIES_FILE, bytes.supplies)?;
        let supply_ids = validate_ids(SUPPLIES_FILE, supplies.iter().map(|supply| supply.id))?;
        require(
            SUPPLIES_FILE,
            "data",
            item_ids.is_disjoint(&supply_ids),
            "definition id also used by equipment",
        )?;
        for supply in &supplies {
            supply.validate(tick, progression.thresholds.len() + 1)?;
        }
        equipment::validate(&items, &refinement, &supplies)?;
        let passives = parse_file::<Vec<Passive>>(PASSIVES_FILE, bytes.passives)?;
        passive::validate(&passives, &skills, &progression, &items)?;
        let drops: Vec<DropTable> = parse_file(DROPS_FILE, bytes.drops)?;
        let drop_ids = validate_ids(DROPS_FILE, drops.iter().map(|drop| drop.id))?;
        for drop in &drops {
            equipment::validate_drop(drop, &items)?;
            require(
                DROPS_FILE,
                &drop.id.to_string(),
                drop.coins_min > 0 && drop.coins_min <= drop.coins_max,
                "coin bounds must be positive and ordered",
            )?;
            require(
                DROPS_FILE,
                &drop.id.to_string(),
                drop.item.is_none_or(|item| item_ids.contains(&item)),
                "unknown item definition id",
            )?;
            require(
                DROPS_FILE,
                &format!("{}.supplies", drop.id),
                drop.supplies.len() <= 2
                    && drop.supplies.iter().all(|stack| {
                        supplies.iter().any(|definition| {
                            definition.id == stack.definition
                                && stack.quantity > 0
                                && u32::from(stack.quantity) <= u32::from(definition.limit) * 16
                        })
                    }),
                "expected at most two positive drops with known stack definitions",
            )?;
        }
        let monsters: Vec<MonsterKind> = parse_file(MONSTERS_FILE, bytes.monsters)?;
        let monster_ids = validate_ids(MONSTERS_FILE, monsters.iter().map(|kind| kind.id))?;
        for kind in &monsters {
            validate_monster(kind, &drop_ids, tick)?;
        }
        let spawns: Vec<SpawnArea> = parse_file(SPAWNS_FILE, bytes.spawns)?;
        validate_ids(SPAWNS_FILE, spawns.iter().map(|area| area.id))?;
        for area in &spawns {
            validate_spawn(area, &monster_ids)?;
        }
        Ok(Self {
            player,
            monsters,
            spawns,
            drops,
            skills,
            items,
            refinement,
            progression,
            passives,
            supplies,
            hash: tables_hash(bytes),
        })
    }

    pub fn progression(&self) -> &Progression {
        &self.progression
    }

    pub fn passives(&self) -> &[Passive] {
        &self.passives
    }

    pub fn player(&self) -> &Player {
        &self.player
    }

    pub fn monsters(&self) -> &[MonsterKind] {
        &self.monsters
    }

    pub fn spawns(&self) -> &[SpawnArea] {
        &self.spawns
    }

    pub fn drops(&self) -> &[DropTable] {
        &self.drops
    }

    pub fn skills(&self) -> &[Skill] {
        &self.skills
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn refinement(&self) -> &[RefinementSchedule] {
        &self.refinement
    }

    pub fn supplies(&self) -> &[Supply] {
        &self.supplies
    }

    pub fn hash(&self) -> u64 {
        self.hash
    }
}

fn parse_file<T: DeserializeOwned>(file: &'static str, bytes: &[u8]) -> Result<T, TableError> {
    let decode = |source| TableError::Decode { file, source };
    let header: Versioned<IgnoredAny> = ron::de::from_bytes(bytes).map_err(decode)?;
    require(
        file,
        "version",
        header.version == schema_version(file),
        "unsupported table version",
    )?;
    let table: Versioned<T> = ron::de::from_bytes(bytes).map_err(decode)?;
    Ok(table.data)
}

fn require(
    file: &'static str,
    key: &str,
    condition: bool,
    reason: &'static str,
) -> Result<(), TableError> {
    if condition {
        Ok(())
    } else {
        Err(TableError::Invalid {
            file,
            key: key.to_owned(),
            reason,
        })
    }
}

fn validate_ids(
    file: &'static str,
    ids: impl Iterator<Item = u16>,
) -> Result<BTreeSet<u16>, TableError> {
    let mut unique = BTreeSet::new();
    for id in ids {
        require(file, &id.to_string(), unique.insert(id), "duplicate id")?;
    }
    Ok(unique)
}

fn validate_combat(file: &'static str, row: &str, combat: &Combat) -> Result<(), TableError> {
    require(
        file,
        &format!("{row}.health"),
        combat.health > 0,
        "health must be positive",
    )?;
    require(
        file,
        &format!("{row}.base_period_ms"),
        combat.base_period_ms > 0 && combat.base_period_ms.checked_mul(100).is_some(),
        "base attack period must be positive and fit the cadence calculation",
    )?;
    for (field, value) in [
        ("attack_range", combat.attack_range),
        ("radius", combat.radius),
    ] {
        require(
            file,
            &format!("{row}.{field}"),
            positive(value) && (3.0 * value).powi(2).is_finite(),
            "distance must be positive, finite and fit the squared reach calculation",
        )?;
    }
    Ok(())
}

fn validate_monster(
    kind: &MonsterKind,
    drop_ids: &BTreeSet<u16>,
    tick: Duration,
) -> Result<(), TableError> {
    let key = kind.id.to_string();
    validate_combat(MONSTERS_FILE, &format!("{key}.combat"), &kind.combat)?;
    require(
        MONSTERS_FILE,
        &format!("{key}.experience"),
        kind.experience > 0,
        "experience must be positive",
    )?;
    let melee = &kind.melee;
    require(
        MONSTERS_FILE,
        &format!("{key}.melee.variance_max"),
        melee.variance_min <= melee.variance_max,
        "variance bounds must be ordered",
    )?;
    require(
        MONSTERS_FILE,
        &format!("{key}.melee.critical_chance"),
        melee.critical_chance <= 25,
        "critical chance exceeds 25 percent",
    )?;
    require(
        MONSTERS_FILE,
        &key,
        text_key(&kind.name),
        "invalid name text key",
    )?;
    for (field, speed) in [
        ("walking_speed", kind.walking_speed),
        ("chasing_speed", kind.chasing_speed),
    ] {
        require(
            MONSTERS_FILE,
            &format!("{key}.{field}"),
            positive(speed) && (speed * speed).is_finite(),
            "speed must be positive, finite and fit the movement calculation",
        )?;
    }
    let valid_notice = kind.notice_distance.is_finite()
        && match kind.temperament {
            Temperament::Retaliating => kind.notice_distance >= 0.0,
            Temperament::Aggressive => kind.notice_distance > 0.0,
        };
    require(
        MONSTERS_FILE,
        &key,
        valid_notice && positive(kind.leash_distance),
        "invalid notice or leash distance",
    )?;
    require(
        MONSTERS_FILE,
        &key,
        tick_interval(kind.respawn_ms, tick),
        "respawn interval must be a positive number of whole ticks",
    )?;
    require(
        MONSTERS_FILE,
        &key,
        drop_ids.contains(&kind.drop_table),
        "unknown drop table id",
    )
}

fn validate_item(item: &Item) -> Result<(), TableError> {
    let row = item.id;
    let ranged = matches!(
        item.weapon.family,
        WeaponFamily::Bow | WeaponFamily::Crossbow | WeaponFamily::Launcher
    );
    for (field, valid, reason) in [
        ("id", row != 0, "id must be nonzero"),
        ("name", text_key(&item.name), "invalid item name text key"),
        (
            "visual_id",
            item.visual_id != 0,
            "visual id must be nonzero",
        ),
        ("icon_id", item.icon_id != 0, "icon id must be nonzero"),
        (
            "weapon.base_attack",
            (9..=13).contains(&item.weapon.base_attack),
            "base attack must be in 9..=13",
        ),
        (
            "weapon.attack_bonus",
            item.weapon.attack_bonus <= if ranged { 6 } else { 2 },
            "flat attack bonus exceeds the limit for this weapon family",
        ),
        (
            "weapon.projectile_speed",
            match item.weapon.projectile_speed {
                Some(speed) => ranged && (16.0..=32.0).contains(&speed),
                None => !ranged,
            },
            "ranged weapons require a projectile speed in 16..=32 m/s",
        ),
    ] {
        require(ITEMS_FILE, &format!("{row}.{field}"), valid, reason)?;
    }
    if ranged {
        for (field, valid, reason) in [
            (
                "base_period_ms",
                (900..=1600).contains(&item.weapon.base_period_ms),
                "ranged period must be in 900..=1600 ms",
            ),
            (
                "speed_index",
                item.weapon.speed_index == 100,
                "ranged speed index must be 100",
            ),
            (
                "edge_reach",
                (8.0..=12.0).contains(&item.weapon.edge_reach),
                "ranged edge reach must be in 8..=12 m",
            ),
        ] {
            require(ITEMS_FILE, &format!("{row}.weapon.{field}"), valid, reason)?;
        }
        return Ok(());
    }
    validate_hand_timing(
        ITEMS_FILE,
        &format!("{row}.weapon"),
        ("base_period_ms", item.weapon.base_period_ms),
        ("speed_index", item.weapon.speed_index),
        ("edge_reach", item.weapon.edge_reach),
    )
}

fn validate_hand_timing(
    file: &'static str,
    row: &str,
    period: (&str, u64),
    index: (&str, u16),
    reach: (&str, f32),
) -> Result<(), TableError> {
    for (field, valid, reason) in [
        (
            period.0,
            (800..=1200).contains(&period.1),
            "base period must be in 800..=1200 ms",
        ),
        (
            index.0,
            (84..=100).contains(&index.1),
            "speed index must be in 84..=100",
        ),
        (
            reach.0,
            (1.6..=2.4).contains(&reach.1),
            "edge reach must be finite and in 1.6..=2.4 m",
        ),
    ] {
        require(file, &format!("{row}.{field}"), valid, reason)?;
    }
    Ok(())
}

fn bounded_interval(ms: u64, tick: Duration) -> bool {
    tick_interval(ms, tick)
        && Duration::from_millis(ms).as_nanos() / tick.as_nanos() <= u128::from(u32::MAX)
}

fn validate_skill(skill: &Skill, maximum_mana: u16, tick: Duration) -> Result<(), TableError> {
    use SkillEffect::{Binding, GroundDamage, Haste, Heal};

    let key = skill.id.to_string();
    require(
        SKILLS_FILE,
        &key,
        text_key(&skill.name)
            && matches!(
                (skill.id, skill.effect),
                (1, GroundDamage { .. })
                    | (7, Heal { .. })
                    | (8, Haste { .. })
                    | (9, Binding { .. })
            ),
        "skill id, target effect or name key is invalid",
    )?;
    require(
        SKILLS_FILE,
        &key,
        if matches!(skill.effect, Haste { .. }) {
            skill.range == 0.0
        } else {
            positive(skill.range) && skill.range.powi(2).is_finite()
        },
        "self range must be zero and targeted range must be positive and finite",
    )?;
    require(
        SKILLS_FILE,
        &key,
        bounded_interval(skill.cast_ms, tick) && bounded_interval(skill.cooldown_ms, tick),
        "cast and cooldown must be positive and fit in whole ticks",
    )?;
    require(
        SKILLS_FILE,
        &key,
        if matches!(skill.effect, GroundDamage { .. }) {
            skill.mana_cost == 0
        } else {
            (1..=maximum_mana).contains(&skill.mana_cost)
        },
        "mana cost must be affordable and Ground Burst remains free",
    )?;
    let valid_effect = match skill.effect {
        GroundDamage {
            radius,
            damage,
            target_cap,
        } => {
            positive(radius)
                && radius.powi(2).is_finite()
                && damage > 0
                && (1..=8).contains(&target_cap)
        }
        Heal { health } => health > 0,
        Haste {
            percent,
            duration_ms,
        } => {
            // Bound the fixture to 8.36 m/s with the validated 7.6 m/s passive profile.
            (1..=10).contains(&percent) && bounded_interval(duration_ms, tick)
        }
        Binding {
            damage,
            slow_percent,
            slow_ms,
            poison_damage,
            poison_ms,
            pulse_ms,
        } => {
            damage > 0
                && (1..100).contains(&slow_percent)
                && poison_damage > 0
                && pulse_ms < poison_ms
                && [slow_ms, poison_ms, pulse_ms]
                    .into_iter()
                    .all(|ms| bounded_interval(ms, tick))
        }
    };
    require(
        SKILLS_FILE,
        &key,
        valid_effect,
        "invalid active skill effect values",
    )
}

fn validate_spawn(area: &SpawnArea, monster_ids: &BTreeSet<u16>) -> Result<(), TableError> {
    let key = area.id.to_string();
    require(
        SPAWNS_FILE,
        &key,
        area.center.into_iter().all(f32::is_finite) && positive(area.radius),
        "spawn center must be finite and radius must be positive and finite",
    )?;
    require(
        SPAWNS_FILE,
        &key,
        !area.groups.is_empty(),
        "spawn has no groups",
    )?;
    for group in &area.groups {
        require(
            SPAWNS_FILE,
            &key,
            group.count > 0,
            "spawn count must be positive",
        )?;
        require(
            SPAWNS_FILE,
            &key,
            monster_ids.contains(&group.kind),
            "unknown monster kind id",
        )?;
    }
    Ok(())
}

fn positive(value: f32) -> bool {
    value.is_finite() && value > 0.0
}

fn tick_interval(milliseconds: u64, tick: Duration) -> bool {
    milliseconds > 0
        && !tick.is_zero()
        && Duration::from_millis(milliseconds)
            .as_nanos()
            .is_multiple_of(tick.as_nanos())
}

fn text_key(key: &str) -> bool {
    let mut bytes = key.bytes();
    bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// FNV-1a, as used for the region source stamp. Length prefixes keep file boundaries unambiguous.
fn tables_hash(bytes: TableBytes<'_>) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for file in [
        bytes.player,
        bytes.monsters,
        bytes.spawns,
        bytes.drops,
        bytes.skills,
        bytes.items,
        bytes.progression,
        bytes.passives,
        bytes.supplies,
    ] {
        for byte in (file.len() as u64)
            .to_le_bytes()
            .into_iter()
            .chain(file.iter().copied())
        {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

#[cfg(test)]
mod tests;
