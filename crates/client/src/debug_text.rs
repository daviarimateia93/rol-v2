//! Developer text on screen (statistics, hints), drawn by our own small renderer.
//!
//! - **Glyphs**: the 8×8 bitmaps of the IBM VGA fonts (public domain) from the
//!   `font8x8` crate: basic Latin (ASCII) and the Latin-1 supplement, so accented
//!   letters work. Each glyph is 8 bytes, one per row (top row first); bit 0 of a
//!   row is its leftmost pixel. All glyphs go into one *storage buffer*, an array
//!   the shader can index like any other array.
//! - **Instancing**: one quad, drawn once per character. The quad's corners come
//!   from the vertex index; what differs per character (position, glyph, scale,
//!   color) comes from an *instance buffer*, which advances once per instance
//!   instead of once per vertex.
//! - **Screen space**: positions are in pixels from the top-left corner of the
//!   image; the vertex shader converts them to clip space (an orthographic
//!   mapping: no perspective, one pixel is one pixel everywhere).
//!
//! The fragment shader finds which glyph cell the pixel falls in and discards it
//! when that bit is 0. Text is drawn last and is not depth-tested, so it is always
//! on top. Developer-only: plain English, never player-facing (no localization).

use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};

use crate::renderer::{DEPTH_FORMAT, SAMPLE_COUNT};
use crate::stream_buffer::StreamBuffer;

pub const TEXT_SHADER: &str = include_str!("../shaders/text.wgsl");

/// Glyph width and height in font pixels (before scaling).
pub const GLYPH_SIZE: u32 = 8;
/// Distance between lines in font pixels: the glyph plus 2 empty rows, so lines
/// never touch.
pub const LINE_HEIGHT: u32 = 10;

const BASIC_GLYPHS: usize = 128;
const LATIN1_GLYPHS: usize = 96;
/// The first code point of the Latin-1 supplement table (no-break space).
const LATIN1_FIRST: u32 = 0xA0;
/// ASCII, the Latin-1 supplement and the fallback glyph.
pub const GLYPH_COUNT: usize = BASIC_GLYPHS + LATIN1_GLYPHS + 1;
/// Drawn for any character without a glyph: a hollow box, so it is visible.
pub const FALLBACK_GLYPH: u32 = (BASIC_GLYPHS + LATIN1_GLYPHS) as u32;
const FALLBACK_BITMAP: [u8; 8] = [0x7E, 0x42, 0x42, 0x42, 0x42, 0x42, 0x7E, 0x00];
/// Characters reserved up front: a full statistics overlay fits without growing.
const INITIAL_CHARACTERS: usize = 1024;

/// The glyph index of a character in the glyph buffer.
pub fn glyph_index(character: char) -> u32 {
    let code = character as u32;
    match code {
        // printable ASCII (control characters have no visible glyph)
        0x20..=0x7E => code,
        LATIN1_FIRST..=0xFF => BASIC_GLYPHS as u32 + (code - LATIN1_FIRST),
        _ => FALLBACK_GLYPH,
    }
}

fn glyph_bitmap(glyph: u32) -> [u8; 8] {
    let glyph = glyph as usize;
    if glyph < BASIC_GLYPHS {
        font8x8::legacy::BASIC_LEGACY[glyph]
    } else if glyph < BASIC_GLYPHS + LATIN1_GLYPHS {
        font8x8::legacy::LATIN_LEGACY[glyph - BASIC_GLYPHS]
    } else {
        FALLBACK_BITMAP
    }
}

/// The contents of the glyph storage buffer: two `u32` per glyph, rows 0-3 in the
/// first and rows 4-7 in the second, row `r` in bits `8 * (r % 4)` to
/// `8 * (r % 4) + 7`. The shader reads it with [`glyph_pixel`]'s arithmetic.
pub fn glyph_words() -> Vec<u32> {
    (0..GLYPH_COUNT as u32)
        .flat_map(|glyph| {
            let rows = glyph_bitmap(glyph);
            [
                u32::from_le_bytes([rows[0], rows[1], rows[2], rows[3]]),
                u32::from_le_bytes([rows[4], rows[5], rows[6], rows[7]]),
            ]
        })
        .collect()
}

/// Whether pixel (`column`, `row`) of a glyph is set: the same arithmetic as the
/// fragment shader, so a test can check the buffer the shader will read.
#[cfg(test)]
pub fn glyph_pixel(words: &[u32], glyph: u32, column: u32, row: u32) -> bool {
    let word = words[(glyph * 2 + row / 4) as usize];
    (word >> ((row % 4) * 8 + column)) & 1 == 1
}

/// One character on screen: the per-instance data of the text pipeline.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct GlyphInstance {
    /// Top-left corner, in pixels from the top-left corner of the image.
    pub position: [f32; 2],
    pub glyph: u32,
    /// Screen pixels per font pixel.
    pub scale: u32,
    /// Linear RGB.
    pub color: [f32; 3],
}

impl GlyphInstance {
    const ATTRIBUTES: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
        0 => Float32x2, 1 => Uint32, 2 => Uint32, 3 => Float32x3
    ];

    pub const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
        array_stride: size_of::<GlyphInstance>() as wgpu::BufferAddress,
        // advance once per character, not once per vertex of the quad
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &Self::ATTRIBUTES,
    };
}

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
            if glyph_bitmap(glyph) != [0; 8] {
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

/// Rust twin of `Screen` in text.wgsl.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct ScreenUniform {
    /// Image size in pixels.
    pub size: [f32; 2],
    pub unused: [f32; 2],
}

/// Draws a [`DebugText`] collector on the GPU.
pub struct TextRenderer {
    pipeline: wgpu::RenderPipeline,
    screen_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    instance_buffer: StreamBuffer,
    instance_count: u32,
}

impl TextRenderer {
    pub fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat) -> Self {
        use wgpu::util::DeviceExt;

        let screen_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("text screen"),
            size: size_of::<ScreenUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // written once: the glyphs never change
        let glyph_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("glyphs"),
            contents: bytemuck::cast_slice(&glyph_words()),
            usage: wgpu::BufferUsages::STORAGE,
        });

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("text layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(size_of::<ScreenUniform>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        // read-only: the shader can index it but never write to it
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(glyph_buffer.size()),
                    },
                    count: None,
                },
            ],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("text"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: screen_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: glyph_buffer.as_entire_binding(),
                },
            ],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("text shader"),
            source: wgpu::ShaderSource::Wgsl(TEXT_SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("text pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("text pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(GlyphInstance::LAYOUT)],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(color_format.into())],
            }),
            // the default: triangle list, no culling needed for flat quads
            primitive: wgpu::PrimitiveState::default(),
            // the pass has a depth buffer, so the pipeline must name its format;
            // `Always` and no writes = not depth-tested, always on top
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: SAMPLE_COUNT,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });

        Self {
            pipeline,
            screen_buffer,
            bind_group,
            instance_buffer: StreamBuffer::new(
                device,
                "debug text instances",
                wgpu::BufferUsages::VERTEX,
                (INITIAL_CHARACTERS * size_of::<GlyphInstance>()) as u64,
            ),
            instance_count: 0,
        }
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        text: &DebugText,
        width: u32,
        height: u32,
    ) {
        profiling::scope!("upload debug text");
        let screen = ScreenUniform {
            size: [width as f32, height as f32],
            unused: [0.0; 2],
        };
        queue.write_buffer(&self.screen_buffer, 0, bytemuck::bytes_of(&screen));
        self.instance_buffer
            .write(device, queue, bytemuck::cast_slice(text.instances()));
        self.instance_count = text.instances().len() as u32;
    }

    /// Records the draw. Returns the number of draw calls and triangles.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) -> (u32, u32) {
        if self.instance_count == 0 {
            return (0, 0);
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.instance_buffer.buffer().slice(..));
        // 6 vertices (two triangles) per quad, one quad per character
        pass.draw(0..6, 0..self.instance_count);
        (1, 2 * self.instance_count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Vec3 = Vec3::ONE;

    fn positions(text: &DebugText) -> Vec<[f32; 2]> {
        text.instances()
            .iter()
            .map(|glyph| glyph.position)
            .collect()
    }

    #[test]
    fn glyph_instance_is_tightly_packed() {
        assert_eq!(size_of::<GlyphInstance>(), 28);
        assert_eq!(GlyphInstance::LAYOUT.array_stride, 28);
        let offsets: Vec<u64> = GlyphInstance::ATTRIBUTES.iter().map(|a| a.offset).collect();
        assert_eq!(offsets, [0, 8, 12, 16]);
    }

    #[test]
    fn glyph_instance_matches_the_shader_inputs() {
        crate::renderer::assert_vertex_inputs_match(
            "text.wgsl",
            TEXT_SHADER,
            "vs_main",
            GlyphInstance::LAYOUT.attributes,
        );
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
    fn accented_characters_map_to_their_latin1_glyphs() {
        for (character, code) in [('é', 0xE9), ('ï', 0xEF), ('ç', 0xE7), ('Ã', 0xC3)] {
            let glyph = glyph_index(character);
            assert_eq!(glyph, 128 + code - 0xA0, "{character}");
            assert_eq!(
                glyph_bitmap(glyph),
                font8x8::legacy::LATIN_LEGACY[(code - 0xA0) as usize]
            );
            assert_ne!(glyph_bitmap(glyph), [0; 8], "{character} has no pixels");
        }
        assert_eq!(glyph_index('A'), 'A' as u32);
    }

    #[test]
    fn unknown_characters_map_to_a_visible_fallback_glyph() {
        for character in ['€', 'ğ', '日', '\t', '\u{7F}', '\u{85}'] {
            assert_eq!(glyph_index(character), FALLBACK_GLYPH, "{character:?}");
        }
        assert_ne!(glyph_bitmap(FALLBACK_GLYPH), [0; 8]);

        let mut text = DebugText::default();
        text.text(Vec2::ZERO, 1, WHITE, "€");
        assert_eq!(text.instances().len(), 1, "the fallback glyph is drawn");
    }

    #[test]
    fn glyph_buffer_has_two_words_per_glyph() {
        let words = glyph_words();
        assert_eq!(words.len(), GLYPH_COUNT * 2);
        assert_eq!(size_of_val(words.as_slice()), 225 * 8);
    }

    #[test]
    fn glyph_buffer_bit_order_matches_the_font() {
        let words = glyph_words();
        // '<' is [0x18, 0x0C, 0x06, 0x03, 0x06, 0x0C, 0x18, 0x00]: its tip is on
        // row 3, at the two leftmost pixels (bit 0 = leftmost)
        let less_than = glyph_index('<');
        assert!(glyph_pixel(&words, less_than, 0, 3));
        assert!(glyph_pixel(&words, less_than, 1, 3));
        assert!(!glyph_pixel(&words, less_than, 2, 3));
        assert!(!glyph_pixel(&words, less_than, 7, 3));
        // row 0 is the top: 0x18 = the two middle pixels
        assert!(glyph_pixel(&words, less_than, 3, 0) && glyph_pixel(&words, less_than, 4, 0));
        assert!(!glyph_pixel(&words, less_than, 0, 0));
        // the last row of '<' is empty
        assert!((0..8).all(|column| !glyph_pixel(&words, less_than, column, 7)));

        // every pixel of every glyph round-trips through the packing
        for glyph in 0..GLYPH_COUNT as u32 {
            let bitmap = glyph_bitmap(glyph);
            for row in 0..8 {
                for column in 0..8 {
                    let expected = (bitmap[row as usize] >> column) & 1 == 1;
                    assert_eq!(glyph_pixel(&words, glyph, column, row), expected);
                }
            }
        }
    }
}
