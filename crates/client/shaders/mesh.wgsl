// Lit, textured meshes, drawn instanced (milestone 9): one draw places a mesh's part as
// many times as it has instances. Since milestone 10 the same fragment stage draws the
// region's **far props** (`vs_far`: each instance a compact record of a prop, expanded
// here), and a prop at the end of its distance **fades**: `fs_faded` covers only a share of
// each pixel's samples (`fade_mask`), so it dissolves instead of popping. Since milestone 11 a
// **masked** material (a leaf on a card) is cut by its texture's alpha: `fs_masked` turns
// the alpha into a share of each pixel's samples too (`alpha_coverage`), combined with the
// fade (`coverage_mask`). The CPU twins of these masks, and why they are built so, are in
// src/render/coverage.rs.
//
// Bind groups go from what changes least to what changes most when draws are
// sorted by material:
//   group 0 = per frame    (camera, light and the texture sampler, shared by every draw)
//   group 1 = per material (the base color texture, tint and UV scale)
// Where each copy is comes from the instance buffer (locations 3 to 6), not a bind group.
// Every struct here has a Rust twin in src/render/ (mesh.rs, material.rs); a test checks
// their byte layouts match.
//
// Camera-relative rendering: the instance's matrix already has the render origin (the eye
// snapped to the meter) subtracted on the CPU, and `view_proj` only moves the small rest of
// the way, rotates and projects. So "world_position" below is really "position relative to
// the render origin": small numbers, full precision.
//
// needs common.wgsl (the globals and the texture sampler, group 0)


// What the surface is made of: the texture's color times the tint.
struct Material {
    // linear RGB; w unused
    tint: vec4<f32>,
    // how many times the texture repeats across a face, along u and v
    uv_scale: vec2<f32>,
    // where a masked material's alpha cuts it (milestone 11); unread by opaque pipelines
    alpha_cutoff: f32,
    unused: f32,
};

// Color textures are in an sRGB format: sampling returns linear RGB.
@group(1) @binding(0) var base_color_texture: texture_2d<f32>;
@group(1) @binding(1) var<uniform> material: Material;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

// One copy of the mesh (Rust twin: `MeshInstanceGpu`): the rows of its model matrix, object
// space to space relative to the render origin (scale, rotate, then move; `w` is the
// translation), a debug tint mixed in by its `w`, and how much of each pixel it covers
// (`fade.x`, 1 when not fading; milestone 10).
struct InstanceInput {
    @location(3) model_x: vec4<f32>,
    @location(4) model_y: vec4<f32>,
    @location(5) model_z: vec4<f32>,
    @location(6) tint: vec4<f32>,
    @location(7) fade: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    // relative to the render origin: for the fog
    @location(2) relative_position: vec3<f32>,
    @location(3) tint: vec4<f32>,
    // the same for every vertex of a copy: not interpolated
    @location(4) @interpolate(flat) fade: f32,
};

@vertex
fn vs_main(input: VertexInput, instance: InstanceInput) -> VertexOutput {
    let position = vec4<f32>(input.position, 1.0);
    let world_position = vec3<f32>(
        dot(instance.model_x, position),
        dot(instance.model_y, position),
        dot(instance.model_z, position),
    );

    // Normals: the model's 3 x 3 part M (rows a, b, c) keeps a surface's tangents on it, but
    // not its normals under a non-uniform scale; its inverse transpose does. That is the
    // matrix whose rows are b x c, c x a and a x b, divided by the determinant a . (b x c):
    // `n * m` dots n with each column of m, so the columns below act as those rows. Times
    // the determinant's sign, so a mirroring matrix does not turn normals inwards; the
    // length goes away when the fragment normalizes. CPU twin: `instance_normal` (mesh.rs).
    let a = instance.model_x.xyz;
    let b = instance.model_y.xyz;
    let c = instance.model_z.xyz;
    let cofactor = mat3x3<f32>(cross(b, c), cross(c, a), cross(a, b));
    let mirrored = sign(dot(a, cross(b, c)));

    var output: VertexOutput;
    output.clip_position = globals.view_proj * vec4<f32>(world_position, 1.0);
    output.relative_position = world_position;
    output.world_normal = (input.normal * cofactor) * mirrored;
    // scaling is linear, so it can be done per vertex and interpolated
    output.uv = input.uv * material.uv_scale;
    output.tint = instance.tint;
    output.fade = instance.fade.x;
    return output;
}

// One far prop (milestone 10, Rust twin: `FarPropInstance`): one of a cell's props as the
// region's far props hold it, uploaded once: its cell's corner (x, z: whole meters), its
// position relative to the corner, its rotation about +y (radians) and its scale.
struct FarInstanceInput {
    @location(3) corner: vec2<f32>,
    @location(4) position: vec3<f32>,
    @location(5) yaw: f32,
    @location(6) scale: f32,
};

// What one draw of far props shares (Rust twin: `FarDrawUniform`), at a dynamic offset: the
// kind's bounding sphere in object space (center, radius), the render origin (the far props
// are placed here, not on the CPU), where the fade begins and ends (meters from the eye) and
// a debug tint (`L`).
struct FarDraw {
    sphere: vec4<f32>,
    origin: vec4<f32>,
    fade: vec4<f32>,
    tint: vec4<f32>,
};
@group(2) @binding(0) var<uniform> far_draw: FarDraw;

// A turn of `yaw` radians about +y (glam's `Quat::from_rotation_y`'s): +x towards -z.
fn turned(v: vec3<f32>, cosine: f32, sine: f32) -> vec3<f32> {
    return vec3<f32>(cosine * v.x + sine * v.z, v.y, -sine * v.x + cosine * v.z);
}

// The share of a pixel a copy covers at `distance` meters from the eye: 1 before the fade
// begins, 0 from where it ends, falling linearly between (CPU twin: `fade_amount`).
fn fade_amount(distance: f32, start: f32, end: f32) -> f32 {
    if (end <= start) {
        return select(0.0, 1.0, distance < end);
    }
    return clamp((end - distance) / (end - start), 0.0, 1.0);
}

@vertex
fn vs_far(input: VertexInput, instance: FarInstanceInput) -> VertexOutput {
    let cosine = cos(instance.yaw);
    let sine = sin(instance.yaw);
    // the corner relative to the render origin is exact: both are whole meters (milestone 8)
    let place = vec3<f32>(
        instance.corner.x - far_draw.origin.x + instance.position.x,
        instance.position.y - far_draw.origin.y,
        instance.corner.y - far_draw.origin.z + instance.position.z,
    );
    let world_position = turned(input.position * instance.scale, cosine, sine) + place;
    // how far the prop is: from the eye to its bounding sphere, as the CPU measures it
    let center = turned(far_draw.sphere.xyz * instance.scale, cosine, sine) + place;
    let distance = max(length(center - globals.eye.xyz) - far_draw.sphere.w * instance.scale, 0.0);

    var output: VertexOutput;
    output.clip_position = globals.view_proj * vec4<f32>(world_position, 1.0);
    output.relative_position = world_position;
    // a turn and a uniform scale keep normals perpendicular: no inverse transpose needed
    output.world_normal = turned(input.normal, cosine, sine);
    output.uv = input.uv * material.uv_scale;
    output.tint = far_draw.tint;
    output.fade = fade_amount(distance, far_draw.fade.x, far_draw.fade.y);
    return output;
}

// Which of a pixel's 4 samples a surface covering `amount` of it writes (milestone 10, D16):
// 16 levels over a 2 x 2 block of pixels (4 samples each, ordered so the covered samples
// spread over the block), a function of the amount and the pixel alone, so a fade needs no
// state between frames. CPU twin: `fade_mask`.
fn fade_mask(amount: f32, pixel: vec2<f32>) -> u32 {
    let level = u32(round(clamp(amount, 0.0, 1.0) * 16.0));
    let cell = (u32(pixel.x) & 1u) + 2u * (u32(pixel.y) & 1u);
    // the block's order: 0 2 / 3 1, a nibble per pixel
    let order = (0x1320u >> (4u * cell)) & 15u;
    var mask = 0u;
    for (var sample = 0u; sample < 4u; sample += 1u) {
        if (sample * 4u + order < level) {
            mask |= 1u << sample;
        }
    }
    return mask;
}

// How much of a pixel a masked surface covers (milestone 11, D1 (a'1)): its alpha at the
// cutoff covers half, and the edge spreads over about one pixel whatever the distance, since
// `width` (`fwidth(alpha)`) is how much alpha changes from one pixel to the next. CPU twin:
// `alpha_coverage`.
fn alpha_coverage(alpha: f32, cutoff: f32, width: f32) -> f32 {
    return clamp((alpha - cutoff) / max(width, 1.0 / 4096.0) + 0.5, 0.0, 1.0);
}

// The samples a masked copy covering `coverage` of a pixel writes while it fades: both masks
// take their samples in the same order, so their AND is the smaller amount's. CPU twin:
// `coverage_mask`.
fn coverage_mask(coverage: f32, fade: f32, pixel: vec2<f32>) -> u32 {
    return fade_mask(min(coverage, fade), pixel);
}

// The impostor's half of a cross-fade at `amount` (D7 (ii)): the complement of the mesh's
// `fade_mask(amount)`, so every sample is offered to exactly one of the two (`fade_mask(1 -
// amount)` would take the same samples as the mesh's). CPU twin: `cross_fade_masks`.
fn complement_mask(amount: f32, pixel: vec2<f32>) -> u32 {
    return ~fade_mask(amount, pixel) & 15u;
}

// What a fading surface writes: its color, and the samples it covers.
struct FadedOutput {
    @location(0) color: vec4<f32>,
    @builtin(sample_mask) mask: u32,
};

@fragment
fn fs_faded(input: VertexOutput) -> FadedOutput {
    var output: FadedOutput;
    output.color = shade(input, surface_texel(input));
    output.mask = fade_mask(input.fade, input.clip_position.xy);
    return output;
}

// A masked material (milestone 11): writes only the samples its alpha covers, and of those
// only the ones its fade keeps.
@fragment
fn fs_masked(input: VertexOutput) -> FadedOutput {
    let texel = surface_texel(input);
    // how fast alpha changes between neighboring pixels: the same derivative that picks the
    // mip level, here making the cut edge about one pixel wide
    let coverage = alpha_coverage(texel.a, material.alpha_cutoff, fwidth(texel.a));
    var output: FadedOutput;
    output.color = shade(input, texel);
    output.mask = coverage_mask(coverage, input.fade, input.clip_position.xy);
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    return shade(input, surface_texel(input));
}

// The material's texture at the fragment. The GPU picks the mip level from how fast `uv`
// changes between neighboring pixels: far away (or at a grazing angle) it changes fast, so a
// smaller level.
fn surface_texel(input: VertexOutput) -> vec4<f32> {
    return textureSample(base_color_texture, texture_sampler, input.uv);
}

// The lit, fogged color of a mesh's surface whose texture shows `texel` there.
fn shade(input: VertexOutput, texel: vec4<f32>) -> vec4<f32> {
    // interpolating between vertices shortens the vector, so normalize again
    let normal = normalize(input.world_normal);

    let surface = texel.rgb * material.tint.rgb;
    // the debug tint (`L`: the level of detail), 0 for none
    let base_color = mix(surface, input.tint.rgb, input.tint.w);

    // Lambert: a surface facing the sun gets full light, one at 90 degrees or
    // facing away gets none.
    let sun_amount = max(dot(normal, globals.direction_to_sun.xyz), 0.0);
    let direct = globals.sun_color.rgb * sun_amount;

    // Hemisphere ambient: surfaces facing up see the sky color, facing down see
    // the ground color, so shadowed sides are not flat black.
    let up_amount = normal.y * 0.5 + 0.5;
    let ambient = mix(globals.ambient_ground.rgb, globals.ambient_sky.rgb, up_amount);

    // the fog fades distant meshes into the sky as it does the terrain (milestone 8)
    return vec4<f32>(fogged(base_color * (direct + ambient), input.relative_position), 1.0);
}
