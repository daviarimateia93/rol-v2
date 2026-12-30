// needs common.wgsl

struct ParticleEmitter {
    position_age: vec4<f32>,
    color_intensity: vec4<f32>,
    lifetime_diameter_speed_gravity: vec4<f32>,
    // seed, first particle, exclusive end, padding
    span: vec4<u32>,
}

@group(1) @binding(0) var<uniform> emitters: array<ParticleEmitter, 64>;

struct ParticleVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) light: vec3<f32>,
}

fn scramble(seed: u32) -> u32 {
    var x = seed ^ (seed >> 16u);
    x *= 0x7feb352du;
    x ^= x >> 15u;
    x *= 0x846ca68bu;
    return x ^ (x >> 16u);
}

fn random(seed: u32) -> f32 {
    return f32(scramble(seed) >> 8u) * (1.0 / 16777216.0);
}

@vertex
fn vs_particle(
    @builtin(vertex_index) corner: u32,
    @builtin(instance_index) index: u32,
) -> ParticleVertex {
    // Each emitter owns a contiguous interval of instance indices.
    var low = 0u;
    var high = u32(globals.particle_view.z);
    while low < high {
        let middle = low + (high - low) / 2u;
        if index < emitters[middle].span.z {
            high = middle;
        } else {
            low = middle + 1u;
        }
    }
    let emitter = emitters[low];
    let seed = emitter.span.x + (index - emitter.span.y) * 5u;
    let shape = emitter.lifetime_diameter_speed_gravity;
    let age = emitter.position_age.w;
    let progress = age / shape.x;
    let angle = random(seed) * 6.283185307;
    let up = mix(0.15, 0.90, random(seed + 1u));
    let horizontal = sqrt(1.0 - up * up);
    let direction = vec3(cos(angle) * horizontal, up, sin(angle) * horizontal);
    let velocity = direction * (shape.z * mix(0.4, 1.0, random(seed + 2u)));
    let position = emitter.position_age.xyz + velocity * age - vec3(0.0, 0.5 * shape.w * age * age, 0.0);
    var clip = globals.view_proj * vec4(position, 1.0);
    let corners = array(
        vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(-1.0, 1.0),
        vec2(-1.0, 1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
    );
    let uv = corners[corner];
    let size = shape.y * mix(0.65, 1.0, random(seed + 3u)) * (1.0 - 0.5 * progress);
    let projected = size * globals.particle_view.w * globals.particle_view.y / (2.0 * max(clip.w, 0.1));
    let diameter = min(globals.particle_limits.x, projected);
    clip = vec4(clip.xy + uv * (diameter / globals.particle_view.xy) * clip.w, clip.zw);
    let fade = max(0.0, 1.0 - progress);
    let light = emitter.color_intensity.rgb * emitter.color_intensity.a * fade * fade;
    return ParticleVertex(clip, uv, light);
}

@fragment
fn fs_particle(input: ParticleVertex) -> @location(0) vec4<f32> {
    let soft = max(0.0, 1.0 - dot(input.uv, input.uv));
    return vec4(input.light * soft * soft, 0.0);
}
