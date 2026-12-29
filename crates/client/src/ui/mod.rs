//! Layer 3: views and the data they present (docs/CONVENTIONS.md, section 7.1).

mod localization;
mod target;

pub use localization::{Catalogs, Language, WINDOW_TITLE};
pub use target::{Target, draw_damage, draw_target, target_panel_contains};
