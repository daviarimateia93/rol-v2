//! Melee range, vital state and strike timing shared by players and monsters.

use rol_sim::{TICK, Tick};

use crate::random::inclusive;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CombatProfile {
    pub health: u32,
    pub melee: MeleeStats,
    pub interval_ticks: u64,
    pub range: f32,
    pub radius: f32,
}

/// The effective values supplied by the player's current hand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandStats {
    pub attack: u32,
    pub interval_ticks: u64,
    pub edge_reach: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandStatError {
    Attack,
    Interval,
    Reach,
    Delivery,
    Attributes,
    Vitality,
    Speed,
}

impl HandStats {
    pub(crate) fn compose(
        primary_attack: u32,
        base_attack: u32,
        flat_bonus: u32,
        period: std::time::Duration,
        speed_index: u16,
        edge_reach: f32,
    ) -> Result<Self, HandStatError> {
        let attack = base_attack
            .checked_add(primary_attack)
            .and_then(|attack| attack.checked_add(flat_bonus))
            .ok_or(HandStatError::Attack)?;
        let period_ms = u64::try_from(period.as_millis()).map_err(|_| HandStatError::Interval)?;
        let interval_ticks =
            melee_interval(period_ms, speed_index).ok_or(HandStatError::Interval)?;
        Ok(Self {
            attack,
            interval_ticks,
            edge_reach,
        })
    }

    pub fn validated(self) -> Result<Self, HandStatError> {
        if !(13..=24).contains(&self.attack) {
            return Err(HandStatError::Attack);
        }
        if !(16..=29).contains(&self.interval_ticks) {
            return Err(HandStatError::Interval);
        }
        if !(1.6..=2.4).contains(&self.edge_reach) {
            return Err(HandStatError::Reach);
        }
        Ok(self)
    }

    pub(crate) fn validated_ranged(self) -> Result<Self, HandStatError> {
        if !(13..=24).contains(&self.attack) {
            return Err(HandStatError::Attack);
        }
        if !(18..=32).contains(&self.interval_ticks) {
            return Err(HandStatError::Interval);
        }
        if !(8.0..=12.0).contains(&self.edge_reach) {
            return Err(HandStatError::Reach);
        }
        Ok(self)
    }
}

impl CombatProfile {
    pub fn hand(self) -> HandStats {
        HandStats {
            attack: self.melee.attack,
            interval_ticks: self.interval_ticks,
            edge_reach: self.range,
        }
    }
}

/// Authored player inputs. Only the encounter's approved relationships are active.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PrimaryAttributes {
    pub strength: u16,
    pub dexterity: u16,
    pub intelligence: u16,
    pub concentration: u16,
    pub charm: u16,
    pub sense: u16,
}

impl PrimaryAttributes {
    pub fn values(self) -> [u16; 6] {
        [
            self.strength,
            self.dexterity,
            self.intelligence,
            self.concentration,
            self.charm,
            self.sense,
        ]
    }

    pub fn invested(self, points: [u16; 6]) -> Option<Self> {
        let [
            strength,
            dexterity,
            intelligence,
            concentration,
            charm,
            sense,
        ] = std::array::from_fn(|index| self.values()[index].checked_add(points[index]));
        Some(Self {
            strength: strength?,
            dexterity: dexterity?,
            intelligence: intelligence?,
            concentration: concentration?,
            charm: charm?,
            sense: sense?,
        })
    }

    pub fn melee(self, base_attack: u16) -> MeleeStats {
        let strength = u32::from(self.strength) / 2;
        let critical_stat = u32::from(self.sense) + (u32::from(self.concentration) + 20) / 5;
        MeleeStats {
            attack: u32::from(base_attack) + strength,
            defence: strength,
            hit: self.concentration,
            dodge: self.dexterity,
            critical_chance: (critical_stat / 2).min(25) as u8,
            variance: [-2, 2],
        }
    }

    pub fn movement_speed(self) -> f32 {
        5.0 + 0.2 * (f32::from(self.dexterity) - 10.0)
    }
}

/// Effective inputs used in either direction of a physical melee strike.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeleeStats {
    pub attack: u32,
    pub defence: u32,
    pub hit: u16,
    pub dodge: u16,
    pub critical_chance: u8,
    pub variance: [i16; 2],
}

/// The approved cadence, rounded up to a whole simulation tick.
pub fn melee_interval(base_period_ms: u64, speed_index: u16) -> Option<u64> {
    let milliseconds = base_period_ms.checked_mul(100)?;
    let tick_ms = u64::try_from(TICK.as_millis()).ok()?;
    let interval = milliseconds.div_ceil(u64::from(speed_index.max(30)) * tick_ms);
    (interval > 0).then_some(interval)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MeleeDefence {
    radius: f32,
    dodge: u16,
    physical: u32,
}

/// A strike evaluated before the defender applies its remaining-health cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Strike {
    Miss,
    Landed { damage: u64, critical: bool },
}

/// A scheduled melee result, including actual applied damage on contact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeleeOutcome {
    Miss,
    Hit { damage: u32, health: u32 },
    Critical { damage: u32, health: u32 },
}

/// Motion inputs captured when the server resolves the attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeleePresentation {
    pub visual: Option<u16>,
    pub interval_ticks: u64,
}

impl MeleeOutcome {
    pub(crate) fn landed(damage: u32, health: u32, critical: bool) -> Self {
        if critical {
            Self::Critical { damage, health }
        } else {
            Self::Hit { damage, health }
        }
    }
}

impl MeleeStats {
    fn hit_chance(self, dodge: u16) -> u64 {
        (85 + i32::from(self.hit) - i32::from(dodge)).clamp(10, 95) as u64
    }

    fn damage(self, defence: u32, variance: i16, critical: bool) -> u64 {
        // Widen the inputs before signed subtraction and the upward-rounded multiplier.
        let mitigated =
            (i64::from(self.attack) + i64::from(variance) - i64::from(defence)).max(1) as u64;
        if critical {
            (3 * mitigated).div_ceil(2)
        } else {
            mitigated
        }
    }

    pub(crate) fn resolve_seeded(
        self,
        target: MeleeDefence,
        seed: u64,
        attacker: u64,
        defender: u64,
        tick: Tick,
    ) -> Strike {
        self.resolve(target, |purpose, max| {
            inclusive(seed, attacker, tick.number(), purpose ^ defender, 0, max)
        })
    }

    fn resolve(self, target: MeleeDefence, roll: impl Fn(u64, u64) -> u64) -> Strike {
        if roll(0x4300_0000_0000_0000, 99) >= self.hit_chance(target.dodge) {
            return Strike::Miss;
        }
        let [minimum, maximum] = self.variance.map(i32::from);
        let offset = roll(0x4100_0000_0000_0000, (maximum - minimum) as u64) as i32;
        let variance = (minimum + offset) as i16;
        let critical = roll(0x4400_0000_0000_0000, 99) < u64::from(self.critical_chance);
        Strike::Landed {
            damage: self.damage(target.physical, variance, critical),
            critical,
        }
    }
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

    pub fn maximum_health(self) -> u32 {
        self.profile.health
    }

    pub fn hand(self) -> HandStats {
        self.profile.hand()
    }

    /// Change the inputs for the next attempt while keeping vitality and its scheduled tick.
    #[cfg(test)]
    pub fn equip_hand(&mut self, hand: HandStats) {
        self.profile.melee.attack = hand.attack;
        self.profile.interval_ticks = hand.interval_ticks;
        self.profile.range = hand.edge_reach;
    }

    pub fn recompose(&mut self, profile: CombatProfile) {
        if self.alive() {
            self.health = self
                .health
                .saturating_add(profile.health.saturating_sub(self.profile.health))
                .min(profile.health);
        }
        self.profile = profile;
    }

    pub fn profile(self) -> CombatProfile {
        self.profile
    }

    pub fn defence(self) -> MeleeDefence {
        MeleeDefence {
            radius: self.profile.radius,
            dodge: self.profile.melee.dodge,
            physical: self.profile.melee.defence,
        }
    }

    pub fn alive(self) -> bool {
        self.health > 0
    }

    pub fn radius(self) -> f32 {
        self.profile.radius
    }

    pub fn reach(self, defender_radius: f32) -> f32 {
        self.profile.range + (self.profile.radius + defender_radius)
    }

    pub fn strike(
        &mut self,
        seed: u64,
        attacker: u64,
        defender: u64,
        tick: Tick,
        distance_squared: f32,
        target: MeleeDefence,
    ) -> Option<Strike> {
        let attack = self.begin_strike(tick, distance_squared, target.radius)?;
        Some(attack.resolve_seeded(target, seed, attacker, defender, tick))
    }

    pub(crate) fn can_begin_strike(self, tick: Tick, distance_squared: f32, radius: f32) -> bool {
        let reach = self.reach(radius);
        self.alive() && tick >= self.next_strike && distance_squared <= reach * reach
    }

    pub(crate) fn begin_strike(
        &mut self,
        tick: Tick,
        distance_squared: f32,
        radius: f32,
    ) -> Option<MeleeStats> {
        if !self.can_begin_strike(tick, distance_squared, radius) {
            return None;
        }
        self.next_strike = Tick::new(tick.number().checked_add(self.profile.interval_ticks)?);
        Some(self.profile.melee)
    }

    pub fn take_damage(&mut self, damage: u64) -> u32 {
        let applied = damage.min(u64::from(self.health)) as u32;
        self.health -= applied;
        applied
    }

    pub fn heal(&mut self, amount: u32) -> u32 {
        let applied = amount.min(self.profile.health - self.health);
        self.health += applied;
        applied
    }

    pub fn restore(&mut self) {
        self.health = self.profile.health;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(strength: u16, dexterity: u16, concentration: u16) -> PrimaryAttributes {
        PrimaryAttributes {
            strength,
            dexterity,
            concentration,
            sense: 10,
            ..PrimaryAttributes::default()
        }
    }

    fn attack(
        attacker: MeleeStats,
        defender: MeleeStats,
        hit: u64,
        variance: u64,
        critical: u64,
    ) -> Strike {
        let defence = MeleeDefence {
            radius: 0.25,
            dodge: defender.dodge,
            physical: defender.defence,
        };
        attacker.resolve(defence, |purpose, _| match purpose {
            0x4300_0000_0000_0000 => hit,
            0x4100_0000_0000_0000 => variance,
            0x4400_0000_0000_0000 => critical,
            _ => unreachable!("unknown roll purpose"),
        })
    }

    #[test]
    fn the_authored_profiles_match_the_worked_examples() {
        let strength = player(12, 9, 9);
        let mobility = player(8, 11, 11);
        assert_eq!(
            (strength.movement_speed(), mobility.movement_speed()),
            (4.8, 5.2)
        );
        let strength = strength.melee(10);
        let mobility = mobility.melee(10);
        let monster = MeleeStats {
            attack: 10,
            defence: 6,
            hit: 10,
            dodge: 10,
            critical_chance: 0,
            variance: [-1, 2],
        };
        assert_eq!(
            attack(strength, monster, 83, 3, 6),
            Strike::Landed {
                damage: 17,
                critical: true
            }
        );
        assert_eq!(attack(strength, monster, 84, 3, 6), Strike::Miss);
        assert_eq!(
            attack(mobility, monster, 85, 2, 8),
            Strike::Landed {
                damage: 8,
                critical: false
            }
        );
        assert_eq!(
            attack(monster, strength, 85, 1, 0),
            Strike::Landed {
                damage: 4,
                critical: false
            }
        );
        assert_eq!(
            attack(monster, mobility, 83, 1, 0),
            Strike::Landed {
                damage: 6,
                critical: false
            }
        );
        assert_eq!(attack(monster, mobility, 84, 1, 0), Strike::Miss);
        assert_eq!(strength.hit_chance(u16::MAX), 10);
        assert_eq!(strength.hit_chance(0), 94);
        assert_eq!(mobility.hit_chance(0), 95);
        assert_eq!(player(0, 0, u16::MAX).melee(10).critical_chance, 25);
        assert_eq!(strength.damage(u32::MAX, i16::MIN, false), 1);
    }

    #[test]
    fn damage_follows_the_rule_and_health_stays_at_or_above_zero() {
        let profile = CombatProfile {
            health: 8,
            melee: player(12, 9, 9).melee(10),
            interval_ticks: 20,
            range: 2.0,
            radius: 0.35,
        };
        let mut attacker = Combat::new(profile);
        let mut defender = Combat::new(CombatProfile {
            radius: 0.25,
            ..profile
        });
        let reach = attacker.reach(defender.radius());
        assert_eq!(reach, 2.6);
        assert_eq!(
            attacker.strike(
                1,
                1,
                2,
                Tick::new(100),
                reach.next_up().powi(2),
                defender.defence()
            ),
            None
        );
        assert!(
            attacker
                .strike(1, 1, 2, Tick::new(100), reach.powi(2), defender.defence())
                .is_some()
        );
        assert_eq!(attacker.next_strike, Tick::new(120));
        assert_eq!(
            attacker.strike(1, 1, 2, Tick::new(119), 0.0, defender.defence()),
            None
        );
        assert_eq!(
            attacker.strike(
                1,
                1,
                2,
                Tick::new(120),
                reach.next_up().powi(2),
                defender.defence()
            ),
            None
        );
        assert!(
            attacker
                .strike(
                    1,
                    1,
                    2,
                    Tick::new(126),
                    reach.next_down().powi(2),
                    defender.defence()
                )
                .is_some()
        );
        assert_eq!(attacker.next_strike, Tick::new(146));
        let damage = profile.melee.damage(defender.defence().physical, 0, false);
        assert!((8..=12).contains(&damage));
        assert_eq!(defender.take_damage(damage), 8);
        assert_eq!(defender.take_damage(damage), 0);
        assert!(!defender.alive());
    }

    #[test]
    fn each_hand_uses_its_center_reach_for_real_attempts() {
        let profile = CombatProfile {
            health: 100,
            melee: player(12, 9, 9).melee(10),
            interval_ticks: 20,
            range: 2.0,
            radius: 0.35,
        };
        let defender = Combat::new(CombatProfile {
            radius: 0.25,
            ..profile
        })
        .defence();
        let tick = Tick::new(100);
        for (edge_reach, expected, attack, interval_ticks) in [
            (2.0, 2.6_f32, 16, 20),
            (2.4, 3.0, 20, 24),
            (1.6, 2.2, 15, 16),
        ] {
            let mut attacker = Combat::new(profile);
            attacker.equip_hand(HandStats {
                attack,
                interval_ticks,
                edge_reach,
            });
            assert_eq!(attacker.reach(defender.radius), expected);
            for (distance, allowed) in [
                (expected.next_up(), false),
                (expected, true),
                (expected.next_down(), true),
            ] {
                let mut attempt = attacker;
                let result = attempt.strike(1, 1, 2, tick, distance.powi(2), defender);
                assert_eq!(result.is_some(), allowed);
                let deadline = if allowed {
                    Tick::new(tick.number() + interval_ticks)
                } else {
                    Tick::ZERO
                };
                assert_eq!(attempt.next_strike, deadline);
            }
        }
    }

    #[test]
    fn cadence_rounds_up_and_respects_the_index_floor() {
        assert_eq!(melee_interval(1000, 100), Some(20));
        assert_eq!(melee_interval(1500, 100), Some(30));
        assert_eq!(melee_interval(1000, 84), Some(24));
        assert_eq!(melee_interval(1000, 25), Some(67));
        assert_eq!(melee_interval(u64::MAX, 100), None);
    }
}
