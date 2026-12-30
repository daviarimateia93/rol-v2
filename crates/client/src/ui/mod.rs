//! Layer 3: views and the data they present (docs/CONVENTIONS.md, section 7.1).

mod localization;
mod skills;
mod target;

pub use localization::{Catalogs, Language, WINDOW_TITLE};
pub use skills::{
    EquipmentSlot, InventoryRow, InventoryView, SkillLabels, SkillView, draw_inventory, draw_skill,
    inventory_hit,
};
pub use target::{
    CombatFeedback, PlayerStatus, Target, draw_combat_feedback, draw_player, draw_target,
    player_panel_contains, target_panel_contains,
};
