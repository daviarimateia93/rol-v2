//! Condition, refinement and socket values for owned weapon instances.

use rol_sim::Tick;

use super::{BagEntry, Equipment, EquipmentDenial, Inventory, ItemInstance, StackKind};
use crate::id::{ItemInstanceId, WeaponFamily};
use crate::random::inclusive;

const DROP_CONDITION: u64 = 0x4445_4701;
const DROP_SOCKET: u64 = 0x4445_4702;
const WEAR: u64 = 0x4445_4703;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EquipmentDegree {
    pub maximum: u16,
    pub wear_chance: u16,
    pub wear_loss: u16,
    pub schedule: u16,
    pub repair_rate: [u16; 2],
}

impl Default for EquipmentDegree {
    fn default() -> Self {
        Self {
            maximum: 1,
            wear_chance: 0,
            wear_loss: 1,
            schedule: 0,
            repair_rate: [1, 1],
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EquipmentDrop {
    pub condition: Option<[u16; 2]>,
    pub socket_chance: u16,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GradeBonus {
    pub attack: u8,
    pub hit: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefinementStep {
    pub bonus: GradeBonus,
    pub material: Option<(u16, u16)>,
    pub coins: u16,
    pub chance: u16,
    pub downgrade: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Socket {
    Absent,
    Empty,
    Filled { definition: u16, hit: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gem {
    pub hit: u16,
    pub families: [bool; 5],
}

impl Gem {
    fn allows(self, weapon: WeaponFamily) -> bool {
        self.families[match weapon {
            WeaponFamily::Waystaff => 0,
            WeaponFamily::LightBlade => 1,
            WeaponFamily::Bow => 2,
            WeaponFamily::Crossbow => 3,
            WeaponFamily::Launcher => 4,
        }]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquipmentAction {
    Refine { grade: u8 },
    Socket { slot: usize, definition: u16 },
    Repair { quote: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EquipmentOutcome {
    Refined,
    RefinementFailed,
    Socketed,
    Repaired,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EquipmentChange {
    pub outcome: EquipmentOutcome,
    pub attempted_grade: Option<u8>,
    pub before: ItemInstance,
    pub after: ItemInstance,
    pub material: Option<(u16, u16)>,
    pub coins: u64,
}

impl ItemInstance {
    pub fn new(id: ItemInstanceId, equipment: Equipment) -> Self {
        Self {
            id,
            equipment,
            condition: equipment.degree.maximum,
            grade: 0,
            grade_bonus: GradeBonus::default(),
            socket: Socket::Absent,
        }
    }

    pub(crate) fn from_drop(
        id: ItemInstanceId,
        equipment: Equipment,
        parameters: EquipmentDrop,
        seed: u64,
        tick: Tick,
    ) -> Self {
        let mut item = Self::new(id, equipment);
        let roll =
            |purpose, min, max| inclusive(seed, id.number(), tick.number(), purpose, min, max);
        if let Some([min, max]) = parameters.condition {
            item.condition = roll(DROP_CONDITION, u64::from(min), u64::from(max)) as u16;
        }
        if roll(DROP_SOCKET, 0, 9_999) < u64::from(parameters.socket_chance) {
            item.socket = Socket::Empty;
        }
        item
    }

    pub fn condition(self) -> u16 {
        self.condition
    }

    pub fn grade(self) -> u8 {
        self.grade
    }

    pub fn socket(self) -> Socket {
        self.socket
    }

    pub fn repair_quote(self) -> u64 {
        let [coins, points] = self.equipment.degree.repair_rate;
        (u64::from(self.equipment.degree.maximum - self.condition) * u64::from(coins))
            .div_ceil(u64::from(points))
    }

    pub(crate) fn broken(self) -> bool {
        self.condition == 0
    }

    pub(crate) fn attack_bonus(self) -> u32 {
        u32::from(self.grade_bonus.attack)
    }

    pub(crate) fn hit_bonus(self) -> u16 {
        u16::from(self.grade_bonus.hit)
            + match self.socket {
                Socket::Filled { hit, .. } => hit,
                _ => 0,
            }
    }

    pub(crate) fn wear(mut self, seed: u64, tick: Tick) -> Option<Self> {
        let degree = self.equipment.degree;
        if self.broken()
            || degree.wear_chance == 0
            || inclusive(seed, self.id.number(), tick.number(), WEAR, 0, 9_999)
                >= u64::from(degree.wear_chance)
        {
            return None;
        }
        self.condition = self.condition.saturating_sub(degree.wear_loss);
        Some(self)
    }
}

impl Inventory {
    pub(crate) fn equipment(&self, id: ItemInstanceId) -> Option<ItemInstance> {
        self.main_hand().filter(|item| item.id == id).or_else(|| {
            self.0
                .bag
                .iter()
                .flatten()
                .filter_map(|entry| entry.equipment())
                .find(|item| item.id == id)
        })
    }

    pub(crate) fn replace_equipment(&mut self, item: ItemInstance) {
        if self
            .main_hand()
            .is_some_and(|current| current.id == item.id)
        {
            self.0.main_hand = Some(item);
        } else {
            let place = self
                .0
                .bag
                .iter_mut()
                .find(|entry| {
                    entry
                        .and_then(BagEntry::equipment)
                        .is_some_and(|current| current.id == item.id)
                })
                .expect("the operation located the owned item");
            *place = Some(BagEntry::Equipment(item));
        }
    }

    pub(crate) fn modify_equipment(
        &mut self,
        before: ItemInstance,
        action: EquipmentAction,
        steps: &[RefinementStep],
        wallet: u64,
        roll: impl FnOnce() -> u16,
    ) -> Result<EquipmentChange, EquipmentDenial> {
        use EquipmentDenial as Denial;
        if before.broken() && !matches!(action, EquipmentAction::Repair { .. }) {
            return Err(Denial::Broken);
        }
        let mut item = before;
        let (outcome, material, coins) = match action {
            EquipmentAction::Refine { grade } => {
                if grade != before.grade {
                    return Err(Denial::StaleEquipment);
                }
                let step = steps.get(usize::from(grade)).ok_or(Denial::GradeCap)?;
                let coins = u64::from(step.coins);
                if coins > wallet {
                    return Err(Denial::InsufficientCoins);
                }
                if let Some((definition, amount)) = step.material {
                    self.spend_material(definition, amount)?;
                }
                let success = roll() < step.chance;
                item.grade = if success {
                    grade + 1
                } else {
                    grade - step.downgrade
                };
                item.grade_bonus = item
                    .grade
                    .checked_sub(1)
                    .map_or_else(GradeBonus::default, |index| steps[usize::from(index)].bonus);
                let outcome = if success {
                    EquipmentOutcome::Refined
                } else {
                    EquipmentOutcome::RefinementFailed
                };
                (outcome, step.material, coins)
            }
            EquipmentAction::Socket { slot, definition } => {
                if item.socket != Socket::Empty {
                    return Err(Denial::SocketUnavailable);
                }
                let stack = self
                    .stack(slot, definition)
                    .map_err(|_| Denial::StaleEquipment)?;
                let StackKind::Gem(gem) = stack.definition.kind else {
                    return Err(Denial::IncompatibleGem);
                };
                if !gem.allows(item.equipment.weapon.family) {
                    return Err(Denial::IncompatibleGem);
                }
                item.socket = Socket::Filled {
                    definition,
                    hit: gem.hit,
                };
                self.0.bag[slot] = stack
                    .with_quantity(stack.quantity() - 1)
                    .map(BagEntry::Stack);
                (EquipmentOutcome::Socketed, Some((definition, 1)), 0)
            }
            EquipmentAction::Repair { quote } => {
                let price = item.repair_quote();
                if price == 0 {
                    return Err(Denial::FullCondition);
                }
                if quote != price {
                    return Err(Denial::StaleEquipment);
                }
                if price > wallet {
                    return Err(Denial::InsufficientCoins);
                }
                item.condition = item.equipment.degree.maximum;
                (EquipmentOutcome::Repaired, None, price)
            }
        };
        self.replace_equipment(item);
        self.advance_revision();
        Ok(EquipmentChange {
            outcome,
            attempted_grade: match action {
                EquipmentAction::Refine { grade } => Some(grade + 1),
                _ => None,
            },
            before,
            after: item,
            material,
            coins,
        })
    }

    fn spend_material(
        &mut self,
        definition: u16,
        mut remaining: u16,
    ) -> Result<(), EquipmentDenial> {
        let mut bag = self.0.bag;
        for entry in &mut bag {
            if remaining == 0 {
                break;
            }
            if let Some(stack) = entry.and_then(BagEntry::stack)
                && stack.definition.id == definition
                && stack.definition.kind == StackKind::Material
            {
                let spent = remaining.min(stack.quantity());
                remaining -= spent;
                *entry = stack
                    .with_quantity(stack.quantity() - spent)
                    .map(BagEntry::Stack);
            }
        }
        if remaining != 0 {
            return Err(EquipmentDenial::InsufficientMaterial);
        }
        self.0.bag = bag;
        Ok(())
    }
}
