//! Draws the frame: the terrain, lit meshes, the sky where nothing else is (milestone 8),
//! then lines in the HDR scene pass, followed by post-processing and display-space text.
//!
//! The renderer draws a [`RenderFrame`]: plain data built fresh every frame by the
//! layers above (a viewpoint, mesh instances, line vertices, glyphs). It never
//! reads game state and the game never touches wgpu (docs/CONVENTIONS.md,
//! section 7.1).
//!
//! How the data reaches the shader:
//! - a *uniform buffer* is a small block of GPU memory with values that are the
//!   same for every vertex/pixel of a draw (matrices, light, color);
//! - a *bind group* says "binding 0 of group N is this buffer";
//! - a *bind group layout* is the type of a bind group (what kinds of resources,
//!   which shader stages see them). The pipeline is built against layouts, so any
//!   bind group with the same layout can be swapped in between draws.
//!
//! The mesh pipeline has two bind groups, from what changes least to what changes most
//! when draws are sorted by material: group 0 per frame (globals and the texture sampler),
//! group 1 per material (texture and material uniform). Switching a bind group between
//! draws costs the driver some work, so a material's group is only set again when the
//! material changes. Where each copy of a mesh is comes from an **instance buffer**
//! (milestone 9): the frame's [`MeshBatch`] lists every copy and the draws that place a
//! mesh's part with a material over a range of them, one draw per group however many
//! copies it has (instancing).
//!
//! A *sampler* says how a shader reads a texture: *filtering* blends the nearest
//! texels (linear) instead of taking the closest one (nearest), within a mip level
//! and between two levels (*trilinear*); *anisotropic* filtering takes several
//! samples along the long footprint of a pixel on a surface seen at a grazing angle;
//! *repeat* addressing tiles the texture outside 0..1. The mipmaps-off debug
//! sampler reads level 0 only, to show the shimmering mipmaps prevent.
//!
//! **Far props** (milestone 10, `super::far_props`): the region's props beyond their cells'
//! reach, compact records copied into the frame's ranges before the pass and placed by the
//! shader. **Fading** copies (a prop at the end of its distance) are drawn after every opaque
//! surface, writing only the samples their fade covers (`@builtin(sample_mask)`): on a
//! tile-based GPU (Apple's) a draw that may leave samples unwritten keeps the hardware from
//! skipping hidden surfaces, so they come last. **Masked** materials (milestone 11, a leaf on
//! a card) leave samples unwritten too, where their alpha is cut: they come after the fading
//! copies, with a pipeline of their own (`fs_masked`), whatever their fade ([`DrawPipeline`]).
//!
//! **Shadows** (milestone 12, `super::shadow` and `super::gpu_shadow`): before the main pass,
//! one depth-only pass per cascade draws the frame's shadow casters as the sun sees them into
//! that cascade's layer of the shadow maps; the main pass then reads them (its group 0 holds
//! the lookup's uniform, the maps and a comparison sampler) to darken the sun's light where
//! something nearer the sun covers a point.
//!
//! Anti-aliasing (MSAA): the pass draws into a color texture with [`SAMPLE_COUNT`]
//! samples per pixel. Coverage and depth are tested at every sample, but the
//! fragment shader still runs once per pixel. At the end of the pass the samples
//! are averaged ("resolved") into the output image, so a pixel half covered by a
//! cube gets a color halfway between the cube and the background: smooth edges.
//! The multisampled textures only live during the pass (`TRANSIENT_ATTACHMENT`,
//! `StoreOp::Discard`): on Apple GPUs they never leave on-chip tile memory.

use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};

use wgpu::util::DeviceExt;

use super::far_props::{FarDraw, FarFrame, FarPropInstance, FarPropsGpu, FarRecordsId};
use super::gpu_shadow::{
    CascadeGlobals, ShadowCasterState, ShadowMaps, begin_pass, cascade_globals, comparison_sampler,
    main_layout_entries, pass_layout,
};
use super::gpu_sky::SkyRenderer;
use super::gpu_terrain::TerrainRenderer;
use super::gpu_texture::GpuTexture;
use super::gpu_timer::{GpuTimer, GpuTimes};
use super::impostor::{GpuImpostor, ImpostorData, ImpostorId, impostor_layout, impostor_sampler};
use super::lines::{LineRenderer, LineVertex};
use super::material::{
    Material, MaterialId, MaterialUniform, MemoryUsage, Registrar, Registry, TextureId,
};
use super::mesh::{GpuMesh, MeshData, MeshId, MeshInstanceGpu, Vertex};
use super::particles::{EmitterInstance, MAX_SPRITE_PIXELS, ParticleRenderer};
use super::post::{HDR_FORMAT, PostProcessor, PostSettings, color_pass};
use super::shadow::{Cascade, MAX_CASCADES, ShadowSettings, ShadowUniform};
use super::skin::{JointMatrix, PaletteBuffer, SkinVertices, VertexSkin};
use super::sky::{Fog, Sky};
use super::stream_buffer::StreamBuffer;
use super::terrain::{
    LayerArray, TerrainBatch, TerrainCellId, TerrainHorizonId, TerrainLayersId,
    TerrainNodeInstance, TerrainSourceData,
};
use super::text::{GlyphInstance, TextRenderer};
use super::texture::TextureData;
use super::viewpoint::{Viewpoint, relative_to};

/// What every 3D shader starts with: the globals and the atmosphere (milestone 8).
#[cfg(test)]
pub const COMMON_SHADER: &str = include_str!("../../shaders/common.wgsl");
pub const MESH_SHADER: &str = concat!(
    include_str!("../../shaders/common.wgsl"),
    include_str!("../../shaders/mesh.wgsl")
);

/// MSAA samples per pixel. 4 is supported for our formats on every backend
/// (WebGPU guarantees it), and is the usual balance between quality and cost.
pub const SAMPLE_COUNT: u32 = 4;

/// 32-bit float depth: the most precise format, supported everywhere. With
/// reversed-Z it keeps precision even kilometers away.
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// What the color target is cleared to (linear RGB, like every color the GPU works with:
/// an sRGB target converts to screen colors when the pixel is written). Since milestone 8
/// the sky covers every pixel nothing else does, so this never shows.
pub const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.04,
    g: 0.05,
    b: 0.08,
    a: 1.0,
};

/// Reversed-Z: 0 is infinitely far away, so at the start everything is closer.
const DEPTH_CLEAR: f32 = 0.0;

/// Rust twin of `Globals` in common.wgsl. vec3 values travel as `[f32; 4]` because in a
/// WGSL uniform a vec3 takes 16 bytes anyway (alignment rule).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct GlobalsUniform {
    /// Position relative to the render origin to clip space.
    pub view_proj: [[f32; 4]; 4],
    pub direction_to_sun: [f32; 4],
    pub sun_color: [f32; 4],
    pub ambient_sky: [f32; 4],
    pub ambient_ground: [f32; 4],
    /// Clip space to the direction seen through a point (the inverse of the eye's
    /// rotation and projection), for the sky.
    pub clip_to_direction: [[f32; 4]; 4],
    pub sky_zenith: [f32; 4],
    pub sky_horizon: [f32; 4],
    pub sky_below: [f32; 4],
    /// The sun's glow color, and in w its exponent.
    pub sun_glow: [f32; 4],
    /// The eye relative to the render origin, and in w its height.
    pub eye: [f32; 4],
    /// The fog's density, falloff and end; w unused.
    pub fog: [f32; 4],
    /// Ring center relative to the render origin in x/z, its radius and half width.
    pub terrain_ring: [f32; 4],
    pub terrain_decal: [f32; 4],
    pub terrain_decal_color: [f32; 4],
    pub particle_view: [f32; 4],
    pub particle_limits: [f32; 4],
}

/// Lighting: one sun plus ambient light. Colors are linear RGB. The values are the
/// scene's choice (`scene::Scene::lighting`); the renderer only applies them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lighting {
    pub direction_to_sun: Vec3,
    pub sun_color: Vec3,
    pub ambient_sky: Vec3,
    pub ambient_ground: Vec3,
}

/// One mesh to draw: a registered mesh placed by its model matrix, in world space. The
/// scene's objects and the character are described so; they reach the renderer as a
/// [`MeshBatch`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshInstance {
    /// Which shape; registered with the renderer before drawing.
    pub mesh: MeshId,
    pub model: Mat4,
    /// What its surface looks like; registered with the renderer before drawing.
    pub material: MaterialId,
}

/// Where one copy of a mesh is drawn, in world space (made relative to the render origin on
/// upload), a debug color mixed into its surface by `tint.w` (0: none), and how much of each
/// pixel it covers (milestone 10: 1, or less at the end of its distance, fading out).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshPlacement {
    pub model: Mat4,
    pub tint: Vec4,
    pub fade: f32,
    pub palette: u32,
}

/// What a mesh draw shows, for the frame's statistics only (milestone 10, the stress scene
/// counts triangles and draws by kind): the renderer draws every kind the same way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DrawKind {
    /// The scene's objects and the character.
    #[default]
    Object,
    /// The region's props.
    Prop,
}

/// One instanced draw (milestone 9, D12 (a)): part `part` of mesh `mesh` with `material`,
/// once for each placement in `instances` (a range of the batch's placements).
#[derive(Debug, Clone, PartialEq)]
pub struct MeshDraw {
    /// What it shows, for the statistics.
    pub kind: DrawKind,
    /// Whether its copies fade (milestone 10): drawn after every opaque surface, writing
    /// only the samples their fade covers.
    pub faded: bool,
    pub mesh: MeshId,
    pub part: u32,
    pub material: MaterialId,
    pub instances: Range<u32>,
}

/// Which pipeline draws a mesh draw, from its material and its fade, in the order they are
/// drawn: opaque surfaces first, then those that may leave some of a pixel's samples
/// unwritten (on a tile-based GPU such a draw keeps the hardware from skipping what it hides),
/// the fading copies, then the masked ones (milestone 11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawPipeline {
    /// `fs_main`: every sample of the pixels it covers.
    Opaque,
    /// `fs_faded`: the share of each pixel its fade keeps (milestone 10).
    Faded,
    /// `fs_masked`: the samples its alpha covers, and of those the ones its fade keeps.
    Masked,
}

impl DrawPipeline {
    /// The pipelines in the order the pass draws them.
    pub const ORDER: [Self; 3] = [Self::Opaque, Self::Faded, Self::Masked];

    /// The pipeline of a draw of `material`, fading (`faded`) or not: a masked or a
    /// double-sided material by the masked pipeline (no culling, the back faces' normal
    /// reversed), whatever its fade.
    pub fn of(faded: bool, material: &Material) -> Self {
        match (material.alpha.is_masked() || material.double_sided, faded) {
            (true, _) => Self::Masked,
            (false, true) => Self::Faded,
            (false, false) => Self::Opaque,
        }
    }
}

/// The meshes a frame draws: every copy's placement, and the draws grouped over them. The
/// layers above group the copies (the scene's `MeshBatchBuilder`); the renderer only
/// uploads and draws.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MeshBatch<'a> {
    pub placements: &'a [MeshPlacement],
    pub draws: &'a [MeshDraw],
}

/// The terrain a frame draws (milestone 8): the nodes the scene selected, grouped by
/// source. Where each source is drawn is the frame's data, as an object's matrix is; the
/// registered sources hold only what is uploaded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerrainFrame<'a> {
    /// The sources drawn, each with its ranges of `nodes`.
    pub batches: &'a [TerrainBatch],
    pub nodes: &'a [TerrainNodeInstance],
    /// Where the levels of detail are measured from (the character), in world space.
    pub lod_center: Vec3,
    /// Debug setting (`L`): tint the terrain by level of detail.
    pub tint_lod: bool,
    pub ring: Option<TerrainRing>,
    pub decal: Option<TerrainDecal>,
}

/// A ring painted on the drawn terrain. Center and widths are in world meters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerrainRing {
    pub center: glam::Vec2,
    pub radius: f32,
    pub half_width: f32,
}

/// A terrain-only marking specified in world meters and linear RGB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerrainDecal {
    pub center: glam::Vec2,
    pub radius: f32,
    pub half_width: f32,
    pub color: Vec3,
    pub fill: f32,
}

/// What one cascade's shadow pass draws (milestone 12): the terrain's nodes its own selection
/// chose (with the main view's LOD center) and the mesh copies that cast into it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ShadowCasters<'a> {
    pub terrain_batches: &'a [TerrainBatch],
    pub terrain_nodes: &'a [TerrainNodeInstance],
    pub meshes: MeshBatch<'a>,
}

/// A frame's shadows (milestone 12): the cascades fitted to the view (none: no shadows, and no
/// shadow pass recorded), what casts into each, and how they are read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShadowFrame<'a> {
    pub settings: &'a ShadowSettings,
    pub cascades: &'a [Cascade],
    /// Each cascade's casters, the first `cascades.len()` used.
    pub casters: [ShadowCasters<'a>; MAX_CASCADES],
    /// Where the shadows start fading and where they end (meters from the eye, D1).
    pub fade_start: f32,
    pub reach: f32,
    /// Debug setting (`K`): tint the receivers by the cascade they read.
    pub tint: bool,
}

impl ShadowFrame<'_> {
    /// The shadow passes the frame records: one per cascade (none without shadows,
    /// `--no-shadows`), at most [`MAX_CASCADES`].
    pub fn passes(&self) -> usize {
        self.cascades.len().min(MAX_CASCADES)
    }

    /// What the lookup reads (`K`'s tint included), from the render `origin`.
    pub fn uniform(&self, origin: Vec3) -> ShadowUniform {
        if self.passes() == 0 {
            return ShadowUniform::none();
        }
        ShadowUniform::new(
            self.cascades,
            origin,
            self.settings,
            self.fade_start,
            self.reach,
            self.tint,
        )
    }
}

/// Everything one frame draws, extracted from the game's state by the layers
/// above. Plain data: the renderer needs nothing else.
pub struct RenderFrame<'a> {
    pub viewpoint: Viewpoint,
    pub lighting: &'a Lighting,
    /// What the sky looks like where nothing else is drawn.
    pub sky: &'a Sky,
    /// The haze that fades distant surfaces into the sky.
    pub fog: &'a Fog,
    pub terrain: TerrainFrame<'a>,
    pub meshes: MeshBatch<'a>,
    pub joint_palettes: &'a [JointMatrix],
    /// The region's far props (milestone 10).
    pub far: FarFrame<'a>,
    /// The sun's shadows (milestone 12).
    pub shadows: ShadowFrame<'a>,
    /// In world space; made camera-relative on upload.
    pub lines: &'a [LineVertex],
    /// In pixels from the top-left corner of the image.
    pub glyphs: &'a [GlyphInstance],
    pub post: PostSettings,
    pub emitters: &'a [EmitterInstance],
    /// Debug setting: `false` samples textures from level 0 only (no mipmaps, no
    /// anisotropic filtering), to show the aliasing mipmaps prevent.
    pub mipmaps: bool,
}

/// How textures are filtered: the seed of a graphics quality setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureFiltering {
    /// Samples taken along the footprint of a pixel at grazing angles, 1 (off) to 16.
    /// Where the GPU does not support it, wgpu silently uses 1.
    pub anisotropy: u16,
}

/// How much work some of a frame's draws sent to the GPU.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KindCounts {
    pub draw_calls: u32,
    pub triangles: u32,
}

impl KindCounts {
    fn add(&mut self, draw_calls: u32, triangles: u32) {
        self.draw_calls += draw_calls;
        self.triangles += triangles;
    }
}

impl std::ops::Add for KindCounts {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            draw_calls: self.draw_calls + other.draw_calls,
            triangles: self.triangles + other.triangles,
        }
    }
}

/// What one cascade's shadow pass drew (milestone 12): the terrain apart from the meshes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShadowCounts {
    pub terrain: KindCounts,
    /// The objects, the character and the props casting.
    pub meshes: KindCounts,
}

impl ShadowCounts {
    pub fn total(&self) -> KindCounts {
        self.terrain + self.meshes
    }
}

/// How much work a frame sent to the GPU, by kind (milestone 10: the stress scene reports
/// them apart).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrawCounts {
    pub terrain: KindCounts,
    /// The scene's objects and the character.
    pub objects: KindCounts,
    pub props: KindCounts,
    /// The region's far props (milestone 10).
    pub far_props: KindCounts,
    /// The impostors (milestone 11): two triangles a copy.
    pub impostors: KindCounts,
    /// The sky and debug lines.
    pub other: KindCounts,
    pub post: KindCounts,
    pub particles: KindCounts,
    /// Subset of object draws that deform vertices in the main and shadow passes.
    pub skinned_main: KindCounts,
    pub skinned_shadows: [KindCounts; MAX_CASCADES],
    /// The shadow passes' casters, per cascade (milestone 12).
    pub shadows: [ShadowCounts; MAX_CASCADES],
}

impl DrawCounts {
    /// Every pass's: the main pass and the shadow passes.
    pub fn total(&self) -> KindCounts {
        self.main() + self.shadow_casters() + self.post
    }

    pub fn main(&self) -> KindCounts {
        self.terrain
            + self.objects
            + self.props
            + self.far_props
            + self.impostors
            + self.other
            + self.particles
    }

    /// The shadow passes' casters, every cascade's.
    pub fn shadow_casters(&self) -> KindCounts {
        self.shadows
            .iter()
            .fold(KindCounts::default(), |sum, cascade| sum + cascade.total())
    }
}

/// A material on the GPU: its uniform (written once) and its bind group.
pub(super) struct GpuMaterial {
    // kept alive by the bind group too; held here so its lifetime is explicit
    _uniform_buffer: wgpu::Buffer,
    pub bind_group: wgpu::BindGroup,
}

/// The multisampled color and depth textures of the main pass, sized like the
/// output image.
struct RenderTargets {
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    width: u32,
    height: u32,
}

impl RenderTargets {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let target = |label, format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: SAMPLE_COUNT,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    // TRANSIENT: only needed while the pass runs, never read later
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TRANSIENT_ATTACHMENT,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        Self {
            color: target("multisampled HDR color", HDR_FORMAT),
            depth: target("msaa depth", DEPTH_FORMAT),
            width,
            height,
        }
    }
}

/// The pipelines of mesh shadow casters (milestone 12), by [`shadow_caster_pipeline`].
type ShadowCasterPipelines = [wgpu::RenderPipeline; 4];

struct SkinPipelines {
    palette: PaletteBuffer,
    main: [wgpu::RenderPipeline; 3],
    shadow_layout: wgpu::PipelineLayout,
    shadows: Option<ShadowCasterPipelines>,
}

pub struct Renderer {
    targets: RenderTargets,
    post: PostProcessor,
    particles: ParticleRenderer,
    mesh_shader: wgpu::ShaderModule,
    mesh_pipeline: wgpu::RenderPipeline,
    /// The same, for copies fading out (milestone 10): writes only their samples.
    mesh_faded_pipeline: wgpu::RenderPipeline,
    /// The same, for masked materials (milestone 11): writes only the samples their alpha
    /// covers.
    mesh_masked_pipeline: wgpu::RenderPipeline,
    skin: Option<SkinPipelines>,
    /// The region's far props (milestone 10).
    far: FarPropsGpu,
    /// The impostors (milestone 11): their pipeline, bind group layout and sampler, and each
    /// one's bind group by id (`None` once removed).
    impostor_pipeline: wgpu::RenderPipeline,
    impostor_layout: wgpu::BindGroupLayout,
    impostor_sampler: wgpu::Sampler,
    impostors: Vec<Option<GpuImpostor>>,
    globals_buffer: wgpu::Buffer,
    /// The main pass's group 0: the globals, a texture sampler and the shadows' lookup.
    globals_layout: wgpu::BindGroupLayout,
    /// The texture sampler, and the mipmaps-off debug one.
    samplers: [wgpu::Sampler; 2],
    /// The globals with the normal sampler, and with the mipmaps-off debug sampler.
    globals_bind_group: wgpu::BindGroup,
    globals_bind_group_without_mipmaps: wgpu::BindGroup,
    material_layout: wgpu::BindGroupLayout,
    /// The shadows (milestone 12): the lookup's uniform, the maps, the comparison sampler.
    shadow_uniform: wgpu::Buffer,
    shadow_maps: ShadowMaps,
    shadow_sampler: wgpu::Sampler,
    /// The shadow passes' group 0, one per cascade, and its layout.
    shadow_pass_layout: wgpu::BindGroupLayout,
    cascade_globals: Vec<CascadeGlobals>,
    /// The mesh casters' pipeline layout and pipelines, built for their caster state.
    shadow_caster_layout: wgpu::PipelineLayout,
    shadow_caster_pipelines: Option<(ShadowCasterState, ShadowCasterPipelines)>,
    /// Whether the adapter can clamp the depth bias (`DownlevelFlags::DEPTH_BIAS_CLAMP`).
    bias_clamp_supported: bool,
    /// The frame's mesh casters, every cascade's, relative to the render origin, and their
    /// draws with the cascade each belongs to; cascades drawn this frame.
    shadow_instances: Vec<MeshInstanceGpu>,
    shadow_instance_buffer: StreamBuffer,
    shadow_draws: Vec<(usize, MeshDraw)>,
    shadow_cascades: usize,
    /// Which id is what; `textures`, `materials` and `meshes` are indexed by those ids.
    registry: Registry,
    /// By id; `None` once removed (ids are never reused).
    textures: Vec<Option<GpuTexture>>,
    /// By id; `None` once removed (ids are never reused).
    materials: Vec<Option<GpuMaterial>>,
    meshes: Vec<Option<GpuMesh>>,
    /// The frame's copies of meshes, relative to the render origin: built in the same memory
    /// every frame, then uploaded to `instance_buffer`.
    instances: Vec<MeshInstanceGpu>,
    instance_buffer: StreamBuffer,
    /// The frame's mesh draws, kept from prepare to render in the same memory.
    draws: Vec<MeshDraw>,
    mipmaps: bool,
    terrain: TerrainRenderer,
    sky: SkyRenderer,
    lines: LineRenderer,
    text: TextRenderer,
    timer: Option<GpuTimer>,
}

impl Renderer {
    /// The adapter's downlevel capabilities control depth-bias clamping and vertex skinning.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        output_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        filtering: TextureFiltering,
        downlevel: wgpu::DownlevelFlags,
    ) -> Self {
        let color_format = HDR_FORMAT;
        let globals_layout = globals_layout(device);
        let material_layout = material_layout(device);

        let globals_buffer = uniform_buffer::<GlobalsUniform>(device, "globals");
        let sampler = texture_sampler(device, "texture sampler", filtering.anisotropy, true);
        let sampler_without_mipmaps = texture_sampler(device, "level 0 sampler", 1, false);
        // the shadows (milestone 12): a placeholder map until a frame asks for its cascades
        let shadow_uniform = uniform_buffer::<ShadowUniform>(device, "shadows");
        queue.write_buffer(
            &shadow_uniform,
            0,
            bytemuck::bytes_of(&ShadowUniform::none()),
        );
        let shadow_maps = ShadowMaps::new(device, 1, 1);
        let shadow_sampler = comparison_sampler(device);
        let shadow_pass_layout = pass_layout(device);
        let cascade_globals = cascade_globals(device, &shadow_pass_layout, &sampler);
        let main_groups = |sampler: &wgpu::Sampler, label: &str| {
            create_globals_bind_group(
                device,
                label,
                &globals_layout,
                GlobalsResources {
                    globals: &globals_buffer,
                    sampler,
                    shadows: &shadow_uniform,
                    shadow_maps: &shadow_maps.view,
                    shadow_sampler: &shadow_sampler,
                },
            )
        };
        let globals_bind_group = main_groups(&sampler, "globals");
        let globals_bind_group_without_mipmaps =
            main_groups(&sampler_without_mipmaps, "globals without mipmaps");

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mesh shader"),
            source: wgpu::ShaderSource::Wgsl(MESH_SHADER.into()),
        });

        // index in this list = the `@group(N)` number in the shader
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mesh pipeline layout"),
            bind_group_layouts: &[Some(&globals_layout), Some(&material_layout)],
            immediate_size: 0,
        });

        let pipeline = |layout: &wgpu::PipelineLayout,
                        label: &str,
                        vertex: &str,
                        instances: wgpu::VertexBufferLayout<'static>,
                        fragment: &str| {
            mesh_like_pipeline(
                device,
                MeshPipeline {
                    label,
                    layout,
                    shader: &shader,
                    vertex,
                    instances,
                    fragment,
                    color_format,
                },
            )
        };
        let mesh_pipeline = pipeline(
            &pipeline_layout,
            "mesh pipeline",
            "vs_main",
            MeshInstanceGpu::LAYOUT,
            "fs_main",
        );
        let mesh_faded_pipeline = pipeline(
            &pipeline_layout,
            "faded mesh pipeline",
            "vs_main",
            MeshInstanceGpu::LAYOUT,
            "fs_faded",
        );
        let mesh_masked_pipeline = pipeline(
            &pipeline_layout,
            "masked mesh pipeline",
            "vs_main",
            MeshInstanceGpu::LAYOUT,
            "fs_masked",
        );
        let far = FarPropsGpu::new(
            device,
            |layout, fragment| {
                pipeline(
                    layout,
                    "far prop pipeline",
                    "vs_far",
                    FarPropInstance::LAYOUT,
                    fragment,
                )
            },
            &globals_layout,
            &material_layout,
        );

        let shadow_caster_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mesh shadow pipeline layout"),
            bind_group_layouts: &[Some(&shadow_pass_layout), Some(&material_layout)],
            immediate_size: 0,
        });

        let skin = PaletteBuffer::new(device, downlevel).map(|palette| {
            let layout = |label, globals| {
                device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some(label),
                    bind_group_layouts: &[
                        Some(globals),
                        Some(&material_layout),
                        Some(&palette.layout),
                    ],
                    immediate_size: 0,
                })
            };
            let main_layout = layout("skinned mesh pipeline layout", &globals_layout);
            let shadow_layout = layout("skinned mesh shadow pipeline layout", &shadow_pass_layout);
            let main = ["fs_main", "fs_faded", "fs_masked"].map(|fragment| {
                pipeline(
                    &main_layout,
                    "skinned mesh pipeline",
                    "vs_skin",
                    MeshInstanceGpu::LAYOUT,
                    fragment,
                )
            });
            SkinPipelines {
                palette,
                main,
                shadow_layout,
                shadows: None,
            }
        });

        let impostor_layout = impostor_layout(device);
        let impostor_pipeline = impostor_pipeline(
            device,
            &shader,
            color_format,
            &[&globals_layout, &impostor_layout, &far.draw_layout],
        );

        let terrain =
            TerrainRenderer::new(device, color_format, &globals_layout, filtering.anisotropy);
        let registry = Registry::default();
        // the registry's built-in white texture is the first one
        let white = GpuTexture::upload(device, queue, "white texture", &TextureData::white());
        debug_assert_eq!(registry.white().index(), 0);

        let sky = SkyRenderer::new(device, color_format, &globals_layout);
        let lines = LineRenderer::new(device, color_format, &globals_layout);
        Self {
            targets: RenderTargets::new(device, width, height),
            post: PostProcessor::new(device, output_format, width, height),
            particles: ParticleRenderer::new(device, &globals_layout),
            mesh_shader: shader,
            mesh_pipeline,
            mesh_faded_pipeline,
            mesh_masked_pipeline,
            skin,
            far,
            impostor_pipeline,
            impostor_layout,
            impostor_sampler: impostor_sampler(device),
            impostors: Vec::new(),
            globals_buffer,
            globals_layout,
            samplers: [sampler, sampler_without_mipmaps],
            globals_bind_group,
            globals_bind_group_without_mipmaps,
            material_layout,
            shadow_uniform,
            shadow_maps,
            shadow_sampler,
            shadow_pass_layout,
            cascade_globals,
            shadow_caster_layout,
            shadow_caster_pipelines: None,
            bias_clamp_supported: downlevel.contains(wgpu::DownlevelFlags::DEPTH_BIAS_CLAMP),
            shadow_instances: Vec::new(),
            shadow_instance_buffer: StreamBuffer::new(
                device,
                "shadow caster instances",
                wgpu::BufferUsages::VERTEX,
                256 * size_of::<MeshInstanceGpu>() as u64,
            ),
            shadow_draws: Vec::new(),
            shadow_cascades: 0,
            registry,
            textures: vec![Some(white)],
            materials: Vec::new(),
            meshes: Vec::new(),
            instances: Vec::new(),
            instance_buffer: StreamBuffer::new(
                device,
                "mesh instances",
                wgpu::BufferUsages::VERTEX,
                256 * size_of::<MeshInstanceGpu>() as u64,
            ),
            draws: Vec::new(),
            mipmaps: true,
            terrain,
            sky,
            lines,
            text: TextRenderer::new(device, output_format),
            timer: GpuTimer::new(device, queue),
        }
    }

    /// Uploads a texture (with its mip levels) and gives its id.
    pub fn add_texture(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &TextureData,
    ) -> TextureId {
        let id = self.registry.push_texture(texture);
        let label = format!("texture {}", id.index());
        self.textures
            .push(Some(GpuTexture::upload(device, queue, &label, texture)));
        debug_assert_eq!(self.textures.len() - 1, id.index());
        id
    }

    /// Frees a texture (wgpu keeps it until the GPU and every bind group using it are done
    /// with it); `false` if the id names no registered texture.
    pub fn remove_texture(&mut self, id: TextureId) -> bool {
        let removed = self.registry.remove_texture(id);
        if removed {
            self.textures[id.index()] = None;
        }
        removed
    }

    /// Uploads an impostor's atlases and creates its bind group (milestone 11), and gives its id.
    pub fn add_impostor(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        impostor: &ImpostorData,
    ) -> ImpostorId {
        let id = self.registry.push_impostor(impostor);
        let label = format!("impostor {}", id.index());
        self.impostors.push(Some(GpuImpostor::upload(
            device,
            queue,
            &label,
            impostor,
            &self.impostor_layout,
            &self.impostor_sampler,
        )));
        debug_assert_eq!(self.impostors.len() - 1, id.index());
        id
    }

    /// Frees an impostor; `false` if the id names no registered impostor.
    pub fn remove_impostor(&mut self, id: ImpostorId) -> bool {
        let removed = self.registry.remove_impostor(id);
        if removed {
            self.impostors[id.index()] = None;
        }
        removed
    }

    /// Creates a material's uniform and bind group and gives its id.
    pub fn add_material(&mut self, device: &wgpu::Device, material: Material) -> MaterialId {
        let id = self.registry.push_material(material);
        let label = format!("material {}", id.index());
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&label),
            contents: bytemuck::bytes_of(&MaterialUniform::new(&material)),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let texture = self.textures[self.registry.bound_texture(&material).index()]
            .as_ref()
            .expect("the registry checked the material's texture");
        let bind_group = material_bind_group(
            device,
            &label,
            &self.material_layout,
            &texture.view,
            &uniform_buffer,
        );
        self.materials.push(Some(GpuMaterial {
            _uniform_buffer: uniform_buffer,
            bind_group,
        }));
        debug_assert_eq!(self.materials.len() - 1, id.index());
        id
    }

    /// Uploads a layer array the sources using its layers share, and gives its id.
    pub fn add_terrain_layers(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layers: &LayerArray,
    ) -> TerrainLayersId {
        let id = self.registry.push_terrain_layers(layers);
        self.terrain.add_layers(device, queue, id, layers);
        id
    }

    /// Uploads a horizon map (its textures and uniform) and gives its id.
    pub fn add_terrain_horizon(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        horizon: &TerrainSourceData,
        layers: TerrainLayersId,
    ) -> TerrainHorizonId {
        let id = self.registry.push_terrain_horizon(horizon, layers);
        self.terrain.add_horizon(device, queue, id, horizon, layers);
        id
    }

    /// Uploads a cell's own data (heights, splat and normal maps, uniform) and gives its id.
    pub fn add_terrain_cell(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cell: &TerrainSourceData,
        layers: TerrainLayersId,
    ) -> TerrainCellId {
        let id = self.registry.push_terrain_cell(cell, layers);
        self.terrain.add_cell(device, queue, id, cell, layers);
        id
    }

    /// Uploads far props' records once (milestone 10) and gives their id.
    pub fn add_far_records(
        &mut self,
        device: &wgpu::Device,
        records: &[FarPropInstance],
    ) -> FarRecordsId {
        let id = self.registry.push_far_records(records);
        self.far.add_records(device, records);
        id
    }

    /// Frees a cell's own data; `false` if the id names no registered cell.
    pub fn remove_terrain_cell(&mut self, id: TerrainCellId) -> bool {
        let removed = self.registry.remove_terrain_cell(id);
        let freed = self.terrain.remove_cell(id);
        debug_assert_eq!(removed, freed);
        removed
    }

    /// The bytes uploaded to the GPU, by kind, and the shadow maps' (milestone 12).
    pub fn memory(&self) -> MemoryUsage {
        MemoryUsage {
            shadow_maps: if self.shadow_maps.resolution > 1 {
                self.shadow_maps.bytes()
            } else {
                0
            },
            skin_weights: self
                .meshes
                .iter()
                .flatten()
                .filter_map(|mesh| mesh.skin.as_ref())
                .map(|skin| skin.buffer.size())
                .sum(),
            joint_palette: self
                .skin
                .as_ref()
                .map_or(0, |skin| skin.palette.uploaded_bytes()),
            joint_palette_buffer: self
                .skin
                .as_ref()
                .map_or(0, |skin| skin.palette.buffer_bytes()),
            hdr_color: u64::from(self.targets.width)
                * u64::from(self.targets.height)
                * u64::from(SAMPLE_COUNT + 1)
                * 8,
            bloom_targets: self.post.bloom_bytes(),
            particle_buffer: self.particles.bytes(),
            ..self.registry.memory()
        }
    }

    /// Uploads a mesh and gives its id.
    ///
    /// # Panics
    ///
    /// If the mesh cannot be drawn ([`MeshData::check`]): whoever reads a mesh from a file
    /// checks it first, so this is a bug.
    pub fn add_mesh(&mut self, device: &wgpu::Device, mesh: &MeshData) -> MeshId {
        if let Err(error) = mesh.check() {
            panic!("an invalid mesh was registered: {error}");
        }
        let id = self.registry.push_mesh(mesh);
        let label = format!("mesh {}", id.index());
        self.meshes
            .push(Some(GpuMesh::upload(device, &label, mesh)));
        debug_assert_eq!(self.meshes.len() - 1, id.index());
        id
    }

    pub fn add_skinned_mesh(
        &mut self,
        device: &wgpu::Device,
        mesh: &MeshData,
        weights: &[VertexSkin],
        joints: usize,
    ) -> Result<MeshId, String> {
        if self.skin.is_none() {
            return Err(
                "the adapter does not support the vertex storage and inputs required for skinning"
                    .to_owned(),
            );
        }
        mesh.check()?;
        if joints == 0
            || weights.len() != mesh.vertices.len()
            || weights
                .iter()
                .any(|vertex| vertex.joints.iter().any(|&index| index as usize >= joints))
        {
            return Err("skin weights do not match the mesh or its joint count".to_owned());
        }
        if size_of_val(weights) as u64 > device.limits().max_buffer_size {
            return Err("the skin's vertex weights exceed the adapter's buffer limit".to_owned());
        }
        let id = self
            .registry
            .push_mesh_with_skin(mesh, size_of_val(weights) as u64);
        let label = format!("skinned mesh {}", id.index());
        let mut gpu = GpuMesh::upload(device, &label, mesh);
        gpu.skin = Some(SkinVertices::upload(device, weights, joints));
        self.meshes.push(Some(gpu));
        debug_assert_eq!(self.meshes.len() - 1, id.index());
        Ok(id)
    }

    /// Frees a mesh's GPU buffers (wgpu keeps them until the GPU is done with them); `false`
    /// if the id names no registered mesh.
    pub fn remove_mesh(&mut self, id: MeshId) -> bool {
        let removed = self.registry.remove_mesh(id);
        let freed = self.meshes.get_mut(id.index()).and_then(Option::take);
        debug_assert_eq!(removed, freed.is_some());
        removed
    }

    /// Frees a material's uniform and bind group; `false` if the id names no registered
    /// material.
    pub fn remove_material(&mut self, id: MaterialId) -> bool {
        let removed = self.registry.remove_material(id);
        let freed = self.materials.get_mut(id.index()).and_then(Option::take);
        debug_assert_eq!(removed, freed.is_some());
        removed
    }

    /// Registration through the [`Registrar`] trait, for code that also runs
    /// without a GPU.
    pub fn registrar<'a>(
        &'a mut self,
        device: &'a wgpu::Device,
        queue: &'a wgpu::Queue,
    ) -> RendererRegistrar<'a> {
        RendererRegistrar {
            renderer: self,
            device,
            queue,
        }
    }

    /// The multisampled targets must have exactly the size of the output image.
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        if (width.max(1), height.max(1)) != (self.targets.width, self.targets.height) {
            self.targets = RenderTargets::new(device, width, height);
            self.post.resize(device, width, height);
        }
    }

    /// Uploads everything the frame needs: positions made relative to the render origin
    /// (the eye snapped to the meter, milestone 8), lighting, lines and text.
    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, frame: &RenderFrame) {
        profiling::scope!("prepare frame");
        self.post.prepare(queue, frame.post);
        let origin = frame.viewpoint.render_origin();
        let aspect_ratio = self.targets.width as f32 / self.targets.height as f32;
        let (lighting, sky) = (frame.lighting, frame.sky);
        let globals = GlobalsUniform {
            view_proj: frame
                .viewpoint
                .view_proj_from(origin, aspect_ratio)
                .to_cols_array_2d(),
            direction_to_sun: lighting.direction_to_sun.normalize().extend(0.0).to_array(),
            sun_color: lighting.sun_color.extend(1.0).to_array(),
            ambient_sky: lighting.ambient_sky.extend(1.0).to_array(),
            ambient_ground: lighting.ambient_ground.extend(1.0).to_array(),
            clip_to_direction: frame
                .viewpoint
                .view_proj_relative(aspect_ratio)
                .inverse()
                .to_cols_array_2d(),
            sky_zenith: sky.zenith.extend(1.0).to_array(),
            sky_horizon: sky.horizon.extend(1.0).to_array(),
            sky_below: sky.below.extend(1.0).to_array(),
            sun_glow: sky.sun_glow.extend(sky.glow_exponent).to_array(),
            eye: (frame.viewpoint.eye - origin)
                .extend(frame.viewpoint.eye.y)
                .to_array(),
            fog: [frame.fog.density, frame.fog.falloff, frame.fog.end, 0.0],
            terrain_ring: frame.terrain.ring.map_or([0.0; 4], |ring| {
                [
                    ring.center.x - origin.x,
                    ring.center.y - origin.z,
                    ring.radius,
                    ring.half_width,
                ]
            }),
            terrain_decal: frame.terrain.decal.map_or([0.0; 4], |decal| {
                [
                    decal.center.x - origin.x,
                    decal.center.y - origin.z,
                    decal.radius,
                    decal.half_width,
                ]
            }),
            terrain_decal_color: frame
                .terrain
                .decal
                .map_or([0.0; 4], |decal| decal.color.extend(decal.fill).to_array()),
            particle_view: [
                self.targets.width as f32,
                self.targets.height as f32,
                frame.emitters.len() as f32,
                frame.viewpoint.projection(aspect_ratio).y_axis.y,
            ],
            particle_limits: [MAX_SPRITE_PIXELS, 0.0, 0.0, 0.0],
        };
        self.particles.prepare(queue, origin, frame.emitters);
        queue.write_buffer(&self.globals_buffer, 0, bytemuck::bytes_of(&globals));
        if let Some(skin) = &mut self.skin {
            skin.palette.upload(device, queue, frame.joint_palettes);
        }
        self.prepare_shadows(device, queue, &frame.shadows, &globals, origin);

        // the copies of meshes: the camera moves every frame, so every origin-relative matrix
        // may change too
        self.instances.clear();
        self.instances
            .extend(frame.meshes.placements.iter().map(|placement| {
                MeshInstanceGpu::new(
                    relative_to(placement.model, origin),
                    placement.tint,
                    placement.fade,
                )
                .with_palette(placement.palette)
            }));
        self.instance_buffer
            .write(device, queue, bytemuck::cast_slice(&self.instances));
        self.draws.clear();
        for draw in frame.meshes.draws {
            self.check_draw(draw, self.instances.len());
            self.draws.push(draw.clone());
        }
        self.mipmaps = frame.mipmaps;

        let cascades = frame.shadows.casters[..self.shadow_cascades]
            .iter()
            .map(|casters| (casters.terrain_batches, casters.terrain_nodes));
        self.terrain
            .prepare(device, queue, &frame.terrain, cascades, origin);
        for draw in frame.far.draws {
            assert!(
                self.registry.material(draw.material).is_some()
                    && self
                        .meshes
                        .get(draw.mesh.index())
                        .is_some_and(Option::is_some),
                "far prop draw with an unregistered mesh or material: {draw:?}"
            );
        }
        for draw in frame.far.impostors {
            assert!(
                self.registry.has_impostor(draw.impostor),
                "impostor draw of an unregistered impostor: {draw:?}"
            );
        }
        self.far.prepare(device, queue, &frame.far, origin);
        self.lines.prepare(device, queue, frame.lines, origin);
        self.text.prepare(
            device,
            queue,
            frame.glyphs,
            self.targets.width,
            self.targets.height,
        );
    }

    /// The shadows' part of the prepare phase (milestone 12): the maps sized for the frame's
    /// cascades, the lookup's uniform, each cascade's group 0 (the frame's `globals` with its
    /// matrix), the casters' pipelines for the settings, and the mesh casters' instances.
    fn prepare_shadows(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shadows: &ShadowFrame,
        globals: &GlobalsUniform,
        origin: Vec3,
    ) {
        let settings = shadows.settings;
        self.shadow_cascades = shadows.passes();
        self.shadow_instances.clear();
        self.shadow_draws.clear();
        let uniform = shadows.uniform(origin);
        queue.write_buffer(&self.shadow_uniform, 0, bytemuck::bytes_of(&uniform));
        if self.shadow_cascades == 0 {
            return;
        }
        let (count, resolution) = (self.shadow_cascades as u32, settings.resolution);
        if (self.shadow_maps.cascades, self.shadow_maps.resolution) != (count, resolution) {
            self.shadow_maps = ShadowMaps::new(device, count, resolution);
            self.rebuild_globals_bind_groups(device);
        }
        for (cascade, pass_globals) in shadows.cascades.iter().zip(&self.cascade_globals) {
            let globals = GlobalsUniform {
                view_proj: cascade.view_proj_from(origin).to_cols_array_2d(),
                ..*globals
            };
            queue.write_buffer(&pass_globals.buffer, 0, bytemuck::bytes_of(&globals));
        }
        let state = ShadowCasterState::of(settings, self.bias_clamp_supported);
        if self
            .shadow_caster_pipelines
            .as_ref()
            .is_none_or(|(built, _)| *built != state)
        {
            let pipelines = |layout, skinned| {
                [(false, true), (false, false), (true, true), (true, false)].map(
                    |(masked, culled)| {
                        shadow_caster_pipeline(
                            device,
                            layout,
                            &self.mesh_shader,
                            state,
                            masked,
                            culled,
                            skinned,
                        )
                    },
                )
            };
            self.shadow_caster_pipelines =
                Some((state, pipelines(&self.shadow_caster_layout, false)));
            if let Some(skin) = &mut self.skin {
                skin.shadows = Some(pipelines(&skin.shadow_layout, true));
            }
        }
        self.terrain
            .ensure_shadow_pipeline(device, &self.shadow_pass_layout, state);
        for (cascade, casters) in shadows.casters[..self.shadow_cascades].iter().enumerate() {
            let first = self.shadow_instances.len() as u32;
            self.shadow_instances
                .extend(casters.meshes.placements.iter().map(|placement| {
                    MeshInstanceGpu::new(relative_to(placement.model, origin), Vec4::ZERO, 1.0)
                        .with_palette(placement.palette)
                }));
            for draw in casters.meshes.draws {
                self.check_draw(draw, casters.meshes.placements.len());
                let mut draw = draw.clone();
                draw.instances = draw.instances.start + first..draw.instances.end + first;
                self.shadow_draws.push((cascade, draw));
            }
        }
        self.shadow_instance_buffer.write(
            device,
            queue,
            bytemuck::cast_slice(&self.shadow_instances),
        );
    }

    /// The main pass's group 0 again, after the shadow maps were made anew.
    fn rebuild_globals_bind_groups(&mut self, device: &wgpu::Device) {
        let [sampler, without_mipmaps] = &self.samplers;
        let resources = |sampler| GlobalsResources {
            globals: &self.globals_buffer,
            sampler,
            shadows: &self.shadow_uniform,
            shadow_maps: &self.shadow_maps.view,
            shadow_sampler: &self.shadow_sampler,
        };
        self.globals_bind_group =
            create_globals_bind_group(device, "globals", &self.globals_layout, resources(sampler));
        self.globals_bind_group_without_mipmaps = create_globals_bind_group(
            device,
            "globals without mipmaps",
            &self.globals_layout,
            resources(without_mipmaps),
        );
    }

    /// A mesh draw's ids and range come only from registrations and the batch builder: a bad
    /// one is a bug.
    fn check_draw(&self, draw: &MeshDraw, placements: usize) {
        assert!(
            self.registry.material(draw.material).is_some(),
            "mesh draw with an unregistered material {:?}",
            draw.material
        );
        let parts = self
            .meshes
            .get(draw.mesh.index())
            .and_then(Option::as_ref)
            .map(|mesh| mesh.parts.len())
            .unwrap_or_else(|| panic!("mesh draw with an unregistered mesh {:?}", draw.mesh));
        assert!(
            (draw.part as usize) < parts,
            "mesh {:?} has {parts} parts, part {} was drawn",
            draw.mesh,
            draw.part
        );
        assert!(
            draw.instances.start <= draw.instances.end && draw.instances.end as usize <= placements,
            "mesh draw of instances {:?} out of {placements}",
            draw.instances,
        );
    }

    fn skin_for_draw(
        &self,
        vertices: &SkinVertices,
        instances: &[MeshInstanceGpu],
        draw: &MeshDraw,
    ) -> Option<&SkinPipelines> {
        self.skin.as_ref().filter(|skin| {
            instances[draw.instances.start as usize..draw.instances.end as usize]
                .iter()
                .all(|instance| skin.palette.contains(instance.palette, vertices.joints))
        })
    }

    /// Records the shadow passes (milestone 12), one per cascade of the frame: the terrain,
    /// then the opaque mesh casters, then the masked ones (a `discard` hinders a tile-based
    /// GPU's hidden surface removal, as in the main pass).
    fn record_shadow_passes(&self, encoder: &mut wgpu::CommandEncoder, counts: &mut DrawCounts) {
        let Some((_, pipelines)) = &self.shadow_caster_pipelines else {
            return;
        };
        for cascade in 0..self.shadow_cascades {
            let globals = &self.cascade_globals[cascade].bind_group;
            let timestamps = self.timer.as_ref().and_then(|timer| {
                timer.shadow_pass_timestamps(cascade == 0, cascade + 1 == self.shadow_cascades)
            });
            let mut pass = begin_pass(
                encoder,
                &self.shadow_maps.layers[cascade],
                cascade,
                timestamps,
            );
            let shadow_counts = &mut counts.shadows[cascade];
            let (draws, triangles) = self.terrain.draw_shadow(&mut pass, globals, cascade);
            shadow_counts.terrain.add(draws, triangles);
            pass.set_bind_group(0, globals, &[]);
            pass.set_vertex_buffer(1, self.shadow_instance_buffer.buffer().slice(..));
            for (index, pipeline) in pipelines.iter().enumerate() {
                let mut bound = (None, None, None);
                for (_, draw) in self
                    .shadow_draws
                    .iter()
                    .filter(|(of, draw)| *of == cascade && !draw.instances.is_empty())
                {
                    let material = self
                        .registry
                        .material(draw.material)
                        .expect("checked in prepare");
                    if shadow_caster_pipeline_index(material) != index {
                        continue;
                    }
                    let mesh = self.meshes[draw.mesh.index()]
                        .as_ref()
                        .expect("checked in prepare");
                    let skin = match &mesh.skin {
                        Some(vertices) => {
                            let Some(skin) =
                                self.skin_for_draw(vertices, &self.shadow_instances, draw)
                            else {
                                continue;
                            };
                            Some(skin)
                        }
                        None => None,
                    };
                    if bound.2 != Some(skin.is_some()) {
                        if let Some(skin) = skin {
                            let pipelines = skin.shadows.as_ref().expect(
                                "skin shadow pipelines are prepared with the regular pipelines",
                            );
                            pass.set_pipeline(&pipelines[index]);
                            pass.set_bind_group(2, &skin.palette.group, &[]);
                        } else {
                            pass.set_pipeline(pipeline);
                        }
                        bound.2 = Some(skin.is_some());
                        bound.1 = None;
                    }
                    if bound.0 != Some(draw.mesh) {
                        pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                        pass.set_index_buffer(mesh.index_buffer.slice(..), mesh.index_format);
                        if let Some(vertices) = &mesh.skin {
                            pass.set_vertex_buffer(2, vertices.buffer.slice(..));
                        }
                        bound.0 = Some(draw.mesh);
                    }
                    if bound.1 != Some(draw.material) {
                        let gpu = self.materials[draw.material.index()]
                            .as_ref()
                            .expect("checked in prepare");
                        pass.set_bind_group(1, &gpu.bind_group, &[]);
                        bound.1 = Some(draw.material);
                    }
                    let part = mesh.parts[draw.part as usize].clone();
                    let triangles = (part.end - part.start) / 3;
                    pass.draw_indexed(part, 0, draw.instances.clone());
                    let triangles = triangles * (draw.instances.end - draw.instances.start);
                    shadow_counts.meshes.add(1, triangles);
                    if skin.is_some() {
                        counts.skinned_shadows[cascade].add(1, triangles);
                    }
                }
            }
        }
    }

    /// Records the shadow passes, then the main pass resolving into `output` (the window image
    /// or an offscreen texture of the same size and format).
    pub fn render(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        output: &wgpu::TextureView,
    ) -> DrawCounts {
        profiling::scope!("record frame passes");
        let mut counts = DrawCounts::default();
        let shadows = self.shadow_cascades > 0 && self.shadow_caster_pipelines.is_some();
        if let Some(timer) = &mut self.timer {
            timer.arm(shadows, self.post.bloom_enabled());
        }
        self.record_shadow_passes(encoder, &mut counts);
        // the far props' visible slices into the frame's ranges, before the pass reads them
        self.far.copy(encoder);
        let timestamp_writes = self.timer.as_ref().and_then(GpuTimer::main_pass_timestamps);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("main pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.targets.color,
                depth_slice: None,
                // the samples are averaged into the output at the end of the pass
                resolve_target: Some(self.post.resolved()),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(CLEAR_COLOR),
                    // the samples themselves are not needed after the resolve
                    store: wgpu::StoreOp::Discard,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.targets.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(DEPTH_CLEAR),
                    // nobody reads depth after this pass (required by TRANSIENT_ATTACHMENT)
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        let globals = if self.mipmaps {
            &self.globals_bind_group
        } else {
            &self.globals_bind_group_without_mipmaps
        };

        // the terrain first: it covers most of the image, and whatever it hides fails
        // the depth test before its fragment shader runs
        let (terrain_draws, terrain_triangles) = self.terrain.draw(&mut pass, globals);
        counts.terrain.add(terrain_draws, terrain_triangles);

        // the opaque copies first, then the fading ones, then the masked ones (after every
        // opaque surface)
        for pipeline in DrawPipeline::ORDER {
            let regular = match pipeline {
                DrawPipeline::Opaque => &self.mesh_pipeline,
                DrawPipeline::Faded => &self.mesh_faded_pipeline,
                DrawPipeline::Masked => &self.mesh_masked_pipeline,
            };
            pass.set_bind_group(0, globals, &[]);
            pass.set_vertex_buffer(1, self.instance_buffer.buffer().slice(..));
            let (mut bound_mesh, mut bound_material) = (None, None);
            let mut bound_skin = None;
            for draw in self
                .draws
                .iter()
                .filter(|draw| self.pipeline_of(draw.faded, draw.material) == pipeline)
            {
                if draw.instances.is_empty() {
                    continue;
                }
                let mesh = self.meshes[draw.mesh.index()]
                    .as_ref()
                    .expect("checked in prepare");
                let skin = match &mesh.skin {
                    Some(vertices) => {
                        let Some(skin) = self.skin_for_draw(vertices, &self.instances, draw) else {
                            continue;
                        };
                        Some(skin)
                    }
                    None => None,
                };
                if bound_skin != Some(skin.is_some()) {
                    if let Some(skin) = skin {
                        pass.set_pipeline(&skin.main[pipeline as usize]);
                        pass.set_bind_group(2, &skin.palette.group, &[]);
                    } else {
                        pass.set_pipeline(regular);
                    }
                    bound_skin = Some(skin.is_some());
                    bound_material = None;
                }
                // switching buffers and bind groups has a cost: only when they change
                if bound_mesh != Some(draw.mesh) {
                    pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                    pass.set_index_buffer(mesh.index_buffer.slice(..), mesh.index_format);
                    if let Some(vertices) = &mesh.skin {
                        pass.set_vertex_buffer(2, vertices.buffer.slice(..));
                    }
                    bound_mesh = Some(draw.mesh);
                }
                if bound_material != Some(draw.material) {
                    let material = self.materials[draw.material.index()]
                        .as_ref()
                        .expect("checked in prepare");
                    pass.set_bind_group(1, &material.bind_group, &[]);
                    bound_material = Some(draw.material);
                }
                // the part's indices, once for each instance of the range: the instance
                // index starts at the range's first, so the shader reads those copies
                let part = mesh.parts[draw.part as usize].clone();
                let triangles = (part.end - part.start) / 3;
                pass.draw_indexed(part, 0, draw.instances.clone());
                let kind = match draw.kind {
                    DrawKind::Object => &mut counts.objects,
                    DrawKind::Prop => &mut counts.props,
                };
                let triangles = triangles * (draw.instances.end - draw.instances.start);
                kind.add(1, triangles);
                if skin.is_some() {
                    counts.skinned_main.add(1, triangles);
                }
            }
            self.draw_far_props(&mut pass, globals, pipeline, &mut counts.far_props);
        }
        // the impostors last: they are masked (milestone 11)
        self.draw_impostors(&mut pass, globals, &mut counts.impostors);

        // the sky where nothing opaque is: after the meshes and the terrain (it tests their
        // depth), before the lines, which write no depth and would be painted over
        let sky_triangles = self.sky.draw(&mut pass, globals);
        counts.other.add(1, sky_triangles);

        // lines read the same globals (group 0), still bound; their pipeline layout
        // has only group 0, and their shader does not use the sampler
        let particles = self.particles.draw(&mut pass, globals);
        counts
            .particles
            .add(u32::from(particles > 0), particles * 2);
        counts.other.add(self.lines.draw(&mut pass), 0);

        drop(pass);
        if self.post.bloom_enabled() {
            self.post.draw_bloom(encoder, self.timer.as_ref());
            counts.post.add(2, 2);
        }
        let timing = self
            .timer
            .as_ref()
            .and_then(GpuTimer::composition_timestamps);
        let mut compose = color_pass(encoder, output, "display composition", timing);
        self.post.compose(&mut compose);
        counts.post.add(1, 1);
        let (text_draws, text_triangles) = self.text.draw(&mut compose);
        counts.post.add(text_draws, text_triangles);
        drop(compose);
        if let Some(timer) = &self.timer {
            timer.resolve(encoder);
        }
        counts
    }

    /// The pipeline of a draw of `material` (registered: checked in prepare), fading or not.
    fn pipeline_of(&self, faded: bool, material: MaterialId) -> DrawPipeline {
        let material = self
            .registry
            .material(material)
            .expect("checked in prepare");
        DrawPipeline::of(faded, material)
    }

    /// Records the far props' draws of `pipeline`.
    fn draw_far_props(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        globals: &wgpu::BindGroup,
        pipeline: DrawPipeline,
        counts: &mut KindCounts,
    ) {
        let far = &self.far;
        let drawn = |draw: &FarDraw| self.pipeline_of(draw.faded, draw.material) == pipeline;
        if !far.draws.iter().any(drawn) {
            return;
        }
        pass.set_pipeline(match pipeline {
            DrawPipeline::Opaque => &far.opaque,
            DrawPipeline::Faded => &far.faded,
            DrawPipeline::Masked => &far.masked,
        });
        pass.set_bind_group(0, globals, &[]);
        pass.set_vertex_buffer(1, far.instances().slice(..));
        let mut bound_mesh = None;
        for (index, draw) in far.draws.iter().enumerate() {
            if !drawn(draw) || draw.instances.is_empty() {
                continue;
            }
            let mesh = self.meshes[draw.mesh.index()]
                .as_ref()
                .expect("checked in prepare");
            if bound_mesh != Some(draw.mesh) {
                pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                pass.set_index_buffer(mesh.index_buffer.slice(..), mesh.index_format);
                bound_mesh = Some(draw.mesh);
            }
            let material = self.materials[draw.material.index()]
                .as_ref()
                .expect("checked in prepare");
            pass.set_bind_group(1, &material.bind_group, &[]);
            pass.set_bind_group(2, &far.uniform_bind_group, &[index as u32 * far.stride]);
            let part = mesh.parts[draw.part as usize].clone();
            let triangles = (part.end - part.start) / 3;
            pass.draw_indexed(part, 0, draw.instances.clone());
            counts.add(1, triangles * (draw.instances.end - draw.instances.start));
        }
    }

    /// Records the impostors' draws: one quad (6 vertices) per copy, from the far instances.
    fn draw_impostors(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        globals: &wgpu::BindGroup,
        counts: &mut KindCounts,
    ) {
        let far = &self.far;
        if far.impostors.iter().all(|draw| draw.instances.is_empty()) {
            return;
        }
        pass.set_pipeline(&self.impostor_pipeline);
        pass.set_bind_group(0, globals, &[]);
        pass.set_vertex_buffer(0, far.instances().slice(..));
        // their uniforms follow the far props' draws'
        let first = far.draws.len();
        for (index, draw) in far.impostors.iter().enumerate() {
            if draw.instances.is_empty() {
                continue;
            }
            let impostor = self.impostors[draw.impostor.index()]
                .as_ref()
                .expect("checked in prepare");
            pass.set_bind_group(1, &impostor.bind_group, &[]);
            pass.set_bind_group(
                2,
                &far.uniform_bind_group,
                &[(first + index) as u32 * far.stride],
            );
            pass.draw(0..6, draw.instances.clone());
            counts.add(1, 2 * (draw.instances.end - draw.instances.start));
        }
    }

    /// Call right after the frame's commands were submitted.
    pub fn submitted(&mut self) {
        if let Some(timer) = &mut self.timer {
            timer.submitted();
        }
    }

    /// The latest measured GPU times of a frame (its passes', and the shadow passes'). Never
    /// waits for the GPU.
    pub fn gpu_time(&mut self, device: &wgpu::Device) -> Option<GpuTimes> {
        let timer = self.timer.as_mut()?;
        // runs the callbacks of finished mappings, without blocking
        if let Err(error) = device.poll(wgpu::PollType::Poll) {
            log::warn!("polling the device failed: {error}");
        }
        timer.collect()
    }

    /// Waits until the GPU has run everything submitted, then gives the GPU time of the last
    /// frame recorded, if it was measured (the stress scene, milestone 10: it waits after
    /// every frame, so each frame's time is its own).
    pub fn wait_for_last_frame(&mut self, device: &wgpu::Device) -> Option<GpuTimes> {
        if let Err(error) = device.poll(wgpu::PollType::wait_indefinitely()) {
            log::warn!("waiting for the device failed: {error}");
        }
        let timer = self.timer.as_mut()?;
        timer.collect();
        timer.last_frame()
    }
}

/// Which of the mesh casters' pipelines draws a material (milestone 12): opaque ones with no
/// fragment stage, masked ones through `fs_shadow_masked` (the plain alpha test); a
/// single-sided material culls its back faces as in the main view (D4 (1)), a double-sided one
/// culls nothing. In the order drawn: the opaque ones first.
pub fn shadow_caster_pipeline_index(material: &Material) -> usize {
    usize::from(material.alpha.is_masked()) * 2 + usize::from(material.double_sided)
}

/// A mesh casters' pipeline (milestone 12): `vs_main` with the cascade's matrix, depth only,
/// single-sampled, with the bias of `state`; `masked` adds the alpha test, `culled` culls back
/// faces.
fn shadow_caster_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    state: ShadowCasterState,
    masked: bool,
    culled: bool,
    skinned: bool,
) -> wgpu::RenderPipeline {
    let (entry, buffers) = mesh_vertex_layout(
        if skinned { "vs_skin" } else { "vs_main" },
        MeshInstanceGpu::LAYOUT,
    );
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(match (masked, culled) {
            (false, true) => "mesh shadow pipeline",
            (false, false) => "double-sided mesh shadow pipeline",
            (true, true) => "masked mesh shadow pipeline",
            (true, false) => "double-sided masked mesh shadow pipeline",
        }),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(entry),
            buffers: &buffers,
            compilation_options: Default::default(),
        },
        // depth only: an opaque caster needs no fragment stage at all
        fragment: masked.then(|| wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_shadow_masked"),
            compilation_options: Default::default(),
            targets: &[],
        }),
        primitive: wgpu::PrimitiveState {
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: culled.then_some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(state.depth_stencil()),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

/// The impostors' pipeline (milestone 11): `vs_impostor` over far records alone (no mesh: the
/// quad's corners come from the vertex index), `fs_impostor` writing its sample mask; no
/// culling (the quad always faces the camera), depth tested and written like a mesh.
fn impostor_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    color_format: wgpu::TextureFormat,
    layouts: &[&wgpu::BindGroupLayout; 3],
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("impostor pipeline layout"),
        bind_group_layouts: &layouts.map(Some),
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("impostor pipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_impostor"),
            buffers: &[Some(FarPropInstance::LAYOUT)],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_impostor"),
            compilation_options: Default::default(),
            targets: &[Some(color_format.into())],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Greater),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: SAMPLE_COUNT,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

/// What a mesh-like pipeline is made of: the mesh shader's entries, the instances' layout,
/// the bind groups' layout.
struct MeshPipeline<'a> {
    label: &'a str,
    layout: &'a wgpu::PipelineLayout,
    shader: &'a wgpu::ShaderModule,
    vertex: &'a str,
    instances: wgpu::VertexBufferLayout<'static>,
    fragment: &'a str,
    color_format: wgpu::TextureFormat,
}

/// A pipeline drawing lit meshes, instanced: the mesh's vertices in slot 0, `instances` in
/// slot 1 (milestone 9's copies, milestone 10's far props).
fn mesh_like_pipeline(device: &wgpu::Device, pipeline: MeshPipeline) -> wgpu::RenderPipeline {
    let (entry, buffers) = mesh_vertex_layout(pipeline.vertex, pipeline.instances);
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(pipeline.label),
        layout: Some(pipeline.layout),
        vertex: wgpu::VertexState {
            module: pipeline.shader,
            entry_point: Some(entry),
            // slot 0 steps per vertex (the mesh), slot 1 per instance (each copy)
            buffers: &buffers,
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: pipeline.shader,
            entry_point: Some(pipeline.fragment),
            compilation_options: Default::default(),
            targets: &[Some(pipeline.color_format.into())],
        }),
        primitive: wgpu::PrimitiveState {
            front_face: wgpu::FrontFace::Ccw,
            // skip triangles facing away from the camera: on a closed mesh they are always
            // hidden, so this halves the pixel work for free. The masked pipeline keeps them
            // (milestone 11): a double-sided material shows its back faces, and the shader
            // leaves out a single-sided one's
            cull_mode: (pipeline.fragment != "fs_masked").then_some(wgpu::Face::Back),
            ..Default::default()
        },
        // Depth test: each sample remembers the depth of the closest thing drawn so far; a
        // new fragment is kept only if it is closer. Reversed-Z: closer means a *bigger*
        // depth, hence `Greater`.
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Greater),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        // every pipeline used in a pass must match its sample count
        multisample: wgpu::MultisampleState {
            count: SAMPLE_COUNT,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

fn mesh_vertex_layout<'a>(
    entry: &'a str,
    instances: wgpu::VertexBufferLayout<'static>,
) -> (&'a str, [Option<wgpu::VertexBufferLayout<'static>>; 3]) {
    (
        entry,
        [
            Some(Vertex::LAYOUT),
            Some(instances),
            (entry == "vs_skin").then_some(VertexSkin::LAYOUT),
        ],
    )
}

/// A uniform buffer holding one `T`, seen by both shader stages.
pub(super) fn uniform_entry<T>(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            // lets wgpu check the buffer size once here instead of at every draw
            min_binding_size: wgpu::BufferSize::new(size_of::<T>() as u64),
        },
        count: None,
    }
}

pub(super) fn uniform_buffer<T>(device: &wgpu::Device, label: &str) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size_of::<T>() as u64,
        // COPY_DST: we update it from the CPU with `queue.write_buffer`
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Group 0 of the main pass: the per-frame globals (binding 0), the texture sampler (its
/// binding 1) and the shadows' lookup (bindings 2 to 4, milestone 12). Every main pass pipeline
/// shares it; the lines and the sky use neither the sampler nor the shadows.
fn globals_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let [shadows, shadow_maps, shadow_sampler] = main_layout_entries();
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("globals layout"),
        entries: &[
            uniform_entry::<GlobalsUniform>(0),
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                // a sampler that blends texels (linear filtering)
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            shadows,
            shadow_maps,
            shadow_sampler,
        ],
    })
}

/// Group 1: a material's base color texture (binding 0) and uniform (binding 1).
fn material_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("material layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    // floats that may be filtered (blended)
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            uniform_entry::<MaterialUniform>(1),
        ],
    })
}

/// The sampler of every texture. With `mipmaps` off it reads level 0 only and
/// without anisotropic filtering (which would still average several texels and
/// partly hide the shimmering the debug toggle is meant to show).
fn texture_sampler(
    device: &wgpu::Device,
    label: &str,
    anisotropy: u16,
    mipmaps: bool,
) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some(label),
        // tile the texture outside 0..1 (a UV scale above 1 repeats it)
        address_mode_u: wgpu::AddressMode::Repeat,
        address_mode_v: wgpu::AddressMode::Repeat,
        address_mode_w: wgpu::AddressMode::Repeat,
        // blend the 4 nearest texels, and the two nearest mip levels (trilinear);
        // anisotropic filtering above 1 requires all three to be linear
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        lod_max_clamp: if mipmaps { 32.0 } else { 0.0 },
        anisotropy_clamp: if mipmaps { anisotropy.clamp(1, 16) } else { 1 },
        ..Default::default()
    })
}

/// What the main pass's group 0 binds.
struct GlobalsResources<'a> {
    globals: &'a wgpu::Buffer,
    sampler: &'a wgpu::Sampler,
    shadows: &'a wgpu::Buffer,
    shadow_maps: &'a wgpu::TextureView,
    shadow_sampler: &'a wgpu::Sampler,
}

fn create_globals_bind_group(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    resources: GlobalsResources,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: resources.globals.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(resources.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: resources.shadows.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(resources.shadow_maps),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(resources.shadow_sampler),
            },
        ],
    })
}

/// A material's bind group. Its own function because streaming mips (milestone 7)
/// recreates textures, and every material using one must be bound again.
fn material_bind_group(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    texture: &wgpu::TextureView,
    uniform: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(texture),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: uniform.as_entire_binding(),
            },
        ],
    })
}

/// The renderer seen as a [`Registrar`]: registers and uploads.
pub struct RendererRegistrar<'a> {
    renderer: &'a mut Renderer,
    device: &'a wgpu::Device,
    queue: &'a wgpu::Queue,
}

impl Registrar for RendererRegistrar<'_> {
    fn add_texture(&mut self, texture: &TextureData) -> TextureId {
        self.renderer.add_texture(self.device, self.queue, texture)
    }

    fn add_material(&mut self, material: Material) -> MaterialId {
        self.renderer.add_material(self.device, material)
    }

    fn add_mesh(&mut self, mesh: &MeshData) -> MeshId {
        self.renderer.add_mesh(self.device, mesh)
    }

    fn add_terrain_layers(&mut self, layers: &LayerArray) -> TerrainLayersId {
        self.renderer
            .add_terrain_layers(self.device, self.queue, layers)
    }

    fn add_terrain_horizon(
        &mut self,
        horizon: &TerrainSourceData,
        layers: TerrainLayersId,
    ) -> TerrainHorizonId {
        self.renderer
            .add_terrain_horizon(self.device, self.queue, horizon, layers)
    }

    fn add_terrain_cell(
        &mut self,
        cell: &TerrainSourceData,
        layers: TerrainLayersId,
    ) -> TerrainCellId {
        self.renderer
            .add_terrain_cell(self.device, self.queue, cell, layers)
    }

    fn remove_terrain_cell(&mut self, id: TerrainCellId) -> bool {
        self.renderer.remove_terrain_cell(id)
    }

    fn remove_mesh(&mut self, id: MeshId) -> bool {
        self.renderer.remove_mesh(id)
    }

    fn remove_material(&mut self, id: MaterialId) -> bool {
        self.renderer.remove_material(id)
    }

    fn remove_texture(&mut self, id: TextureId) -> bool {
        self.renderer.remove_texture(id)
    }

    fn add_far_records(&mut self, records: &[FarPropInstance]) -> FarRecordsId {
        self.renderer.add_far_records(self.device, records)
    }

    fn add_impostor(&mut self, impostor: &ImpostorData) -> ImpostorId {
        self.renderer
            .add_impostor(self.device, self.queue, impostor)
    }

    fn remove_impostor(&mut self, id: ImpostorId) -> bool {
        self.renderer.remove_impostor(id)
    }
}

/// Checks that a WGSL struct and its Rust twin have the same size and the same
/// byte offset for every field. A mismatch would not crash: the shader would
/// silently read garbage (for example a light color as a matrix row).
#[cfg(test)]
pub fn assert_layout_matches(
    shader_name: &str,
    shader_source: &str,
    wgsl_struct: &str,
    rust_size: usize,
    rust_offsets: &[(&str, usize)],
) {
    let module = naga::front::wgsl::parse_str(shader_source)
        .unwrap_or_else(|error| panic!("{shader_name} does not parse: {error}"));
    let (members, span) = module
        .types
        .iter()
        .find_map(|(_, ty)| match (&ty.name, &ty.inner) {
            (Some(name), naga::TypeInner::Struct { members, span }) if name == wgsl_struct => {
                Some((members, *span))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("struct {wgsl_struct} not found in {shader_name}"));

    assert_eq!(
        span as usize, rust_size,
        "{shader_name} {wgsl_struct}: size differs between WGSL and Rust"
    );
    assert_eq!(
        members.len(),
        rust_offsets.len(),
        "{shader_name} {wgsl_struct}: field count differs"
    );
    for (member, &(rust_name, rust_offset)) in members.iter().zip(rust_offsets) {
        assert_eq!(
            member.name.as_deref(),
            Some(rust_name),
            "{shader_name} {wgsl_struct}: field order differs"
        );
        assert_eq!(
            member.offset as usize, rust_offset,
            "{shader_name} {wgsl_struct}.{rust_name}: offset differs"
        );
    }
}

/// Checks that the vertex buffer attributes declared in Rust (location and format)
/// match the `@location` inputs of the shader's vertex entry point. A mismatch
/// (for example `Uint32` sent where the shader reads a `vec3<f32>`) would only be
/// caught when the pipeline is created, on a GPU.
#[cfg(test)]
pub fn assert_vertex_inputs_match(
    shader_name: &str,
    shader_source: &str,
    entry_point: &str,
    attributes: &[wgpu::VertexAttribute],
) {
    let module = naga::front::wgsl::parse_str(shader_source)
        .unwrap_or_else(|error| panic!("{shader_name} does not parse: {error}"));
    let function = &module
        .entry_points
        .iter()
        .find(|entry| entry.name == entry_point)
        .unwrap_or_else(|| panic!("entry point {entry_point} not found in {shader_name}"))
        .function;

    // every (location, type) input, whether a plain argument or a struct member
    let mut inputs = Vec::new();
    for argument in &function.arguments {
        match (&argument.binding, &module.types[argument.ty].inner) {
            (Some(naga::Binding::Location { location, .. }), _) => {
                inputs.push((*location, argument.ty));
            }
            (None, naga::TypeInner::Struct { members, .. }) => {
                for member in members {
                    if let Some(naga::Binding::Location { location, .. }) = member.binding {
                        inputs.push((location, member.ty));
                    }
                }
            }
            _ => {} // a builtin such as the vertex index
        }
    }
    inputs.sort_by_key(|&(location, _)| location);

    let mut declared: Vec<_> = attributes
        .iter()
        .map(|attribute| (attribute.shader_location, attribute.format))
        .collect();
    declared.sort_by_key(|&(location, _)| location);

    let found: Vec<_> = inputs
        .iter()
        .map(|&(location, ty)| (location, wgsl_vertex_format(&module.types[ty].inner)))
        .collect();
    let expected: Vec<_> = declared
        .iter()
        .map(|&(location, format)| (location, Some(format)))
        .collect();
    assert_eq!(
        found, expected,
        "{shader_name} {entry_point}: shader inputs differ from the Rust vertex attributes"
    );
}

/// The vertex format that feeds a WGSL input type (only the ones we use).
#[cfg(test)]
fn wgsl_vertex_format(inner: &naga::TypeInner) -> Option<wgpu::VertexFormat> {
    use naga::{Scalar, TypeInner, VectorSize};
    match *inner {
        TypeInner::Scalar(Scalar::F32) => Some(wgpu::VertexFormat::Float32),
        TypeInner::Scalar(Scalar::U32) => Some(wgpu::VertexFormat::Uint32),
        TypeInner::Vector {
            size: VectorSize::Bi,
            scalar: Scalar::U32,
        } => Some(wgpu::VertexFormat::Uint32x2),
        TypeInner::Vector {
            size: VectorSize::Quad,
            scalar: Scalar::U32,
        } => Some(wgpu::VertexFormat::Uint32x4),
        TypeInner::Vector {
            size,
            scalar: Scalar::F32,
        } => Some(match size {
            VectorSize::Bi => wgpu::VertexFormat::Float32x2,
            VectorSize::Tri => wgpu::VertexFormat::Float32x3,
            VectorSize::Quad => wgpu::VertexFormat::Float32x4,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use super::*;
    use crate::render::lines::LINE_SHADER;
    use crate::render::text::{ScreenUniform, TEXT_SHADER};

    /// The globals every 3D pipeline binds, defined once in common.wgsl (milestone 8).
    #[test]
    fn globals_layout_matches_wgsl() {
        assert_layout_matches(
            "common.wgsl",
            COMMON_SHADER,
            "Globals",
            size_of::<GlobalsUniform>(),
            &[
                ("view_proj", offset_of!(GlobalsUniform, view_proj)),
                (
                    "direction_to_sun",
                    offset_of!(GlobalsUniform, direction_to_sun),
                ),
                ("sun_color", offset_of!(GlobalsUniform, sun_color)),
                ("ambient_sky", offset_of!(GlobalsUniform, ambient_sky)),
                ("ambient_ground", offset_of!(GlobalsUniform, ambient_ground)),
                (
                    "clip_to_direction",
                    offset_of!(GlobalsUniform, clip_to_direction),
                ),
                ("sky_zenith", offset_of!(GlobalsUniform, sky_zenith)),
                ("sky_horizon", offset_of!(GlobalsUniform, sky_horizon)),
                ("sky_below", offset_of!(GlobalsUniform, sky_below)),
                ("sun_glow", offset_of!(GlobalsUniform, sun_glow)),
                ("eye", offset_of!(GlobalsUniform, eye)),
                ("fog", offset_of!(GlobalsUniform, fog)),
                ("terrain_ring", offset_of!(GlobalsUniform, terrain_ring)),
                ("terrain_decal", offset_of!(GlobalsUniform, terrain_decal)),
                (
                    "terrain_decal_color",
                    offset_of!(GlobalsUniform, terrain_decal_color),
                ),
                ("particle_view", offset_of!(GlobalsUniform, particle_view)),
                (
                    "particle_limits",
                    offset_of!(GlobalsUniform, particle_limits),
                ),
            ],
        );
        // every 3D shader starts with it
        for (name, shader) in [
            ("mesh.wgsl", MESH_SHADER),
            ("line.wgsl", LINE_SHADER),
            ("terrain.wgsl", super::super::gpu_terrain::TERRAIN_SHADER),
            ("sky.wgsl", super::super::gpu_sky::SKY_SHADER),
        ] {
            assert!(shader.starts_with(COMMON_SHADER), "{name}");
        }
    }

    /// `[check: coverage mask tests]` (milestone 11, scope item 3): a draw's pipeline follows
    /// its material: masked ones by the masked pipeline whatever their fade, after the fading
    /// ones, after the opaque ones.
    #[test]
    fn a_draws_pipeline_follows_its_material_and_masked_draws_come_last() {
        use crate::render::AlphaMode;

        let opaque = Material {
            base_color: None,
            tint: Vec3::ONE,
            uv_scale: glam::Vec2::ONE,
            alpha: AlphaMode::Opaque,
            alpha_factor: 1.0,
            double_sided: false,
        };
        let masked = Material {
            alpha: AlphaMode::Mask { cutoff: 0.5 },
            ..opaque
        };
        let double_sided = Material {
            double_sided: true,
            ..opaque
        };
        assert_eq!(DrawPipeline::of(false, &opaque), DrawPipeline::Opaque);
        assert_eq!(DrawPipeline::of(true, &opaque), DrawPipeline::Faded);
        assert_eq!(DrawPipeline::of(false, &masked), DrawPipeline::Masked);
        assert_eq!(DrawPipeline::of(true, &masked), DrawPipeline::Masked);
        // milestone 11: a double-sided opaque material too (no culling there)
        assert_eq!(DrawPipeline::of(false, &double_sided), DrawPipeline::Masked);
        assert_eq!(
            DrawPipeline::ORDER,
            [
                DrawPipeline::Opaque,
                DrawPipeline::Faded,
                DrawPipeline::Masked
            ]
        );
    }

    /// `[check: shader and layout tests]` (milestone 12): the shadows' lookup uniform, in
    /// common.wgsl, matches its Rust twin.
    #[test]
    fn shadow_layout_matches_wgsl() {
        assert_layout_matches(
            "common.wgsl",
            COMMON_SHADER,
            "Shadows",
            size_of::<ShadowUniform>(),
            &[
                ("cascades", offset_of!(ShadowUniform, cascades)),
                ("texels", offset_of!(ShadowUniform, texels)),
                ("counts", offset_of!(ShadowUniform, counts)),
                ("reach", offset_of!(ShadowUniform, reach)),
            ],
        );
    }

    /// `[check: shadow overlay and key tests]` (milestone 12): `K` and `--cascade-tint` reach the
    /// lookup's uniform; a frame without cascades (`--no-shadows`) records no shadow pass and
    /// reads no shadow (its draws are counted by `acceptance_objects_cast_shadows_on_the_ground`).
    #[test]
    fn the_cascade_tint_and_no_shadows_reach_the_frames_data() {
        use crate::render::shadow::{DepthBias, ShadowSettings, ShadowView, fit_cascades};
        let settings = ShadowSettings {
            cascades: 3,
            resolution: 2048,
            split_lambda: 0.75,
            filter_size: 5,
            blend_share: 0.1,
            normal_offset: 0.6,
            depth_bias: DepthBias {
                constant: 0,
                slope_scale: 1.5,
                clamp: 0.002,
            },
            reach: None,
            fade_share: 0.1,
            stable: true,
        };
        let viewpoint = super::super::Viewpoint {
            eye: Vec3::new(9.0, 3.0, 25.0),
            forward: Vec3::new(0.2, -0.4, -0.9).normalize(),
            vertical_fov: 45_f32.to_radians(),
        };
        let mut cascades = Vec::new();
        fit_cascades(
            &ShadowView {
                viewpoint,
                aspect_ratio: 16.0 / 9.0,
                direction_to_sun: Vec3::new(0.5, 1.0, 0.35).normalize(),
                reach: 200.0,
                highest_shadow_caster: 40.0,
            },
            &settings,
            &mut cascades,
        );
        fn frame<'a>(
            settings: &'a ShadowSettings,
            cascades: &'a [Cascade],
            tint: bool,
        ) -> ShadowFrame<'a> {
            ShadowFrame {
                settings,
                cascades,
                casters: Default::default(),
                fade_start: 180.0,
                reach: 200.0,
                tint,
            }
        }
        let origin = viewpoint.render_origin();
        let tinted = frame(&settings, &cascades, true);
        assert_eq!(tinted.passes(), 3);
        assert_eq!(tinted.uniform(origin).counts, [3, 5, 2048, 1]);
        assert_eq!(
            frame(&settings, &cascades, false).uniform(origin).counts[3],
            0
        );
        let none = frame(&settings, &[], true);
        assert_eq!(none.passes(), 0);
        assert_eq!(none.uniform(origin), ShadowUniform::none());
        assert_eq!(
            none.uniform(origin).counts[0],
            0,
            "the lookup reads nothing"
        );
    }

    /// Milestone 12: a material's casters' pipeline: opaque ones first, with no fragment stage;
    /// a single-sided material culls its back faces (D4 (1)), a double-sided one nothing.
    #[test]
    fn a_casters_pipeline_follows_its_material() {
        use crate::render::AlphaMode;

        let opaque = Material {
            base_color: None,
            tint: Vec3::ONE,
            uv_scale: glam::Vec2::ONE,
            alpha: AlphaMode::Opaque,
            alpha_factor: 1.0,
            double_sided: false,
        };
        let masked = Material {
            alpha: AlphaMode::Mask { cutoff: 0.5 },
            ..opaque
        };
        let both = |material: Material| Material {
            double_sided: true,
            ..material
        };
        // opaque culled, opaque double-sided, masked culled, masked double-sided: the order of
        // `shadow_caster_pipeline`'s list
        assert_eq!(shadow_caster_pipeline_index(&opaque), 0);
        assert_eq!(shadow_caster_pipeline_index(&both(opaque)), 1);
        assert_eq!(shadow_caster_pipeline_index(&masked), 2);
        assert_eq!(shadow_caster_pipeline_index(&both(masked)), 3);
    }

    #[test]
    fn material_layout_matches_wgsl() {
        assert_layout_matches(
            "mesh.wgsl",
            MESH_SHADER,
            "Material",
            size_of::<MaterialUniform>(),
            &[
                ("tint", offset_of!(MaterialUniform, tint)),
                ("uv_scale", offset_of!(MaterialUniform, uv_scale)),
                ("alpha_cutoff", offset_of!(MaterialUniform, alpha_cutoff)),
                ("double_sided", offset_of!(MaterialUniform, double_sided)),
            ],
        );
    }

    #[test]
    fn text_screen_layout_matches_wgsl() {
        assert_layout_matches(
            "text.wgsl",
            TEXT_SHADER,
            "Screen",
            size_of::<ScreenUniform>(),
            &[
                ("size", offset_of!(ScreenUniform, size)),
                ("unused", offset_of!(ScreenUniform, unused)),
            ],
        );
    }

    /// The vertex (locations 0 to 2) and the instance (3 to 6, milestone 9) together are
    /// every input of the mesh shader's vertex stage.
    #[test]
    fn mesh_vertex_and_instance_match_the_shader_inputs() {
        let attributes: Vec<wgpu::VertexAttribute> = Vertex::LAYOUT
            .attributes
            .iter()
            .chain(MeshInstanceGpu::LAYOUT.attributes)
            .copied()
            .collect();
        assert_vertex_inputs_match("mesh.wgsl", MESH_SHADER, "vs_main", &attributes);
    }
}
