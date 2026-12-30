// Lit, textured meshes, drawn instanced (milestone 9): one draw places a mesh's part as
// many times as it has instances. Since milestone 10 the same fragment stage draws the
// region's **far props** (`vs_far`: each instance a compact record of a prop, expanded
// here), and a prop at the end of its distance **fades**: `fs_faded` covers only a share of
// each pixel's samples (`fade_mask`), so it dissolves instead of popping. Since milestone 11 a
// **masked** material (a leaf on a card) is cut by its texture's alpha: `fs_masked` turns
// the alpha into a share of each pixel's samples too (`alpha_coverage`), combined with the
// fade (`coverage_mask`). The CPU twins of these masks, and why they are built so, are in
// src/render/coverage.rs. And a kind far away is drawn as its **impostor** (milestone 11,
// `vs_impostor`, `fs_impostor` at the end): one quad per copy showing the kind's baked
// pictures, lit by their baked normals as the mesh is by its own.
//
// Bind groups go from what changes least to what changes most when draws are
// sorted by material:
//   group 0 = per frame    (camera, light and the texture sampler, shared by every draw)
//   group 1 = per material (the base color texture, tint and UV scale)
// The instance buffer carries placement and, for skinned meshes, a joint palette offset.
// The skinning entry point reads all the frame's joint matrices from group 2.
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
    // linear RGB; w the base color factor's alpha (milestone 11)
    tint: vec4<f32>,
    // how many times the texture repeats across a face, along u and v
    uv_scale: vec2<f32>,
    // where a masked material's alpha cuts it (milestone 11); -1 for an opaque one
    alpha_cutoff: f32,
    // 1 for a double-sided material (milestone 11)
    double_sided: f32,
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
// (`fade`, 1 when not fading; milestone 10).
struct InstanceInput {
    @location(3) model_x: vec4<f32>,
    @location(4) model_y: vec4<f32>,
    @location(5) model_z: vec4<f32>,
    @location(6) tint: vec4<f32>,
    @location(7) fade: f32,
    @location(8) palette: u32,
};

struct SkinInput {
    @location(9) joints: vec4<u32>,
    @location(10) weights: vec4<f32>,
};

@group(2) @binding(1) var<storage, read> joint_palette: array<mat4x4<f32>>;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    // relative to the render origin: for the fog
    @location(2) relative_position: vec3<f32>,
    @location(3) tint: vec4<f32>,
    // the same for every vertex of a copy: not interpolated
    @location(4) @interpolate(flat) fade: f32,
    // the order its alpha's samples are taken in (milestone 11): the provoking vertex's
    @location(5) @interpolate(flat) seed: u32,
};

@vertex
fn vs_main(input: VertexInput, instance: InstanceInput) -> VertexOutput {
    return mesh_vertex(input.position, input.normal, input.uv, input.normal, instance);
}

@vertex
fn vs_skin(input: VertexInput, instance: InstanceInput, skin: SkinInput) -> VertexOutput {
    let indices = vec4<u32>(instance.palette) + skin.joints;
    let posed = joint_palette[indices.x] * skin.weights.x
        + joint_palette[indices.y] * skin.weights.y
        + joint_palette[indices.z] * skin.weights.z
        + joint_palette[indices.w] * skin.weights.w;
    let position = (posed * vec4<f32>(input.position, 1.0)).xyz;
    let normal = (posed * vec4<f32>(input.normal, 0.0)).xyz;
    return mesh_vertex(position, normal, input.uv, input.normal, instance);
}

fn mesh_vertex(
    local_position: vec3<f32>, local_normal: vec3<f32>, uv: vec2<f32>,
    rest_normal: vec3<f32>, instance: InstanceInput,
) -> VertexOutput {
    let position = vec4<f32>(local_position, 1.0);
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
    output.world_normal = (local_normal * cofactor) * mirrored;
    // scaling is linear, so it can be done per vertex and interpolated
    output.uv = uv * material.uv_scale;
    output.tint = instance.tint;
    output.fade = instance.fade;
    output.seed = surface_seed(rest_normal);
    return output;
}

// One far prop (milestone 10, Rust twin: `FarPropInstance`): one of a cell's props as the
// region's far props hold it, uploaded once: its cell's corner (x, z: whole meters), its
// position relative to the corner, its rotation about +y (radians), its scale, and its fade
// (milestone 11: 0 to 1 when the CPU computed it, negative for "compute it here").
struct FarInstanceInput {
    @location(3) corner: vec2<f32>,
    @location(4) position: vec3<f32>,
    @location(5) yaw: f32,
    @location(6) scale: f32,
    @location(7) fade: f32,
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
    output.fade = select(
        fade_amount(distance, far_draw.fade.x, far_draw.fade.y),
        instance.fade,
        instance.fade >= 0.0,
    );
    output.seed = surface_seed(input.normal);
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

// The samples a surface covering `coverage` of a pixel writes, in an order of its own chosen
// by `seed` (0 to 15): `fade_mask`'s pattern shifted over the 2 x 2 block and turned within the
// pixel. Two overlapping leaf cards with different seeds cover different samples, so their
// coverage adds up as their leaves do; in one order, two cards of 27% would both write the
// same 27%. CPU twin: `alpha_mask`.
fn alpha_mask(coverage: f32, pixel: vec2<f32>, seed: u32) -> u32 {
    let shifted = pixel + vec2<f32>(f32(seed & 1u), f32((seed >> 1u) & 1u));
    let mask = fade_mask(coverage, shifted);
    let turn = (seed >> 2u) & 3u;
    return ((mask << turn) | (mask >> (4u - turn))) & 15u;
}

// The samples a masked copy covering `coverage` of a pixel writes while it fades: its alpha's
// (in its own order) that its fade's mask keeps. In a cross-fade the fade's mask is the mesh's
// half, so the copy never writes a sample of the impostor's. CPU twin: `coverage_mask`.
fn coverage_mask(coverage: f32, fade: f32, pixel: vec2<f32>, seed: u32) -> u32 {
    return alpha_mask(coverage, pixel, seed) & fade_mask(fade, pixel);
}

// A surface's seed for `alpha_mask`, 0 to 15, from its normal's bits (object space, the same
// at every vertex of a flat leaf card): different cards, different orders.
fn surface_seed(normal: vec3<f32>) -> u32 {
    var h = bitcast<u32>(normal.x) * 0x9E3779B1u;
    h = h ^ (bitcast<u32>(normal.y) * 0x85EBCA77u);
    h = h ^ (bitcast<u32>(normal.z) * 0xC2B2AE3Du);
    h = h ^ (h >> 16u);
    return h & 15u;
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
    output.color = shade(input, surface_texel(input), 1.0);
    output.mask = fade_mask(input.fade, input.clip_position.xy);
    return output;
}

// A masked material (milestone 11): writes only the samples its alpha covers (the texture's
// alpha times the factor's), and of those only the ones its fade keeps. Its pipeline culls
// nothing: a back face of a double-sided material is lit with its normal reversed (glTF's
// rule: a card turned away from the sun is lit as its front would be from the other side),
// one of a single-sided material writes nothing (an opaque double-sided material comes here
// too, its cutoff -1 covering all of it).
@fragment
fn fs_masked(input: VertexOutput, @builtin(front_facing) front: bool) -> FadedOutput {
    let texel = surface_texel(input);
    let alpha = texel.a * material.tint.w;
    // how fast alpha changes between neighboring pixels: the same derivative that picks the
    // mip level, here making the cut edge about one pixel wide
    let coverage = alpha_coverage(alpha, material.alpha_cutoff, fwidth(alpha));
    var output: FadedOutput;
    output.color = shade(input, texel, select(-1.0, 1.0, front));
    output.mask = coverage_mask(coverage, input.fade, input.clip_position.xy, input.seed);
    if (!front && material.double_sided < 0.5) {
        output.mask = 0u;
    }
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    return shade(input, surface_texel(input), 1.0);
}

// A masked caster in the shadow passes (milestone 12, D1 (b) of milestone 11): a plain alpha
// test, since a single-sampled depth pass has no samples to mask. Writes nothing but depth (the
// pipeline has no color target). Opaque casters have no fragment stage at all.
@fragment
fn fs_shadow_masked(input: VertexOutput) {
    let alpha = surface_texel(input).a * material.tint.w;
    if (alpha < material.alpha_cutoff) {
        discard;
    }
}

// The material's texture at the fragment. The GPU picks the mip level from how fast `uv`
// changes between neighboring pixels: far away (or at a grazing angle) it changes fast, so a
// smaller level.
fn surface_texel(input: VertexOutput) -> vec4<f32> {
    return textureSample(base_color_texture, texture_sampler, input.uv);
}

// The lit, fogged color of a mesh's surface whose texture shows `texel` there, its normal
// times `facing` (-1 on a double-sided material's back face).
fn shade(input: VertexOutput, texel: vec4<f32>, facing: f32) -> vec4<f32> {
    // interpolating between vertices shortens the vector, so normalize again
    let normal = normalize(input.world_normal) * facing;

    let surface = texel.rgb * material.tint.rgb;
    // the debug tint (`L`: the level of detail), 0 for none
    let base_color = mix(surface, input.tint.rgb, input.tint.w);
    // the sun's shadow (milestone 12), read with the normal it is lit by
    let shadow = shadow_lookup(input.relative_position, normal);
    return lit(tinted_by_cascade(base_color, shadow), normal, input.relative_position, shadow.lit);
}

// A surface of `base_color` facing `normal` (unit), lit by the sun (times `sun_shadow`: 1 lit,
// 0 in the sun's shadow, milestone 12) and the ambient light, and fogged, `relative_position`
// from the render origin: what every mesh and impostor shows.
fn lit(
    base_color: vec3<f32>,
    normal: vec3<f32>,
    relative_position: vec3<f32>,
    sun_shadow: f32,
) -> vec4<f32> {
    // Lambert: a surface facing the sun gets full light, one at 90 degrees or
    // facing away gets none.
    let sun_amount = max(dot(normal, globals.direction_to_sun.xyz), 0.0) * sun_shadow;
    let direct = globals.sun_color.rgb * sun_amount;

    // Hemisphere ambient: surfaces facing up see the sky color, facing down see
    // the ground color, so shadowed sides are not flat black.
    let up_amount = normal.y * 0.5 + 0.5;
    let ambient = mix(globals.ambient_ground.rgb, globals.ambient_sky.rgb, up_amount);

    // the fog fades distant meshes into the sky as it does the terrain (milestone 8)
    return vec4<f32>(fogged(base_color * (direct + ambient), relative_position), 1.0);
}

// ---- Impostors (milestone 11, D5 (a) with (ii), D7) ----
//
// A kind's impostor: `frames x frames` pictures of it (the frames) in two atlases, each frame
// looking at its bounding sphere from one direction of the upper hemisphere, which the
// hemi-octahedral map lays out on a square. Its copies are far records; each is one quad facing
// the camera through the sphere's center, showing the three frames nearest the view, blended.
// CPU twins of the map and the blend: `rol_cooked::impostor`.

// What every copy of an impostor shares (Rust twin: `ImpostorUniform`).
struct Impostor {
    // the sphere the frames span, object space: center, radius
    sphere: vec4<f32>,
    // frames per side, texels per frame, the margin, texels per side of the atlas
    grid: vec4<f32>,
};

// Group 1 of the impostor pipeline (bindings 4 to 7: the mesh material's 0 and 1 are above).
// The albedo (sRGB, decoded when sampled) with the coverage in alpha, and the normals in the
// prop's own space (n * 0.5 + 0.5), sampled clamped to the edge, down to the mip limit.
@group(1) @binding(4) var impostor_color: texture_2d<f32>;
@group(1) @binding(5) var impostor_normal: texture_2d<f32>;
@group(1) @binding(6) var impostor_sampler: sampler;
@group(1) @binding(7) var<uniform> impostor: Impostor;

// The point of the square [-1, 1]^2 a direction of the upper hemisphere maps to: its x and z
// over the sum of its three components' sizes (a diamond), turned 45 degrees onto the square;
// below the horizon, taken at the horizon. CPU twin: `hemi_octahedral_encode`.
fn hemi_octahedral_encode(direction: vec3<f32>) -> vec2<f32> {
    let d = vec3<f32>(direction.x, max(direction.y, 0.0), direction.z);
    let sum = abs(d.x) + d.y + abs(d.z);
    if (sum <= 0.0) {
        return vec2<f32>(0.0, 0.0);
    }
    let a = d.x / sum;
    let b = d.z / sum;
    return vec2<f32>(a + b, a - b);
}

// The unit direction a point of the square stands for. CPU twin: `hemi_octahedral_decode`.
fn hemi_octahedral_decode(point: vec2<f32>) -> vec3<f32> {
    let a = (point.x + point.y) * 0.5;
    let b = (point.x - point.y) * 0.5;
    return normalize(vec3<f32>(a, 1.0 - abs(a) - abs(b), b));
}

// A frame's right axis seen from `direction`: horizontal (up x the direction), +x straight up
// or down. Its up axis is direction x right. CPU twin: `frame_basis`.
fn frame_right(direction: vec3<f32>) -> vec3<f32> {
    let horizontal = vec3<f32>(direction.z, 0.0, -direction.x);
    if (length(horizontal) > 1e-6) {
        return normalize(horizontal);
    }
    return vec3<f32>(1.0, 0.0, 0.0);
}

// The three frames a view blends ((column, row) each) and their weights.
struct FrameBlend {
    a: vec2<f32>,
    b: vec2<f32>,
    c: vec2<f32>,
    weights: vec3<f32>,
};

// The three frames nearest a view from `direction` (towards the eye, the prop's own space):
// the triangle of frame centers holding its point of the square, and its barycentric weights.
// CPU twin: `frame_blend`.
fn frame_blend(frames: f32, direction: vec3<f32>) -> FrameBlend {
    let point = hemi_octahedral_encode(direction);
    let last = frames - 1.0;
    let grid = clamp((point * 0.5 + 0.5) * frames - 0.5, vec2<f32>(0.0), vec2<f32>(last));
    let base = min(floor(grid), vec2<f32>(max(last - 1.0, 0.0)));
    let f = grid - base;
    let next = min(base + 1.0, vec2<f32>(last));
    var blend: FrameBlend;
    blend.a = base;
    blend.c = next;
    if (f.x >= f.y) {
        blend.b = vec2<f32>(next.x, base.y);
        blend.weights = vec3<f32>(1.0 - f.x, f.x - f.y, f.y);
    } else {
        blend.b = vec2<f32>(base.x, next.y);
        blend.weights = vec3<f32>(1.0 - f.y, f.y - f.x, f.x);
    }
    return blend;
}

// Where a point `offset` from the sphere's center (the prop's own space, in radii) lands in
// frame `frame`'s picture, as a coordinate of the atlas: projected onto the frame's own axes,
// the sphere's diameter spanning the frame's content, inside its margin.
fn frame_uv(frame: vec2<f32>, offset: vec3<f32>) -> vec2<f32> {
    let frames = impostor.grid.x;
    let size = impostor.grid.y;
    let margin = impostor.grid.z;
    let direction = hemi_octahedral_decode((frame + 0.5) / frames * 2.0 - 1.0);
    let right = frame_right(direction);
    let up = cross(direction, right);
    let content = size - 2.0 * margin;
    let texel = vec2<f32>(
        margin + (dot(offset, right) * 0.5 + 0.5) * content,
        margin + (0.5 - dot(offset, up) * 0.5) * content,
    );
    return (frame * size + texel) / impostor.grid.w;
}

struct ImpostorOutput {
    @builtin(position) clip_position: vec4<f32>,
    // the point in each of the three frames' pictures
    @location(0) uv_a: vec2<f32>,
    @location(1) uv_b: vec2<f32>,
    @location(2) uv_c: vec2<f32>,
    // chosen once per copy, in the vertex shader: the same for every pixel of it
    @location(3) @interpolate(flat) weights: vec3<f32>,
    // relative to the render origin: for the fog
    @location(4) relative_position: vec3<f32>,
    // the copy's turn about +y (cosine, sine), to bring its normals into the world
    @location(5) @interpolate(flat) turn: vec2<f32>,
    @location(6) @interpolate(flat) tint: vec4<f32>,
    // the fade's amount, and 1 when it is a cross-fade's (the impostor takes the complement of
    // the mesh's samples) or 0 when it is the far end's
    @location(7) @interpolate(flat) fade: vec2<f32>,
    // the order its coverage's samples are taken in: one per copy, from where it stands, so
    // overlapping impostors and the two halves of a cross-fade do not take the same samples
    @location(8) @interpolate(flat) seed: u32,
};

// One copy of an impostor: a quad of two triangles (6 vertices, from the vertex index) facing
// the camera through the copy's sphere's center, the sphere's size.
@vertex
fn vs_impostor(@builtin(vertex_index) vertex: u32, instance: FarInstanceInput) -> ImpostorOutput {
    let cosine = cos(instance.yaw);
    let sine = sin(instance.yaw);
    let place = vec3<f32>(
        instance.corner.x - far_draw.origin.x + instance.position.x,
        instance.position.y - far_draw.origin.y,
        instance.corner.y - far_draw.origin.z + instance.position.z,
    );
    let radius = impostor.sphere.w * instance.scale;
    let center = turned(impostor.sphere.xyz * instance.scale, cosine, sine) + place;
    let to_eye = globals.eye.xyz - center;
    let forward = normalize(to_eye);
    let right = frame_right(forward);
    let up = cross(forward, right);
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    let corner = corners[vertex % 6u];
    let world_position = center + (right * corner.x + up * corner.y) * radius;
    // the view and the corner in the prop's own space: its turn undone
    let view = turned(to_eye, cosine, -sine);
    let offset = turned(world_position - center, cosine, -sine) / radius;
    let blend = frame_blend(impostor.grid.x, view);

    var output: ImpostorOutput;
    output.clip_position = globals.view_proj * vec4<f32>(world_position, 1.0);
    output.uv_a = frame_uv(blend.a, offset);
    output.uv_b = frame_uv(blend.b, offset);
    output.uv_c = frame_uv(blend.c, offset);
    output.weights = blend.weights;
    output.relative_position = world_position;
    output.turn = vec2<f32>(cosine, sine);
    output.tint = far_draw.tint;
    output.seed = surface_seed(vec3<f32>(
        instance.corner.x + instance.position.x,
        instance.position.y,
        instance.corner.y + instance.position.z,
    ));
    let distance = max(length(center - globals.eye.xyz) - radius, 0.0);
    if (instance.fade >= 0.0) {
        output.fade = vec2<f32>(instance.fade, 1.0);
    } else {
        output.fade = vec2<f32>(fade_amount(distance, far_draw.fade.x, far_draw.fade.y), 0.0);
    }
    return output;
}

// An impostor's pixel: the three frames blended by their weights and coverage, its coverage
// written as that share of the pixel's samples, in an order of its own per copy (CPU twin:
// `impostor_mask`) (the atlas's alpha is the share of a texel the
// prop covers, baked with the leaves' cutoff already applied: it is not cut again, or a porous
// crown would turn solid), combined with its fade: the complement of the mesh's samples in a
// cross-fade, the far end's fade otherwise.
@fragment
fn fs_impostor(input: ImpostorOutput) -> FadedOutput {
    let a = textureSample(impostor_color, impostor_sampler, input.uv_a);
    let b = textureSample(impostor_color, impostor_sampler, input.uv_b);
    let c = textureSample(impostor_color, impostor_sampler, input.uv_c);
    let na = textureSample(impostor_normal, impostor_sampler, input.uv_a).xyz * 2.0 - 1.0;
    let nb = textureSample(impostor_normal, impostor_sampler, input.uv_b).xyz * 2.0 - 1.0;
    let nc = textureSample(impostor_normal, impostor_sampler, input.uv_c).xyz * 2.0 - 1.0;
    // each frame counts by its weight and its coverage there
    let w = input.weights * vec3<f32>(a.a, b.a, c.a);
    let alpha = w.x + w.y + w.z;
    let albedo = (a.rgb * w.x + b.rgb * w.y + c.rgb * w.z) / max(alpha, 1e-4);
    let summed = na * w.x + nb * w.y + nc * w.z;
    let own = select(vec3<f32>(0.0, 1.0, 0.0), normalize(summed), length(summed) > 1e-6);
    let normal = turned(own, input.turn.x, input.turn.y);
    let pixel = input.clip_position.xy;
    var band = fade_mask(input.fade.x, pixel);
    if (input.fade.y > 0.5) {
        band = complement_mask(input.fade.x, pixel);
    }
    var output: FadedOutput;
    output.mask = alpha_mask(alpha, pixel, input.seed) & band;
    // impostors neither cast nor receive shadows (milestone 12, D1 (b)): they begin where the
    // shadows end
    output.color = lit(mix(albedo, input.tint.rgb, input.tint.w), normal, input.relative_position, 1.0);
    return output;
}
