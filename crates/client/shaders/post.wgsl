// Scene values and all filtering are linear. The output attachment encodes sRGB.
struct PostUniform {
    exposure: f32,
    threshold: f32,
    knee: f32,
    bloom_strength: f32,
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var half_bloom: texture_2d<f32>;
@group(0) @binding(2) var quarter_bloom: texture_2d<f32>;
@group(0) @binding(3) var linear_clamp: sampler;
@group(0) @binding(4) var<uniform> settings: PostUniform;

struct ScreenVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_fullscreen(@builtin(vertex_index) index: u32) -> ScreenVertex {
    let positions = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    let position = positions[index];
    return ScreenVertex(vec4(position, 0.0, 1.0), position * vec2(0.5, -0.5) + 0.5);
}

fn sample_source(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(source, linear_clamp, uv, 0.0).rgb;
}

fn highlight(color: vec3<f32>) -> vec3<f32> {
    let peak = max(color.r, max(color.g, color.b));
    let excess = peak - settings.threshold;
    let soft = clamp(excess + settings.knee, 0.0, 2.0 * settings.knee);
    let contribution = max(excess, soft * soft / (4.0 * settings.knee));
    return color * (contribution / max(peak, 1e-5));
}

@fragment
fn fs_highlights(input: ScreenVertex) -> @location(0) vec4<f32> {
    let d = 0.5 / vec2<f32>(textureDimensions(source));
    let light = highlight(sample_source(input.uv + vec2(d.x, d.y)))
        + highlight(sample_source(input.uv + vec2(-d.x, d.y)))
        + highlight(sample_source(input.uv + vec2(d.x, -d.y)))
        + highlight(sample_source(input.uv - d));
    return vec4(light * 0.25, 1.0);
}

@fragment
fn fs_downsample(input: ScreenVertex) -> @location(0) vec4<f32> {
    let d = 1.0 / vec2<f32>(textureDimensions(source));
    let light = sample_source(input.uv + vec2(d.x, d.y))
        + sample_source(input.uv + vec2(-d.x, d.y))
        + sample_source(input.uv + vec2(d.x, -d.y))
        + sample_source(input.uv - d);
    return vec4(light * 0.25, 1.0);
}

// Preserve RGB ratios and the lower part of the linear range. The smooth shoulder
// approaches display white as the scene peak tends to infinity.
fn tone_map(color: vec3<f32>) -> vec3<f32> {
    let positive = max(color, vec3(0.0));
    let peak = max(positive.r, max(positive.g, positive.b));
    let excess = max(0.0, peak - 0.75);
    let mapped = min(peak, 0.75) + 0.25 * excess / (0.25 + excess);
    return positive * (mapped / max(peak, 1e-6));
}

@fragment
fn fs_compose(input: ScreenVertex) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(input.position.xy);
    let scene = textureLoad(source, pixel, 0).rgb;
    var light = scene;
    if settings.bloom_strength > 0.0 {
        let near = textureSampleLevel(half_bloom, linear_clamp, input.uv, 0.0).rgb;
        let wide = textureSampleLevel(quarter_bloom, linear_clamp, input.uv, 0.0).rgb;
        light += settings.bloom_strength * (near + wide);
    }
    return vec4(tone_map(light * settings.exposure), 1.0);
}
