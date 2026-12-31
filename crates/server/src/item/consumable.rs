//! Authored item effects and independent readiness deadlines.

use rol_sim::Tick;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resource {
    Health,
    Mana,
}

impl Resource {
    pub(crate) const ALL: [Self; 2] = [Self::Health, Self::Mana];

    pub(crate) const fn index(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CooldownKey {
    Item(u16),
    Group(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemCooldown {
    None,
    Individual { ticks: u64 },
    Group { group: u16, ticks: u64 },
}

impl ItemCooldown {
    pub(crate) fn deadline(self, definition: u16, tick: Tick) -> Option<(CooldownKey, Tick)> {
        let (key, ticks) = match self {
            Self::None => return None,
            Self::Individual { ticks } => (CooldownKey::Item(definition), ticks),
            Self::Group { group, ticks } => (CooldownKey::Group(group), ticks),
        };
        Some((key, Tick::new(tick.number().saturating_add(ticks))))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Consumable {
    pub minimum_level: u8,
    pub effect: ConsumableEffect,
    pub cooldown: ItemCooldown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsumableEffect {
    Restore {
        resource: Resource,
        amount: u16,
    },
    Recover {
        resource: Resource,
        amount: u16,
        interval: u64,
        duration: u64,
    },
    Haste {
        percent: u8,
        duration: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Recovery {
    next: Tick,
    expiry: Tick,
    interval: u64,
    amount: u16,
}

impl Recovery {
    pub(crate) fn new(tick: Tick, amount: u16, interval: u64, duration: u64) -> Self {
        let after = |ticks| Tick::new(tick.number().saturating_add(ticks));
        Self {
            amount,
            interval,
            next: after(interval),
            expiry: after(duration),
        }
    }

    pub(crate) fn active(self, tick: Tick) -> bool {
        tick < self.expiry
    }

    pub(crate) fn due(&mut self, tick: Tick) -> Option<u16> {
        if tick < self.next || !self.active(tick) {
            return None;
        }
        self.next = Tick::new(self.next.number().saturating_add(self.interval));
        Some(self.amount)
    }
}
