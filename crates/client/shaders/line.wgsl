// Debug lines: one color per vertex, no lighting.
//
// Uses the same per-frame `Globals` as mesh.wgsl (same buffer, same bind group);
// only `view_proj` is read here, and the texture sampler the group also holds
// (binding 1) is simply not declared. The struct must stay identical to the one in
// mesh.wgsl and to its Rust twin in src/render/renderer.rs: a test checks the layout.

struct Globals {
    // position relative to the render origin (the eye snapped to the meter) -> clip
    // space: the small move to the eye, the camera rotation, then reversed-Z projection
    view_proj: mat4x4<f32>,
    direction_to_sun: vec4<f32>,
    sun_color: vec4<f32>,
    ambient_sky: vec4<f32>,
    ambient_ground: vec4<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;

// How far lines are pulled towards the camera, as a fraction of their distance
// (0.1%: 1.2 cm at 12 m). Without it, a line lying on a surface (an axis on the
// ground, a box edge on a cube edge) fights with it for the same depth and comes
// out dashed. WebGPU forbids depth bias on lines, so it is done here.
const DEPTH_PULL: f32 = 0.001;

struct VertexInput {
    // already relative to the camera (subtracted on the CPU)
    @location(0) position: vec3<f32>,
    @location(1) color: vec3<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec3<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var clip = globals.view_proj * vec4<f32>(input.position, 1.0);
    // With reversed-Z and an infinite far plane, depth = near / distance. Scaling
    // it up by (1 + DEPTH_PULL) is the same as dividing the distance by it.
    clip.z = clip.z * (1.0 + DEPTH_PULL);

    var output: VertexOutput;
    output.clip_position = clip;
    output.color = input.color;
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(input.color, 1.0);
}
