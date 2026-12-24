// The sky (milestone 8, D9 (a)), after common.wgsl: one triangle covering the whole screen
// at depth 0, infinitely far in reversed-Z, drawn after the opaque geometry with a depth
// test of "equal": only the pixels (and samples) nothing else covered still hold the
// cleared depth 0, so only they are painted. Each gets the sky's color in the direction
// seen through it.
//
// needs common.wgsl

struct SkyOutput {
    @builtin(position) position: vec4<f32>,
    // the point in normalized device coordinates (x and y, -1 to 1)
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> SkyOutput {
    // (-1, -1), (3, -1), (-1, 3): a triangle whose part inside the screen is all of it
    let x = f32((index << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(index & 2u) * 2.0 - 1.0;
    var output: SkyOutput;
    output.position = vec4<f32>(x, y, 0.0, 1.0);
    output.ndc = vec2<f32>(x, y);
    return output;
}

@fragment
fn fs_main(input: SkyOutput) -> @location(0) vec4<f32> {
    // the point of the near plane (depth 1) seen at this pixel, relative to the eye: its
    // direction is the pixel's ray (as `Viewpoint::ray_through_pixel`)
    let point = globals.clip_to_direction * vec4<f32>(input.ndc, 1.0, 1.0);
    return vec4<f32>(sky_color(normalize(point.xyz / point.w)), 1.0);
}
