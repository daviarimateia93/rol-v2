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
    // ring center relative to the render origin in x/z, radius, and half width
    terrain_ring: vec4<f32>,
    terrain_decal: vec4<f32>,
    terrain_decal_color: vec4<f32>,
    // viewport width, viewport height, visible emitter count, projection scale
    particle_view: vec4<f32>,
    particle_limits: vec4<f32>,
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

// ---- Cascaded shadows (milestone 12) ----
//
// The sun's shadow maps, one layer per cascade, and how to read them. Rust twins: `Shadows` is
// `ShadowUniform` in src/render/shadow.rs, and the functions below have CPU twins there
// (`ShadowUniform::choose`, `normal_offset`, `fade_at`, `filter_taps`, `cascade_tint`). Only the
// main pass binds these (the shadow passes draw the maps and bind a group 0 of their own).

struct Shadows {
    // a position relative to the render origin -> each cascade's clip space: x and y from -1
    // to 1 across its box, z its depth from the sun's end (0) to the far end (1)
    cascades: array<mat4x4<f32>, 4>,
    // per cascade: x = meters per texel, y = the blend band and z = the margin (clip units)
    texels: array<vec4<f32>, 4>,
    // x = cascades in use (0: no shadows), y = the filter's size, z = texels per side,
    // w = 1 tints the receivers by cascade (`K`)
    counts: vec4<u32>,
    // x = where the fade starts, y = the reach (meters from the eye), z = the normal offset
    // (texels of the cascade read); w unused
    reach: vec4<f32>,
};

@group(0) @binding(2) var<uniform> shadows: Shadows;
// depth as the sun sees it, one layer per cascade
@group(0) @binding(3) var shadow_maps: texture_depth_2d_array;
// a comparison sampler: compares a depth with the 2 x 2 texels around a point and blends
// the answers (hardware 2 x 2 PCF)
@group(0) @binding(4) var shadow_sampler: sampler_comparison;

// What a lookup found: how lit the point is by the sun (1 lit, 0 in shadow) and the cascade
// it read plus the share of the next one mixed in (for the tint; -1 when it read none).
struct ShadowLookup {
    lit: f32,
    cascade: f32,
};

// One bilinear comparison tap: 1 where the point's depth is not behind the map's.
fn shadow_tap(cascade: u32, texel: vec2<f32>, depth: f32) -> f32 {
    let size = f32(shadows.counts.z);
    return textureSampleCompareLevel(shadow_maps, shadow_sampler, texel / size, cascade, depth);
}

// The point's shadow in one cascade, filtered (D3 (b)): Castaño's kernel of `counts.y`
// texels per side in bilinear comparison taps whose places and weights make a tent over the
// texels, continuous as the point moves (CPU twin: `filter_taps`). The map's coordinate is
// in texels, texel n's center at n + 0.5.
fn shadow_filtered(cascade: u32, position: vec3<f32>) -> f32 {
    let clip = shadows.cascades[cascade] * vec4<f32>(position, 1.0);
    let size = f32(shadows.counts.z);
    let texel = vec2<f32>(clip.x * 0.5 + 0.5, 0.5 - clip.y * 0.5) * size;
    let depth = clip.z;
    let filter_size = shadows.counts.y;
    if (filter_size != 3u && filter_size != 5u) {
        return shadow_tap(cascade, texel, depth);
    }
    let base = floor(texel + 0.5);
    let s = texel.x + 0.5 - base.x;
    let t = texel.y + 0.5 - base.y;
    let corner = base - 0.5;
    var sum = 0.0;
    if (filter_size == 3u) {
        let uw = vec2<f32>(3.0 - 2.0 * s, 1.0 + 2.0 * s);
        let vw = vec2<f32>(3.0 - 2.0 * t, 1.0 + 2.0 * t);
        let u = vec2<f32>((2.0 - s) / uw.x - 1.0, s / uw.y + 1.0);
        let v = vec2<f32>((2.0 - t) / vw.x - 1.0, t / vw.y + 1.0);
        for (var j = 0u; j < 2u; j += 1u) {
            for (var i = 0u; i < 2u; i += 1u) {
                sum += uw[i] * vw[j] * shadow_tap(cascade, corner + vec2<f32>(u[i], v[j]), depth);
            }
        }
        return sum / 16.0;
    }
    let uw = vec3<f32>(4.0 - 3.0 * s, 7.0, 1.0 + 3.0 * s);
    let vw = vec3<f32>(4.0 - 3.0 * t, 7.0, 1.0 + 3.0 * t);
    let u = vec3<f32>((3.0 - 2.0 * s) / uw.x - 2.0, (3.0 + s) / 7.0, s / uw.z + 2.0);
    let v = vec3<f32>((3.0 - 2.0 * t) / vw.x - 2.0, (3.0 + t) / 7.0, t / vw.z + 2.0);
    for (var j = 0u; j < 3u; j += 1u) {
        for (var i = 0u; i < 3u; i += 1u) {
            sum += uw[i] * vw[j] * shadow_tap(cascade, corner + vec2<f32>(u[i], v[j]), depth);
        }
    }
    return sum / 144.0;
}

// The sun's shadow at a point (relative to the render origin) whose surface faces `normal`
// (the one it is lit by: reversed on a double-sided back face). The cascade is the finest
// whose box, less its margin, holds the point (D3 (2)); inside the band at the box's edge the
// next cascade is read too and mixed in (D3 (ii)), toward "lit" past the last one. The point
// is first moved along its normal by the normal offset in texels of the cascade read (mixed
// across the band, D4), and the shadow fades out by the point's distance from the eye toward
// the reach (D1). Where the surface faces away from the sun nothing is read: the sun's term is
// 0 there anyway. Only `textureSampleCompareLevel`, which needs no derivatives, so the
// branches are allowed.
fn shadow_lookup(position: vec3<f32>, normal: vec3<f32>) -> ShadowLookup {
    var result = ShadowLookup(1.0, -1.0);
    let count = shadows.counts.x;
    if (count == 0u) {
        return result;
    }
    let distance = length(position - globals.eye.xyz);
    if (distance >= shadows.reach.y) {
        return result;
    }
    var chosen = count;
    var edge = 0.0;
    for (var i = 0u; i < count; i += 1u) {
        let clip = shadows.cascades[i] * vec4<f32>(position, 1.0);
        let e = max(abs(clip.x), abs(clip.y));
        if (e <= 1.0 - shadows.texels[i].z && clip.z >= 0.0 && clip.z <= 1.0) {
            chosen = i;
            edge = e;
            break;
        }
    }
    if (chosen == count) {
        return result;
    }
    let band = shadows.texels[chosen].y;
    let blend = clamp((edge - (1.0 - shadows.texels[chosen].z - band)) / band, 0.0, 1.0);
    let has_next = chosen + 1u < count;
    let next = min(chosen + 1u, count - 1u);
    let toward_next = select(0.0, blend, has_next);
    result.cascade = f32(chosen) + toward_next;
    if (dot(normal, globals.direction_to_sun.xyz) <= 0.0) {
        return result;
    }
    let texel = mix(shadows.texels[chosen].x, shadows.texels[next].x, toward_next);
    let moved = position + normal * (texel * shadows.reach.z);
    var lit = shadow_filtered(chosen, moved);
    if (blend > 0.0) {
        var other = 1.0;
        if (has_next) {
            other = shadow_filtered(next, moved);
        }
        lit = mix(lit, other, blend);
    }
    let start = shadows.reach.x;
    let faded = clamp((distance - start) / max(shadows.reach.y - start, 1e-6), 0.0, 1.0);
    result.lit = mix(lit, 1.0, faded);
    return result;
}

// The tint of a cascade (`K`): one color per cascade, blended toward the next across the
// band. CPU twin: `cascade_tint`.
fn cascade_tint(cascade: f32) -> vec3<f32> {
    var palette = array<vec3<f32>, 4>(
        vec3<f32>(0.9, 0.15, 0.1),
        vec3<f32>(0.15, 0.85, 0.2),
        vec3<f32>(0.15, 0.35, 0.95),
        vec3<f32>(0.95, 0.9, 0.15),
    );
    let index = u32(clamp(floor(cascade), 0.0, 3.0));
    let next = min(index + 1u, 3u);
    return mix(palette[index], palette[next], clamp(cascade - f32(index), 0.0, 1.0));
}

// How strongly the cascade's tint covers a receiver's color (as `L`'s). Rust twin:
// `CASCADE_TINT_AMOUNT`.
const CASCADE_TINT_AMOUNT: f32 = 0.5;

// `color` tinted by the cascade the lookup read, when `K` is on and it read one.
fn tinted_by_cascade(color: vec3<f32>, lookup: ShadowLookup) -> vec3<f32> {
    if (shadows.counts.w == 0u || lookup.cascade < 0.0) {
        return color;
    }
    return mix(color, cascade_tint(lookup.cascade), CASCADE_TINT_AMOUNT);
}
