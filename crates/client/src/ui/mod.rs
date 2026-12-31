//! Layer 3: views and the data they present (docs/CONVENTIONS.md, section 7.1).

mod character;
mod localization;
mod passives;
mod skills;
mod target;

pub use character::{
    CharacterLabels, CharacterView, character_hit, draw_character, draw_progression_notice,
};
pub use localization::{Catalogs, Language, WINDOW_TITLE};
pub use passives::{SkillBook, SkillBookView, draw_skill_book, skill_book_hit};
pub use skills::{
    EffectView, EquipmentDetail, EquipmentSlot, InventoryRow, InventoryView, SkillLabels,
    SkillSlot, SkillView, UpgradeButton, draw_ammunition, draw_inventory, draw_skill,
    draw_target_effects, inventory_hit, skill_panel_contains, target_effects_contain,
};
#[cfg(test)]
pub use skills::{inventory_attack_point, inventory_quantity_point, inventory_slot_center};
pub use target::{
    CombatFeedback, PlayerStatus, Target, draw_combat_feedback, draw_player, draw_target,
    player_panel_contains, target_panel_contains,
};
