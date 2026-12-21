// The terrain: a grid mesh painted by blending four texture layers by a splat map.
//
// Its own pipeline (milestone 5): the props' `Material` (mesh.wgsl) is one texture per
// surface, while the terrain samples a texture array and a splat map. Bind groups follow
// mesh.wgsl's order:
//   group 0 = per frame   (the same globals and texture sampler as every pipeline, so
//                          the `M` mipmap toggle applies here too)
//   group 1 = per terrain (the layers, the splat map, its sampler and the repeat lengths)
//   group 2 = per cell    (where the cell is: its camera-relative model matrix)
// Every struct here has a Rust twin in src/render/ (renderer.rs, terrain.rs); a test
// checks their byte layouts match.
//
// The texturing (`terrain_albedo`) takes only the cell-local position and the normal, so
// the continuous LOD of milestone 8 can replace the vertex stage alone.

struct Globals {
    // camera-relative position -> clip space (camera rotation, then reversed-Z projection)
    view_proj: mat4x4<f32>,
    // unit vector from the surface towards the sun; w unused (padding)
    direction_to_sun: vec4<f32>,
    // linear RGB; w unused
    sun_color: vec4<f32>,
    // ambient light coming from above (sky) and from below (ground bounce)
    ambient_sky: vec4<f32>,
    ambient_ground: vec4<f32>,
};

struct Terrain {
    // meters per repeat of each layer's texture (x = layer 0 ... w = layer 3)
    repeat_lengths: vec4<f32>,
    // cell-local x and z in meters -> splat map coordinate: local * scale + offset, so
    // height sample i lands on the center of splat texel i
    splat_scale: vec2<f32>,
    splat_offset: vec2<f32>,
};

struct Object {
    // cell-local -> camera-relative space (the cell's corner minus the camera position)
    model: mat4x4<f32>,
    // inverse-transpose of `model`, for normals
    normal_matrix: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
// filtered, repeating, anisotropic: the layers tile
@group(0) @binding(1) var texture_sampler: sampler;
// four layers of equal size and format (sRGB: sampling returns linear RGB)
@group(1) @binding(0) var layers: texture_2d_array<f32>;
// one RGBA weight per height sample, linear (data, not a color)
@group(1) @binding(1) var splat_map: texture_2d<f32>;
// clamps to the edge: repeating would blend the cell's last texels with its first ones
@group(1) @binding(2) var splat_sampler: sampler;
@group(1) @binding(3) var<uniform> terrain: Terrain;
@group(2) @binding(0) var<uniform> object: Object;

struct VertexInput {
    // relative to the cell's corner, in meters
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_normal: vec3<f32>,
    // small numbers (at most the cell's size), so texture coordinates keep full precision
    @location(1) local_position: vec3<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    let relative_position = object.model * vec4<f32>(input.position, 1.0);

    var output: VertexOutput;
    output.clip_position = globals.view_proj * relative_position;
    output.world_normal = (object.normal_matrix * vec4<f32>(input.normal, 0.0)).xyz;
    output.local_position = input.position;
    return output;
}

// How much of each layer, from the splat weights: normalized so they sum to 1; a texel
// whose weights sum to 0 (a badly painted map) shows layer 0 instead of dividing by zero.
// CPU twin: `blend_weights` in src/render/terrain.rs.
fn blend_weights(splat: vec4<f32>) -> vec4<f32> {
    let sum = splat.x + splat.y + splat.z + splat.w;
    return select(splat / max(sum, 1e-6), vec4<f32>(1.0, 0.0, 0.0, 0.0), sum <= 0.0);
}

// The terrain's color at a cell-local position, before lighting. Planar projection from
// above (milestone 5, D8): u along +x, v along +z, divided by each layer's repeat length.
// `normal` is unused by the planar projection; triplanar mapping would blend by it.
fn terrain_albedo(local_position: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    let ground = local_position.xz;
    let splat = textureSample(
        splat_map, splat_sampler, ground * terrain.splat_scale + terrain.splat_offset
    );
    let weights = blend_weights(splat);
    // every layer is sampled: skipping one whose weight is 0 would need
    // textureSampleGrad, since textureSample is not allowed in non-uniform control flow
    let layer0 = textureSample(layers, texture_sampler, ground / terrain.repeat_lengths.x, 0);
    let layer1 = textureSample(layers, texture_sampler, ground / terrain.repeat_lengths.y, 1);
    let layer2 = textureSample(layers, texture_sampler, ground / terrain.repeat_lengths.z, 2);
    let layer3 = textureSample(layers, texture_sampler, ground / terrain.repeat_lengths.w, 3);
    return layer0.rgb * weights.x + layer1.rgb * weights.y + layer2.rgb * weights.z
        + layer3.rgb * weights.w;
}

// The same lighting as mesh.wgsl: a Lambert sun plus hemisphere ambient.
fn lit(albedo: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    let sun_amount = max(dot(normal, globals.direction_to_sun.xyz), 0.0);
    let direct = globals.sun_color.rgb * sun_amount;
    let up_amount = normal.y * 0.5 + 0.5;
    let ambient = mix(globals.ambient_ground.rgb, globals.ambient_sky.rgb, up_amount);
    return albedo * (direct + ambient);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // interpolating between vertices shortens the vector, so normalize again
    let normal = normalize(input.world_normal);
    return vec4<f32>(lit(terrain_albedo(input.local_position, normal), normal), 1.0);
}
