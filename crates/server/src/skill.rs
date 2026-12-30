//! Shared values for a ground-targeted cast and its server clock.

use glam::Vec3;
use rol_sim::Tick;

use crate::id::CastId;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Skill {
    pub id: u16,
    pub reach: f32,
    pub radius: f32,
    pub cast_ticks: u64,
    pub cooldown_ticks: u64,
    pub damage: u32,
    pub target_cap: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cast {
    pub execution: CastId,
    pub skill: Skill,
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
    InvalidGround,
    OutOfReach,
}
