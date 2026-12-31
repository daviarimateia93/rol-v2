//! Authored levels, promotions and equipment requirements, validated at table load.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::{PROGRESSION_FILE, Player, TableError, require, text_key};

/// The largest level and allocation budget supported by this encounter.
const MAX_LEVEL: u8 = 5;
const MAX_ATTRIBUTE_POINTS: u16 = 8;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Progression {
    pub starting_class: u16,
    pub thresholds: Vec<u32>,
    pub attribute_points_per_level: u16,
    pub skill_points_per_level: u16,
    pub health_per_level: u32,
    pub classes: Vec<Class>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Class {
    pub id: u16,
    pub name: String,
    #[serde(default)]
    pub parent: Option<u16>,
    pub minimum_level: u8,
    #[serde(default)]
    pub health_bonus: u32,
    #[serde(default)]
    pub hit_bonus: u16,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EquipmentRequirements {
    pub level: Option<u8>,
    pub class: Option<RequiredClass>,
    pub primaries: MinimumPrimaries,
}

#[derive(Debug, Clone, Copy, Deserialize)]
pub enum RequiredClass {
    Exact(u16),
    Line(u16),
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MinimumPrimaries {
    pub strength: u16,
    pub dexterity: u16,
    pub intelligence: u16,
    pub concentration: u16,
    pub charm: u16,
    pub sense: u16,
}

impl Progression {
    pub(crate) fn validate(&self, player: &Player) -> Result<(), TableError> {
        let require = |key, valid, reason| require(PROGRESSION_FILE, key, valid, reason);
        require(
            "thresholds",
            (1..usize::from(MAX_LEVEL)).contains(&self.thresholds.len()),
            "the playtest supports levels 1 through 5",
        )?;
        let levels_gained = self.thresholds.len() as u16;
        let mut total_xp = 0_u32;
        for (index, &threshold) in self.thresholds.iter().enumerate() {
            super::require(
                PROGRESSION_FILE,
                &format!("thresholds[{}]", index + 1),
                threshold > 0 && total_xp.checked_add(threshold).is_some(),
                "threshold must be positive and total XP must fit u32",
            )?;
            total_xp += threshold;
        }
        require(
            "attribute_points_per_level",
            self.attribute_points_per_level > 0
                && self
                    .attribute_points_per_level
                    .saturating_mul(levels_gained)
                    <= MAX_ATTRIBUTE_POINTS,
            "the playtest supports at most eight earned attribute points",
        )?;
        require(
            "skill_points_per_level",
            self.skill_points_per_level > 0
                && self
                    .skill_points_per_level
                    .checked_mul(levels_gained)
                    .is_some(),
            "the cumulative skill point balance must fit u16",
        )?;
        let base_maximum = self
            .health_per_level
            .checked_mul(u32::from(levels_gained))
            .and_then(|growth| player.combat.health.checked_add(growth));
        require(
            "health_per_level",
            base_maximum.is_some(),
            "maximum health must fit u32",
        )?;

        require(
            "classes",
            (1..=13).contains(&self.classes.len()),
            "the playtest supports up to thirteen classes",
        )?;
        let mut classes = BTreeMap::new();
        let mut names = BTreeSet::new();
        for class in &self.classes {
            let key = |field| format!("classes[{}].{field}", class.id);
            super::require(
                PROGRESSION_FILE,
                &key("id"),
                class.id != 0 && classes.insert(class.id, class).is_none(),
                "class id must be unique and nonzero",
            )?;
            super::require(
                PROGRESSION_FILE,
                &key("name"),
                text_key(&class.name) && names.insert(&class.name),
                "class text key must be valid and unique",
            )?;
            super::require(
                PROGRESSION_FILE,
                &key("minimum_level"),
                (1..=levels_gained as u8 + 1).contains(&class.minimum_level),
                "class level must be reachable",
            )?;
            super::require(
                PROGRESSION_FILE,
                &key("health_bonus"),
                base_maximum
                    .and_then(|maximum| maximum.checked_add(class.health_bonus))
                    .is_some(),
                "maximum health must fit u32",
            )?;
            let highest_concentration = player
                .strength
                .concentration
                .max(player.mobility.concentration);
            super::require(
                PROGRESSION_FILE,
                &key("hit_bonus"),
                highest_concentration
                    .checked_add(self.attribute_points_per_level * levels_gained)
                    .and_then(|concentration| concentration.checked_add(class.hit_bonus))
                    .is_some(),
                "effective hit must fit u16",
            )?;
        }
        let start = classes.get(&self.starting_class);
        require(
            "starting_class",
            start.is_some_and(|class| {
                class.parent.is_none()
                    && class.minimum_level == 1
                    && class.health_bonus == 0
                    && class.hit_bonus == 0
            }),
            "starting class must be a level one root with zero modifiers",
        )?;
        for class in self
            .classes
            .iter()
            .filter(|class| class.id != self.starting_class)
        {
            let parent = class.parent.and_then(|id| classes.get(&id).copied());
            let reaches_start = parent.is_some_and(|parent| {
                parent.minimum_level < class.minimum_level
                    && (parent.id == self.starting_class
                        || parent.parent == Some(self.starting_class))
            });
            super::require(
                PROGRESSION_FILE,
                &format!("classes[{}].parent", class.id),
                reaches_start,
                "promotion must follow a reachable parent from an earlier level",
            )?;
        }
        for class in &self.classes {
            let count = self
                .classes
                .iter()
                .filter(|child| child.parent == Some(class.id))
                .count();
            let limit = if class.id == self.starting_class {
                4
            } else {
                2
            };
            super::require(
                PROGRESSION_FILE,
                &format!("classes[{}].children", class.id),
                count <= limit,
                "too many promotion destinations",
            )?;
        }
        Ok(())
    }

    pub(crate) fn validate_equipment(&self, item: &super::Item) -> Result<(), TableError> {
        let requirements = &item.requirements;
        let row = item.id;
        super::require(
            super::ITEMS_FILE,
            &format!("{row}.requirements.level"),
            requirements
                .level
                .is_none_or(|level| level > 0 && usize::from(level) <= self.thresholds.len() + 1),
            "required level must be reachable",
        )?;
        let valid_class = requirements.class.is_none_or(|required| {
            self.classes.iter().any(|class| match required {
                RequiredClass::Exact(id) => class.id == id,
                RequiredClass::Line(id) => {
                    class.id == id && class.parent == Some(self.starting_class)
                }
            })
        });
        super::require(
            super::ITEMS_FILE,
            &format!("{row}.requirements.class"),
            valid_class,
            "unknown class or first class line",
        )
    }
}
