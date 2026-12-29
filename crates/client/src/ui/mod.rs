//! Layer 3: views and the data they present (docs/CONVENTIONS.md, section 7.1).

mod localization;
mod target;

pub use localization::{Catalogs, Language, WINDOW_TITLE};
pub use target::{
    PlayerStatus, Target, draw_damage, draw_player, draw_target, player_panel_contains,
    target_panel_contains,
};
