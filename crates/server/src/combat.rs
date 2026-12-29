//! Melee range, vital state and strike timing shared by players and monsters.

use rol_sim::Tick;

use crate::random::roll;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombatProfile {
    pub health: u32,
    pub damage: [u32; 2],
    pub interval_ticks: u64,
    pub range: f32,
    pub radius: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Combat {
    profile: CombatProfile,
    health: u32,
    next_strike: Tick,
}

impl Combat {
    pub fn new(profile: CombatProfile) -> Self {
        Self {
            profile,
            health: profile.health,
            next_strike: Tick::ZERO,
        }
    }

    pub fn health(self) -> u32 {
        self.health
    }

    pub fn alive(self) -> bool {
        self.health > 0
    }

    pub fn radius(self) -> f32 {
        self.profile.radius
    }

    pub fn reach(self, defender_radius: f32) -> f32 {
        self.profile.radius + self.profile.range + defender_radius
    }

    pub fn strike(
        &mut self,
        seed: u64,
        attacker: u64,
        defender: u64,
        tick: Tick,
        distance_squared: f32,
        defender_radius: f32,
    ) -> Option<u32> {
        let reach = self.reach(defender_radius);
        if !self.alive() || tick < self.next_strike || distance_squared > reach * reach {
            return None;
        }
        self.next_strike = Tick::new(tick.number() + self.profile.interval_ticks);
        let [minimum, maximum] = self.profile.damage;
        Some(sample_inclusive(
            seed,
            attacker,
            defender,
            tick.number(),
            minimum.into(),
            maximum.into(),
        ) as u32)
    }

    pub fn take_damage(&mut self, damage: u32) -> u32 {
        let applied = self.health.min(damage);
        self.health -= applied;
        applied
    }
}

fn sample_inclusive(seed: u64, subject: u64, target: u64, tick: u64, min: u64, max: u64) -> u64 {
    let width = max - min + 1;
    let threshold = width.wrapping_neg() % width;
    let mut counter = 0_u64;
    loop {
        let purpose = roll(0x4100_0000_0000_0000, target, 0, counter);
        let sample = roll(seed, subject, tick, purpose);
        if sample >= threshold {
            return min + sample % width;
        }
        counter += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_follows_the_rule_and_health_stays_at_or_above_zero() {
        let profile = CombatProfile {
            health: 8,
            damage: [8, 12],
            interval_ticks: 20,
            range: 2.0,
            radius: 0.35,
        };
        let mut attacker = Combat::new(profile);
        let mut defender = Combat::new(profile);
        assert_eq!(
            attacker.strike(1, 1, 2, Tick::ZERO, 3.0_f32.powi(2), 0.25),
            None
        );
        let dealt = attacker
            .strike(1, 1, 2, Tick::ZERO, 2.5_f32.powi(2), 0.25)
            .unwrap();
        assert!((8..=12).contains(&dealt));
        assert_eq!(defender.take_damage(dealt), 8);
        assert_eq!(defender.take_damage(dealt), 0);
        assert!(!defender.alive());
    }
}
