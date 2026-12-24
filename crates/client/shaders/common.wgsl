// What every 3D shader shares (milestone 8): the per-frame globals and the atmosphere (the
// sky, and the fog that fades distant surfaces into it). WGSL has no #include, so this
// source is prepended to mesh.wgsl, terrain.wgsl, line.wgsl and sky.wgsl when the renderer
// builds them (`concat!` in src/render/), and the shader test validates each pair. One
// definition, so the sky behind the terrain and the fog on the terrain can never disagree.
//
// `Globals` has a Rust twin, `GlobalsUniform` in src/render/renderer.rs; a test checks
// their byte layouts match. `sky_color`, `fog_factor` and `fog_color` have CPU twins in
// src/render/sky.rs.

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
    // the eye, relative to the render origin (xyz), and its height above the world's 0 (w),
    // which the height fog needs: positions here are relative, the fog's density is not
    eye: vec4<f32>,
    // the fog: x = its density at height 0 (per meter), y = how fast it thins with height
    // (per meter), z = the distance where it is complete whatever the height; w unused
    fog: vec4<f32>,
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

// Below this |falloff x rise|, `(1 - exp(-x)) / x` is taken from its series: computed
// directly it loses its digits to cancellation (WGSL has no expm1), worst for the nearly
// horizontal rays the fog matters most for.
const FOG_SERIES_BELOW: f32 = 0.01;

// How much of a surface's color the fog replaces, 0 (none) to 1 (all), for a point
// `distance` meters from the eye and `rise` meters above it (milestone 8, D10 (b) with
// (b2)). Exponential height fog: the density falls with height, a * exp(-b * y), and
// integrated along the straight ray from the eye in closed form its optical depth is
// a * exp(-b * eye height) * distance * (1 - exp(-b * rise)) / (b * rise); the light that
// gets through is exp(-depth) (Beer-Lambert). Then the distance term: the rest is
// multiplied by 1 - (distance / end)^4, nearly 1 nearby and 0 at the end, so the region's
// edge is fully fogged whatever its height. CPU twin: `fog_factor` in src/render/sky.rs.
fn fog_factor(distance: f32, rise: f32) -> f32 {
    let falloff = globals.fog.y;
    let x = falloff * rise;
    let shape = select(
        (1.0 - exp(-x)) / x,
        1.0 - x * (0.5 - x * (1.0 / 6.0 - x / 24.0)),
        abs(x) < FOG_SERIES_BELOW,
    );
    let depth = globals.fog.x * exp(-falloff * globals.eye.w) * distance * shape;
    let ratio = distance / globals.fog.z;
    let edge = clamp(1.0 - ratio * ratio * ratio * ratio, 0.0, 1.0);
    return clamp(1.0 - exp(-depth) * edge, 0.0, 1.0);
}

// The fog's color looking along `direction` (unit length): the sky's in that direction
// with its elevation clamped to at least 0, so a fully fogged surface matches the sky just
// above its silhouette, the sun's glow included. CPU twin: `fog_color`.
fn fog_color(direction: vec3<f32>) -> vec3<f32> {
    let level = vec3<f32>(direction.x, max(direction.y, 0.0), direction.z);
    let length_ = length(level);
    return select(globals.sky_horizon.rgb, sky_color(level / max(length_, 1e-6)), length_ > 1e-4);
}

// A surface's color with the fog applied, for its position relative to the render origin.
fn fogged(color: vec3<f32>, relative_position: vec3<f32>) -> vec3<f32> {
    let to_point = relative_position - globals.eye.xyz;
    let distance = length(to_point);
    let direction = to_point / max(distance, 1e-6);
    return mix(color, fog_color(direction), fog_factor(distance, to_point.y));
}
