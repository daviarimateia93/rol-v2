//! Presentation of the selected actor in the game's HUD.

use glam::Vec2;

use crate::render::text::{GLYPH_SIZE, GlyphInstance, SOLID_GLYPH, glyph_index, glyph_is_visible};

pub struct Target<'a> {
    pub name: &'a str,
    pub health: u32,
    pub maximum: u32,
}

const SIZE: Vec2 = Vec2::new(228.0, 46.0);
const MARGIN: Vec2 = Vec2::splat(12.0);

fn origin(image_size: Vec2) -> Vec2 {
    Vec2::new((image_size.x - MARGIN.x - SIZE.x).max(0.0), MARGIN.y)
}

pub fn target_panel_contains(cursor: Vec2, image_size: Vec2) -> bool {
    let offset = cursor - origin(image_size);
    offset.cmpge(Vec2::ZERO).all() && offset.cmplt(SIZE).all()
}

fn rectangle(out: &mut Vec<GlyphInstance>, position: Vec2, size: Vec2, color: [f32; 3]) {
    out.push(GlyphInstance {
        position: position.to_array(),
        size: size.to_array(),
        glyph: SOLID_GLYPH,
        color,
    });
}

pub fn draw_target(target: Target<'_>, image_size: Vec2, out: &mut Vec<GlyphInstance>) {
    let at = origin(image_size);
    rectangle(out, at, SIZE, [0.025, 0.034, 0.047]);
    let bar = at + Vec2::new(10.0, 31.0);
    let width = SIZE.x - 20.0;
    rectangle(out, bar, Vec2::new(width, 5.0), [0.17, 0.20, 0.24]);
    let fraction = (target.health.min(target.maximum) as f32) / (target.maximum.max(1) as f32);
    if fraction > 0.0 {
        rectangle(
            out,
            bar,
            Vec2::new(width * fraction, 5.0),
            [0.39, 0.74, 0.30],
        );
    }

    let at = at + Vec2::new(10.0, 12.0);
    let glyph_size = GLYPH_SIZE as f32;
    let columns = (width / glyph_size) as usize;
    for (column, character) in target.name.chars().take(columns).enumerate() {
        let glyph = glyph_index(character);
        if glyph_is_visible(glyph) {
            out.push(GlyphInstance {
                position: (at + Vec2::X * (column as f32 * glyph_size)).to_array(),
                size: [glyph_size; 2],
                glyph,
                color: [0.92, 0.92, 0.88],
            });
        }
    }
}

pub fn draw_damage(at: Vec2, damage: u32, age: f32, out: &mut Vec<GlyphInstance>) {
    let number = damage.to_string();
    let size = GLYPH_SIZE as f32 * 1.5;
    let left = at.x - size * number.len() as f32 * 0.5;
    let light = 1.0 - age * 0.75;
    for (column, digit) in number.chars().enumerate() {
        out.push(GlyphInstance {
            position: [left + column as f32 * size, at.y],
            size: [size, size],
            glyph: glyph_index(digit),
            color: [light, light * 0.78, light * 0.23],
        });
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
