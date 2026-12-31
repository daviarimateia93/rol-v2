//! Authored passive ranks and activation conditions.

use std::collections::BTreeSet;

use serde::Deserialize;

use super::{Item, PASSIVES_FILE, Progression, Skill, TableError, WeaponFamily, require, text_key};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Passive {
    pub id: u16,
    pub name: String,
    #[serde(default)]
    pub class_line: Option<u16>,
    #[serde(default)]
    pub weapon: Option<WeaponFamily>,
    pub ranks: Vec<PassiveRank>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PassiveRank {
    pub rank: u8,
    pub minimum_level: u8,
    pub cost: u16,
    pub effect: PassiveEffect,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub enum PassiveEffect {
    FlatAttack(u16),
    ScaledAttack(ScalingPrimary, u8),
    SpeedTenths(u8),
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub enum ScalingPrimary {
    Strength,
    Dexterity,
    Intelligence,
    Concentration,
    Charm,
    Sense,
}

pub(super) fn validate(
    passives: &[Passive],
    active: &[Skill],
    progression: &Progression,
    items: &[Item],
) -> Result<(), TableError> {
    require(
        PASSIVES_FILE,
        "data",
        passives.len() <= 5,
        "at most five passive skills",
    )?;
    let mut ids: BTreeSet<_> = active.iter().map(|skill| skill.id).collect();
    let mut names: BTreeSet<_> = active.iter().map(|skill| skill.name.as_str()).collect();
    let maximum_level = progression.thresholds.len() as u8 + 1;
    let points_per_level = progression.skill_points_per_level;
    for passive in passives {
        let check = |field, valid, reason| {
            require(
                PASSIVES_FILE,
                &format!("{}.{field}", passive.id),
                valid,
                reason,
            )
        };
        check(
            "id",
            passive.id != 0 && ids.insert(passive.id),
            "skill id must be nonzero and unique",
        )?;
        check(
            "name",
            text_key(&passive.name) && names.insert(&passive.name),
            "skill text key must be valid and unique",
        )?;
        check(
            "class_line",
            passive.class_line.is_none_or(|id| {
                progression
                    .classes
                    .iter()
                    .any(|class| class.id == id && class.parent == Some(progression.starting_class))
            }),
            "unknown class line",
        )?;
        check(
            "weapon",
            passive
                .weapon
                .is_none_or(|family| items.iter().any(|item| item.weapon.family == family)),
            "weapon family has no item definition",
        )?;
        check(
            "ranks",
            passive.ranks.len() == 2,
            "expected two consecutive ranks",
        )?;
        let mut total_cost = 0_u32;
        let mut previous_level = 2;
        for (index, rank) in passive.ranks.iter().enumerate() {
            let row = |field: &str| format!("{}.ranks[{}].{field}", passive.id, index + 1);
            total_cost += u32::from(rank.cost);
            for (field, valid, reason) in [
                (
                    "rank",
                    usize::from(rank.rank) == index + 1,
                    "ranks must be consecutive from one",
                ),
                (
                    "minimum_level",
                    (previous_level..=maximum_level).contains(&rank.minimum_level),
                    "rank levels must be ordered and reachable",
                ),
                (
                    "cost",
                    rank.cost > 0
                        && total_cost <= u32::from(maximum_level - 1) * u32::from(points_per_level),
                    "cumulative cost must be positive and reachable",
                ),
                (
                    "effect",
                    match rank.effect {
                        PassiveEffect::FlatAttack(value) => value > 0,
                        PassiveEffect::ScaledAttack(_, percent) => (1..=100).contains(&percent),
                        PassiveEffect::SpeedTenths(value) => value > 0,
                    },
                    "effect must be positive and use supported units",
                ),
            ] {
                require(PASSIVES_FILE, &row(field), valid, reason)?;
            }
            previous_level = rank.minimum_level;
        }
    }
    Ok(())
}
