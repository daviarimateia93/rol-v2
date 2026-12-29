//! A coin drop on the ground, reserved by contribution to the fight (D5).

use glam::Vec3;
use rol_sim::Tick;

use crate::id::{DropId, MonsterId, PlayerId};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundDrop {
    pub id: DropId,
    pub owner: PlayerId,
    pub source: MonsterId,
    pub position: Vec3,
    pub coins: u64,
    pub born: Tick,
    pub expires: Tick,
}
