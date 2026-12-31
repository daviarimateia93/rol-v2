//! One rendering session: the scene, its cameras, the debug overlays and the
//! renderer, driven frame by frame. The window and the offscreen renderer
//! (verification mode, acceptance tests) both use it, so they draw exactly the
//! same thing; they only differ in where the image goes and where time comes from.
//!
//! The phases of a frame (docs/CONVENTIONS.md, section 7.1, rule 3), in order:
//! 1. **input**: applied to the cameras and the cursor by the caller (the window);
//! 2. **update**: [`Session::update`] advances the world by the frame's time: the
//!    simulation in fixed ticks (`super::fixed_step`), then the cells of ground around the
//!    character change (streaming, milestone 7), then the character is placed between its
//!    last two states, the chase camera follows it, and the ground under the cursor is
//!    found;
//! 3. **extract**: [`Session::render`] builds the frame's plain render data (a
//!    `RenderFrame`) from the scene, the cameras and the debug tools;
//! 4. **prepare**: the renderer uploads it to the GPU;
//! 5. **record**: the renderer records the main pass; the caller submits it
//!    and presents (or reads the image back).
//!
//! Before the first frame, [`Session::new`] loads the scene's textures from disk, reads the
//! cooked region's manifest and horizon map (milestones 8 and 9: without them the start
//! fails, naming the file and `cargo xtask cook`) and loads the ring of cells around the
//! spawn point, waiting
//! for them: the only time the window's frame thread may wait for the disk
//! (docs/CONVENTIONS.md, section 9). From then on the cells stream around the character
//! (`super::streaming`): the update places the finished cells in the ground (a few per
//! frame) and takes the dropped ones out; the prepare uploads and frees their GPU data; the
//! extract selects the terrain's nodes (`scene::lod`, milestone 8): the loaded cells near
//! the character, the horizon map beyond them, each at its level of detail.
//!
//! **Shadows** (milestone 12): every frame the extract fits the sun's cascades to the view
//! (`render::shadow`), selects each cascade's terrain with the main view's LOD center and
//! gathers what casts into each; the renderer draws them in shadow passes before the main pass.
//!
//! **Mouse picking**: every frame the ray from the eye through the cursor's pixel
//! (`Viewpoint::ray_through_pixel`, the inverse of the projection) is cast against the
//! ground (`rol_world`'s raycast); the hit is marked with debug lines and shown in the
//! overlay, and a click sends the character there ([`Session::walk_to`]).

use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{Mat4, Vec2, Vec3, Vec4};
use rol_world::{CellLookup, LoadedCells, RangePyramid};

use super::assets::{cooked_root, load_layers, load_texture, or_fallback, register_materials};
use super::character_assets::load_characters;
use super::cli::{EffectPreview, WorldOptions};
use super::click::{ClickTarget, pick_target};
use super::cooked::{COOK_COMMAND, REGION, read_horizon_map, read_manifest};
use super::fixed_step::FixedStep;
use super::online::Online;
use super::props::CookedFiles;
use super::streaming::{
    CookedCells, LOADER_THREADS, Streamer, StreamingReport, StreamingSettings, ThreadedLoader,
};
use crate::debug::stats::{
    CellStats, FarOverlay, FrameReport, FrameTimes, PropOverlay, ShadowOverlay, write_overlay,
};
use crate::debug::{DebugLines, DebugText};
use crate::render::GlyphInstance;
use crate::render::MeshInstance;
use crate::render::shadow::{
    Cascade, MAX_CASCADES, ShadowUniform, ShadowView, fit_cascades, sun_at_elevation,
};
use crate::render::{
    DrawCounts, FarPropInstance, GpuContext, GpuTimes, MemoryUsage, MeshId, Registrar, RenderFrame,
    Renderer, ShadowCasters, ShadowFrame, TerrainFrame, TerrainHorizonId, TextureFiltering,
};
use crate::scene::animated_actors::{ActorVisualInput, AnimatedActors, Crowd, Look, VisualTime};
use crate::scene::batch::MeshBatchBuilder;
use crate::scene::character::draw_walk_debug;
use crate::scene::character_study::CharacterStudy;
use crate::scene::effects::{
    CROWD_EFFECT_AUDIENCE, CROWD_EFFECT_COUNT, CROWD_EFFECT_PERIOD, EffectCatalog, EffectStats,
    Effects, crowd_anchors, seed_crowd_effects,
};
use crate::scene::far_props::{FarKind, FarStats, FixedImpostor};
use crate::scene::lod::{Frustum, LEVELS, LodSettings, LodSources, TerrainLod};
use crate::scene::props::{
    PropKindDrawn, PropStats, PropView, ShadowCasterView, ShadowCasting, pixels_per_meter,
    with_impostor_distance,
};
use crate::scene::shadows::{shadow_reach, smallest};
use crate::scene::terrain::{
    MARKER_COLOR, draw_area_of_interest, draw_cell_outlines, draw_ground_marker, horizon_source,
};
use crate::scene::{
    Cameras, OfflineCharacter, SHADOW_REACH_WITHOUT_IMPOSTORS, Scene, TerrainDescription, ViewMode,
};
use crate::ui::{
    draw_combat_feedback, draw_player, draw_target, player_panel_contains, target_panel_contains,
};

/// Debug text color, linear RGB.
pub const TEXT_COLOR: Vec3 = Vec3::ONE;
/// The dark rectangle behind the debug text, linear RGB: keeps it readable over the
/// terrain.
pub const TEXT_BACKDROP_COLOR: Vec3 = Vec3::new(0.008, 0.009, 0.012);
/// How far the backdrop reaches beyond the text, in font pixels.
const TEXT_BACKDROP_PADDING: u32 = 2;
/// Distance of the overlay from the top-left corner, in font pixels.
pub const TEXT_MARGIN: u32 = 4;
/// Texture filtering (milestone 4, D6): 16x anisotropic filtering, the usual choice
/// on desktop GPUs. The seed of a graphics quality setting.
pub const TEXTURE_FILTERING: TextureFiltering = TextureFiltering { anisotropy: 16 };

/// A prop drawn alone at a fixed place (acceptance tests' setup): the kind as registered alone,
/// where, its level forced, the share of each pixel it covers and, with an impostor, the
/// cross-fade's amount (milestone 11).
struct FixedShown {
    drawn: PropKindDrawn,
    model: Mat4,
    level: u32,
    fade: f32,
    impostor: Option<f32>,
}

pub struct Session {
    pub post: crate::render::PostSettings,
    effects: Effects,
    catalog: EffectCatalog,
    preview: Option<EffectPreview>,
    preview_center: Option<Vec2>,
    aiming: bool,
    bag_open: bool,
    character_open: bool,
    skill_book_open: bool,
    preview_cycle: Option<u64>,
    effect_crowd: Option<[Vec3; CROWD_EFFECT_COUNT]>,
    effect_crowd_cycle: Option<u64>,
    cast_particles: bool,
    renderer: Renderer,
    pub scene: Scene,
    pub cameras: Cameras,
    /// Debug setting (`M` in the window): `false` turns mipmaps off.
    pub mipmaps: bool,
    /// Debug setting (`G` in the window): outline the ground too steep to walk on near the
    /// character.
    pub show_unwalkable: bool,
    /// Debug setting (`C` in the window): outline the cells near the character, by state.
    pub show_cells: bool,
    /// `I` (milestone 14): the area of interest drawn around the own character, online.
    pub show_interest: bool,
    /// Debug setting (`L` in the window): tint the terrain and the props by level of detail.
    pub show_lod: bool,
    /// Whether the region's props are drawn (`--no-props` in captures: the bare terrain).
    pub show_props: bool,
    /// Whether the sun casts shadows (`--no-shadows` in captures: none, and no shadow pass).
    pub show_shadows: bool,
    /// Debug setting (`K` in the window): tint the receivers by the shadow cascade they read.
    pub show_cascades: bool,
    /// The frame's shadow cascades and each one's terrain selection (milestone 12), in memory
    /// kept between frames.
    cascades: Vec<Cascade>,
    shadow_lods: Vec<TerrainLod>,
    /// Each cascade's box, for culling, and the mesh copies casting into it (D5 (b)).
    cascade_frusta: Vec<Frustum>,
    shadow_caster_batches: Vec<MeshBatchBuilder>,
    /// The region's highest ground (the horizon map's), for the cascades' stretch toward the sun.
    highest_ground: f32,
    /// The smallest impostor distance of a prop kind with an impostor, and its name (D1).
    impostor_reach: Option<(f32, String)>,
    /// A shadow reach asked for on the command line (`--shadow-reach`).
    reach_asked: Option<f32>,
    /// The reach asked for when the last warning was logged, so it is logged once.
    reach_warned: Option<f32>,
    /// What the last frame's lookup read (the renderer's uniform, built the same way): the
    /// acceptance tests' CPU twins read it.
    shadow_uniform: ShadowUniform,
    /// Streams the region's cells around the character.
    streamer: Streamer<ThreadedLoader>,
    /// The horizon map, registered, and its min/max pyramid (milestone 8).
    horizon: TerrainHorizonId,
    horizon_pyramid: RangePyramid,
    /// The terrain's level of detail: the frame's nodes, selected in the same memory every
    /// frame.
    lod: TerrainLod,
    /// Real time not simulated yet (the fixed step of the simulation).
    fixed_step: FixedStep,
    /// Real time since the start, in whole nanoseconds.
    elapsed: Duration,
    /// The frame's copies of meshes grouped into instanced draws: the scene's objects, the
    /// character and the props, rebuilt every frame in the same memory.
    meshes: MeshBatchBuilder,
    projectile_instances: Vec<crate::render::MeshInstance>,
    projectile_counts: crate::scene::projectiles::ProjectileCounts,
    /// What the props' selection did last frame, shown in the overlay (the statistics shown
    /// are the latest known).
    prop_stats: PropStats,
    /// The region's far props, registered (milestone 10), and the frame's selection of them:
    /// the props the near path handed over, what was drawn.
    far_kinds: Vec<FarKind>,
    /// The frame's selection of props, near and far (milestone 10).
    pub props: super::far_props::PropSelection,
    far_stats: FarStats,
    /// Props drawn alone at a fixed place with their level forced (acceptance tests' setup,
    /// milestone 9, scope item 11).
    fixed_props: Vec<FixedShown>,
    /// Where the mouse cursor is, in pixels from the image's top-left corner; `None`
    /// outside the window and in captures.
    pub cursor: Option<Vec2>,
    /// The ground point under the cursor, found by the last update.
    pointed: Option<Vec3>,
    image_size: Vec2,
    lines: DebugLines,
    text: DebugText,
    frame_glyphs: Vec<GlyphInstance>,
    text_scale: u32,
    frame_times: FrameTimes,
    report: FrameReport,
    /// What the last frame drew, by kind.
    counts: DrawCounts,
    /// The overlay text, rebuilt every frame in the same memory.
    overlay: String,
    /// The client online (milestone 13), or `None` offline: the own character is then the
    /// offline stand-in, `scene.character`.
    online: Option<Online>,
    /// The frame's character capsules (the offline character's, or every mirror's), in memory
    /// reused between frames.
    capsules: Vec<MeshInstance>,
    character_study: Option<CharacterStudy>,
    animated: Option<AnimatedActors>,
    actor_inputs: Vec<ActorVisualInput>,
    crowd: Option<Crowd>,
    character_counts: CharacterCounts,
    animation_time: Duration,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CharacterCounts {
    pub posed: usize,
    pub visible: usize,
    pub casters: [usize; MAX_CASCADES],
}

impl Session {
    /// Loads everything before the first frame (see the module's documentation), the character
    /// standing at `start` (x, z), its ring loaded there: the spawn point, where the server has
    /// the character online (milestone 13), or a stress view's place (milestone 10). Fails when
    /// the region cannot be cooked, its horizon map cannot be read (milestone 8, D15), the start
    /// point's cell has no ground (milestone 7, D14), or an impostor distance asked for on the
    /// command line does not suit a prop kind (milestone 12).
    pub fn new_at(
        context: &GpuContext,
        color_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        text_scale: u32,
        start: Vec2,
        world: &WorldOptions,
    ) -> Result<Self, String> {
        let (device, queue) = (&context.device, &context.queue);
        let catalog_path = super::assets::asset_root()
            .join("effects")
            .join("catalog.ron");
        let source = std::fs::read(&catalog_path)
            .map_err(|error| format!("{}: {error}", catalog_path.display()))?;
        let catalog = EffectCatalog::decode(&catalog_path.to_string_lossy(), &source)?;
        let tables_path = super::assets::asset_root().join("tables");
        let tables = rol_data::Tables::read_with(rol_sim::TICK, |file| {
            std::fs::read(tables_path.join(file))
        })
        .map_err(|error| error.to_string())?;
        catalog.validate_tables(&tables, &catalog_path.to_string_lossy())?;
        let mut renderer = Renderer::new(
            device,
            queue,
            color_format,
            width,
            height,
            TEXTURE_FILTERING,
            context.downlevel,
        );
        let mut scene = Scene::default();
        // the textures are read cooked (milestone 10)
        let root = cooked_root();
        let mut registrar = renderer.registrar(device, queue);
        register_materials(
            &scene.materials,
            |key| or_fallback(load_texture(&root, key)),
            &mut registrar,
        );

        // the scene names its meshes by table index before registering them, so they come
        // before the props' (milestone 9), which the spawn's ring registers
        for (index, mesh) in scene.meshes.iter().enumerate() {
            let id = registrar.add_mesh(mesh);
            assert_eq!(
                id,
                MeshId::from_index(index as u32),
                "mesh ids must equal the table's indices"
            );
        }

        // the region, as the cooker wrote it: its shared parts registered, the spawn's ring
        // loaded
        let cooked = root.clone();
        let manifest = read_manifest(&cooked, REGION).map_err(|error| error.to_string())?;
        let terrain = TerrainDescription::from_manifest(&manifest)?;
        let horizon =
            read_horizon_map(&cooked, REGION, &manifest).map_err(|error| error.to_string())?;
        let (low, high) = horizon.header().height_range();
        log::info!(
            "horizon map: {} x {} samples {} m apart, heights {low} to {high} m",
            horizon.layout().samples_x(),
            horizon.layout().samples_z(),
            horizon.layout().spacing(manifest.spacing)
        );
        let keys = terrain.layers.each_ref().map(String::as_str);
        let layers = load_layers(&keys, |key| load_texture(&root, key));
        let layers_id = registrar.add_terrain_layers(&layers);
        let (horizon_data, horizon_pyramid) =
            horizon_source(&horizon, manifest.spacing, terrain.repeat_lengths)
                .map_err(|error| format!("the horizon map cannot be drawn: {error}"))?;
        let horizon_id = registrar.add_terrain_horizon(&horizon_data, layers_id);
        let grid = manifest.grid();
        log::info!(
            "region: {} x {} cells of {} m; terrain layers {} x {}, {} mip levels",
            grid.extent.width(),
            grid.extent.depth(),
            grid.cell_size,
            layers.first().width,
            layers.first().height,
            layers.first().levels.len()
        );
        // the impostor distance asked for on the command line (milestone 12), the manifest's
        // otherwise
        let prop_kinds = match world.impostor_distance {
            Some(distance) => {
                log::info!("prop kinds with an impostor turn into it at {distance} m");
                with_impostor_distance(&manifest.prop_kinds, distance)?
            }
            None => manifest.prop_kinds.clone(),
        };
        // the reach of the shadows follows the impostors (milestone 12, D1)
        let impostor_reach = prop_kinds
            .iter()
            .filter_map(|kind| {
                kind.impostor_distance
                    .map(|distance| (distance, kind.name.clone()))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        log::info!(
            "props: {} kind(s): {}",
            prop_kinds.len(),
            prop_kinds
                .iter()
                .map(|kind| kind.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let assets = Arc::new(CookedFiles {
            root: cooked.clone(),
        });
        let source = Arc::new(CookedCells {
            root: cooked.clone(),
            region: REGION.to_owned(),
            manifest: manifest.clone(),
            repeat_lengths: terrain.repeat_lengths,
        });
        let names = prop_kinds.iter().map(|kind| kind.name.clone()).collect();
        let mut streamer = Streamer::new(
            ThreadedLoader::with_props(source, assets, names, LOADER_THREADS),
            grid,
            StreamingSettings::default(),
            layers_id,
        )
        .with_prop_kinds(prop_kinds);
        // the far props (milestone 10): read, registered once, and their kinds held for good
        let far = super::far_props::read_far_props(&cooked, REGION, &manifest)
            .map_err(|error| error.to_string())?;
        let far_kinds = super::far_props::register_far_props(&far, &manifest, &mut registrar);
        for kind in &far_kinds {
            streamer.hold_prop_kind(kind.kind);
        }
        scene.ground = LoadedCells::new(grid);
        streamer.load_ring_now(start, &mut scene.ground, &mut registrar);
        scene.character = OfflineCharacter::spawn_at(&scene.ground, start).ok_or_else(|| {
            format!(
                "there is no ground at the start point {start}: its cell {:?} did not load \
                 (cook the region with `{COOK_COMMAND}`)",
                grid.cell_of(start.x, start.y)
            )
        })?;
        let mut cameras = Cameras::default();
        let (character_study, animated) = if world.capsule_actors {
            (None, None)
        } else {
            let assets =
                load_characters(&root, context, &mut renderer, &catalog, !world.no_held_item)?;
            if world.character_study {
                cameras.character.wanted_distance = 6.5;
                (
                    Some(CharacterStudy::new(
                        assets,
                        start,
                        cameras.character.orbit.yaw,
                    )),
                    None,
                )
            } else {
                (
                    None,
                    Some(AnimatedActors::new(assets).with_catalog(&catalog)),
                )
            }
        };
        let mut session = Self {
            post: crate::render::PostSettings {
                exposure: world.exposure.unwrap_or(1.0),
                bloom_strength: world
                    .bloom
                    .unwrap_or(crate::render::PostSettings::default().bloom_strength),
                ..crate::render::PostSettings::default()
            },
            effects: Effects::default(),
            catalog,
            preview: world.effect_preview,
            preview_center: None,
            aiming: false,
            bag_open: false,
            character_open: false,
            skill_book_open: false,
            preview_cycle: None,
            effect_crowd: None,
            effect_crowd_cycle: None,
            cast_particles: true,
            renderer,
            scene,
            cameras,
            mipmaps: true,
            show_unwalkable: false,
            show_cells: false,
            show_interest: false,
            show_lod: false,
            show_props: true,
            show_shadows: true,
            show_cascades: false,
            cascades: Vec::with_capacity(MAX_CASCADES),
            shadow_lods: (0..MAX_CASCADES)
                .map(|_| TerrainLod::new(LodSettings::default()))
                .collect(),
            cascade_frusta: Vec::with_capacity(MAX_CASCADES),
            shadow_caster_batches: (0..MAX_CASCADES)
                .map(|_| MeshBatchBuilder::default())
                .collect(),
            highest_ground: high,
            impostor_reach,
            reach_asked: None,
            reach_warned: None,
            shadow_uniform: ShadowUniform::none(),
            streamer,
            horizon: horizon_id,
            horizon_pyramid,
            lod: TerrainLod::new(LodSettings::default()),
            fixed_step: FixedStep::default(),
            elapsed: Duration::ZERO,
            meshes: MeshBatchBuilder::default(),
            projectile_instances: Vec::new(),
            projectile_counts: Default::default(),
            fixed_props: Vec::new(),
            prop_stats: PropStats::default(),
            far_kinds,
            props: super::far_props::PropSelection::default(),
            far_stats: FarStats::default(),
            cursor: None,
            pointed: None,
            image_size: Vec2::new(width as f32, height as f32),
            lines: DebugLines::default(),
            text: DebugText::default(),
            frame_glyphs: Vec::new(),
            text_scale,
            frame_times: FrameTimes::default(),
            report: FrameReport::default(),
            counts: DrawCounts::default(),
            overlay: String::with_capacity(512),
            online: None,
            capsules: Vec::new(),
            character_study,
            animated,
            actor_inputs: Vec::new(),
            crowd: None,
            character_counts: CharacterCounts::default(),
            animation_time: Duration::ZERO,
        };
        session.apply_world_options(world);
        if world.effect_preview == Some(EffectPreview::Crowd) {
            let yaw = session.cameras.character.orbit.yaw;
            let crowd = Crowd {
                center: start,
                forward: -Vec2::new(yaw.sin(), yaw.cos()),
            };
            session.show_crowd(crowd);
            session.show_effect_crowd(crowd)?;
        }
        Ok(session)
    }

    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        self.renderer.resize(device, width, height);
        self.image_size = Vec2::new(width.max(1) as f32, height.max(1) as f32);
    }

    /// For fixed-step captures: leave the measured CPU and GPU times out of the
    /// overlay, and make each frame wait for every cell in flight (D10), so the same frame
    /// always gives the same image. The window never does this.
    pub fn make_reproducible(&mut self) {
        self.report.reproducible = true;
        self.streamer.set_wait_for_loads(true);
    }

    /// The streaming's state: cells loaded and loading, and their memory.
    pub fn streaming(&self) -> StreamingReport {
        self.streamer.report()
    }

    pub fn set_text_scale(&mut self, text_scale: u32) {
        self.text_scale = text_scale.max(1);
    }

    /// The top-left corner of the overlay text, in pixels.
    fn text_origin(&self) -> Vec2 {
        Vec2::splat((TEXT_MARGIN * self.text_scale) as f32)
    }

    /// The rectangle (top-left, bottom-right, in pixels) covered by the last
    /// frame's characters (the backdrop reaches a little beyond), or `None` if there
    /// were none.
    pub fn text_bounds(&self) -> Option<(Vec2, Vec2)> {
        self.text.glyph_bounds()
    }

    /// Draws prop kind `kind` alone at `model`, at `level`, covering `fade` of each pixel,
    /// from the next frame: its cooked files read and registered now (blocking: only before
    /// the first frame, in captures). With `impostor` (milestone 11), a cross-fade at that
    /// amount instead: the mesh covering that share of each pixel, the kind's impostor the
    /// rest (0: the impostor alone).
    pub fn show_prop(
        &mut self,
        context: &GpuContext,
        kind: &str,
        model: Mat4,
        level: u32,
        fade: f32,
        impostor: Option<f32>,
    ) -> Result<(), String> {
        let source = super::props::CookedFiles {
            root: cooked_root(),
        };
        let products =
            super::props::load_prop_kind(&source, kind).map_err(|error| error.to_string())?;
        let mut registrar = self.renderer.registrar(&context.device, &context.queue);
        // its textures loaded now, each its own (no sharing for one prop drawn alone)
        let drawn = products.register_alone(&mut registrar, |key| {
            or_fallback(
                super::props::load_prop_texture(&source, key).map_err(|error| {
                    super::assets::AssetLoadError {
                        kind: "texture",
                        key: error.key,
                        path: None,
                        reason: format!("{} ({})", error.reason, error.file),
                    }
                }),
            )
        });
        if impostor.is_some() && drawn.impostor.is_none() {
            return Err(format!("prop kind {kind:?} has no impostor"));
        }
        self.fixed_props.push(FixedShown {
            drawn,
            model,
            level,
            fade,
            impostor,
        });
        Ok(())
    }

    /// Applies the world's options from the command line (milestone 12): the sun's elevation,
    /// its horizontal direction kept (D8), and the shadows' reach (D1); the impostor distance
    /// is the prop kinds', set when they are read.
    fn apply_world_options(&mut self, world: &WorldOptions) {
        if let Some(degrees) = world.sun_elevation {
            let lighting = &mut self.scene.lighting;
            lighting.direction_to_sun = sun_at_elevation(lighting.direction_to_sun, degrees);
            log::info!("the sun at {degrees}° above the horizon");
        }
        self.reach_asked = world.shadow_reach;
    }

    /// Where the shadows end (D1): the impostor distance, or less if asked for; a reach asked
    /// beyond it is clamped and logged once.
    fn shadow_reach(&mut self) -> f32 {
        let asked = smallest(self.scene.shadows.reach, self.reach_asked);
        let impostor = self
            .impostor_reach
            .as_ref()
            .map(|(distance, name)| (*distance, name.as_str()));
        let reach = shadow_reach(asked, impostor, SHADOW_REACH_WITHOUT_IMPOSTORS);
        let asked = reach.clamped.map(|(asked, _)| asked);
        if asked.is_some() && asked != self.reach_warned {
            if let Some(warning) = reach.warning() {
                log::warn!("{warning}");
            }
            self.reach_warned = asked;
        }
        reach.meters
    }

    /// Goes online (milestone 13): from the next frame every character is a mirror of the
    /// server's state, the own one included, and clicks are sent to the server.
    pub fn go_online(&mut self, online: Online) {
        self.online = Some(online);
    }

    /// The client online, if it is.
    pub fn online(&self) -> Option<&Online> {
        self.online.as_ref()
    }

    /// Tells the character to walk to a point on the ground: from the next tick offline, once
    /// the server says so online.
    pub fn walk_to(&mut self, goal: Vec3) {
        let goal = Vec2::new(goal.x, goal.z);
        if matches!(
            self.preview,
            Some(EffectPreview::Area | EffectPreview::Outline)
        ) {
            self.preview_center = Some(goal);
        }
        match &mut self.online {
            Some(online) => online.walk_to(goal, &self.scene.ground),
            None => self.scene.character.walk_to(goal),
        }
    }

    /// The `T` key (milestone 13, D9 (iii)): asks the server to teleport the own character to
    /// the ground under the cursor; offline there is no server to ask.
    pub fn teleport_to_pointed(&mut self) {
        match (&mut self.online, self.pointed) {
            (Some(online), Some(point)) => online.teleport(Vec2::new(point.x, point.z)),
            (Some(_), None) => log::info!("teleport: no ground under the cursor"),
            (None, _) => log::info!("teleport: offline, there is no server to ask"),
        }
    }

    /// Where the own character is now: offline, where the simulation has it; online, where the
    /// server has it now by the client's clock. The streaming's and the terrain's level of
    /// detail's center.
    fn own_position(&self) -> Vec3 {
        let offline = self.scene.character.simulation().character().position();
        match self.online.as_ref().map(Online::own_now) {
            Some(own) => Vec3::new(
                own.x,
                self.scene.ground.height(own.x, own.y).unwrap_or(offline.y),
                own.y,
            ),
            None => offline,
        }
    }

    /// The point the chase camera aims at: the own character's head, as drawn.
    fn own_aim_point(&self) -> Vec3 {
        if let Some(animated) = &self.animated {
            let feet = self
                .online
                .as_ref()
                .map_or_else(|| self.scene.character.drawn(), Online::own_drawn);
            return animated.aim_point(feet);
        }
        match &self.online {
            Some(online) => online.own_aim_point(),
            None => self.character_study.as_ref().map_or_else(
                || self.scene.character.aim_point(),
                |study| study.aim_point(self.scene.character.drawn()),
            ),
        }
    }

    pub fn aim_skill(&mut self) {
        self.aiming = self.online.as_ref().is_some_and(Online::can_aim);
    }

    pub fn use_skill(&mut self, slot: usize) {
        self.aiming = false;
        if let Some(online) = &mut self.online {
            online.cast_slot(slot);
        }
    }

    pub fn cancel_skill(&mut self) {
        self.aiming = false;
        if let Some(online) = &mut self.online {
            online.cancel_cast();
        }
    }

    pub fn toggle_bag(&mut self) {
        self.bag_open = self.online.is_some() && !self.bag_open;
    }

    pub fn toggle_character(&mut self) {
        self.character_open = self.online.is_some() && !self.character_open;
    }

    pub fn toggle_skill_book(&mut self) {
        self.skill_book_open = self.online.is_some() && !self.skill_book_open;
    }

    /// Resolve a press against the frame that the cursor is over.
    pub fn click_target(&self, cursor: Vec2) -> Option<ClickTarget> {
        if self.skill_book_open
            && let Some(state) = self.online.as_ref().and_then(Online::character_state)
            && let Some(action) = crate::ui::skill_book_hit(cursor, self.image_size, state)
        {
            return Some(ClickTarget::SkillBook(action));
        }
        if self.bag_open
            && let Some(slot) = crate::ui::inventory_hit(cursor, self.image_size)
        {
            return Some(ClickTarget::Interface(
                slot.and_then(|slot| self.online.as_ref()?.inventory_click(slot)),
            ));
        }
        if self.character_open
            && let Some(state) = self.online.as_ref().and_then(Online::character_state)
            && let Some(action) = crate::ui::character_hit(cursor, self.image_size, state)
        {
            return Some(ClickTarget::Character(action));
        }
        let on_hud = self.online.as_ref().is_some_and(|online| {
            player_panel_contains(cursor, self.image_size)
                || online.skill_view(self.aiming).is_some_and(|view| {
                    crate::ui::skill_panel_contains(&view, cursor, self.image_size)
                })
                || (online.selected_target().is_some()
                    && (target_panel_contains(cursor, self.image_size)
                        || crate::ui::target_effects_contain(
                            online.selected_effects(),
                            cursor,
                            self.image_size,
                        )))
        });
        pick_target(on_hud, || {
            let view = self.cameras.active().viewpoint();
            let ray = view.ray_through_pixel(cursor, self.image_size);
            let ground = self
                .scene
                .ground
                .raycast(view.eye, ray, 0.0, f32::INFINITY)
                .map(|hit| hit.position);
            if self.aiming {
                return (ground, None);
            }
            let limit = ground.map_or(f32::INFINITY, |hit| view.eye.distance(hit));
            let entity = self
                .online
                .as_ref()
                .and_then(|online| online.pointed_entity(view.eye, ray, limit));
            (ground, entity)
        })
    }

    pub fn click(&mut self, target: ClickTarget) {
        match target {
            ClickTarget::Interface(click) => {
                if self.bag_open
                    && let (Some(click), Some(online)) = (click, &mut self.online)
                {
                    online.apply_inventory_click(click);
                }
            }
            ClickTarget::Character(action) => {
                if self.character_open
                    && let (Some(action), Some(online)) = (action, &mut self.online)
                {
                    online.character_action(action);
                }
            }
            ClickTarget::SkillBook(action) => {
                if self.skill_book_open
                    && let (Some(action), Some(online)) = (action, &mut self.online)
                {
                    online.passive_action(action);
                }
            }
            ClickTarget::Ground(goal) => {
                if self.aiming
                    && let Some(online) = &mut self.online
                {
                    online.confirm_cast(Vec2::new(goal.x, goal.z));
                    self.aiming = false;
                } else {
                    if let Some(online) = &mut self.online {
                        online.select(None);
                    }
                    self.walk_to(goal);
                }
            }
            ClickTarget::Entity(id) => {
                if let Some(online) = &mut self.online {
                    online.click_entity(id);
                }
            }
        }
    }

    /// Advances the world by `frame_time`, the time since the previous frame: the animated
    /// objects and the far view's own orbit, then the simulation in fixed ticks; places the
    /// character between its last two states and the chase camera behind it. Then finds the
    /// ground under the cursor, as seen from where the cameras now are.
    pub fn update(&mut self, frame_time: Duration) {
        profiling::scope!("update");
        self.elapsed += frame_time;
        let dt = frame_time.as_secs_f32();
        self.scene.set_time(self.elapsed.as_secs_f32());
        self.cameras.advance(dt);
        // online, what arrived from the server since the last frame (the input phase: the
        // frame never waits for the network)
        if let Some(online) = &mut self.online {
            online.receive(frame_time);
        }
        let ticks = self.fixed_step.advance(frame_time);
        if self.online.is_none() {
            for _ in 0..ticks {
                self.scene.character.tick(&self.scene.ground);
            }
        }
        // the cells around where the character now is: everything after this (and the frame's
        // rendering) sees the same ground
        let position = self.own_position();
        self.streamer
            .update(Vec2::new(position.x, position.z), &mut self.scene.ground);
        let alpha = self.fixed_step.alpha();
        match &mut self.online {
            Some(online) => {
                let ground = &self.scene.ground;
                // a point is on loaded ground, or outside the region where no ground is the truth
                let loaded =
                    |at: Vec2| !matches!(ground.locate(at.x, at.y), CellLookup::NotLoaded(_));
                online.update(frame_time, ground, &loaded);
            }
            None => self.scene.character.place(alpha, &self.scene.ground),
        }
        self.cameras
            .character
            .follow(self.own_aim_point(), &self.scene.ground, dt);
        if let Some(study) = &mut self.character_study {
            study.update(
                self.elapsed.as_secs_f32(),
                self.scene.character.drawn(),
                self.cameras.character.orbit.distance,
                &self.scene.ground,
            );
        }
        if let Some(animated) = &mut self.animated {
            let start = Instant::now();
            self.actor_inputs.clear();
            let distance = if self.cameras.view == ViewMode::Character {
                self.cameras.character.orbit.distance
            } else {
                f32::INFINITY
            };
            match &self.online {
                Some(online) => {
                    online.visual_inputs(&mut self.actor_inputs);
                    animated.update(
                        &self.actor_inputs,
                        online.motion_events(),
                        online.visual_time(frame_time),
                        distance,
                    );
                }
                None => {
                    let own = if let Some(crowd) = &self.crowd {
                        crowd.place(
                            &self.scene.ground,
                            self.elapsed.as_secs_f32(),
                            &mut self.actor_inputs,
                        );
                        u64::MAX
                    } else {
                        self.actor_inputs.push(ActorVisualInput {
                            id: 0,
                            look: Look::Player,
                            feet: self.scene.character.drawn(),
                            facing: Vec2::Y,
                            alive: true,
                            predicted: true,
                            discontinuity: 0,
                            equipment: Some(crate::scene::animated_actors::STUDY_EQUIPMENT),
                            cast: None,
                        });
                        0
                    };
                    let time = VisualTime {
                        own,
                        remote_tick: 0.0,
                        own_vitality_tick: 0.0,
                        own_cast_tick: 0.0,
                        elapsed: self.elapsed.as_secs_f64(),
                        delta: dt,
                    };
                    animated.update(&self.actor_inputs, &[], time, distance);
                }
            }
            self.animation_time = start.elapsed();
        }
        if let (Some(online), Some(actors)) = (&mut self.online, &self.animated) {
            let viewpoint = self.cameras.active().viewpoint();
            let frustum = Frustum::of_view(&viewpoint, self.image_size.x / self.image_size.y);
            online.place_projectile_origins(|id| actors.effect_hand(id, &frustum));
        }
        self.present_effects();
        if let Some(online) = &mut self.online {
            online.clear_motion_events();
        }
        self.pointed = self.cursor.and_then(|cursor| {
            let viewpoint = self.cameras.active().viewpoint();
            let direction = viewpoint.ray_through_pixel(cursor, self.image_size);
            self.scene
                .ground
                .raycast(viewpoint.eye, direction, 0.0, f32::INFINITY)
                .map(|hit| hit.position)
        });
    }

    fn present_effects(&mut self) {
        let now = self.elapsed.as_secs_f64();
        if self.cast_particles
            && let Some(online) = &self.online
        {
            self.effects
                .casts(&self.catalog, online.cast_visuals(), now);
        }
        if let Some(online) = &self.online
            && !online.motion_events().is_empty()
        {
            let animated = self.animated.as_ref();
            let viewpoint = self.cameras.active().viewpoint();
            let frustum = Frustum::of_view(&viewpoint, self.image_size.x / self.image_size.y);
            self.effects.contacts(
                &self.catalog.melee,
                online.motion_events(),
                now,
                |defender| match animated {
                    Some(actors) => actors.effect_feet(defender, &frustum),
                    None => online.effect_feet(defender, &frustum),
                },
                |attacker| animated.and_then(|actors| actors.effect_hand(attacker, &frustum)),
            );
        }
        if let Some(online) = &self.online {
            for impact in online.projectile_impacts() {
                self.effects.burst(
                    &self.catalog.melee,
                    crate::scene::projectiles::point(impact.position),
                    now,
                    [Some(impact.attacker), Some(impact.defender)],
                    impact.id as u32,
                );
            }
        }
        if let Some(ref sites) = self.effect_crowd {
            let cycle = (now / CROWD_EFFECT_PERIOD).floor() as u64;
            if self.effect_crowd_cycle != Some(cycle) {
                self.effect_crowd_cycle = Some(cycle);
                seed_crowd_effects(
                    &mut self.effects,
                    &self.catalog.melee,
                    sites,
                    cycle as f64 * CROWD_EFFECT_PERIOD,
                    cycle,
                );
            }
        }
        if let Some(preview) = self.preview {
            let own = self.own_position();
            let forward = self.cameras.active().viewpoint().forward;
            let center = *self.preview_center.get_or_insert_with(|| {
                Vec2::new(own.x, own.z) + Vec2::new(forward.x, forward.z).normalize_or_zero() * 3.5
            });
            if preview == EffectPreview::Impact {
                let cycle = (now / 1.25).floor() as u64;
                if self.preview_cycle != Some(cycle)
                    && let Some(height) = self.scene.ground.height(center.x, center.y)
                {
                    self.preview_cycle = Some(cycle);
                    let position = Vec3::new(
                        center.x,
                        height + self.catalog.melee.defender_height,
                        center.y,
                    );
                    self.effects.burst(
                        &self.catalog.melee,
                        position,
                        cycle as f64 * 1.25,
                        [None; 2],
                        cycle as u32,
                    );
                }
            }
        }
    }

    fn terrain_decal(&self) -> Option<crate::render::TerrainDecal> {
        if let Some(online) = &self.online {
            if let Some(cast) = online.own_cast()
                && let Some(radius) = online.skill_radius(cast.skill)
                && let Some(visual) = self.catalog.skills.get(&cast.skill)
            {
                let center = Vec2::new(cast.epicenter.x, cast.epicenter.z);
                return Some(crate::render::TerrainDecal {
                    center,
                    radius,
                    ..visual.warning
                });
            }
            if self.aiming
                && let Some(at) = self.pointed
                && let Some(radius) = online.aim_radius()
            {
                return Some(crate::render::TerrainDecal {
                    center: Vec2::new(at.x, at.z),
                    radius,
                    ..self.catalog.indicator
                });
            }
        }
        let center = self.preview_center?;
        match self.preview? {
            EffectPreview::Area => Some(crate::render::TerrainDecal {
                center,
                ..self.catalog.indicator
            }),
            EffectPreview::Outline => Some(crate::render::TerrainDecal {
                center,
                fill: 0.0,
                ..self.catalog.indicator
            }),
            EffectPreview::Impact | EffectPreview::Crowd => None,
        }
    }

    pub fn visible_effect_sites(&self, sites: &[Vec3]) -> usize {
        let viewpoint = self.cameras.active().viewpoint();
        sites
            .iter()
            .filter(|&&site| {
                viewpoint
                    .project(site, self.image_size)
                    .is_some_and(|pixel| {
                        pixel.cmpge(Vec2::ZERO).all() && pixel.cmplt(self.image_size).all()
                    })
            })
            .count()
    }

    #[cfg(test)]
    pub fn projectile_draws(&self) -> &[crate::render::MeshInstance] {
        &self.projectile_instances
    }

    pub fn projectile_counts(&self) -> crate::scene::projectiles::ProjectileCounts {
        self.projectile_counts
    }

    pub fn effect_stats(&self) -> EffectStats {
        self.effects.stats()
    }

    /// Time from the start of the previous frame to the start of this one.
    pub fn record_frame_time(&mut self, frame_time: Duration) {
        self.frame_times.record(frame_time);
    }

    /// Builds this frame's overlays, uploads everything and records the main pass
    /// into `output`. Submit the returned commands, then call [`Self::submitted`].
    pub fn render(
        &mut self,
        context: &GpuContext,
        output: &wgpu::TextureView,
    ) -> wgpu::CommandBuffer {
        profiling::scope!("render");
        let (device, queue) = (&context.device, &context.queue);

        // prepare (the cells' part): upload the cells the update placed, free the ones it
        // unloaded, before the frame is extracted
        self.streamer
            .prepare(&mut self.renderer.registrar(device, queue));
        let position = self.own_position();
        let terrain_decal = self.terrain_decal();
        let center = Vec2::new(position.x, position.z);
        let viewpoint = self.cameras.active().viewpoint();
        // the characters' capsules: the offline character, or every mirror
        self.capsules.clear();
        match &self.online {
            Some(online) if self.animated.is_some() => online.drop_instances(&mut self.capsules),
            Some(online) => online.instances(&mut self.capsules),
            None if self.character_study.is_some() || self.animated.is_some() => {}
            None => self.capsules.push(self.scene.character.instance()),
        }

        // extract (the terrain's part): the nodes drawn and how finely, around the LOD center,
        // which is the streaming's (the character, D5 (b)), within the view
        // where the shadows end (milestone 12, D1)
        let reach = self.shadow_reach();
        let fade_start = reach * (1.0 - self.scene.shadows.fade_share);
        let frustum = Frustum::of_view(&viewpoint, self.image_size.x / self.image_size.y);
        let streamer = &self.streamer;
        let sources = LodSources {
            grid: *self.scene.ground.grid(),
            horizon: self.horizon,
            horizon_pyramid: &self.horizon_pyramid,
            cell: |cell| streamer.cell(cell),
        };
        self.lod.select(&sources, &frustum, position);
        self.effects.extract(
            self.elapsed.as_secs_f64(),
            &viewpoint,
            self.image_size,
            &frustum,
            if self.effect_crowd.is_some() {
                CROWD_EFFECT_AUDIENCE
            } else {
                self.online
                    .as_ref()
                    .map_or_else(Default::default, Online::effect_audience)
            },
        );

        // extract (the shadows' part, milestone 12): the cascades fitted to the view, stretched
        // toward the sun up to the highest ground or caster (D4 (i)), and each one's terrain
        // selected with its box and the main view's LOD center
        self.cascades.clear();
        self.cascade_frusta.clear();
        if self.show_shadows {
            let objects = self
                .scene
                .objects
                .iter()
                .chain([&self.scene.leaf_card])
                .chain(&self.capsules)
                .map(|object| self.scene.bounds(object).1.y)
                .fold(f32::NEG_INFINITY, f32::max);
            let highest_shadow_caster = streamer
                .highest_loaded()
                .unwrap_or(f32::NEG_INFINITY)
                .max(self.highest_ground)
                .max(objects)
                .max(
                    self.character_study
                        .as_ref()
                        .map_or(f32::NEG_INFINITY, CharacterStudy::highest_caster),
                )
                .max(
                    self.animated
                        .as_ref()
                        .map_or(f32::NEG_INFINITY, AnimatedActors::highest_caster),
                );
            let view = ShadowView {
                viewpoint,
                aspect_ratio: self.image_size.x / self.image_size.y,
                direction_to_sun: self.scene.lighting.direction_to_sun.normalize(),
                reach,
                highest_shadow_caster,
            };
            fit_cascades(&view, &self.scene.shadows, &mut self.cascades);
        }
        let origin = viewpoint.render_origin();
        for (cascade, lod) in self.cascades.iter().zip(&mut self.shadow_lods) {
            let frustum = Frustum::of_cascade(cascade, origin);
            lod.select(&sources, &frustum, position);
            self.cascade_frusta.push(frustum);
        }

        // the statistics shown are the latest known: CPU and draw counts from the
        // previous frame, GPU time from a frame or two before (it arrives later)
        self.report.average = self.frame_times.average();
        self.report.worst = self.frame_times.worst();
        let gpu = self.renderer.gpu_time(device);
        self.report.gpu = gpu.and_then(|times| times.frame);
        self.report.gpu_shadows = gpu.and_then(|times| times.shadows);
        self.report.mipmaps = self.mipmaps;
        self.report.ground = self.pointed;
        self.report.character = Some(match &self.online {
            Some(online) => (position, online.server_tick()),
            None => {
                let simulation = self.scene.character.simulation();
                (
                    simulation.character().position(),
                    simulation.tick().number(),
                )
            }
        });
        self.report.network = self.online.as_ref().map(Online::overlay);
        self.report.unwalkable = self.show_unwalkable;
        let streaming = self.streamer.report();
        let memory = self.renderer.memory();
        self.report.cells = Some(CellStats {
            loaded: streaming.loaded,
            loading: streaming.loading,
            cell_bytes: memory.terrain_cells,
            budget: streaming.budget,
            character_cell: match self.scene.ground.locate(center.x, center.y) {
                CellLookup::Loaded(cell) | CellLookup::NotLoaded(cell) => Some((cell.x, cell.z)),
                CellLookup::Outside => None,
            },
            textures: memory.textures,
            layers: memory.terrain_layers,
            compressed: memory.compressed,
            meshes: memory.meshes,
            horizon: memory.terrain_horizon,
            outlined: self.show_cells,
            lod_nodes: {
                let mut counts = [0; 8];
                counts[..LEVELS].copy_from_slice(&self.lod.nodes_per_level());
                counts
            },
            lod_levels: LEVELS,
            lod_tinted: self.show_lod,
        });
        self.report.far = Some(FarOverlay {
            drawn: self.far_stats.drawn,
            cells: self.far_stats.cells,
            culled: self.far_stats.culled,
            bytes: memory.far_props,
            impostors: self.far_stats.impostors,
            impostor_bytes: memory.impostors,
        });
        // the shadows the previous frame drew, as the draw counts are
        self.report.shadows = self.show_shadows.then(|| {
            let mut triangles = [(0, 0); 4];
            let mut cascade_draws = [0; 4];
            for ((shown, draws), counts) in triangles
                .iter_mut()
                .zip(&mut cascade_draws)
                .zip(&self.counts.shadows)
            {
                *shown = (counts.terrain.triangles, counts.meshes.triangles);
                *draws = counts.total().draw_calls;
            }
            ShadowOverlay {
                bytes: memory.shadow_maps,
                triangles,
                cascade_draws,
                cascades: self.scene.shadows.cascade_count(),
                draws: self.counts.shadow_casters().draw_calls,
                tinted: self.show_cascades,
            }
        });
        self.report.props = Some(PropOverlay {
            per_level: self.prop_stats.per_level,
            culled: self.prop_stats.culled,
            kinds_ready: streaming.props.ready,
            kinds: self.streamer.prop_kind_count(),
            bytes: streaming.props.bytes,
        });
        write_overlay(&mut self.overlay, &self.report, self.cameras.view.label());

        self.lines.clear();
        self.scene.draw_debug(&mut self.lines);
        if let Some(point) = self.pointed {
            draw_ground_marker(
                &mut self.lines,
                &self.scene.ground,
                point,
                viewpoint.eye,
                MARKER_COLOR,
            );
        }
        match &self.online {
            Some(online) => draw_walk_debug(
                &mut self.lines,
                &self.scene.ground,
                viewpoint.eye,
                online.move_goal(),
                online.own_drawn(),
                self.show_unwalkable,
            ),
            None => self.scene.character.draw_debug(
                &mut self.lines,
                &self.scene.ground,
                viewpoint.eye,
                self.show_unwalkable,
            ),
        }
        if let (true, Some(online)) = (self.show_interest, &self.online) {
            draw_area_of_interest(
                &mut self.lines,
                &self.scene.ground,
                online.own_now(),
                online.area_of_interest(),
                position.y,
            );
        }
        if self.show_cells {
            draw_cell_outlines(
                &mut self.lines,
                &self.scene.ground,
                self.scene.ground.grid(),
                self.streamer.shown(),
                position.y,
            );
        }
        self.text.clear();
        self.text.text(
            self.text_origin(),
            self.text_scale,
            TEXT_COLOR,
            &self.overlay,
        );
        self.text.backdrop(
            (TEXT_BACKDROP_PADDING * self.text_scale) as f32,
            TEXT_BACKDROP_COLOR,
        );
        let glyphs = if let Some(online) = &self.online {
            self.frame_glyphs.clear();
            let character = self
                .character_open
                .then(|| online.character_view())
                .flatten();
            let lost_with_panel = character.is_some()
                && self
                    .report
                    .network
                    .as_ref()
                    .is_some_and(|network| network.lost.is_some());
            if character.is_none() {
                self.frame_glyphs.extend_from_slice(self.text.instances());
            }
            if let Some(target) = online.selected_target() {
                draw_target(target, self.image_size, &mut self.frame_glyphs);
                crate::ui::draw_target_effects(
                    online.selected_effects(),
                    self.image_size,
                    &mut self.frame_glyphs,
                );
            }
            draw_player(
                online.player_status(),
                self.image_size,
                &mut self.frame_glyphs,
            );
            if let Some(view) = online.skill_view(self.aiming) {
                crate::ui::draw_skill(view, self.image_size, &mut self.frame_glyphs);
            }
            for (at, feedback, age) in online.combat_feedback() {
                if let Some(pixel) = viewpoint.project(at, self.image_size) {
                    let (miss, critical) = online.combat_labels();
                    draw_combat_feedback(
                        pixel,
                        feedback,
                        miss,
                        critical,
                        age,
                        &mut self.frame_glyphs,
                    );
                }
            }
            if let Some(view) = character {
                crate::ui::draw_character(view, self.image_size, &mut self.frame_glyphs);
            }
            if let Some(notice) = online.progression_notice() {
                crate::ui::draw_progression_notice(notice, self.image_size, &mut self.frame_glyphs);
            }
            if self.bag_open
                && let Some(view) = online.inventory_view(&self.catalog)
            {
                crate::ui::draw_inventory(view, self.image_size, &mut self.frame_glyphs);
            }
            if !self.bag_open
                && let Some((label, quantity)) = online.ammunition_view()
            {
                crate::ui::draw_ammunition(
                    label,
                    quantity,
                    self.image_size,
                    &mut self.frame_glyphs,
                );
            }
            if self.skill_book_open
                && let Some(view) = online.skill_book_view()
            {
                crate::ui::draw_skill_book(view, self.image_size, &mut self.frame_glyphs);
            }
            if lost_with_panel {
                self.frame_glyphs.extend_from_slice(self.text.instances());
            }
            self.frame_glyphs.as_slice()
        } else {
            self.text.instances()
        };

        // extract: plain data only, the renderer sees nothing else of the game. The
        // character is not one of the scene's objects (cubes): it joins them here
        self.meshes.clear();
        for object in &self.scene.objects {
            self.meshes.push_instance(object);
        }
        self.meshes.push_instance(&self.scene.leaf_card);
        self.projectile_counts = self
            .online
            .as_ref()
            .map_or_else(Default::default, |online| {
                let counts = online.projectile_instances(&frustum, &mut self.projectile_instances);
                for projectile in &self.projectile_instances {
                    self.meshes.push_instance(projectile);
                }
                counts
            });
        for capsule in &self.capsules {
            self.meshes.push_instance(capsule);
        }
        if let (Some(online), Some(actors)) = (&self.online, &self.animated) {
            actors.extract_item_drops(&mut self.meshes, online.equipment_drops());
        }
        // the scene's objects cast into every cascade whose box holds them (milestone 12)
        let casting = &mut self.shadow_caster_batches[..self.cascades.len()];
        for batch in casting.iter_mut() {
            batch.clear();
        }
        for object in self
            .scene
            .objects
            .iter()
            .chain([&self.scene.leaf_card])
            .chain(&self.capsules)
        {
            let (low, high) = self.scene.bounds(object);
            for (frustum, batch) in self.cascade_frusta.iter().zip(casting.iter_mut()) {
                if frustum.intersects(low, high) {
                    batch.push_instance(object);
                }
            }
        }
        if let Some(study) = &self.character_study {
            study.extract(&mut self.meshes, &frustum, true);
            for (frustum, batch) in self.cascade_frusta.iter().zip(casting.iter_mut()) {
                study.extract(batch, frustum, false);
            }
        }
        if let Some(animated) = &self.animated {
            self.character_counts = CharacterCounts {
                posed: self.actor_inputs.len(),
                visible: animated.extract(&mut self.meshes, &frustum, true),
                ..CharacterCounts::default()
            };
            for (cascade, (frustum, batch)) in self
                .cascade_frusta
                .iter()
                .zip(casting.iter_mut())
                .enumerate()
            {
                self.character_counts.casters[cascade] = animated.extract(batch, frustum, false);
            }
        }
        for fixed in &self.fixed_props {
            let fade = fixed.impostor.unwrap_or(fixed.fade);
            if fade > 0.0 {
                fixed
                    .drawn
                    .push_copy(&mut self.meshes, fixed.level, fixed.model, Vec4::ZERO, fade);
                // a capture's prop casts as its kind's copies do: fully, into every cascade
                // whose box holds it, within the reach
                let (center, radius) = fixed.drawn.sphere();
                let scale = fixed.model.x_axis.truncate().length();
                let (center, radius) = (fixed.model.transform_point3(center), radius * scale);
                let within = (center.distance(viewpoint.eye) - radius).max(0.0) <= reach;
                let (low, high) = (center - Vec3::splat(radius), center + Vec3::splat(radius));
                for (_, batch) in self
                    .cascade_frusta
                    .iter()
                    .zip(&mut self.shadow_caster_batches)
                    .filter(|(frustum, _)| within && frustum.intersects(low, high))
                {
                    fixed
                        .drawn
                        .push_copy(batch, fixed.level, fixed.model, Vec4::ZERO, 1.0);
                }
            }
        }
        let fixed_impostors: Vec<FixedImpostor> = self
            .fixed_props
            .iter()
            .filter_map(|fixed| {
                let amount = fixed.impostor?;
                let (scale, rotation, position) = fixed.model.to_scale_rotation_translation();
                let (yaw, _, _) = rotation.to_euler(glam::EulerRot::YXZ);
                Some(FixedImpostor {
                    kind: &fixed.drawn,
                    instance: FarPropInstance::new(Vec2::ZERO, position.to_array(), yaw, scale.x)
                        .with_fade(amount),
                })
            })
            .collect();
        // the props of the loaded cells: culled, each at its level of detail (milestone 9),
        // those beyond their near distance handed over to the far props (milestone 10)
        let prop_view = PropView {
            frustum: &frustum,
            eye: viewpoint.eye,
            pixels_per_meter: pixels_per_meter(viewpoint.vertical_fov),
        };
        (self.prop_stats, self.far_stats) = if self.show_props {
            self.props.select(
                &self.streamer,
                &self.far_kinds,
                &prop_view,
                self.show_lod,
                &mut self.meshes,
                &fixed_impostors,
                Some(ShadowCasting {
                    view: ShadowCasterView {
                        cascades: &self.cascade_frusta,
                        reach,
                    },
                    batches: &mut self.shadow_caster_batches[..self.cascades.len()],
                }),
            )
        } else {
            self.props.clear(&prop_view, &fixed_impostors);
            (PropStats::default(), FarStats::default())
        };
        self.meshes.finish();
        for batch in &mut self.shadow_caster_batches[..self.cascades.len()] {
            batch.finish();
        }
        let mut casters = [ShadowCasters::default(); MAX_CASCADES];
        for ((casters, lod), batch) in casters
            .iter_mut()
            .zip(&self.shadow_lods)
            .zip(&self.shadow_caster_batches)
            .take(self.cascades.len())
        {
            *casters = ShadowCasters {
                terrain_batches: lod.batches(),
                terrain_nodes: lod.nodes(),
                meshes: batch.batch(),
            };
        }
        let shadows = ShadowFrame {
            settings: &self.scene.shadows,
            cascades: &self.cascades,
            casters,
            fade_start,
            reach,
            tint: self.show_cascades,
        };
        // what the lookup reads, as the renderer builds it
        self.shadow_uniform = shadows.uniform(viewpoint.render_origin());
        self.renderer.prepare(
            device,
            queue,
            &RenderFrame {
                viewpoint,
                lighting: &self.scene.lighting,
                sky: &self.scene.sky,
                fog: &self.scene.fog,
                terrain: TerrainFrame {
                    batches: self.lod.batches(),
                    nodes: self.lod.nodes(),
                    lod_center: position,
                    tint_lod: self.show_lod,
                    ring: self.online.as_ref().and_then(Online::selected_ring),
                    decal: terrain_decal,
                },
                meshes: self.meshes.batch(),
                joint_palettes: match (&self.animated, &self.character_study) {
                    (Some(animated), _) => animated.palettes(),
                    (_, Some(study)) => study.palettes(),
                    _ => &[],
                },
                far: self.props.far_frame(),
                shadows,
                lines: self.lines.vertices(),
                glyphs,
                post: self.post,
                emitters: self.effects.emitters(),
                mipmaps: self.mipmaps,
            },
        );

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("frame"),
        });
        let counts = self.renderer.render(&mut encoder, output);
        self.counts = counts;
        self.report.draw_calls = counts.total().draw_calls;
        self.report.triangles = counts.total().triangles;
        encoder.finish()
    }

    pub fn show_effect_crowd(&mut self, crowd: Crowd) -> Result<(), String> {
        let sites = crowd_anchors(
            crowd,
            &self.scene.ground,
            self.catalog.melee.defender_height,
        )
        .ok_or("effect crowd cannot be placed in the loaded terrain")?;
        self.effect_crowd = Some(sites);
        self.effect_crowd_cycle = None;
        Ok(())
    }

    pub(super) fn set_cast_particles(&mut self, enabled: bool) {
        self.cast_particles = enabled;
    }

    #[cfg(test)]
    pub fn set_preview_center(&mut self, center: Vec2) {
        self.preview_center = Some(center);
    }

    pub fn show_crowd(&mut self, crowd: Crowd) {
        self.crowd = Some(crowd);
    }

    #[cfg(test)]
    pub fn animation_playback(&self, id: u64) -> Option<(rol_cooked::character::Role, f64)> {
        self.animated.as_ref()?.playback(id)
    }

    #[cfg(test)]
    pub fn posed_hand(&self, id: u64) -> Option<Vec3> {
        let frustum = Frustum::of_view(
            &self.cameras.active().viewpoint(),
            self.image_size.x / self.image_size.y,
        );
        self.animated.as_ref()?.effect_hand(id, &frustum)
    }

    pub fn character_counts(&self) -> CharacterCounts {
        self.character_counts
    }

    pub fn animation_time(&self) -> Duration {
        self.animation_time
    }

    /// What the last frame's shadow lookup read (milestone 12): its cascades, from the render
    /// origin.
    pub fn shadow_uniform(&self) -> ShadowUniform {
        self.shadow_uniform
    }

    /// What the last frame recorded drew, by kind.
    pub fn draw_counts(&self) -> DrawCounts {
        self.counts
    }

    /// The GPU memory uploaded, by kind of asset.
    pub fn memory(&self) -> MemoryUsage {
        self.renderer.memory()
    }

    /// Waits for the GPU to run everything submitted and gives the last frame's GPU time, if
    /// measured (the stress scene, milestone 10; never the window).
    pub fn wait_for_last_frame(&mut self, context: &GpuContext) -> Option<GpuTimes> {
        self.renderer.wait_for_last_frame(&context.device)
    }

    /// Call after submitting the frame; `cpu_time` is how long the frame's CPU
    /// work took, shown on the next frame.
    pub fn submitted(&mut self, cpu_time: Duration) {
        self.report.cpu = cpu_time;
        self.renderer.submitted();
    }
}

#[cfg(test)]
mod live_review;
