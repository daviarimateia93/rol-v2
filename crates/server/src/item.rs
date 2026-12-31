//! An instance changes location without changing identity. The inventory owns its bag and hand.

use crate::id::{DropId, ItemInstanceId, MonsterId, PlayerId, WeaponFamily};

pub const BAG_SLOTS: usize = 8;

/// A validated main-hand definition. The visual is opaque to the domain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Equipment {
    pub definition: u16,
    pub visual: u16,
    pub weapon: Weapon,
    pub requirements: EquipmentRequirements,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EquipmentRequirements {
    pub level: Option<u8>,
    pub class: Option<RequiredClass>,
    pub primaries: [u16; 6],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequiredClass {
    Exact(u16),
    Line(u16),
}

impl EquipmentRequirements {
    pub fn allows(
        self,
        level: u8,
        class: u16,
        class_line: Option<u16>,
        primaries: [u16; 6],
    ) -> bool {
        self.level.is_none_or(|minimum| level >= minimum)
            && self.class.is_none_or(|requirement| match requirement {
                RequiredClass::Exact(required) => class == required,
                RequiredClass::Line(required) => class_line == Some(required),
            })
            && primaries
                .into_iter()
                .zip(self.primaries)
                .all(|(value, minimum)| value >= minimum)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Weapon {
    pub family: WeaponFamily,
    pub base_attack: u32,
    pub attack_bonus: u32,
    pub base_period: std::time::Duration,
    pub speed_index: u16,
    pub edge_reach: f32,
    pub projectile_speed: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ItemInstance {
    pub id: ItemInstanceId,
    pub equipment: Equipment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemLocation {
    Monster(MonsterId),
    Ground(DropId),
    Bag(PlayerId),
    MainHand(PlayerId),
    Expired,
    Departed,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct InventoryState {
    pub revision: u64,
    pub bag: [Option<ItemInstance>; BAG_SLOTS],
    pub main_hand: Option<ItemInstance>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquipmentDenial {
    UnknownPlayer,
    Dead,
    Casting,
    ItemNotInBag,
    ItemNotInHand,
    BagFull,
    InvalidCombatProfile,
    Requirements,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Inventory(InventoryState);

impl Inventory {
    pub(crate) fn advance_revision(&mut self) {
        self.0.revision += 1;
    }

    pub(crate) fn state(self) -> InventoryState {
        self.0
    }

    pub(crate) fn main_hand(&self) -> Option<ItemInstance> {
        self.0.main_hand
    }

    pub(crate) fn collect(&mut self, item: ItemInstance) -> Result<(), EquipmentDenial> {
        let slot = self.free_slot().ok_or(EquipmentDenial::BagFull)?;
        self.0.bag[slot] = Some(item);
        self.0.revision += 1;
        Ok(())
    }

    pub(crate) fn equip(
        &mut self,
        id: ItemInstanceId,
    ) -> Result<(ItemInstance, Option<ItemInstance>), EquipmentDenial> {
        let (slot, item) = self
            .0
            .bag
            .iter()
            .enumerate()
            .find_map(|(index, entry)| entry.filter(|item| item.id == id).map(|item| (index, item)))
            .ok_or(EquipmentDenial::ItemNotInBag)?;
        let previous = self.0.main_hand.replace(item);
        self.0.bag[slot] = previous;
        self.0.revision += 1;
        Ok((item, previous))
    }

    pub(crate) fn unequip(&mut self, id: ItemInstanceId) -> Result<ItemInstance, EquipmentDenial> {
        let item = self
            .0
            .main_hand
            .filter(|item| item.id == id)
            .ok_or(EquipmentDenial::ItemNotInHand)?;
        let slot = self.free_slot().ok_or(EquipmentDenial::BagFull)?;
        self.0.main_hand = None;
        self.0.bag[slot] = Some(item);
        self.0.revision += 1;
        Ok(item)
    }

    fn free_slot(&self) -> Option<usize> {
        self.0.bag.iter().position(Option::is_none)
    }
}
