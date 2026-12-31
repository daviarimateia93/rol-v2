//! Authored stack definitions shared by the server and the inventory presentation.

use std::time::Duration;

use serde::Deserialize;

use super::{SUPPLIES_FILE, TableError, bounded_interval, require, text_key};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum AmmoCategory {
    Arrow,
    Shell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Resource {
    Health,
    Mana,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum RecoveryEffect {
    Restore {
        resource: Resource,
        amount: u16,
    },
    Recover {
        resource: Resource,
        amount: u16,
        interval_ms: u64,
        duration_ms: u64,
    },
    Haste {
        percent: u8,
        duration_ms: u64,
    },
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ItemCooldown {
    None,
    Individual { duration_ms: u64 },
    Group { group: u16, duration_ms: u64 },
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum SupplyKind {
    Material,
    Gem {
        hit: u16,
        families: super::GemFamilies,
    },
    Ammunition {
        category: AmmoCategory,
        quality: u16,
    },
    Consumable {
        minimum_level: u8,
        effect: RecoveryEffect,
        cooldown: ItemCooldown,
    },
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Supply {
    pub id: u16,
    pub name: String,
    pub limit: u16,
    pub kind: SupplyKind,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupplyDrop {
    pub definition: u16,
    pub quantity: u16,
}

impl Supply {
    pub(super) fn validate(&self, tick: Duration, maximum_level: usize) -> Result<(), TableError> {
        let id = self.id;
        let check =
            |field, valid, reason| require(SUPPLIES_FILE, &format!("{id}.{field}"), valid, reason);
        check("name", text_key(&self.name), "expected a localization key")?;
        check(
            "limit",
            (1..=999).contains(&self.limit),
            "stack cap must be in 1..=999",
        )?;
        if let SupplyKind::Gem { hit, families } = self.kind {
            check(
                "gem",
                (1..=20).contains(&hit) && families.any(),
                "expected a positive bounded bonus and compatible weapons",
            )?;
        }
        if let SupplyKind::Consumable {
            minimum_level,
            effect,
            cooldown,
        } = self.kind
        {
            check(
                "minimum_level",
                usize::from(minimum_level) <= maximum_level,
                "unreachable level requirement",
            )?;
            let valid_time = |ms| bounded_interval(ms, tick);
            let valid_effect = match effect {
                RecoveryEffect::Restore { amount, .. } => amount > 0,
                RecoveryEffect::Recover {
                    amount,
                    interval_ms,
                    duration_ms,
                    ..
                } => {
                    amount > 0
                        && valid_time(interval_ms)
                        && valid_time(duration_ms)
                        && interval_ms < duration_ms
                }
                RecoveryEffect::Haste {
                    percent,
                    duration_ms,
                } => (1..=10).contains(&percent) && valid_time(duration_ms),
            };
            check(
                "effect",
                valid_effect,
                "invalid magnitude, duration or pulse interval",
            )?;
            let valid_cooldown = match cooldown {
                ItemCooldown::None => true,
                ItemCooldown::Individual { duration_ms } => valid_time(duration_ms),
                ItemCooldown::Group { group, duration_ms } => group != 0 && valid_time(duration_ms),
            };
            check(
                "cooldown",
                valid_cooldown,
                "invalid cooldown group or duration",
            )?;
        }
        Ok(())
    }
}
