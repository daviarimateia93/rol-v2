// The terrain with a continuous level of detail (milestone 8, CDLOD): one patch of 32 x 32
// squares drawn once per node of a quadtree, each node an instance saying where it is (in
// its source's integer samples) and how coarse (samples between two vertices). The vertex
// shader reads each vertex's height from the source's height texture (vertex texture
// fetch) and morphs it towards the next coarser grid near the end of the node's range; the
// fragment shader paints it by blending four texture layers by a splat map and lights it
// with a normal map. The CPU twins are in src/render/terrain.rs (`patch_vertex`,
// `decode_normal`, `blend_weights`), the layouts' Rust twins too; tests check they match.
//
// needs common.wgsl (the globals and the texture sampler, group 0)
//
// Bind groups:
//   group 0 = per frame   (the same globals and texture sampler as every pipeline, so the
//                          `M` mipmap toggle applies to the layers here too)
//   group 1 = per source  (a cell or the horizon map: the layers, its heights, splat map,
//                          normal map, their sampler and its uniform)
//   group 2 = per batch   (where the source is this frame, relative to the render origin,
//                          and the LOD center)

// Vertices along a side of the patch: its vertex index is j * PATCH_SIDE + i.
const PATCH_SIDE: u32 = 33u;


struct Terrain {
    // meters per repeat of each layer's texture (x = layer 0 ... w = layer 3)
    repeat_lengths: vec4<f32>,
    // source-local x and z in meters -> splat and normal map coordinate: local * scale +
    // offset, so sample i lands on the center of texel i
    splat_scale: vec2<f32>,
    splat_offset: vec2<f32>,
    // meters between samples
    sample_spacing: f32,
    // the heights texel of sample (0, 0): 1 when the heights carry a one-sample border
    height_offset: u32,
    unused: vec2<u32>,
};

struct Draw {
    // the source's sample (0, 0), relative to the render origin (whole meters); w unused
    corner: vec4<f32>,
    // the LOD center, relative to the render origin; w = 1 tints the terrain by level (`L`)
    lod_center: vec4<f32>,
};

// four layers of equal size and format (sRGB: sampling returns linear RGB)
@group(1) @binding(0) var layers: texture_2d_array<f32>;
// heights in meters, read texel by texel (R32Float, not filterable)
@group(1) @binding(1) var heights: texture_2d<f32>;
// one RGBA weight per sample, linear (data, not a color), with mipmaps
@group(1) @binding(2) var splat_map: texture_2d<f32>;
// one normal per sample (x and z, Rg8Snorm), with mipmaps
@group(1) @binding(3) var normal_map: texture_2d<f32>;
// clamps to the edge (repeating would blend a source's last texels with its first ones),
// trilinear and anisotropic: the data maps are seen far away and at grazing angles
@group(1) @binding(4) var data_sampler: sampler;
@group(1) @binding(5) var<uniform> terrain: Terrain;
@group(2) @binding(0) var<uniform> draw: Draw;

// One node: an instance of the patch.
struct NodeInput {
    // the node's corner, in the source's samples
    @location(0) origin: vec2<u32>,
    // samples between two vertices of the patch
    @location(1) step: u32,
    // the level of detail, 0 the finest
    @location(2) level: u32,
    // distances from the LOD center where the morph starts and where it is complete
    @location(3) morph: vec2<f32>,
};

struct VertexOutput {
    // @invariant: the same inputs give the same position bit for bit in every pipeline and
    // draw that uses this function, so shared vertices never open cracks
    @builtin(position) @invariant clip_position: vec4<f32>,
    // meters from the source's sample (0, 0): for the splat and normal maps
    @location(0) source_local: vec2<f32>,
    // meters from the node's corner (a multiple of every repeat length): for the layers,
    // small numbers that keep full precision kilometers away
    @location(1) node_local: vec2<f32>,
    // the level of detail plus the morph (0 to 1 towards the next level): for the tint
    @location(2) lod: f32,
    // the position relative to the render origin: for the fog
    @location(3) relative_position: vec3<f32>,
};

fn height_at(sample: vec2<u32>) -> f32 {
    return textureLoad(heights, vec2<i32>(sample + vec2<u32>(terrain.height_offset)), 0).r;
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32, node: NodeInput) -> VertexOutput {
    let grid = vec2<u32>(index % PATCH_SIDE, index / PATCH_SIDE);
    let sample = node.origin + grid * node.step;
    let own = height_at(sample);
    let spacing = terrain.sample_spacing;

    // the morph comes from the position before morphing: a vertex shared by two nodes has
    // the same sample and inputs in both, so the same factor
    let unmorphed = draw.corner.xyz + vec3<f32>(f32(sample.x) * spacing, own, f32(sample.y) * spacing);
    let morph = clamp(
        (distance(unmorphed, draw.lod_center.xyz) - node.morph.x) / (node.morph.y - node.morph.x),
        0.0,
        1.0,
    );
    // an odd vertex slides onto its even neighbor, towards -x and -z
    let target_sample = sample - (grid % vec2<u32>(2u)) * node.step;
    let target_height = height_at(target_sample);
    let from_sample = vec2<f32>(sample);
    let to_sample = vec2<f32>(target_sample);
    // fully morphed it is exactly the target, selected rather than blended (a blend may round)
    let samples = select(from_sample + (to_sample - from_sample) * morph, to_sample, morph >= 1.0);
    let height = select(own + (target_height - own) * morph, target_height, morph >= 1.0);
    let local = samples * spacing;

    let relative_position = draw.corner.xyz + vec3<f32>(local.x, height, local.y);
    var output: VertexOutput;
    output.clip_position = globals.view_proj * vec4<f32>(relative_position, 1.0);
    output.relative_position = relative_position;
    output.source_local = local;
    output.node_local = local - vec2<f32>(node.origin) * spacing;
    output.lod = f32(node.level) + morph;
    return output;
}

// How much of each layer, from the splat weights: normalized so they sum to 1; a texel
// whose weights sum to 0 (a badly painted map) shows layer 0 instead of dividing by zero.
// CPU twin: `blend_weights` in src/render/terrain.rs.
fn blend_weights(splat: vec4<f32>) -> vec4<f32> {
    let sum = splat.x + splat.y + splat.z + splat.w;
    return select(splat / max(sum, 1e-6), vec4<f32>(1.0, 0.0, 0.0, 0.0), sum <= 0.0);
}

// The terrain's color before lighting: the layers blended by the splat map. `splat_uv` is
// the splat map coordinate; `ground` the position seen from above, from an origin that is
// a multiple of every repeat length. Planar projection from above (milestone 5, D8): u
// along +x, v along +z, divided by each layer's repeat length.
fn terrain_albedo(splat_uv: vec2<f32>, ground: vec2<f32>) -> vec3<f32> {
    let weights = blend_weights(textureSample(splat_map, data_sampler, splat_uv));
    // every layer is sampled: skipping one whose weight is 0 would need
    // textureSampleGrad, since textureSample is not allowed in non-uniform control flow
    let layer0 = textureSample(layers, texture_sampler, ground / terrain.repeat_lengths.x, 0);
    let layer1 = textureSample(layers, texture_sampler, ground / terrain.repeat_lengths.y, 1);
    let layer2 = textureSample(layers, texture_sampler, ground / terrain.repeat_lengths.z, 2);
    let layer3 = textureSample(layers, texture_sampler, ground / terrain.repeat_lengths.w, 3);
    return layer0.rgb * weights.x + layer1.rgb * weights.y + layer2.rgb * weights.z
        + layer3.rgb * weights.w;
}

// A normal from its normal map texel (x and z): the up component rebuilt, since a
// terrain's normal always points up. CPU twin: `decode_normal` in src/render/terrain.rs.
fn decode_normal(texel: vec2<f32>) -> vec3<f32> {
    let up = sqrt(max(1.0 - dot(texel, texel), 0.0));
    return normalize(vec3<f32>(texel.x, up, texel.y));
}

// The same lighting as mesh.wgsl: a Lambert sun, times its shadow (milestone 12), plus
// hemisphere ambient; tinted by cascade under `K`. `position` is relative to the render origin.
fn lit(albedo: vec3<f32>, normal: vec3<f32>, position: vec3<f32>) -> vec3<f32> {
    let shadow = shadow_lookup(position, normal);
    let sun_amount = max(dot(normal, globals.direction_to_sun.xyz), 0.0) * shadow.lit;
    let direct = globals.sun_color.rgb * sun_amount;
    let up_amount = normal.y * 0.5 + 0.5;
    let ambient = mix(globals.ambient_ground.rgb, globals.ambient_sky.rgb, up_amount);
    return tinted_by_cascade(albedo, shadow) * (direct + ambient);
}

// The terrain in the shadow passes (milestone 12): `vs_main` alone, its depth written by a
// pipeline without a fragment stage, so a node casts exactly the geometry drawn.

// The debug tint of a level of detail (`L`): one color per level, blended towards the next
// across the morph. CPU twin: `lod_tint` in src/render/terrain.rs.
fn lod_tint(lod: f32) -> vec3<f32> {
    var palette = array<vec3<f32>, 8>(
        vec3<f32>(0.9, 0.1, 0.1),
        vec3<f32>(0.95, 0.55, 0.05),
        vec3<f32>(0.9, 0.9, 0.1),
        vec3<f32>(0.1, 0.8, 0.2),
        vec3<f32>(0.1, 0.75, 0.85),
        vec3<f32>(0.15, 0.3, 0.95),
        vec3<f32>(0.6, 0.2, 0.9),
        vec3<f32>(0.95, 0.95, 0.95),
    );
    let level = u32(clamp(floor(lod), 0.0, 7.0));
    let next = min(level + 1u, 7u);
    return mix(palette[level], palette[next], clamp(lod - f32(level), 0.0, 1.0));
}

// How strongly the tint covers the terrain's own color: the shapes stay readable.
const TINT_AMOUNT: f32 = 0.65;

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let splat_uv = input.source_local * terrain.splat_scale + terrain.splat_offset;
    let normal = decode_normal(textureSample(normal_map, data_sampler, splat_uv).rg);
    let albedo = terrain_albedo(splat_uv, input.node_local);
    let tinted = mix(albedo, lod_tint(input.lod), TINT_AMOUNT);
    var color = lit(select(albedo, tinted, draw.lod_center.w > 0.5), normal, input.relative_position);
    let decal = globals.terrain_decal;
    if decal.z > 0.0 {
        let offset = length(input.relative_position.xz - decal.xy) - decal.z;
        let aa = max(0.0001, fwidth(offset) * 0.5);
        let outline = 1.0 - smoothstep(decal.w - aa, decal.w + aa, abs(offset));
        let fill = globals.terrain_decal_color.a * (1.0 - smoothstep(-aa, aa, offset));
        color = mix(color, globals.terrain_decal_color.rgb, max(outline, fill));
    }
    let ring = globals.terrain_ring;
    if ring.z > 0.0 {
        let offset = length(input.relative_position.xz - ring.xy) - ring.z;
        let aa = max(fwidth(offset) * 0.5, 0.001);
        let coverage = 1.0 - smoothstep(ring.w - aa, ring.w + aa, abs(offset));
        color = mix(color, vec3<f32>(1.0, 0.68, 0.12), coverage);
    }
    return vec4<f32>(fogged(color, input.relative_position), 1.0);
}
