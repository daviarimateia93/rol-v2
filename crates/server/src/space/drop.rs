//! A drop on the ground, reserved by contribution to the fight.

use glam::Vec3;
use rol_sim::Tick;

use crate::id::{DropId, MonsterId, PlayerId};
use crate::item::{ItemInstance, ItemStack};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DropContents {
    Coins(u64),
    Equipment(ItemInstance),
    Stack(ItemStack),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundDrop {
    pub id: DropId,
    pub owner: PlayerId,
    pub source: MonsterId,
    pub position: Vec3,
    pub contents: DropContents,
    pub born: Tick,
    pub expires: Tick,
}
