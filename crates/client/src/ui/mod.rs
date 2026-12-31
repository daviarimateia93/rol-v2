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
    EquipmentSlot, InventoryRow, InventoryView, SkillLabels, SkillView, draw_inventory, draw_skill,
    inventory_hit,
};
pub use target::{
    CombatFeedback, PlayerStatus, Target, draw_combat_feedback, draw_player, draw_target,
    player_panel_contains, target_panel_contains,
};
