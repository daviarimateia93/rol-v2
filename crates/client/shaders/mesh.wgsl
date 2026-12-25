// Lit, textured meshes, drawn instanced (milestone 9): one draw places a mesh's part as
// many times as it has instances.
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
    unused: vec2<f32>,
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
// translation), and a debug tint mixed in by its `w`.
struct InstanceInput {
    @location(3) model_x: vec4<f32>,
    @location(4) model_y: vec4<f32>,
    @location(5) model_z: vec4<f32>,
    @location(6) tint: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    // relative to the render origin: for the fog
    @location(2) relative_position: vec3<f32>,
    @location(3) tint: vec4<f32>,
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
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // interpolating between vertices shortens the vector, so normalize again
    let normal = normalize(input.world_normal);

    // The GPU picks the mip level from how fast `uv` changes between neighboring
    // pixels: far away (or at a grazing angle) it changes fast, so a smaller level.
    let surface = textureSample(base_color_texture, texture_sampler, input.uv).rgb
        * material.tint.rgb;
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
