//! Presentation of the selected actor in the game's HUD.

use glam::Vec2;

use crate::render::text::{GLYPH_SIZE, GlyphInstance, SOLID_GLYPH, glyph_index, glyph_is_visible};

pub struct Target<'a> {
    pub name: &'a str,
    pub health: u32,
    pub maximum: u32,
}

pub struct PlayerStatus<'a> {
    pub vitality: Target<'a>,
    pub coins_label: &'a str,
    pub coins: &'a str,
}

const SIZE: Vec2 = Vec2::new(228.0, 46.0);
const PLAYER_SIZE: Vec2 = Vec2::new(260.0, 63.0);
const MARGIN: Vec2 = Vec2::splat(12.0);

fn origin(image_size: Vec2) -> Vec2 {
    Vec2::new((image_size.x - MARGIN.x - SIZE.x).max(0.0), MARGIN.y)
}

pub fn target_panel_contains(cursor: Vec2, image_size: Vec2) -> bool {
    let offset = cursor - origin(image_size);
    offset.cmpge(Vec2::ZERO).all() && offset.cmplt(SIZE).all()
}

fn player_origin(image_size: Vec2) -> Vec2 {
    Vec2::new(MARGIN.x, (image_size.y - MARGIN.y - PLAYER_SIZE.y).max(0.0))
}

pub fn player_panel_contains(cursor: Vec2, image_size: Vec2) -> bool {
    let offset = cursor - player_origin(image_size);
    offset.cmpge(Vec2::ZERO).all() && offset.cmplt(PLAYER_SIZE).all()
}

pub(super) fn rectangle(out: &mut Vec<GlyphInstance>, position: Vec2, size: Vec2, color: [f32; 3]) {
    out.push(GlyphInstance {
        position: position.to_array(),
        size: size.to_array(),
        glyph: SOLID_GLYPH,
        color: [color[0], color[1], color[2], 1.0],
    });
}

pub fn draw_target(target: Target<'_>, image_size: Vec2, out: &mut Vec<GlyphInstance>) {
    draw_panel(target, origin(image_size), SIZE, out);
}

pub fn draw_player(status: PlayerStatus<'_>, image_size: Vec2, out: &mut Vec<GlyphInstance>) {
    let at = player_origin(image_size);
    draw_panel(status.vitality, at, PLAYER_SIZE, out);
    let coins = status
        .coins_label
        .chars()
        .chain([':', ' '])
        .chain(status.coins.chars());
    line(
        at + Vec2::new(10.0, 45.0),
        coins,
        ((PLAYER_SIZE.x - 20.0) / GLYPH_SIZE as f32) as usize,
        out,
    );
}

fn draw_panel(target: Target<'_>, at: Vec2, size: Vec2, out: &mut Vec<GlyphInstance>) {
    rectangle(out, at, size, [0.025, 0.034, 0.047]);
    let bar = at + Vec2::new(10.0, 31.0);
    let width = size.x - 20.0;
    if target.maximum > 0 {
        rectangle(out, bar, Vec2::new(width, 5.0), [0.17, 0.20, 0.24]);
        let fraction = target.health.min(target.maximum) as f32 / target.maximum as f32;
        if fraction > 0.0 {
            rectangle(
                out,
                bar,
                Vec2::new(width * fraction, 5.0),
                [0.39, 0.74, 0.30],
            );
        }
    }

    let at = at + Vec2::new(10.0, 12.0);
    line(
        at,
        target.name.chars(),
        (width / GLYPH_SIZE as f32) as usize,
        out,
    );
}

pub(super) fn line(
    at: Vec2,
    text: impl Iterator<Item = char>,
    columns: usize,
    out: &mut Vec<GlyphInstance>,
) {
    let glyph_size = GLYPH_SIZE as f32;
    for (column, character) in text.take(columns).enumerate() {
        let glyph = glyph_index(character);
        if glyph_is_visible(glyph) {
            out.push(GlyphInstance {
                position: (at + Vec2::X * (column as f32 * glyph_size)).to_array(),
                size: [glyph_size; 2],
                glyph,
                color: [0.92, 0.92, 0.88, 1.0],
            });
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombatFeedback {
    Miss,
    Hit(u32),
    Critical(u32),
    Heal(u32),
}

pub fn draw_combat_feedback(
    at: Vec2,
    feedback: CombatFeedback,
    miss: &str,
    critical: &str,
    age: f32,
    out: &mut Vec<GlyphInstance>,
) {
    let (number, marker, color) = match feedback {
        CombatFeedback::Miss => (String::new(), miss, [0.80, 0.88, 1.0]),
        CombatFeedback::Hit(damage) => (damage.to_string(), "", [1.0, 0.78, 0.23]),
        CombatFeedback::Critical(damage) => (damage.to_string(), critical, [1.0, 0.62, 0.16]),
        CombatFeedback::Heal(health) => (format!("+{health}"), "", [0.46, 1.0, 0.48]),
    };
    let space = matches!(feedback, CombatFeedback::Critical(_)).then_some(' ');
    let size = GLYPH_SIZE as f32 * 1.5;
    let columns = number.len() + usize::from(space.is_some()) + marker.chars().count();
    let left = at.x - size * columns as f32 * 0.5;
    for (column, character) in number
        .chars()
        .chain(space)
        .chain(marker.chars())
        .enumerate()
    {
        let glyph = glyph_index(character);
        if glyph_is_visible(glyph) {
            out.push(GlyphInstance {
                position: [left + column as f32 * size, at.y],
                size: [size, size],
                glyph,
                color: [color[0], color[1], color[2], 1.0 - age],
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_target_panel_draws_a_name_and_health_fraction() {
        let mut glyphs = Vec::new();
        let screen = Vec2::new(800.0, 450.0);
        draw_target(
            Target {
                name: "Alvo",
                health: 25,
                maximum: 100,
            },
            screen,
            &mut glyphs,
        );
        assert_eq!(glyphs[2].size[0], (SIZE.x - 20.0) / 4.0);
        assert_eq!(glyphs[3].glyph, glyph_index('A'));
        assert!(target_panel_contains(
            origin(screen) + Vec2::splat(2.0),
            screen
        ));
        assert!(!target_panel_contains(Vec2::ZERO, screen));
    }
}
