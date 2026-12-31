//! Cast definitions, target intents and the player's authoritative skill deadlines.

use glam::{Vec2, Vec3};
use rol_sim::Tick;

use crate::id::{ActorId, CastId};

mod effect;
pub(crate) use effect::TimedEffects;
pub use effect::{EffectKind, TimedEffect};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Skill {
    pub id: u16,
    pub reach: f32,
    pub cast_ticks: u64,
    pub cooldown_ticks: u64,
    pub mana_cost: u16,
    pub effect: SkillEffect,
}

#[derive(Debug, Clone, Copy, PartialEq)]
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
        duration: u64,
    },
    Binding {
        damage: u32,
        slow_percent: u8,
        slow_duration: u64,
        poison_damage: u32,
        poison_duration: u64,
        pulse_interval: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CastTarget {
    SelfTarget,
    Actor(ActorId),
    Ground(Vec2),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cast {
    pub execution: CastId,
    pub skill: Skill,
    pub target: CastTarget,
    pub epicenter: Vec3,
    pub start: Tick,
    pub due: Tick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CastPhase {
    Started,
    Cancelled,
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CastDenial {
    UnknownPlayer,
    UnknownSkill,
    Dead,
    AlreadyCasting,
    NoCast,
    CoolingDown,
    GlobalCooldown,
    InsufficientMana,
    InvalidGround,
    InvalidTarget,
    UnknownTarget,
    TargetDead,
    TargetInvulnerable,
    OutOfReach,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CastingRules {
    pub maximum_mana: u16,
    pub mana_recovery: u16,
    pub recovery_ticks: u64,
    pub global_cooldown_ticks: u64,
}

impl Default for CastingRules {
    fn default() -> Self {
        Self {
            maximum_mana: 24,
            mana_recovery: 2,
            recovery_ticks: 20,
            global_cooldown_ticks: 5,
        }
    }
}

pub(crate) fn after(tick: Tick, duration: u64) -> Tick {
    Tick::new(tick.number().saturating_add(duration))
}
