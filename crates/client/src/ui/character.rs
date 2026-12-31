//! Character panel layout, labels and hit testing.

use glam::Vec2;
use rol_protocol::{Action, Attribute, ProgressionState};

use super::localization::{Catalogs, Language};
use super::target::{line, rectangle};
use crate::render::text::GlyphInstance;

const WIDTH: f32 = 260.0;
const HEIGHT: f32 = 276.0;
const ROW: f32 = 22.0;
const ATTRIBUTE_TOP: f32 = 123.0;
const PROMOTION_TOP: f32 = 204.0;
const COLUMN: f32 = 126.0;
const PANEL: [f32; 3] = [0.025, 0.034, 0.047];
const BUTTON: [f32; 3] = [0.067, 0.084, 0.11];

const ATTRIBUTES: [Attribute; 6] = [
    Attribute::Strength,
    Attribute::Dexterity,
    Attribute::Intelligence,
    Attribute::Concentration,
    Attribute::Charm,
    Attribute::Sense,
];

pub struct CharacterLabels {
    pub title: String,
    pub level: String,
    pub experience: String,
    pub cap: String,
    pub attribute_points: String,
    pub skill_points: String,
    pub health: String,
    pub defence: String,
    pub hit: String,
    pub dodge: String,
    pub critical: String,
    pub speed: String,
    pub promotion: String,
    pub level_gained: String,
    pub promoted: String,
    pub attributes: [String; 6],
}

impl CharacterLabels {
    pub fn read(catalogs: &Catalogs, language: Language) -> Result<Self, String> {
        let text = |key| catalogs.text(language, key, &[]);
        Ok(Self {
            title: text("character-title")?,
            level: text("character-level")?,
            experience: text("character-xp")?,
            cap: text("character-cap")?,
            attribute_points: text("character-attribute-points")?,
            skill_points: text("character-skill-points")?,
            health: text("character-health")?,
            defence: text("character-defence")?,
            hit: text("character-hit")?,
            dodge: text("character-dodge")?,
            critical: text("character-critical")?,
            speed: text("character-speed")?,
            promotion: text("character-promotion")?,
            level_gained: text("character-level-gained")?,
            promoted: text("character-promoted")?,
            attributes: [
                text("attribute-strength")?,
                text("attribute-dexterity")?,
                text("attribute-intelligence")?,
                text("attribute-concentration")?,
                text("attribute-charm")?,
                text("attribute-sense")?,
            ],
        })
    }
}

pub struct CharacterView<'a> {
    pub labels: &'a CharacterLabels,
    pub state: ProgressionState,
    pub class: &'a str,
    pub destinations: [Option<&'a str>; 4],
    pub hand: &'a str,
    pub refusal: Option<&'a str>,
}

fn origin(size: Vec2) -> Vec2 {
    Vec2::new(12.0, 60.0_f32.min((size.y - HEIGHT).max(0.0)))
}

fn available(attribute: Attribute) -> bool {
    !matches!(attribute, Attribute::Intelligence | Attribute::Charm)
}

fn button(index: usize, top: f32) -> Vec2 {
    Vec2::new(
        7.0 + COLUMN * (index % 2) as f32,
        top + ROW * (index / 2) as f32,
    )
}

fn hovered(local: Vec2, index: usize, top: f32) -> bool {
    let at = local - button(index, top);
    at.cmpge(Vec2::ZERO).all() && at.x < COLUMN - 5.0 && at.y < ROW - 3.0
}

/// The outer option captures any gesture inside the panel.
pub fn character_hit(cursor: Vec2, size: Vec2, state: ProgressionState) -> Option<Option<Action>> {
    let local = cursor - origin(size);
    if !local.cmpge(Vec2::ZERO).all() || local.x >= WIDTH || local.y >= HEIGHT {
        return None;
    }
    for (index, attribute) in ATTRIBUTES.into_iter().enumerate() {
        if available(attribute) && hovered(local, index, ATTRIBUTE_TOP) {
            return Some(Some(Action::Allocate { attribute }));
        }
    }
    for (index, class) in state.destinations.into_iter().enumerate() {
        if let Some(class) = class
            && hovered(local, index, PROMOTION_TOP)
        {
            return Some(Some(Action::Promote { class }));
        }
    }
    Some(None)
}

pub fn draw_character(view: CharacterView<'_>, size: Vec2, out: &mut Vec<GlyphInstance>) {
    let at = origin(size);
    rectangle(out, at, Vec2::new(WIDTH, HEIGHT), PANEL);
    let labels = view.labels;
    let state = view.state;
    let draw = |y, text: &str, out: &mut Vec<GlyphInstance>| {
        line(at + Vec2::new(8.0, y), text.chars(), 30, out);
    };
    draw(7.0, &format!("{} [P]", labels.title), out);
    draw(
        23.0,
        &format!("{} {}  {}", labels.level, state.level, view.class),
        out,
    );
    let experience = state.threshold.map_or_else(
        || labels.cap.clone(),
        |threshold| format!("{} {}/{threshold}", labels.experience, state.experience),
    );
    draw(39.0, &experience, out);
    if let Some(threshold) = state.threshold {
        let bar = at + Vec2::new(8.0, 52.0);
        rectangle(out, bar, Vec2::new(244.0, 5.0), BUTTON);
        let fill = (state.experience as f32 / threshold.max(1) as f32).min(1.0);
        if fill > 0.0 {
            rectangle(out, bar, Vec2::new(244.0 * fill, 5.0), [0.25, 0.72, 0.94]);
        }
    }
    draw(
        63.0,
        &format!(
            "{} {}  {} {}",
            labels.attribute_points,
            state.attribute_points,
            labels.skill_points,
            state.skill_points
        ),
        out,
    );
    draw(78.0, view.hand, out);
    draw(
        93.0,
        &format!(
            "{} {}  {} {}  {} {}",
            labels.health,
            state.maximum_health,
            labels.defence,
            state.defence,
            labels.hit,
            state.hit
        ),
        out,
    );
    draw(
        108.0,
        &format!(
            "{} {}  {} {}%  {} {:.1}",
            labels.dodge,
            state.dodge,
            labels.critical,
            state.critical_chance,
            labels.speed,
            state.speed
        ),
        out,
    );

    for (index, attribute) in ATTRIBUTES.into_iter().enumerate() {
        let button_at = at + button(index, ATTRIBUTE_TOP);
        let can_buy = available(attribute);
        if can_buy {
            rectangle(out, button_at, Vec2::new(COLUMN - 5.0, ROW - 3.0), BUTTON);
        }
        let suffix = if can_buy { " +" } else { "" };
        line(
            button_at + Vec2::new(4.0, 6.0),
            format!(
                "{} {}{suffix}",
                labels.attributes[index], state.attributes[index]
            )
            .chars(),
            14,
            out,
        );
    }
    if view.destinations.iter().any(Option::is_some) {
        draw(190.0, &labels.promotion, out);
        for (index, label) in view.destinations.into_iter().enumerate() {
            if let Some(label) = label {
                let button_at = at + button(index, PROMOTION_TOP);
                rectangle(out, button_at, Vec2::new(COLUMN - 5.0, ROW - 3.0), BUTTON);
                line(button_at + Vec2::new(5.0, 6.0), label.chars(), 14, out);
            }
        }
    }
    if let Some(refusal) = view.refusal {
        draw(255.0, refusal, out);
    }
}

pub fn draw_progression_notice(notice: &str, size: Vec2, out: &mut Vec<GlyphInstance>) {
    let width = 8.0 * notice.chars().count().min(34) as f32 + 16.0;
    let at = Vec2::new((size.x - width).max(0.0) * 0.5, (size.y - 58.0).max(0.0));
    rectangle(out, at, Vec2::new(width, 22.0), PANEL);
    line(at + Vec2::new(8.0, 7.0), notice.chars(), 34, out);
}
