//! Debug text layout: turns strings into positioned glyphs (one quad each), drawn
//! by `render::TextRenderer` in one draw call. Positions are in pixels from the
//! top-left corner of the image. Immediate mode, like the debug lines: cleared and
//! rebuilt every frame, in the same memory.

use glam::{Vec2, Vec3};

use crate::render::GlyphInstance;
use crate::render::text::{
    GLYPH_SIZE, INITIAL_CHARACTERS, LINE_HEIGHT, glyph_index, glyph_is_visible,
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
                    glyph,
                    scale,
                    color: color.to_array(),
                });
            }
            pen.x += advance;
        }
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
        assert!(text.instances().iter().all(|g| g.scale == 2));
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
