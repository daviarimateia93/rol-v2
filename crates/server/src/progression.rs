//! The level curve, class links, and point spending are rules over player-owned values.

use std::collections::BTreeMap;

mod passive;
pub use passive::{PASSIVE_SLOTS, Passive, PassiveEffect, PassiveRank, PassiveView};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attribute {
    Strength,
    Dexterity,
    Intelligence,
    Concentration,
    Charm,
    Sense,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Class {
    pub id: u16,
    pub parent: Option<u16>,
    pub minimum_level: u8,
    pub health_bonus: u32,
    pub hit_bonus: u16,
}

/// Validated authored inputs provided by the server adapter.
#[derive(Debug)]
pub struct ProgressionRules {
    starting_class: u16,
    thresholds: Vec<u32>,
    attribute_points_per_level: u16,
    skill_points_per_level: u16,
    health_per_level: u32,
    classes: BTreeMap<u16, Class>,
    passives: [Option<Passive>; PASSIVE_SLOTS],
}

impl ProgressionRules {
    pub fn new(
        starting_class: u16,
        thresholds: Vec<u32>,
        attribute_points_per_level: u16,
        skill_points_per_level: u16,
        health_per_level: u32,
        classes: impl IntoIterator<Item = Class>,
    ) -> Self {
        Self {
            starting_class,
            thresholds,
            attribute_points_per_level,
            skill_points_per_level,
            health_per_level,
            classes: classes.into_iter().map(|class| (class.id, class)).collect(),
            passives: [None; PASSIVE_SLOTS],
        }
    }

    pub(crate) fn starting_class(&self) -> u16 {
        self.starting_class
    }

    pub(crate) fn threshold(&self, level: u8) -> Option<u32> {
        self.thresholds.get(usize::from(level) - 1).copied()
    }

    pub(crate) fn class_line(&self, class: u16) -> Option<u16> {
        let parent = self.classes.get(&class)?.parent?;
        Some(if parent == self.starting_class {
            class
        } else {
            parent
        })
    }

    pub(crate) fn modifiers(&self, state: Progression) -> Option<(u32, u16)> {
        let class = self.classes.get(&state.class)?;
        let health = self
            .health_per_level
            .checked_mul(u32::from(state.level - 1))?
            .checked_add(class.health_bonus)?;
        Some((health, class.hit_bonus))
    }

    fn destinations(&self, state: Progression) -> [Option<u16>; 4] {
        let mut choices = [None; 4];
        for (slot, class) in choices.iter_mut().zip(
            self.classes
                .values()
                .filter(|class| class.parent == Some(state.class)),
        ) {
            *slot = Some(class.id);
        }
        choices
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressionDenial {
    UnknownPlayer,
    Dead,
    Casting,
    UnknownClass,
    InvalidPromotion,
    LevelRequired,
    ReadOnlyAttribute,
    NoAttributePoints,
    IneligibleHand,
    InvalidCombatProfile,
    UnknownPassive,
    InvalidPassiveRank,
    PassiveAlreadyLearned,
    PassiveClassRequired,
    NoSkillPoints,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressionChange {
    Experience { amount: u32, levels: u8 },
    Promoted,
    Allocated,
    LearnedPassive { skill: u16, rank: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgressionState {
    pub level: u8,
    pub class: u16,
    pub experience: u32,
    pub threshold: Option<u32>,
    pub attribute_points: u16,
    pub skill_points: u16,
    pub destinations: [Option<u16>; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Progression {
    level: u8,
    class: u16,
    experience: u32,
    attribute_points: u16,
    skill_points: u16,
    purchases: [u16; 6],
    passive_ranks: [u8; PASSIVE_SLOTS],
}

impl Progression {
    pub(crate) fn new(class: u16) -> Self {
        Self {
            level: 1,
            class,
            experience: 0,
            attribute_points: 0,
            skill_points: 0,
            purchases: [0; 6],
            passive_ranks: [0; PASSIVE_SLOTS],
        }
    }

    pub(crate) fn state(self, rules: &ProgressionRules) -> ProgressionState {
        ProgressionState {
            level: self.level,
            class: self.class,
            experience: self.experience,
            threshold: rules.threshold(self.level),
            attribute_points: self.attribute_points,
            skill_points: self.skill_points,
            destinations: rules.destinations(self),
        }
    }

    pub(crate) fn class(self) -> u16 {
        self.class
    }
    pub(crate) fn level(self) -> u8 {
        self.level
    }

    pub(crate) fn purchases(self) -> [u16; 6] {
        self.purchases
    }

    pub(crate) fn gain(
        &mut self,
        rules: &ProgressionRules,
        amount: u32,
    ) -> Option<ProgressionChange> {
        if amount == 0 || rules.threshold(self.level).is_none() {
            return None;
        }
        let previous_level = self.level;
        let mut remaining = u64::from(self.experience) + u64::from(amount);
        while let Some(threshold) = rules.threshold(self.level) {
            if remaining < u64::from(threshold) {
                break;
            }
            remaining -= u64::from(threshold);
            self.level += 1;
            self.attribute_points += rules.attribute_points_per_level;
            self.skill_points += rules.skill_points_per_level;
        }
        self.experience = rules.threshold(self.level).map_or(0, |_| remaining as u32);
        Some(ProgressionChange::Experience {
            amount,
            levels: self.level - previous_level,
        })
    }

    pub(crate) fn allocate(&mut self, attribute: Attribute) -> Result<(), ProgressionDenial> {
        if matches!(attribute, Attribute::Intelligence | Attribute::Charm) {
            return Err(ProgressionDenial::ReadOnlyAttribute);
        }
        if self.attribute_points == 0 {
            return Err(ProgressionDenial::NoAttributePoints);
        }
        self.purchases[attribute as usize] += 1;
        self.attribute_points -= 1;
        Ok(())
    }

    pub(crate) fn promote(
        &mut self,
        rules: &ProgressionRules,
        id: u16,
    ) -> Result<(), ProgressionDenial> {
        let class = rules
            .classes
            .get(&id)
            .ok_or(ProgressionDenial::UnknownClass)?;
        if class.parent != Some(self.class) {
            return Err(ProgressionDenial::InvalidPromotion);
        }
        if self.level < class.minimum_level {
            return Err(ProgressionDenial::LevelRequired);
        }
        self.class = id;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_consume_excess_and_grant_both_balances_at_each_level() {
        let rules = ProgressionRules::new(1, vec![30, 45, 60, 90], 2, 1, 3, []);
        let mut state = Progression::new(1);
        assert_eq!(
            state.gain(&rules, 30),
            Some(ProgressionChange::Experience {
                amount: 30,
                levels: 1
            })
        );
        assert_eq!(
            (
                state.level,
                state.experience,
                state.attribute_points,
                state.skill_points
            ),
            (2, 0, 2, 1)
        );
        assert_eq!(
            state.gain(&rules, 110),
            Some(ProgressionChange::Experience {
                amount: 110,
                levels: 2
            })
        );
        assert_eq!(
            (
                state.level,
                state.experience,
                state.attribute_points,
                state.skill_points
            ),
            (4, 5, 6, 3)
        );
        state.gain(&rules, u32::MAX).unwrap();
        assert_eq!(
            (
                state.level,
                state.experience,
                state.attribute_points,
                state.skill_points
            ),
            (5, 0, 8, 4)
        );
        assert_eq!(state.gain(&rules, 15), None);
    }
}
