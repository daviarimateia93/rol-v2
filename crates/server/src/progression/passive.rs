//! Passive purchasing and composition over validated rules and player-owned ranks.

use super::{Attribute, Progression, ProgressionDenial, ProgressionRules};
use crate::id::WeaponFamily;

pub const PASSIVE_SLOTS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassiveEffect {
    FlatAttack(u16),
    ScaledAttack(Attribute, u8),
    SpeedTenths(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PassiveRank {
    pub minimum_level: u8,
    pub cost: u16,
    pub effect: PassiveEffect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Passive {
    pub id: u16,
    pub class_line: Option<u16>,
    pub weapon: Option<WeaponFamily>,
    pub ranks: [PassiveRank; 2],
}

impl Passive {
    fn applies(self, class_line: Option<u16>, hand: Option<WeaponFamily>) -> bool {
        self.class_line
            .is_none_or(|needed| class_line == Some(needed))
            && self.weapon.is_none_or(|needed| hand == Some(needed))
    }

    fn rank(self, number: u8) -> Option<PassiveRank> {
        self.ranks.get(usize::from(number.checked_sub(1)?)).copied()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PassiveView {
    pub skill: u16,
    pub rank: u8,
    pub active: bool,
    pub can_buy: bool,
}

impl ProgressionRules {
    pub fn with_passives(mut self, passives: [Option<Passive>; PASSIVE_SLOTS]) -> Self {
        self.passives = passives;
        self
    }

    pub(crate) fn passive_bonuses(
        &self,
        state: Progression,
        permanent: [u16; 6],
        hand: Option<WeaponFamily>,
    ) -> (u32, u16) {
        let line = self.class_line(state.class);
        let mut flat = 0_u32;
        let mut scaled = 0_u32;
        let mut speed = 0_u16;
        for (definition, rank) in self.passives.into_iter().zip(state.passive_ranks) {
            if let Some(passive) = definition.filter(|passive| passive.applies(line, hand))
                && let Some(rank) = passive.rank(rank)
            {
                match rank.effect {
                    PassiveEffect::FlatAttack(value) => flat += u32::from(value),
                    PassiveEffect::ScaledAttack(primary, percent) => {
                        scaled += u32::from(permanent[primary as usize]) * u32::from(percent);
                    }
                    PassiveEffect::SpeedTenths(value) => speed += u16::from(value),
                }
            }
        }
        (flat + scaled / 100, speed)
    }

    pub(crate) fn reachable_passive_states(
        &self,
        level: u8,
        class: u16,
    ) -> impl Iterator<Item = Progression> + '_ {
        let pool = u32::from(level - 1) * u32::from(self.skill_points_per_level);
        let line = self.class_line(class);
        let eligible = self.passives.map(|entry| {
            entry.filter(|passive| passive.class_line.is_none_or(|needed| Some(needed) == line))
        });
        let combinations = 3_u32.pow(eligible.iter().flatten().count() as u32);
        (0..combinations).filter_map(move |mut encoded| {
            let mut costs = 0;
            let mut state = Progression {
                level,
                ..Progression::new(class)
            };
            for (slot, definition) in state.passive_ranks.iter_mut().zip(eligible) {
                let Some(passive) = definition else { continue };
                *slot = (encoded % 3) as u8;
                encoded /= 3;
                if *slot == 0 {
                    continue;
                }
                for rank in passive.ranks.iter().take(usize::from(*slot)) {
                    if level < rank.minimum_level {
                        return None;
                    }
                    costs += u32::from(rank.cost);
                }
            }
            (costs <= pool).then_some(state)
        })
    }
}

impl Progression {
    pub(crate) fn buy_passive(
        &mut self,
        rules: &ProgressionRules,
        skill: u16,
        desired: u8,
    ) -> Result<(), ProgressionDenial> {
        let (slot, passive) = rules
            .passives
            .iter()
            .enumerate()
            .find_map(|(slot, definition)| {
                definition
                    .filter(|passive| passive.id == skill)
                    .map(|passive| (slot, passive))
            })
            .ok_or(ProgressionDenial::UnknownPassive)?;
        let rank = self.check_passive_purchase(rules, slot, passive, desired)?;
        self.skill_points -= rank.cost;
        self.passive_ranks[slot] = desired;
        Ok(())
    }

    fn check_passive_purchase(
        self,
        rules: &ProgressionRules,
        slot: usize,
        passive: Passive,
        desired: u8,
    ) -> Result<PassiveRank, ProgressionDenial> {
        let rank = passive
            .rank(desired)
            .ok_or(ProgressionDenial::InvalidPassiveRank)?;
        let current = self.passive_ranks[slot];
        if desired <= current {
            return Err(ProgressionDenial::PassiveAlreadyLearned);
        }
        if desired != current + 1 {
            return Err(ProgressionDenial::InvalidPassiveRank);
        }
        if passive
            .class_line
            .is_some_and(|line| rules.class_line(self.class) != Some(line))
        {
            return Err(ProgressionDenial::PassiveClassRequired);
        }
        if self.level < rank.minimum_level {
            return Err(ProgressionDenial::LevelRequired);
        }
        if self.skill_points < rank.cost {
            return Err(ProgressionDenial::NoSkillPoints);
        }
        Ok(rank)
    }

    pub(crate) fn passive_view(
        self,
        rules: &ProgressionRules,
        hand: Option<WeaponFamily>,
    ) -> [Option<PassiveView>; PASSIVE_SLOTS] {
        std::array::from_fn(|slot| {
            let passive = rules.passives[slot]?;
            let rank = self.passive_ranks[slot];
            Some(PassiveView {
                skill: passive.id,
                rank,
                active: rank != 0 && passive.applies(rules.class_line(self.class), hand),
                can_buy: self
                    .check_passive_purchase(rules, slot, passive, rank + 1)
                    .is_ok(),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progression::Class;

    #[test]
    fn scaled_contributions_round_once_regardless_of_catalog_order() {
        let scaled = |id, primary| Passive {
            id,
            class_line: None,
            weapon: None,
            ranks: [PassiveRank {
                minimum_level: 2,
                cost: 1,
                effect: PassiveEffect::ScaledAttack(primary, 15),
            }; 2],
        };
        let focus = scaled(3, Attribute::Concentration);
        let edge = scaled(4, Attribute::Dexterity);
        for first in [[Some(focus), Some(edge)], [Some(edge), Some(focus)]] {
            let [a, b] = first;
            let rules = ProgressionRules::new(
                1,
                vec![30, 45],
                2,
                1,
                3,
                [Class {
                    id: 1,
                    parent: None,
                    minimum_level: 1,
                    health_bonus: 0,
                    hit_bonus: 0,
                }],
            )
            .with_passives([a, b, None, None, None]);
            let mut state = Progression::new(1);
            state.gain(&rules, 75);
            state.buy_passive(&rules, 4, 1).unwrap();
            state.buy_passive(&rules, 3, 1).unwrap();
            // Each term is 1.65. Truncating them independently gives 2 instead of 3.
            assert_eq!(
                rules.passive_bonuses(state, [8, 11, 10, 11, 10, 10], None),
                (3, 0)
            );
        }
    }

    #[test]
    fn each_line_keeps_its_learned_passive_in_both_second_classes() {
        let class = |id, parent, minimum_level| Class {
            id,
            parent,
            minimum_level,
            health_bonus: 0,
            hit_bonus: 0,
        };
        let lines = [2, 3, 4, 5];
        let classes =
            std::iter::once(class(1, None, 1)).chain(lines.into_iter().flat_map(|line| {
                [
                    class(line, Some(1), 2),
                    class(2 * line + 6, Some(line), 4),
                    class(2 * line + 7, Some(line), 4),
                ]
            }));
        let passives = [
            (None, None, PassiveEffect::SpeedTenths(2)),
            (
                Some(2),
                Some(WeaponFamily::Waystaff),
                PassiveEffect::FlatAttack(2),
            ),
            (
                Some(3),
                None,
                PassiveEffect::ScaledAttack(Attribute::Concentration, 15),
            ),
            (
                Some(4),
                Some(WeaponFamily::LightBlade),
                PassiveEffect::ScaledAttack(Attribute::Dexterity, 10),
            ),
            (
                Some(5),
                Some(WeaponFamily::LightBlade),
                PassiveEffect::SpeedTenths(3),
            ),
        ];
        let definitions = std::array::from_fn(|slot| {
            let (class_line, weapon, effect) = passives[slot];
            Some(Passive {
                id: slot as u16 + 2,
                class_line,
                weapon,
                ranks: [PassiveRank {
                    minimum_level: 2,
                    cost: 1,
                    effect,
                }; 2],
            })
        });
        let rules = ProgressionRules::new(1, vec![30, 45, 60, 90], 2, 1, 3, classes)
            .with_passives(definitions);
        for line in lines {
            let weapon = passives[usize::from(line - 1)].1;
            let mut state = Progression::new(1);
            state.gain(&rules, 135);
            state.buy_passive(&rules, 2, 1).unwrap();
            state.promote(&rules, line).unwrap();
            state.buy_passive(&rules, line + 1, 1).unwrap();
            for next in [2 * line + 6, 2 * line + 7] {
                let mut promoted = state;
                promoted.promote(&rules, next).unwrap();
                let view = promoted.passive_view(&rules, weapon);
                assert_eq!(
                    view[usize::from(line - 1)],
                    Some(PassiveView {
                        skill: line + 1,
                        rank: 1,
                        active: true,
                        can_buy: true
                    })
                );
                assert!(
                    !view
                        .into_iter()
                        .flatten()
                        .any(|skill| skill.skill != 2 && skill.skill != line + 1 && skill.can_buy)
                );
            }
        }
    }
}
