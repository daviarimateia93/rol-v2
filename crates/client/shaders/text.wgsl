// Debug text: one instanced quad per character, glyph bits read from a storage buffer.
// The backdrop behind the text is one more quad, the solid glyph stretched over it.
//
// `Screen` has a Rust twin in src/render/text.rs; a test checks that their byte
// layouts match. The glyph packing is described there (`glyph_words`).

struct Screen {
    // image size in pixels
    size: vec2<f32>,
    unused: vec2<f32>,
};

@group(0) @binding(0) var<uniform> screen: Screen;
// two u32 per glyph: rows 0-3, then rows 4-7, 8 bits per row, bit 0 = leftmost pixel
@group(0) @binding(1) var<storage, read> glyphs: array<u32>;

const GLYPH_SIZE: f32 = 8.0;

// one entry per character (the instance buffer advances once per instance)
struct Character {
    // top-left corner, in pixels from the top-left corner of the image
    @location(0) position: vec2<f32>,
    // width and height on screen, in pixels: the 8 x 8 font pixels stretched over it
    @location(1) size: vec2<f32>,
    @location(2) glyph: u32,
    @location(3) color: vec3<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    // where this point is inside the glyph, in font pixels (0 to 8)
    @location(0) cell: vec2<f32>,
    // integers cannot be interpolated between vertices: `flat` passes the value as is
    @location(1) @interpolate(flat) glyph: u32,
    @location(2) @interpolate(flat) color: vec3<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, character: Character) -> VertexOutput {
    // the quad's two triangles, as corners from (0, 0) top-left to (1, 1) bottom-right
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
    );
    let corner = corners[vertex_index];
    let pixel = character.position + corner * character.size;

    // Orthographic mapping from pixels to clip space: x from [0, width] to [-1, 1],
    // y from [0, height] to [1, -1] (pixels grow downwards, clip space y grows up).
    let clip = vec2<f32>(
        pixel.x / screen.size.x * 2.0 - 1.0,
        1.0 - pixel.y / screen.size.y * 2.0,
    );

    var output: VertexOutput;
    // any depth inside [0, 1] works: text is not depth-tested
    output.clip_position = vec4<f32>(clip, 0.5, 1.0);
    output.cell = corner * GLYPH_SIZE;
    output.glyph = character.glyph;
    output.color = character.color;
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let column = min(u32(input.cell.x), 7u);
    let row = min(u32(input.cell.y), 7u);
    let word = glyphs[input.glyph * 2u + row / 4u];
    let bit = (word >> ((row % 4u) * 8u + column)) & 1u;
    if bit == 0u {
        // not part of the letter: leave the pixel as it is
        discard;
    }
    return vec4<f32>(input.color, 1.0);
}
