//! An instance changes location without changing identity. The inventory owns its bag and hand.

use crate::id::{DropId, ItemInstanceId, MonsterId, PlayerId, WeaponFamily};

mod consumable;
mod degree;
pub use consumable::{Consumable, ConsumableEffect, ItemCooldown, Resource};
pub(crate) use consumable::{CooldownKey, Recovery};
pub use degree::{
    EquipmentAction, EquipmentChange, EquipmentDegree, EquipmentDrop, EquipmentOutcome, Gem,
    GradeBonus, RefinementStep, Socket,
};

pub const BAG_SLOTS: usize = 16;
pub const AMMO_SLOTS: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmmoCategory {
    Arrow,
    Shell,
}

impl AmmoCategory {
    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn for_family(family: WeaponFamily) -> Option<Self> {
        match family {
            WeaponFamily::Bow | WeaponFamily::Crossbow => Some(Self::Arrow),
            WeaponFamily::Launcher => Some(Self::Shell),
            _ => None,
        }
    }

    pub fn attack_bonus(self, quality: u16, dexterity: u16, concentration: u16) -> u32 {
        let quality = u32::from(quality);
        let (attribute, divisor) = match self {
            Self::Arrow => (dexterity, 20),
            Self::Shell => (concentration, 10),
        };
        quality + quality * u32::from(attribute) / divisor
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackKind {
    Material,
    Gem(Gem),
    Ammunition {
        category: AmmoCategory,
        quality: u16,
    },
    Consumable(Consumable),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackDefinition {
    pub id: u16,
    pub limit: u16,
    pub kind: StackKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemStack {
    pub definition: StackDefinition,
    quantity: std::num::NonZeroU16,
}

impl ItemStack {
    pub fn new(definition: StackDefinition, quantity: u16) -> Option<Self> {
        (definition.limit > 0).then_some(())?;
        Some(Self {
            definition,
            quantity: std::num::NonZeroU16::new(quantity)?,
        })
    }

    pub fn quantity(self) -> u16 {
        self.quantity.get()
    }

    fn with_quantity(self, quantity: u16) -> Option<Self> {
        Self::new(self.definition, quantity)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BagEntry {
    Equipment(ItemInstance),
    Stack(ItemStack),
}

impl BagEntry {
    pub fn equipment(self) -> Option<ItemInstance> {
        match self {
            Self::Equipment(item) => Some(item),
            Self::Stack(_) => None,
        }
    }

    pub fn stack(self) -> Option<ItemStack> {
        match self {
            Self::Equipment(_) => None,
            Self::Stack(stack) => Some(stack),
        }
    }

    pub fn identity(self) -> BagEntryIdentity {
        match self {
            Self::Equipment(item) => BagEntryIdentity::Equipment(item.id),
            Self::Stack(stack) => BagEntryIdentity::Stack {
                definition: stack.definition.id,
                quantity: stack.quantity(),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BagEntryIdentity {
    Equipment(ItemInstanceId),
    Stack { definition: u16, quantity: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InventoryDenial {
    UnknownPlayer,
    Dead,
    Casting,
    BagFull,
    StaleEntry,
    NotAmmunition,
    NoAmmunition,
    AmmunitionFull,
    NotConsumable,
    Cooldown,
    LevelTooLow,
    ResourceFull,
    AlreadyRecovering,
}

/// A validated main-hand definition. The visual is opaque to the domain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Equipment {
    pub definition: u16,
    pub visual: u16,
    pub weapon: Weapon,
    pub requirements: EquipmentRequirements,
    pub degree: EquipmentDegree,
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
    condition: u16,
    grade: u8,
    grade_bonus: GradeBonus,
    socket: Socket,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemLocation {
    Monster(MonsterId),
    Ground(DropId),
    Bag(PlayerId),
    MainHand(PlayerId),
    Expired,
    Departed,
    Discarded,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct InventoryState {
    pub revision: u64,
    pub bag: [Option<BagEntry>; BAG_SLOTS],
    pub main_hand: Option<ItemInstance>,
    pub loaded: [Option<ItemStack>; AMMO_SLOTS],
    pub ready: [u64; BAG_SLOTS],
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
    Broken,
    StaleEquipment,
    GradeCap,
    InsufficientMaterial,
    InsufficientCoins,
    SocketUnavailable,
    IncompatibleGem,
    FullCondition,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Inventory(InventoryState);

#[cfg(test)]
mod tests;

impl Inventory {
    pub(crate) fn advance_revision(&mut self) {
        self.0.revision += 1;
    }

    pub(crate) fn state(self) -> InventoryState {
        self.0
    }

    pub(crate) fn revision(&self) -> u64 {
        self.0.revision
    }

    pub(crate) fn main_hand(&self) -> Option<ItemInstance> {
        self.0.main_hand
    }

    pub(crate) fn collect(&mut self, item: ItemInstance) -> Result<(), EquipmentDenial> {
        let slot = self.free_slot().ok_or(EquipmentDenial::BagFull)?;
        self.0.bag[slot] = Some(BagEntry::Equipment(item));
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
            .find_map(|(index, entry)| {
                entry
                    .and_then(BagEntry::equipment)
                    .filter(|item| item.id == id)
                    .map(|item| (index, item))
            })
            .ok_or(EquipmentDenial::ItemNotInBag)?;
        let previous = self.0.main_hand.replace(item);
        self.0.bag[slot] = previous.map(BagEntry::Equipment);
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
        self.0.bag[slot] = Some(BagEntry::Equipment(item));
        self.0.revision += 1;
        Ok(item)
    }

    fn free_slot(&self) -> Option<usize> {
        self.0.bag.iter().position(Option::is_none)
    }

    pub(crate) fn collect_stack(&mut self, stack: ItemStack) -> Result<(), InventoryDenial> {
        self.insert_stack(stack)?;
        self.advance_revision();
        Ok(())
    }

    fn insert_stack(&mut self, stack: ItemStack) -> Result<(), InventoryDenial> {
        let mut bag = self.0.bag;
        let mut remaining = stack.quantity();
        for slot in bag.iter_mut().flatten() {
            if let BagEntry::Stack(existing) = slot
                && existing.definition == stack.definition
            {
                let added = remaining.min(stack.definition.limit - existing.quantity());
                *existing = existing
                    .with_quantity(existing.quantity() + added)
                    .expect("a filled stack is positive");
                remaining -= added;
            }
        }
        for slot in bag.iter_mut().filter(|slot| slot.is_none()) {
            if remaining == 0 {
                break;
            }
            let added = remaining.min(stack.definition.limit);
            *slot = stack.with_quantity(added).map(BagEntry::Stack);
            remaining -= added;
        }
        if remaining != 0 {
            return Err(InventoryDenial::BagFull);
        }
        self.0.bag = bag;
        Ok(())
    }

    pub(crate) fn stack(&self, slot: usize, definition: u16) -> Result<ItemStack, InventoryDenial> {
        self.0
            .bag
            .get(slot)
            .and_then(|entry| entry.and_then(BagEntry::stack))
            .filter(|stack| stack.definition.id == definition)
            .ok_or(InventoryDenial::StaleEntry)
    }

    pub(crate) fn spend_item(&mut self, slot: usize, stack: ItemStack) {
        self.0.bag[slot] = stack
            .with_quantity(stack.quantity() - 1)
            .map(BagEntry::Stack);
        self.advance_revision();
    }

    pub(crate) fn load(&mut self, slot: usize, definition: u16) -> Result<(), InventoryDenial> {
        let stack = self.stack(slot, definition)?;
        let StackKind::Ammunition { category, .. } = stack.definition.kind else {
            return Err(InventoryDenial::NotAmmunition);
        };
        let loaded = &mut self.0.loaded[category.index()];
        if let Some(existing) = loaded.filter(|old| old.definition == stack.definition) {
            let added = stack
                .quantity()
                .min(stack.definition.limit - existing.quantity());
            if added == 0 {
                return Err(InventoryDenial::AmmunitionFull);
            }
            *loaded = existing.with_quantity(existing.quantity() + added);
            self.0.bag[slot] = stack
                .with_quantity(stack.quantity() - added)
                .map(BagEntry::Stack);
        } else {
            self.0.bag[slot] = loaded.replace(stack).map(BagEntry::Stack);
        }
        self.advance_revision();
        Ok(())
    }

    pub(crate) fn unload(
        &mut self,
        category: AmmoCategory,
        definition: u16,
    ) -> Result<(), InventoryDenial> {
        let stack = self
            .loaded(category)
            .filter(|stack| stack.definition.id == definition)
            .ok_or(InventoryDenial::StaleEntry)?;
        self.insert_stack(stack)?;
        self.0.loaded[category.index()] = None;
        self.advance_revision();
        Ok(())
    }

    pub(crate) fn loaded(&self, category: AmmoCategory) -> Option<ItemStack> {
        self.0.loaded[category.index()]
    }

    pub(crate) fn spend_round(&mut self, category: AmmoCategory, stack: ItemStack) {
        self.0.loaded[category.index()] = stack.with_quantity(stack.quantity() - 1);
        self.advance_revision();
    }

    pub(crate) fn discard(
        &mut self,
        slot: usize,
        expected: BagEntryIdentity,
    ) -> Result<BagEntry, InventoryDenial> {
        let entry = self
            .0
            .bag
            .get_mut(slot)
            .ok_or(InventoryDenial::StaleEntry)?;
        let item = entry
            .filter(|item| item.identity() == expected)
            .ok_or(InventoryDenial::StaleEntry)?;
        *entry = None;
        self.advance_revision();
        Ok(item)
    }
}
