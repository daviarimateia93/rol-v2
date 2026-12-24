// Lit, textured meshes.
//
// Bind groups go from what changes least to what changes most when draws are
// sorted by material:
//   group 0 = per frame    (camera, light and the texture sampler, shared by every draw)
//   group 1 = per material (the base color texture, tint and UV scale)
//   group 2 = per object   (where the object is)
// Every struct here has a Rust twin in src/render/ (renderer.rs, material.rs); a
// test checks their byte layouts match.
//
// Camera-relative rendering: `model` already has the render origin (the eye snapped to
// the meter) subtracted on the CPU, and `view_proj` only moves the small rest of the way,
// rotates and projects. So "world_position" below is really "position relative to the
// render origin": small numbers, full precision.
//
// needs common.wgsl (the globals and the texture sampler, group 0)


// What the surface is made of: the texture's color times the tint.
struct Material {
    // linear RGB; w unused
    tint: vec4<f32>,
    // how many times the texture repeats across a face, along u and v
    uv_scale: vec2<f32>,
    unused: vec2<f32>,
};

struct Object {
    // object space -> space relative to the render origin (scale, rotate, then move)
    model: mat4x4<f32>,
    // inverse-transpose of `model`: transforms normals correctly even under
    // non-uniform scale. A mat4 instead of mat3 avoids mat3 padding rules.
    normal_matrix: mat4x4<f32>,
};

// Color textures are in an sRGB format: sampling returns linear RGB.
@group(1) @binding(0) var base_color_texture: texture_2d<f32>;
@group(1) @binding(1) var<uniform> material: Material;
@group(2) @binding(0) var<uniform> object: Object;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    // relative to the render origin: for the fog
    @location(2) relative_position: vec3<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    let world_position = object.model * vec4<f32>(input.position, 1.0);

    var output: VertexOutput;
    output.clip_position = globals.view_proj * world_position;
    output.relative_position = world_position.xyz;
    // w = 0: a direction, so the translation part of the matrix is ignored
    output.world_normal = (object.normal_matrix * vec4<f32>(input.normal, 0.0)).xyz;
    // scaling is linear, so it can be done per vertex and interpolated
    output.uv = input.uv * material.uv_scale;
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // interpolating between vertices shortens the vector, so normalize again
    let normal = normalize(input.world_normal);

    // The GPU picks the mip level from how fast `uv` changes between neighboring
    // pixels: far away (or at a grazing angle) it changes fast, so a smaller level.
    let base_color = textureSample(base_color_texture, texture_sampler, input.uv).rgb
        * material.tint.rgb;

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
