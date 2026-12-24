// What every 3D shader shares (milestone 8): the per-frame globals and the atmosphere (the
// sky, and the fog that fades distant surfaces into it). WGSL has no #include, so this
// source is prepended to mesh.wgsl, terrain.wgsl, line.wgsl and sky.wgsl when the renderer
// builds them (`concat!` in src/render/), and the shader test validates each pair. One
// definition, so the sky behind the terrain and the fog on the terrain can never disagree.
//
// `Globals` has a Rust twin, `GlobalsUniform` in src/render/renderer.rs; a test checks
// their byte layouts match. `sky_color` has a CPU twin in src/render/sky.rs.

struct Globals {
    // position relative to the render origin (the eye snapped to the meter) -> clip
    // space: the small move to the eye, the camera rotation, then reversed-Z projection
    view_proj: mat4x4<f32>,
    // unit vector from the surface towards the sun; w unused (padding)
    direction_to_sun: vec4<f32>,
    // linear RGB; w unused
    sun_color: vec4<f32>,
    // ambient light coming from above (sky) and from below (ground bounce)
    ambient_sky: vec4<f32>,
    ambient_ground: vec4<f32>,
    // clip space -> the direction seen through that point (world axes, from the eye): the
    // inverse of the eye's rotation and projection, for the sky
    clip_to_direction: mat4x4<f32>,
    // the sky's colors, linear RGB: straight up, at the horizon, below it; w unused
    sky_zenith: vec4<f32>,
    sky_horizon: vec4<f32>,
    sky_below: vec4<f32>,
    // the glow around the sun, linear RGB added to the sky; w = how tight it is (the
    // exponent of the cosine of the angle to the sun)
    sun_glow: vec4<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
// How texels are read: filtered between texels and between mip levels, repeating
// outside 0..1. One for every texture, chosen per frame (mipmaps on or off).
@group(0) @binding(1) var texture_sampler: sampler;

// How fast the sky turns from the horizon's color to the color below it, looking down:
// fully below at about 14° under the horizon.
const SKY_BELOW_SHARPNESS: f32 = 4.0;

// The sky's color looking along `direction` (unit length, world axes): a stylized gradient
// from the horizon to the zenith above (quick near the horizon: a square root), and to the
// color below it, plus a soft glow around the sun. A function of the direction only: the
// sky is infinitely far. Continuous across the horizon (both sides give the horizon's
// color there). CPU twin: `sky_color` in src/render/sky.rs.
fn sky_color(direction: vec3<f32>) -> vec3<f32> {
    let up = direction.y;
    let above = mix(globals.sky_horizon.rgb, globals.sky_zenith.rgb, sqrt(clamp(up, 0.0, 1.0)));
    let below = mix(
        globals.sky_horizon.rgb,
        globals.sky_below.rgb,
        clamp(-up * SKY_BELOW_SHARPNESS, 0.0, 1.0),
    );
    let towards_sun = max(dot(direction, globals.direction_to_sun.xyz), 0.0);
    let glow = globals.sun_glow.rgb * pow(towards_sun, globals.sun_glow.w);
    return min(select(below, above, up >= 0.0) + glow, vec3<f32>(1.0));
}
