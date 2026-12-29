//! Debug text layout: turns strings into positioned glyphs (one quad each), drawn
//! by `render::TextRenderer` in one draw call. Positions are in pixels from the
//! top-left corner of the image. Immediate mode, like the debug lines: cleared and
//! rebuilt every frame, in the same memory.
//!
//! A backdrop (a dark rectangle behind the text) keeps it readable over anything:
//! since milestone 5 the top-left corner shows hills, not the background.

use glam::{Vec2, Vec3};

use crate::render::GlyphInstance;
use crate::render::text::{
    GLYPH_SIZE, INITIAL_CHARACTERS, LINE_HEIGHT, SOLID_GLYPH, glyph_index, glyph_is_visible,
};

/// Collects the text of one frame as glyph quads.
pub struct DebugText {
    instances: Vec<GlyphInstance>,
}

impl Default for DebugText {
    fn default() -> Self {
        Self {
            instances: Vec::with_capacity(INITIAL_CHARACTERS),
        }
    }
}

impl DebugText {
    /// Lays out `text` from `top_left` (pixels), `scale` screen pixels per font
    /// pixel. `\n` starts a new line; spaces move the pen but draw nothing.
    pub fn text(&mut self, top_left: Vec2, scale: u32, color: Vec3, text: &str) {
        let advance = (GLYPH_SIZE * scale) as f32;
        let line_height = (LINE_HEIGHT * scale) as f32;
        let size = [advance; 2];
        let mut pen = top_left;
        for character in text.chars() {
            if character == '\n' {
                pen = Vec2::new(top_left.x, pen.y + line_height);
                continue;
            }
            let glyph = glyph_index(character);
            if glyph_is_visible(glyph) {
                self.instances.push(GlyphInstance {
                    position: pen.to_array(),
                    size,
                    glyph,
                    color: color.extend(1.0).to_array(),
                });
            }
            pen.x += advance;
        }
    }

    /// The rectangle (top-left, bottom-right, in pixels) covered by the characters laid
    /// out so far (not the backdrop), or `None` if there are none.
    pub fn glyph_bounds(&self) -> Option<(Vec2, Vec2)> {
        self.instances
            .iter()
            .filter(|instance| instance.glyph != SOLID_GLYPH)
            .fold(None, |bounds, instance| {
                let top_left = Vec2::from(instance.position);
                let bottom_right = top_left + Vec2::from(instance.size);
                Some(match bounds {
                    None => (top_left, bottom_right),
                    Some((min, max)) => (top_left.min(min), bottom_right.max(max)),
                })
            })
    }

    /// Puts an opaque rectangle of `color` behind the text laid out so far, `padding`
    /// pixels larger on every side. It goes first in the list: drawn first, covered by
    /// the characters.
    pub fn backdrop(&mut self, padding: f32, color: Vec3) {
        let Some((min, max)) = self.glyph_bounds() else {
            return;
        };
        let (min, max) = (min - padding, max + padding);
        self.instances.insert(
            0,
            GlyphInstance {
                position: min.to_array(),
                size: (max - min).to_array(),
                glyph: SOLID_GLYPH,
                color: color.extend(1.0).to_array(),
            },
        );
    }

    /// Forgets this frame's text but keeps the memory for the next frame.
    pub fn clear(&mut self) {
        self.instances.clear();
    }

    pub fn instances(&self) -> &[GlyphInstance] {
        &self.instances
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::text::FALLBACK_GLYPH;

    const WHITE: Vec3 = Vec3::ONE;

    fn positions(text: &DebugText) -> Vec<[f32; 2]> {
        text.instances()
            .iter()
            .map(|glyph| glyph.position)
            .collect()
    }

    #[test]
    fn layout_places_one_quad_per_visible_character() {
        let mut text = DebugText::default();
        // scale 2: each character is 16 px wide, each line 20 px tall
        text.text(Vec2::new(10.0, 20.0), 2, WHITE, "Ab c\n d");
        assert_eq!(
            positions(&text),
            [[10.0, 20.0], [26.0, 20.0], [58.0, 20.0], [26.0, 40.0]],
            "the spaces move the pen without drawing"
        );
        let glyphs: Vec<u32> = text.instances().iter().map(|g| g.glyph).collect();
        assert_eq!(glyphs, ['A', 'b', 'c', 'd'].map(|c| c as u32));
        assert!(text.instances().iter().all(|g| g.size == [16.0, 16.0]));
    }

    #[test]
    fn backdrop_goes_first_and_covers_the_text_with_a_margin() {
        let mut text = DebugText::default();
        text.backdrop(4.0, Vec3::ZERO);
        assert!(text.instances().is_empty(), "no text, no backdrop");

        // scale 2: "Ab" is 32 x 16 px, the second line ends 20 px lower
        text.text(Vec2::new(10.0, 20.0), 2, WHITE, "Ab\nc");
        let bounds = text.glyph_bounds();
        assert_eq!(bounds, Some((Vec2::new(10.0, 20.0), Vec2::new(42.0, 56.0))));
        text.backdrop(4.0, Vec3::new(0.1, 0.1, 0.1));
        let backdrop = text.instances()[0];
        assert_eq!(backdrop.glyph, SOLID_GLYPH);
        assert_eq!(backdrop.position, [6.0, 16.0]);
        assert_eq!(backdrop.size, [40.0, 44.0]);
        assert_eq!(backdrop.color, [0.1, 0.1, 0.1, 1.0]);
        // the characters come after it, and the bounds still describe only them
        assert_eq!(text.instances().len(), 4);
        assert_eq!(text.glyph_bounds(), bounds);
    }

    #[test]
    fn empty_lines_still_advance() {
        let mut text = DebugText::default();
        text.text(Vec2::ZERO, 1, WHITE, "a\n\nb");
        assert_eq!(positions(&text), [[0.0, 0.0], [0.0, 20.0]]);
    }

    #[test]
    fn clearing_keeps_the_capacity() {
        let mut text = DebugText::default();
        text.text(Vec2::ZERO, 1, WHITE, &"x".repeat(5000));
        let capacity = text.instances.capacity();
        text.clear();
        assert!(text.instances().is_empty());
        assert_eq!(text.instances.capacity(), capacity);
    }

    #[test]
    fn unknown_characters_are_drawn_with_the_fallback_glyph() {
        let mut text = DebugText::default();
        text.text(Vec2::ZERO, 1, WHITE, "€");
        assert_eq!(text.instances().len(), 1);
        assert_eq!(text.instances()[0].glyph, FALLBACK_GLYPH);
    }
}
