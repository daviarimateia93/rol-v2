//! Versioned weapon condition, refinement, socket and repair parameters.

use serde::Deserialize;

use super::{
    DROPS_FILE, ITEMS_FILE, Item, Supply, SupplyDrop, SupplyKind, TableError, WeaponFamily,
    require, validate_ids,
};

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EquipmentDegree {
    pub maximum: u16,
    pub wear_chance: u16,
    pub wear_loss: u16,
    pub schedule: u16,
    pub sockets: u8,
    pub repair_rate: [u16; 2],
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EquipmentDrop {
    pub condition: Option<[u16; 2]>,
    #[serde(default)]
    pub socket_chance: u16,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefinementSchedule {
    pub id: u16,
    /// Rows start at the first upgrade, from grade zero to grade one.
    pub steps: Vec<RefinementStep>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefinementStep {
    pub attack: u8,
    pub hit: u8,
    pub material: Option<SupplyDrop>,
    #[serde(default)]
    pub coins: u16,
    pub chance: u16,
    pub downgrade: u8,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GemFamilies {
    pub waystaff: bool,
    pub light_blade: bool,
    pub bow: bool,
    pub crossbow: bool,
    pub launcher: bool,
}

impl GemFamilies {
    pub fn allows(self, family: WeaponFamily) -> bool {
        match family {
            WeaponFamily::Waystaff => self.waystaff,
            WeaponFamily::LightBlade => self.light_blade,
            WeaponFamily::Bow => self.bow,
            WeaponFamily::Crossbow => self.crossbow,
            WeaponFamily::Launcher => self.launcher,
        }
    }

    pub(super) fn any(self) -> bool {
        self.waystaff || self.light_blade || self.bow || self.crossbow || self.launcher
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ItemTable {
    pub version: u16,
    pub data: Vec<Item>,
    #[serde(default)]
    pub refinement: Vec<RefinementSchedule>,
}

pub(super) fn validate(
    items: &[Item],
    schedules: &[RefinementSchedule],
    supplies: &[Supply],
) -> Result<(), TableError> {
    let ids = validate_ids(ITEMS_FILE, schedules.iter().map(|schedule| schedule.id))?;
    for schedule in schedules {
        let key = format!("refinement.{}", schedule.id);
        require(
            ITEMS_FILE,
            &key,
            (1..=usize::from(u8::MAX)).contains(&schedule.steps.len()),
            "invalid number of refinement grades",
        )?;
        for (source, step) in schedule.steps.iter().enumerate() {
            let valid_material = step.material.is_none_or(|cost| {
                cost.quantity != 0
                    && supplies.iter().any(|supply| {
                        supply.id == cost.definition
                            && matches!(supply.kind, SupplyKind::Material)
                            && u32::from(cost.quantity) <= u32::from(supply.limit) * 16
                    })
            });
            require(
                ITEMS_FILE,
                &format!("{key}.{}", source + 1),
                step.attack <= 6
                    && step.hit <= 20
                    && step.chance <= 10_000
                    && usize::from(step.downgrade) <= source
                    && valid_material
                    && (step.material.is_some() || step.coins != 0),
                "invalid refinement bonuses, chance, downgrade or cost",
            )?;
        }
    }
    for item in items {
        if let Some(degree) = item.degree {
            require(
                ITEMS_FILE,
                &format!("{}.degree", item.id),
                degree.maximum > 0
                    && (1..=degree.maximum).contains(&degree.wear_loss)
                    && degree.wear_chance <= 10_000
                    && degree.sockets <= 1
                    && degree.repair_rate[0] != 0
                    && degree.repair_rate[1] != 0
                    && ids.contains(&degree.schedule),
                "invalid condition, wear, socket capacity, repair rate or refinement schedule",
            )?;
        }
    }
    Ok(())
}

pub(super) fn validate_drop(drop: &super::DropTable, items: &[Item]) -> Result<(), TableError> {
    let parameters = drop.equipment;
    let degree = drop
        .item
        .and_then(|id| items.iter().find(|item| item.id == id))
        .and_then(|item| item.degree);
    let valid_condition = parameters.condition.is_none_or(|[min, max]| {
        degree.is_some_and(|degree| min > 0 && min <= max && max <= degree.maximum)
    });
    let valid_socket = parameters.socket_chance == 0
        || (parameters.socket_chance <= 10_000 && degree.is_some_and(|degree| degree.sockets == 1));
    require(
        DROPS_FILE,
        &format!("{}.equipment", drop.id),
        valid_condition && valid_socket,
        "invalid starting condition or socket chance for this item",
    )
}
