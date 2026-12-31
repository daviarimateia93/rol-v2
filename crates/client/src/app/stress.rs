//! The world stress scene (milestone 10, D11): a fixed set of views of the cooked region,
//! rendered without a window, each warmed up then measured, with a report of what a frame
//! costs. `cargo xtask stress` builds the client in the release profile and runs this mode
//! (`--stress <report.md>`); the report is judged by people against the 16.6 ms budget, never
//! by a failing threshold (the numbers depend on the machine).
//!
//! **The views** ([`stress_views`]), found from the cooked data, so the same region always
//! gives the same views:
//! - **the densest spot**: the cell center with the most props within the streaming ring's
//!   load radius ([`densest_spot`]), seen by the chase camera at its nearest and its farthest
//!   zoom;
//! - **a summit**: the highest sample of the horizon map ([`highest_point`]), the chase camera
//!   at its farthest zoom looking a little below level towards the region's center, the
//!   horizon in view;
//! - **the overview** of the area around the origin, the character at the spawn point;
//! - **under a tree's crown** (milestone 11, D8 (a)): the character at the densest spot's
//!   nearest tree, the chase camera at its nearest zoom looking up as far as it can: the leaf
//!   cards' worst case, their masked fragments drawn over each other (with today's opaque
//!   crown, the baseline the cards are measured against).
//!
//! **What is measured**, frame by frame after the warm-up: the **CPU time** of the frame's own
//! work (update, extract, prepare, record and submit), then the GPU is waited for, so the CPU
//! time never includes a wait for the GPU and each frame's **GPU time** (the main pass's
//! timestamps) is its own; the median, the 95th percentile and the longest of each. The
//! triangles and draws by kind (terrain, props, far props, impostors, objects, other) and the GPU memory
//! by kind are the last frame's.
//!
//! **Shadows** (milestone 12): the GPU time runs from the first shadow pass to the end of the main
//! pass, and the shadow passes' own time (from the first's beginning to the last's end) is
//! reported apart using four pass-level timestamps when the adapter supports them; on a tile-based GPU passes
//! may overlap, so the parts need not add up to the whole. Each view is measured again without
//! shadows (`--no-shadows`: no shadow pass at all, not only no lookup), so the comparison gives
//! their real cost. The shadow casters' draws and triangles are their own kind, each cascade's
//! terrain apart from its meshes, and the shadow maps' memory its own column.

use std::fmt::Write as _;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use glam::{Vec2, Vec3};
use rol_world::RegionManifest;

use super::assets::cooked_root;
use super::capture::FRAME_STEP;
use super::cli::{StressOptions, WorldOptions};
use super::cooked::{REGION, read_cell_props, read_horizon_map, read_manifest};
use super::session::{CharacterCounts, Session};
use super::streaming::RING;
#[cfg(test)]
use crate::render::ShadowCounts;
use crate::render::{DrawCounts, GpuContext, KindCounts, MemoryUsage, OffscreenTarget};
use crate::scene::animated_actors::Crowd;
use crate::scene::camera::{
    CHASE_MAX_DISTANCE, CHASE_MIN_DISTANCE, CHASE_MIN_PITCH, CHASE_START_PITCH,
};
use crate::scene::character::SPAWN;
#[cfg(test)]
use crate::scene::effects::CROWD_EFFECT_SAMPLE;
use crate::scene::effects::{CROWD_EFFECT_COUNT, EffectStats, crowd_anchors};
use crate::scene::{Cameras, ViewMode};

/// The stress scene's image size (D11): a common desktop resolution, larger than the
/// captures' 1280 x 720.
pub const STRESS_WIDTH: u32 = 1920;
pub const STRESS_HEIGHT: u32 = 1080;
/// Frames rendered before measuring, so caches, pipelines and the clocks of the GPU settle.
pub const WARMUP_FRAMES: u32 = 120;
/// Frames measured per view.
pub const MEASURED_FRAMES: u32 = 300;
/// Debug text scale (the window's at scale factor 1).
const TEXT_SCALE: u32 = 2;
const COMBAT_HUD: &str = "combat with HUD";
/// The chase camera's pitch on the summit: a little above level (looking slightly down), as
/// milestone 8's horizon test looks.
const SUMMIT_PITCH: f32 = 0.05;
/// The chase camera's yaw at the densest spot: the window's starting yaw.
const DENSE_YAW: f32 = crate::scene::camera::CHASE_START_YAW;

/// One view of the stress scene: where the character stands, which camera looks and how.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StressView {
    pub name: &'static str,
    /// Where the character stands (x, z); its ring is loaded around it.
    pub start: Vec2,
    pub mode: ViewMode,
    /// The chase camera's yaw, pitch and wanted distance (the character view only).
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub crowd: bool,
}

impl StressView {
    fn crowd(&self) -> Crowd {
        Crowd {
            center: self.start,
            forward: -Vec2::new(self.yaw.sin(), self.yaw.cos()),
        }
    }

    /// Points `cameras` the way this view looks.
    pub fn configure(&self, cameras: &mut Cameras) {
        cameras.view = self.mode;
        if self.mode == ViewMode::Character {
            let chase = &mut cameras.character;
            chase.orbit.yaw = self.yaw;
            chase.orbit.pitch = self.pitch;
            chase.orbit.distance = self.distance;
            chase.wanted_distance = self.distance;
        }
    }
}

/// The cell center (x, z) with the most props within `radius` of it, and their number:
/// `cells` gives each cell's center and its props' world positions (x, z). Ties go to the
/// first cell given, so the same cells in the same order give the same spot. `None` without
/// cells.
pub fn densest_spot(
    cells: &[(Vec2, Vec<Vec2>)],
    radius: f32,
    cell_size: f32,
) -> Option<(Vec2, u32)> {
    // a cell whose center is farther than this has no prop within the radius
    let reach = radius + cell_size * std::f32::consts::FRAC_1_SQRT_2;
    let mut best: Option<(Vec2, u32)> = None;
    for &(center, _) in cells {
        let count = cells
            .iter()
            .filter(|(other, _)| other.distance(center) <= reach)
            .flat_map(|(_, props)| props)
            .filter(|prop| prop.distance(center) <= radius)
            .count() as u32;
        if best.is_none_or(|(_, most)| count > most) {
            best = Some((center, count));
        }
    }
    best
}

/// The (x, z) of the highest of `heights` (row by row, `samples_x` per row, the first at
/// `origin`, `spacing` meters apart). Ties go to the first. `None` without heights.
pub fn highest_point(
    heights: &[f32],
    samples_x: usize,
    origin: Vec2,
    spacing: f32,
) -> Option<Vec2> {
    let (index, _) =
        heights
            .iter()
            .enumerate()
            .fold(
                None,
                |best: Option<(usize, f32)>, (index, &height)| match best {
                    Some((_, highest)) if highest >= height => best,
                    _ => Some((index, height)),
                },
            )?;
    let (i, j) = (index % samples_x, index / samples_x);
    Some(origin + Vec2::new(i as f32, j as f32) * spacing)
}

/// The chase camera's yaw that looks from `from` towards `to` (horizontally): the camera sits
/// on the side opposite to where it looks. Looks along -z when the two are the same point.
pub fn yaw_towards(from: Vec2, to: Vec2) -> f32 {
    let direction = to - from;
    if direction.length() < 1.0 {
        return 0.0;
    }
    // the orbit's offset from its target is (sin yaw, cos yaw) on (x, z); the view looks
    // the other way
    (-direction.x).atan2(-direction.y)
}

/// The stress scene's views over the cooked region under `root` (see the module's
/// documentation).
pub fn stress_views(root: &Path) -> Result<Vec<StressView>, String> {
    let manifest = read_manifest(root, REGION).map_err(|error| error.to_string())?;
    let tree = manifest
        .prop_kinds
        .iter()
        .position(|kind| kind.name == "tree")
        .map(|index| index as u16);
    let cells_with_kinds = region_props(root, &manifest)?;
    let cells: Vec<(Vec2, Vec<Vec2>)> = cells_with_kinds
        .iter()
        .map(|(center, props)| (*center, props.iter().map(|&(at, _)| at).collect()))
        .collect();
    let grid = manifest.grid();
    let (dense, props) =
        densest_spot(&cells, RING.load_radius, grid.cell_size).ok_or("the region has no cells")?;
    // the densest spot's nearest tree (milestone 11, D8 (a)): the camera under its crown
    let under = cells_with_kinds
        .iter()
        .flat_map(|(_, props)| props)
        .filter(|&&(_, kind)| Some(kind) == tree)
        .map(|&(at, _)| at)
        .min_by(|a, b| a.distance(dense).total_cmp(&b.distance(dense)))
        .ok_or("the region has no tree")?;
    log::info!(
        "the densest spot is {dense}, {props} props within {} m",
        RING.load_radius
    );
    let horizon = read_horizon_map(root, REGION, &manifest).map_err(|error| error.to_string())?;
    let layout = horizon.layout();
    let (low, high) = grid.bounds();
    let summit = highest_point(
        &horizon.heights(),
        layout.samples_x() as usize,
        low,
        layout.spacing(manifest.spacing),
    )
    .ok_or("the horizon map has no samples")?;
    // a sample on the region's far edge belongs to no cell: step inside
    let summit = summit.min(high - Vec2::splat(1.0));
    let character = |name, start, distance| StressView {
        name,
        start,
        mode: ViewMode::Character,
        yaw: DENSE_YAW,
        pitch: CHASE_START_PITCH,
        distance,
        crowd: false,
    };
    Ok(vec![
        character("densest spot, nearest zoom", dense, CHASE_MIN_DISTANCE),
        character("densest spot, farthest zoom", dense, CHASE_MAX_DISTANCE),
        StressView {
            yaw: yaw_towards(summit, (low + high) / 2.0),
            pitch: SUMMIT_PITCH,
            ..character("summit, towards the horizon", summit, CHASE_MAX_DISTANCE)
        },
        StressView {
            mode: ViewMode::Overview,
            ..character("overview", SPAWN, CHASE_MAX_DISTANCE)
        },
        // milestone 11 (D8 (a)): the foliage's worst case, its fragments drawn over each other
        StressView {
            pitch: CHASE_MIN_PITCH,
            ..character("under a tree's crown", under, CHASE_MIN_DISTANCE)
        },
        character(
            COMBAT_HUD,
            SPAWN,
            crate::scene::camera::CHASE_START_DISTANCE,
        ),
        StressView {
            crowd: true,
            pitch: 0.035,
            ..character("200 characters, nearest zoom", dense, CHASE_MIN_DISTANCE)
        },
        StressView {
            crowd: true,
            pitch: 0.22,
            ..character("200 characters, farthest zoom", dense, CHASE_MAX_DISTANCE)
        },
    ])
}

/// A cell's center and its props' world positions (x, z) and kinds.
type CellProps = (Vec2, Vec<(Vec2, u16)>);

/// Every cell's center and its props' world positions (x, z) and kinds, in the manifest's cell
/// order.
fn region_props(root: &Path, manifest: &RegionManifest) -> Result<Vec<CellProps>, String> {
    let grid = manifest.grid();
    manifest
        .extent
        .cells()
        .map(|cell| {
            let corner = grid.corner(cell);
            let props =
                read_cell_props(root, REGION, manifest, cell).map_err(|error| error.to_string())?;
            Ok((
                corner + Vec2::splat(grid.cell_size / 2.0),
                props
                    .iter()
                    .map(|prop| {
                        (
                            corner + Vec2::new(prop.position[0], prop.position[2]),
                            prop.kind,
                        )
                    })
                    .collect(),
            ))
        })
        .collect()
}

/// The median, a high percentile and the longest of a series of times.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Timing {
    pub samples: usize,
    pub median: Duration,
    pub p95: Duration,
    pub longest: Duration,
}

impl Timing {
    /// Of `times` (in any order); `None` when empty. Percentiles by nearest rank: the
    /// smallest time at least that share of the series reaches.
    pub fn of(times: &[Duration]) -> Option<Self> {
        let mut sorted = times.to_vec();
        sorted.sort_unstable();
        let rank = |share: f64| {
            let index = (share * sorted.len() as f64).ceil() as usize;
            sorted[index.clamp(1, sorted.len()) - 1]
        };
        let longest = *sorted.last()?;
        Some(Self {
            samples: sorted.len(),
            median: rank(0.5),
            p95: rank(0.95),
            longest,
        })
    }
}

/// What one view measured.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewNumbers {
    pub effects: Vec<EffectNumbers>,
    pub view: StressView,
    /// Where the camera was at the last frame: its eye and the direction it looked.
    pub eye: Vec3,
    pub forward: Vec3,
    pub cpu: Timing,
    /// `None` when the GPU cannot time passes (no `TIMESTAMP_QUERY`). The shadow passes
    /// included (milestone 12).
    pub gpu: Option<Timing>,
    /// The shadow passes' own GPU time (milestone 12).
    pub gpu_shadows: Option<Timing>,
    /// The same view without shadows (`--no-shadows`, milestone 12): its CPU and GPU times.
    pub cpu_without_shadows: Timing,
    pub gpu_without_shadows: Option<Timing>,
    pub counts: DrawCounts,
    pub memory: MemoryUsage,
    /// The registered prop kinds' bytes (meshes and materials; part of the meshes' and
    /// textures').
    pub prop_kinds: u64,
    pub crowd: Option<[CrowdNumbers; 2]>,
}

/// The animation stage and the draw passes of one crowd run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrowdNumbers {
    pub animation: Timing,
    pub actors: CharacterCounts,
    pub draws: DrawCounts,
    pub memory: MemoryUsage,
}

/// One replay of an identical crowd sequence with a different effect setting.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectNumbers {
    pub label: &'static str,
    pub actors: CharacterCounts,
    pub stats: EffectStats,
    pub projectiles: crate::scene::projectiles::ProjectileCounts,
    pub cpu: Timing,
    pub animation: Timing,
    pub frame: Option<Timing>,
    pub scene: Option<Timing>,
    pub bloom: Option<Timing>,
    pub composition: Option<Timing>,
    pub draws: DrawCounts,
    pub memory: MemoryUsage,
}

/// The whole stress scene's report.
#[derive(Debug, Clone, PartialEq)]
pub struct StressReport {
    pub commit: String,
    pub profile: &'static str,
    pub system: String,
    pub adapter: String,
    pub width: u32,
    pub height: u32,
    pub warmup_frames: u32,
    pub measured_frames: u32,
    pub views: Vec<ViewNumbers>,
}

fn ms(duration: Duration) -> String {
    format!("{:.2}", duration.as_secs_f64() * 1000.0)
}

fn mib(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / f64::from(1 << 20))
}

fn draws(counts: KindCounts) -> String {
    format!("{} / {}", counts.draw_calls, counts.triangles)
}

impl StressReport {
    /// The report as Markdown, to read in a terminal or paste into a pull request.
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        // writing into a String cannot fail
        let _ = writeln!(out, "# Stress scene\n");
        let _ = writeln!(out, "- commit: {}", self.commit);
        let _ = writeln!(out, "- profile: {}", self.profile);
        let _ = writeln!(out, "- system: {}", self.system);
        let _ = writeln!(out, "- adapter: {}", self.adapter);
        let _ = writeln!(
            out,
            "- resolution: {} x {}, 4x MSAA",
            self.width, self.height
        );
        let _ = writeln!(
            out,
            "- frames per view: {} warm-up, {} measured",
            self.warmup_frames, self.measured_frames
        );
        let _ = writeln!(out, "\n## Frame times (ms)\n");
        let _ = writeln!(
            out,
            "With shadows: the GPU's time runs from the first shadow pass to the end of the \
             composition pass; the shadow passes' own time is apart (passes may overlap on a tile-based GPU, \
             so the parts need not add up to the whole).\n"
        );
        let _ = writeln!(
            out,
            "| view | cpu median | cpu p95 | cpu longest | gpu median | gpu p95 | gpu longest | shadow passes median | shadow passes p95 |"
        );
        let _ = writeln!(out, "|---|---|---|---|---|---|---|---|---|");
        let three = |timing: Option<Timing>| {
            timing.map_or_else(
                || ["n/a".to_owned(), "n/a".to_owned(), "n/a".to_owned()],
                |timing| [ms(timing.median), ms(timing.p95), ms(timing.longest)],
            )
        };
        for numbers in &self.views {
            let gpu = three(numbers.gpu);
            let shadows = three(numbers.gpu_shadows);
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                numbers.view.name,
                ms(numbers.cpu.median),
                ms(numbers.cpu.p95),
                ms(numbers.cpu.longest),
                gpu[0],
                gpu[1],
                gpu[2],
                shadows[0],
                shadows[1]
            );
        }
        let _ = writeln!(out, "\nWithout shadows (`--no-shadows`: no shadow pass):\n");
        let _ = writeln!(
            out,
            "| view | cpu median | cpu p95 | cpu longest | gpu median | gpu p95 | gpu longest |"
        );
        let _ = writeln!(out, "|---|---|---|---|---|---|---|");
        for numbers in &self.views {
            let gpu = three(numbers.gpu_without_shadows);
            let cpu = numbers.cpu_without_shadows;
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} |",
                numbers.view.name,
                ms(cpu.median),
                ms(cpu.p95),
                ms(cpu.longest),
                gpu[0],
                gpu[1],
                gpu[2]
            );
        }
        let _ = writeln!(
            out,
            "\nValid GPU timestamp samples (of {} frames per series):\n",
            self.measured_frames
        );
        let _ = writeln!(
            out,
            "| view | with shadows | shadow passes | without shadows |"
        );
        let _ = writeln!(out, "|---|---|---|---|");
        let samples = |timing: Option<Timing>| timing.map_or(0, |timing| timing.samples);
        for numbers in &self.views {
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} |",
                numbers.view.name,
                samples(numbers.gpu),
                samples(numbers.gpu_shadows),
                samples(numbers.gpu_without_shadows)
            );
        }
        let _ = writeln!(out, "\n## Draws / triangles\n");
        let _ = writeln!(
            out,
            "| view | terrain | props | far props | impostors | objects | other | post | total |"
        );
        let _ = writeln!(out, "|---|---|---|---|---|---|---|---|---|");
        for numbers in &self.views {
            let counts = numbers.counts;
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                numbers.view.name,
                draws(counts.terrain),
                draws(counts.props),
                draws(counts.far_props),
                draws(counts.impostors),
                draws(counts.objects),
                draws(counts.other),
                draws(counts.post),
                draws(counts.total())
            );
        }
        let _ = writeln!(
            out,
            "\n## Shadow casters, draws / triangles (terrain + meshes, per cascade)\n"
        );
        let _ = writeln!(
            out,
            "| view | cascade 1 | cascade 2 | cascade 3 | cascade 4 | all |"
        );
        let _ = writeln!(out, "|---|---|---|---|---|---|");
        for numbers in &self.views {
            let counts = numbers.counts;
            let cascade = |index: usize| {
                let shadows = counts.shadows[index];
                format!("{} + {}", draws(shadows.terrain), draws(shadows.meshes))
            };
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} |",
                numbers.view.name,
                cascade(0),
                cascade(1),
                cascade(2),
                cascade(3),
                draws(counts.shadow_casters())
            );
        }
        if self.views.iter().any(|numbers| numbers.crowd.is_some()) {
            let _ = writeln!(out, "\n## Animated characters\n");
            let _ = writeln!(
                out,
                "Actor and draw counts are from the last measured frame of each run. Casters are counted independently in each cascade.\n"
            );
            for numbers in &self.views {
                let Some([bare, shadowed]) = numbers.crowd else {
                    continue;
                };
                let _ = writeln!(out, "### {}\n", numbers.view.name);
                for (label, run) in [("Without shadows", bare), ("With shadows", shadowed)] {
                    let _ = writeln!(
                        out,
                        "- **{label}**. {} posed, {} visible, {:?} casters by cascade.",
                        run.actors.posed, run.actors.visible, run.actors.casters
                    );
                    let _ = writeln!(
                        out,
                        "  - CPU animation median / p95 / longest (ms): {} / {} / {}.",
                        ms(run.animation.median),
                        ms(run.animation.p95),
                        ms(run.animation.longest)
                    );
                    let all = run.draws;
                    let _ = writeln!(
                        out,
                        "  - Main-pass draws / triangles: {} total, {} skinned.",
                        draws(all.main()),
                        draws(all.skinned_main)
                    );
                    for (index, (all, skin)) in
                        all.shadows.iter().zip(all.skinned_shadows).enumerate()
                    {
                        let _ = writeln!(
                            out,
                            "  - Cascade {} draws / triangles: {} total, {} skinned.",
                            index + 1,
                            draws(all.total()),
                            draws(skin)
                        );
                    }
                    let memory = run.memory;
                    let _ = writeln!(
                        out,
                        "  - Palette upload: {} bytes. Palette buffer: {} bytes. Skin weights: {} bytes.",
                        memory.joint_palette, memory.joint_palette_buffer, memory.skin_weights
                    );
                }
                let _ = writeln!(out);
            }
        }
        if self.views.iter().any(|view| !view.effects.is_empty()) {
            let _ = writeln!(out, "\n## Effects crowd\n");
            let _ = writeln!(
                out,
                "The same 200 actors and camera play in all scripted runs. The fourth adds 50 concurrent projectile flights. The 900 ms sample shows 50 sites requesting a completed cast effect before budgeting. Positions use five rows, starting 17 m ahead and spaced 2 m apart, with lanes 1.55 m apart. The replay uses the authored cast and cooldown durations and draws the active-skill HUD. Caps are 64 emitters, 4,096 particles and 96 px per sprite.\n",
            );
            let _ = writeln!(
                out,
                "GPU medians in ms include valid sample counts. A paired scene median gives an estimate of the particles' cost. Composition includes the overlay.\n"
            );
            let timed = |timing: Option<Timing>| {
                timing.map_or_else(
                    || "n/a (0)".into(),
                    |value| format!("{} ({})", ms(value.median), value.samples),
                )
            };
            for numbers in self.views.iter().filter(|view| !view.effects.is_empty()) {
                let _ = writeln!(out, "### {}\n", numbers.view.name);
                for run in &numbers.effects {
                    let stats = run.stats;
                    let memory = run.memory;
                    let _ = writeln!(
                        out,
                        "- **{}**. {} posed, {} visible characters. Effects requested/drawn {}/{}. Emitters requested/selected {}/{}. Expired {}, culled {}, reduced {}, dropped {}.",
                        run.label,
                        run.actors.posed,
                        run.actors.visible,
                        stats.visible_effects,
                        stats.drawn_effects,
                        stats.requested_emitters,
                        stats.selected_emitters,
                        stats.expired,
                        stats.culled,
                        stats.reduced,
                        stats.dropped,
                    );
                    let _ = writeln!(
                        out,
                        "  - Projectiles requested/drawn {}/{}. Particles requested/selected {}/{}. Estimated projected sprite area {:.0} px². Particle draws / triangles {}. Post draws / triangles {}.",
                        run.projectiles.requested,
                        run.projectiles.drawn,
                        stats.requested_particles,
                        stats.selected_particles,
                        stats.projected_pixels,
                        draws(run.draws.particles),
                        draws(run.draws.post),
                    );
                    let _ = writeln!(
                        out,
                        "  - CPU median/p95 {} / {} ms. Clip and pose CPU median {} ms. GPU frame {}, scene {}, bloom {}, composition {}.",
                        ms(run.cpu.median),
                        ms(run.cpu.p95),
                        ms(run.animation.median),
                        timed(run.frame),
                        timed(run.scene),
                        timed(run.bloom),
                        timed(run.composition)
                    );
                    let _ = writeln!(
                        out,
                        "  - HDR scene {} bytes (logical, includes transient samples). Bloom textures {} bytes. Particle buffer {} bytes.",
                        memory.hdr_color, memory.bloom_targets, memory.particle_buffer,
                    );
                }
                let all = &numbers.effects;
                if let (Some(base), Some(sparks)) = (all[0].scene, all[1].scene) {
                    let delta = sparks.median.as_secs_f64() - base.median.as_secs_f64();
                    let _ = writeln!(
                        out,
                        "\nPaired median scene difference for particles: {:.2} ms.\n",
                        delta * 1000.0
                    );
                }
            }
        }
        let _ = writeln!(out, "\n## GPU memory (MiB)\n");
        let _ = writeln!(
            out,
            "| view | textures | of which impostor atlases | terrain layers | of which BC7 | meshes | terrain cells | horizon map | far props | of which prop kinds | shadow maps |"
        );
        let _ = writeln!(out, "|---|---|---|---|---|---|---|---|---|---|---|");
        for numbers in &self.views {
            let memory = numbers.memory;
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                numbers.view.name,
                // the impostors' atlases are textures too (milestone 11)
                mib(memory.textures + memory.impostors),
                mib(memory.impostors),
                mib(memory.terrain_layers),
                mib(memory.compressed),
                mib(memory.meshes),
                mib(memory.terrain_cells),
                mib(memory.terrain_horizon),
                mib(memory.far_props),
                mib(numbers.prop_kinds),
                mib(memory.shadow_maps)
            );
        }
        let _ = writeln!(out, "\n## Views\n");
        let _ = writeln!(out, "| view | character at | eye | looking along |");
        let _ = writeln!(out, "|---|---|---|---|");
        for numbers in &self.views {
            let (start, eye, forward) = (numbers.view.start, numbers.eye, numbers.forward);
            let _ = writeln!(
                out,
                "| {} | {:.1}, {:.1} | {:.1}, {:.1}, {:.1} | {:.3}, {:.3}, {:.3} |",
                numbers.view.name,
                start.x,
                start.y,
                eye.x,
                eye.y,
                eye.z,
                forward.x,
                forward.y,
                forward.z
            );
        }
        out
    }
}

/// Renders every view of `views` at `width` x `height`, `warmup` frames then `measured`
/// frames each, reports their costs and captures the two projectile views.
pub fn measure(
    views: &[StressView],
    resolution: (u32, u32),
    warmup: u32,
    measured: u32,
    commit: &str,
    report_path: Option<&Path>,
) -> Result<StressReport, String> {
    let (width, height) = resolution;
    let context = GpuContext::headless()?;
    let target = OffscreenTarget::new(&context, width, height);
    let mut numbers = Vec::with_capacity(views.len());
    for view in views {
        log::info!("measuring the view \"{}\"", view.name);
        numbers.push(measure_view(
            &context,
            &target,
            view,
            resolution,
            warmup,
            measured,
            report_path,
        )?);
    }
    let adapter = &context.adapter;
    Ok(StressReport {
        commit: commit.to_owned(),
        profile: if cfg!(debug_assertions) {
            "dev"
        } else {
            "release"
        },
        system: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        adapter: format!(
            "{} ({:?}, {:?}{})",
            adapter.name,
            adapter.backend,
            adapter.device_type,
            [adapter.driver.as_str(), adapter.driver_info.as_str()]
                .iter()
                .filter(|text| !text.is_empty())
                .fold(String::new(), |out, text| out + ", " + text)
        ),
        width,
        height,
        warmup_frames: warmup,
        measured_frames: measured,
        views: numbers,
    })
}

fn stress_presentation() -> Result<(rol_data::Tables, crate::ui::Catalogs), String> {
    let root = super::assets::asset_root();
    let tables = rol_data::Tables::read_with(rol_sim::TICK, |file| {
        std::fs::read(root.join("tables").join(file))
    })
    .map_err(|error| error.to_string())?;
    let catalog = |name| {
        std::fs::read_to_string(root.join("text").join(name)).map_err(|error| error.to_string())
    };
    let texts = crate::ui::Catalogs::parse(&catalog("en.ftl")?, &catalog("pt-BR.ftl")?)?;
    Ok((tables, texts))
}

fn skill_book_stress_inventory(tables: &rol_data::Tables) -> rol_protocol::InventoryState {
    let blade = rol_protocol::ItemState {
        instance: 1,
        definition: 2,
        condition: 24,
        ..Default::default()
    };
    let hand = rol_protocol::HandStats {
        attack: 17,
        interval_ticks: 16,
        edge_reach: 1.6,
    };
    rol_protocol::InventoryState {
        revision: 1,
        main_hand: Some(blade),
        hand,
        progression: Some(rol_protocol::ProgressionState {
            level: 2,
            class: 4,
            experience: 22,
            threshold: Some(45),
            attribute_points: 1,
            skill_points: 0,
            attributes: [12, 10, 10, 9, 10, 10],
            destinations: [Some(10), Some(11), None, None],
            maximum_health: 107,
            defence: 6,
            hit: 10,
            dodge: 9,
            critical_chance: 7,
            speed: 5.0,
            passives: std::array::from_fn(|index| {
                tables.passives().get(index).map(|passive| {
                    let active = passive.id == 5;
                    rol_protocol::PassiveState {
                        skill: passive.id,
                        rank: u8::from(active),
                        active,
                        can_buy: false,
                    }
                })
            }),
        }),
        ..Default::default()
    }
}

/// Add the online HUD to its own view so the previous views remain comparable.
fn show_combat_hud(session: &mut Session, frames: u32) -> Result<(), String> {
    use super::capture::{
        RemoteWalk, SCRIPTED_OWN, SCRIPTED_REMOTE, SCRIPTED_WELCOME_TICK, scripted_welcome,
    };
    use crate::net::ScriptedLink;
    use crate::ui::Language;

    let (tables, texts) = stress_presentation()?;
    let at = SPAWN - Vec2::new(4.0, 3.5);
    let mut welcome = scripted_welcome(
        session,
        RemoteWalk {
            from: at,
            to: at,
            speed: 2.0,
        },
    );
    let kind = &tables.monsters()[0];
    welcome.actors[1].what = rol_protocol::ActorKind::Monster { kind: kind.id };
    welcome.actors[1].health = kind.combat.health;
    welcome.actors[1].maximum_health = kind.combat.health;
    let (link, script) = ScriptedLink::new();
    let mut online = super::online::Online::new(Box::new(link), "stress".into(), &welcome);
    online.set_combat_presentation(&tables, &texts, Language::English)?;
    online.select(Some(SCRIPTED_REMOTE));
    let inventory = skill_book_stress_inventory(&tables);
    let hand = inventory.hand;
    script.push(rol_protocol::ServerMessage::Inventory(Box::new(inventory)));
    script.push(rol_protocol::ServerMessage::EquipmentChanged {
        actor: SCRIPTED_OWN,
        visual: Some(2),
        tick: SCRIPTED_WELCOME_TICK,
    });
    use rol_protocol::{EffectKind, EffectState, ServerMessage, SkillCooldown, SkillState};
    script.push(ServerMessage::SkillState(SkillState {
        mana: 18,
        maximum_mana: 24,
        global_ready: SCRIPTED_WELCOME_TICK + 5,
        cooldowns: [
            Some(SkillCooldown {
                skill: 7,
                ready: SCRIPTED_WELCOME_TICK + 50,
            }),
            None,
            None,
            None,
        ],
    }));
    let ticks = u64::from(frames) * FRAME_STEP.as_nanos() as u64 / rol_sim::TICK.as_nanos() as u64;
    for offset in (0..=ticks).step_by(16) {
        script.push(rol_protocol::ServerMessage::Strike {
            attacker: SCRIPTED_OWN,
            defender: SCRIPTED_REMOTE,
            presentation: rol_protocol::MeleePresentation {
                visual: Some(2),
                interval_ticks: hand.interval_ticks,
            },
            outcome: rol_protocol::MeleeOutcome::Hit {
                damage: 10,
                health: kind.combat.health / 2,
            },
            tick: SCRIPTED_WELCOME_TICK + offset,
        });
    }
    for offset in (0..=ticks).step_by(80) {
        let tick = SCRIPTED_WELCOME_TICK + offset;
        for (actor, kind) in [
            (SCRIPTED_OWN, EffectKind::Haste),
            (SCRIPTED_REMOTE, EffectKind::Slow),
            (SCRIPTED_REMOTE, EffectKind::Poison),
        ] {
            let effect = EffectState {
                kind,
                source: SCRIPTED_OWN,
                start: tick,
                expiry: tick + 60 + u64::from(kind == EffectKind::Poison) * 10,
            };
            script.push(ServerMessage::EffectChanged {
                actor,
                effect,
                active: true,
                tick,
            });
            script.push(ServerMessage::EffectChanged {
                actor,
                effect,
                active: false,
                tick: effect.expiry,
            });
        }
        script.push(ServerMessage::SkillHeal {
            execution: tick,
            caster: SCRIPTED_OWN,
            target: SCRIPTED_OWN,
            applied: 16,
            health: 100,
            tick,
        });
        for pulse in [20, 40, 60] {
            script.push(ServerMessage::PoisonPulse {
                source: SCRIPTED_OWN,
                target: SCRIPTED_REMOTE,
                damage: 2,
                health: (kind.combat.health / 2).saturating_sub(pulse as u32 / 10),
                tick: tick + pulse,
            });
        }
    }
    session.go_online(online);
    session.toggle_bag();
    session.toggle_skill_book();
    Ok(())
}

struct ProjectileReplay {
    script: crate::net::Script,
    templates: Vec<rol_protocol::ProjectileLaunch>,
}

impl ProjectileReplay {
    fn feed(&self, wave: u64) {
        for template in &self.templates {
            let offset = wave * 9;
            self.script
                .push(rol_protocol::ServerMessage::ProjectileLaunched(
                    rol_protocol::ProjectileLaunch {
                        id: template.id + wave * CROWD_EFFECT_COUNT as u64,
                        release: template.release + offset,
                        due: template.due + offset,
                        ..*template
                    },
                ));
        }
    }
}

fn show_cast_replay(
    session: &mut Session,
    crowd: Crowd,
    frames: u32,
    projectiles: bool,
) -> Result<([Vec3; CROWD_EFFECT_COUNT], Option<ProjectileReplay>), String> {
    use crate::net::{ScriptedLink, Welcomed};
    use crate::scene::animated_actors::Look;
    use rol_protocol::{
        ActorKind, ActorPresent, CastPhase, CastState, Position, ServerMessage, WalkState,
    };

    const WELCOME: u64 = 100;
    let (tables, texts) = stress_presentation()?;
    let skill = tables
        .skills()
        .first()
        .ok_or("the replay needs the authored skill")?;
    let sites = crowd_anchors(crowd, &session.scene.ground, 0.0)
        .ok_or("cast crowd cannot be placed on the loaded ground")?;
    let mut inputs = Vec::with_capacity(Crowd::COUNT);
    crowd.place(&session.scene.ground, 0.0, &mut inputs);
    if inputs.len() != Crowd::COUNT {
        return Err("every crowd actor needs ground under it".to_owned());
    }
    let height = session
        .scene
        .ground
        .height(crowd.center.x, crowd.center.y)
        .ok_or("the scripted viewer needs ground")?;
    let protocol_position = |at: Vec3| Position {
        x: at.x,
        y: at.y,
        z: at.z,
    };
    let standing = |at| WalkState {
        tick: WELCOME,
        from: protocol_position(at),
        goal: None,
        speed: 0.0,
    };
    let viewer = ActorPresent {
        id: 1,
        what: ActorKind::Player {
            name: "Viewer".to_owned(),
        },
        walk: standing(Vec3::new(crowd.center.x, height, crowd.center.y)),
        health: 100,
        maximum_health: 100,
        facing: crowd.forward.to_array(),
        equipment: None,
    };
    let mut actors = vec![viewer];
    actors.extend(inputs.iter().map(|actor| ActorPresent {
        id: actor.id + 2,
        what: match actor.look {
            Look::Mossback => ActorKind::Monster { kind: 1 },
            Look::Guard => ActorKind::Monster { kind: 2 },
            Look::Player => ActorKind::Player {
                name: format!("Player {}", actor.id),
            },
        },
        walk: standing(actor.feet),
        health: 100,
        maximum_health: 100,
        facing: actor.facing.to_array(),
        equipment: actor.equipment,
    }));
    let welcome = Welcomed {
        player: 1,
        tick: WELCOME,
        area_of_interest: 150.0,
        actors,
    };
    let (link, script) = ScriptedLink::new();
    let mut online = super::online::Online::new(Box::new(link), "cast replay".into(), &welcome);
    online.set_combat_presentation(&tables, &texts, crate::ui::Language::English)?;
    online.omit_viewer_model();
    let mut inventory = skill_book_stress_inventory(&tables);
    if projectiles {
        use rol_protocol::{BagEntry, ItemState, StackState};
        inventory.main_hand = Some(ItemState {
            instance: 3,
            definition: 3,
            condition: 19,
            repair_quote: 1,
            grade: 2,
            socket: rol_protocol::SocketState::Filled(15),
        });
        inventory.hand = rol_protocol::HandStats {
            attack: 19,
            interval_ticks: 18,
            edge_reach: 10.0,
        };
        inventory.loaded = [
            Some(StackState {
                definition: 12,
                quantity: 19,
                ready: 0,
            }),
            Some(StackState {
                definition: 13,
                quantity: 24,
                ready: 0,
            }),
        ];
        inventory.bag = std::array::from_fn(|index| {
            let supply = tables.supplies().get(index % tables.supplies().len())?;
            Some(BagEntry::Stack(StackState {
                definition: supply.id,
                quantity: (index as u16 + 2).min(supply.limit),
                ready: 0,
            }))
        });
    }
    script.push(ServerMessage::Inventory(Box::new(inventory)));
    let period = (skill.cast_ms + skill.cooldown_ms) / rol_sim::TICK.as_millis() as u64 + 2;
    let windup = skill.cast_ms / rol_sim::TICK.as_millis() as u64;
    let ticks =
        u64::from(frames) * FRAME_STEP.as_nanos() as u64 / rol_sim::TICK.as_nanos() as u64 + 20;
    let mut casters = Vec::with_capacity(CROWD_EFFECT_COUNT);
    for &at in &sites {
        let caster = inputs
            .iter()
            .filter(|actor| actor.look == Look::Player && !casters.contains(&actor.id))
            .min_by(|left, right| {
                left.feet
                    .distance_squared(at)
                    .total_cmp(&right.feet.distance_squared(at))
            })
            .ok_or("every cast needs a distinct crowd player")?;
        casters.push(caster.id);
    }
    script.push(ServerMessage::SkillState(rol_protocol::SkillState {
        mana: 18,
        maximum_mana: 24,
        ..Default::default()
    }));
    let selected = casters[0] + 2;
    online.select(Some(selected));
    for (cycle, offset) in (0..=ticks).step_by(period as usize).enumerate() {
        let tick = WELCOME + offset + 14;
        script.push(ServerMessage::EffectChanged {
            actor: selected,
            effect: rol_protocol::EffectState {
                kind: rol_protocol::EffectKind::Haste,
                source: selected,
                start: tick,
                expiry: tick + 60,
            },
            active: true,
            tick,
        });
        for (index, (&at, &caster)) in sites.iter().zip(&casters).enumerate() {
            let start = WELCOME + offset + 2;
            let cast = CastState {
                execution: (cycle * CROWD_EFFECT_COUNT + index + 1) as u64,
                caster: caster + 2,
                skill: skill.id,
                epicenter: protocol_position(at),
                start,
                due: start + windup,
            };
            script.push(ServerMessage::CastCue {
                cast,
                phase: CastPhase::Started,
                tick: cast.start,
            });
            script.push(ServerMessage::CastCue {
                cast,
                phase: CastPhase::Completed,
                tick: cast.due,
            });
        }
    }
    let projectile_replay = projectiles.then(|| {
        let direction = Vec3::new(crowd.forward.x, 0.0, crowd.forward.y);
        let templates = sites
            .iter()
            .zip(casters)
            .enumerate()
            .map(|(index, (&at, caster))| rol_protocol::ProjectileLaunch {
                id: index as u64 + 1,
                attacker: caster + 2,
                defender: 0,
                origin: protocol_position(at + Vec3::Y - direction * 3.0),
                aim: protocol_position(at + Vec3::Y + direction * 3.0),
                release: WELCOME + 13,
                due: WELCOME + 22,
                visual: 3 + (index % 3) as u16,
                interval_ticks: [18, 26, 32][index % 3],
            })
            .collect();
        let replay = ProjectileReplay { script, templates };
        replay.feed(0);
        replay
    });
    session.go_online(online);
    session.toggle_skill_book();
    Ok((sites, projectile_replay))
}

fn measure_view(
    context: &GpuContext,
    target: &OffscreenTarget,
    view: &StressView,
    resolution: (u32, u32),
    warmup: u32,
    measured: u32,
    report_path: Option<&Path>,
) -> Result<ViewNumbers, String> {
    let (width, height) = resolution;
    let mut session = Session::new_at(
        context,
        OffscreenTarget::FORMAT,
        width,
        height,
        TEXT_SCALE,
        view.start,
        &WorldOptions {
            capsule_actors: !view.crowd,
            ..WorldOptions::default()
        },
    )?;
    if view.crowd {
        session.show_crowd(view.crowd());
    }
    view.configure(&mut session.cameras);
    if view.name == COMBAT_HUD {
        show_combat_hud(&mut session, warmup + 2 * (measured + 1))?;
    }
    // every frame waits for the cells in flight, so a view is measured with its ring loaded
    session.make_reproducible();
    let frame = |session: &mut Session, step| render_sample(session, context, target, step);
    for index in 0..warmup {
        frame(
            &mut session,
            if index == 0 {
                Duration::ZERO
            } else {
                FRAME_STEP
            },
        );
    }
    // with shadows, then without (milestone 12): the comparison is their real cost
    let series = |session: &mut Session, shadows: bool| {
        session.show_shadows = shadows;
        // a frame for the change to settle (the first frame without shadows still reads the
        // timer armed with them)
        frame(session, FRAME_STEP);
        let (mut cpu, mut gpu, mut gpu_shadows) = (Vec::new(), Vec::new(), Vec::new());
        let mut animation = Vec::with_capacity(measured as usize);
        for _ in 0..measured {
            let (cpu_time, gpu_time) = frame(session, FRAME_STEP);
            cpu.push(cpu_time);
            if view.crowd {
                animation.push(session.animation_time());
            }
            gpu.extend(gpu_time.and_then(|times| times.frame));
            gpu_shadows.extend(gpu_time.and_then(|times| times.shadows));
        }
        let crowd = view.crowd.then(|| CrowdNumbers {
            animation: Timing::of(&animation).unwrap_or_default(),
            actors: session.character_counts(),
            draws: session.draw_counts(),
            memory: session.memory(),
        });
        (cpu, gpu, gpu_shadows, crowd)
    };
    let (cpu_bare, gpu_bare, _, crowd_bare) = series(&mut session, false);
    let (cpu, gpu, gpu_shadows, crowd_shadowed) = series(&mut session, true);
    let viewpoint = session.cameras.active().viewpoint();
    let effects = if view.crowd {
        measure_effects(
            context,
            target,
            view,
            resolution,
            warmup,
            measured,
            report_path,
        )?
    } else {
        Vec::new()
    };
    Ok(ViewNumbers {
        effects,
        view: *view,
        eye: viewpoint.eye,
        forward: viewpoint.forward,
        cpu: Timing::of(&cpu).unwrap_or_default(),
        gpu: Timing::of(&gpu),
        gpu_shadows: Timing::of(&gpu_shadows),
        cpu_without_shadows: Timing::of(&cpu_bare).unwrap_or_default(),
        gpu_without_shadows: Timing::of(&gpu_bare),
        counts: session.draw_counts(),
        memory: session.memory(),
        prop_kinds: session.streaming().props.bytes,
        crowd: crowd_bare
            .zip(crowd_shadowed)
            .map(|(bare, shadowed)| [bare, shadowed]),
    })
}

fn render_sample(
    session: &mut Session,
    context: &GpuContext,
    target: &OffscreenTarget,
    step: Duration,
) -> (Duration, Option<crate::render::GpuTimes>) {
    let start = Instant::now();
    session.record_frame_time(FRAME_STEP);
    session.update(step);
    let commands = session.render(context, target.view());
    context.queue.submit(Some(commands));
    let cpu = start.elapsed();
    session.submitted(cpu);
    (cpu, session.wait_for_last_frame(context))
}

fn measure_effects(
    context: &GpuContext,
    target: &OffscreenTarget,
    view: &StressView,
    resolution: (u32, u32),
    warmup: u32,
    measured: u32,
    report_path: Option<&Path>,
) -> Result<Vec<EffectNumbers>, String> {
    let (width, height) = resolution;
    let mut numbers = Vec::with_capacity(5);
    for (label, particles, bloom, projectiles, bag) in [
        ("HDR", false, false, false, false),
        ("HDR and particles", true, false, false, false),
        ("HDR, particles and bloom", true, true, false, false),
        (
            "HDR, particles, bloom and projectiles",
            true,
            true,
            true,
            false,
        ),
        (
            "HDR, particles, bloom and projectiles with inventory",
            true,
            true,
            true,
            true,
        ),
    ] {
        let mut session = Session::new_at(
            context,
            OffscreenTarget::FORMAT,
            width,
            height,
            TEXT_SCALE,
            view.start,
            &WorldOptions::default(),
        )?;
        if !bloom {
            session.post.bloom_strength = 0.0;
        }
        let (sites, replay) =
            show_cast_replay(&mut session, view.crowd(), warmup + measured, projectiles)?;
        if bag {
            session.toggle_bag();
        }
        session.set_cast_particles(particles);
        view.configure(&mut session.cameras);
        session.make_reproducible();
        render_sample(&mut session, context, target, Duration::from_millis(900));
        if bag
            && let Some(click) = session
                .online()
                .and_then(|online| online.inventory_click(crate::ui::EquipmentSlot::InspectHand))
        {
            session.click(super::click::ClickTarget::Interface(Some(click)));
        }
        let actors = session.character_counts();
        if actors.posed != Crowd::COUNT {
            return Err(format!(
                "{}: {} posed replay actors, expected {}",
                view.name,
                actors.posed,
                Crowd::COUNT
            ));
        }
        let stats = session.effect_stats();
        if particles
            && (session.visible_effect_sites(&sites) != CROWD_EFFECT_COUNT
                || stats.visible_effects != CROWD_EFFECT_COUNT)
        {
            return Err(format!(
                "{}: {} visible impact centers and {} requested effects, expected {CROWD_EFFECT_COUNT}",
                view.name,
                session.visible_effect_sites(&sites),
                stats.visible_effects
            ));
        }
        let draws = session.draw_counts();
        let memory = session.memory();
        let projectile_counts = session.projectile_counts();
        if projectiles && projectile_counts.requested != CROWD_EFFECT_COUNT {
            return Err(format!(
                "{}: expected {CROWD_EFFECT_COUNT} flights at the effect sample, got {}",
                view.name, projectile_counts.requested
            ));
        }
        if projectiles && let Some(report_path) = report_path {
            let suffix = match (bag, view.distance == CHASE_MIN_DISTANCE) {
                (false, true) => "-projectiles-near.bmp",
                (false, false) => "-projectiles-far.bmp",
                (true, true) => "-inventory-near.bmp",
                (true, false) => "-inventory-far.bmp",
            };
            let mut name = report_path.file_stem().unwrap_or_default().to_os_string();
            name.push(suffix);
            let capture = report_path.with_file_name(name);
            std::fs::write(&capture, target.read(context)?.to_bmp())
                .map_err(|error| format!("cannot write {}: {error}", capture.display()))?;
        }
        let feed = |frame: u32| {
            if frame.is_multiple_of(27)
                && let Some(replay) = &replay
            {
                replay.feed(u64::from(frame / 27) + 1);
            }
        };
        for frame in 0..warmup {
            feed(frame);
            render_sample(&mut session, context, target, FRAME_STEP);
        }
        let (mut cpu, mut animation, mut frame, mut scene, mut bloom, mut composition) = (
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        for frame_index in warmup..warmup + measured {
            feed(frame_index);
            let (time, gpu) = render_sample(&mut session, context, target, FRAME_STEP);
            cpu.push(time);
            animation.push(session.animation_time());
            if let Some(gpu) = gpu {
                frame.extend(gpu.frame);
                scene.extend(gpu.scene);
                bloom.extend(gpu.bloom);
                composition.extend(gpu.composition);
            }
        }
        numbers.push(EffectNumbers {
            label,
            actors,
            stats,
            projectiles: projectile_counts,
            draws,
            memory,
            cpu: Timing::of(&cpu).unwrap_or_default(),
            animation: Timing::of(&animation).unwrap_or_default(),
            frame: Timing::of(&frame),
            scene: Timing::of(&scene),
            bloom: Timing::of(&bloom),
            composition: Timing::of(&composition),
        });
    }
    Ok(numbers)
}

/// The stress mode: finds the views, measures them, writes the report and prints it.
pub fn run_stress(options: &StressOptions) -> ExitCode {
    if let Some(parent) = options.path.parent()
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        log::error!("cannot create {}: {error}", parent.display());
        return ExitCode::FAILURE;
    }
    let report = stress_views(&cooked_root()).and_then(|views| {
        measure(
            &views,
            (STRESS_WIDTH, STRESS_HEIGHT),
            WARMUP_FRAMES,
            MEASURED_FRAMES,
            &options.commit,
            Some(&options.path),
        )
    });
    let report = match report {
        Ok(report) => report.to_markdown(),
        Err(error) => {
            log::error!("{error}");
            return ExitCode::FAILURE;
        }
    };
    match std::fs::write(&options.path, &report) {
        Ok(()) => {
            log::info!("wrote {}\n{report}", options.path.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            log::error!("cannot write {}: {error}", options.path.display());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn the_effect_stress_scene_records_combined_work() {
        use crate::scene::effects::{
            CROWD_EFFECT_AUDIENCE, EffectCatalog, Effects, crowd_anchors, seed_crowd_effects,
        };
        use crate::scene::lod::Frustum;

        let catalog = EffectCatalog::decode(
            "catalog.ron",
            include_bytes!("../../../../assets/effects/catalog.ron"),
        )
        .unwrap_or_else(|error| panic!("{error}"));
        let ground = rol_world::Heightmap::flat(129, 1.0, Vec2::splat(-64.0), 0.0)
            .expect("valid flat heightmap");
        let mut snapshots = Vec::new();
        for (name, distance, pitch) in [
            ("near", CHASE_MIN_DISTANCE, 0.035),
            ("far", CHASE_MAX_DISTANCE, 0.22),
        ] {
            let view = StressView {
                name,
                start: Vec2::ZERO,
                mode: ViewMode::Character,
                yaw: DENSE_YAW,
                pitch,
                distance,
                crowd: true,
            };
            let mut cameras = Cameras::default();
            view.configure(&mut cameras);
            cameras.character.follow(Vec3::Y * 1.6, &ground, 1.0);
            let viewpoint = cameras.active().viewpoint();
            let size = Vec2::new(STRESS_WIDTH as f32, STRESS_HEIGHT as f32);
            let sites = crowd_anchors(view.crowd(), &ground, catalog.melee.defender_height)
                .expect("all effect sites have ground");
            for site in sites {
                let pixel = viewpoint
                    .project(site, size)
                    .expect("site in front of camera");
                assert!(
                    pixel.cmpge(Vec2::ZERO).all() && pixel.cmplt(size).all(),
                    "{name}: {pixel}"
                );
            }
            let frustum = Frustum::of_view(&viewpoint, size.x / size.y);
            let mut actors = Vec::new();
            view.crowd()
                .place(&ground, CROWD_EFFECT_SAMPLE as f32, &mut actors);
            assert_eq!(actors.len(), 200);
            let fixture = || {
                let mut effects = Effects::default();
                seed_crowd_effects(&mut effects, &catalog.melee, &sites, 0.0, 0);
                effects.extract(
                    CROWD_EFFECT_SAMPLE,
                    &viewpoint,
                    size,
                    &frustum,
                    CROWD_EFFECT_AUDIENCE,
                );
                (effects.stats(), effects.emitters().to_vec())
            };
            let (stats, records) = fixture();
            assert_eq!((stats, records), fixture());
            assert_eq!(stats.visible_effects, 50);
            assert_eq!(stats.requested_emitters, 100);
            assert_eq!(stats.selected_emitters, 64);
            assert_eq!(stats.dropped, 36);
            let blank = report_view_without_gpu(view);
            let mut numbers = blank;
            numbers.effects = vec![
                EffectNumbers {
                    label: "HDR",
                    actors: CharacterCounts {
                        posed: actors.len(),
                        ..CharacterCounts::default()
                    },
                    stats: EffectStats::default(),
                    projectiles: Default::default(),
                    cpu: Timing::default(),
                    animation: Timing::default(),
                    frame: None,
                    scene: None,
                    bloom: None,
                    composition: None,
                    draws: DrawCounts::default(),
                    memory: MemoryUsage::default(),
                };
                3
            ];
            numbers.effects[1].stats = stats;
            snapshots.push(numbers);
        }
        let markdown = StressReport {
            views: snapshots,
            ..report()
        }
        .to_markdown();
        assert!(markdown.contains("## Effects crowd"));
        assert!(markdown.contains("Emitters requested/selected 100/64"));
        assert!(markdown.contains("composition n/a (0)"));
        assert!(markdown.contains("Particle buffer"));
    }

    /// `[check: stress scene tests]`: the densest spot is the cell center with the most props
    /// within the radius, counting the neighbors' props too, and ties go to the first cell.
    #[test]
    fn the_densest_spot_counts_the_props_around_each_cell_center() {
        let cells = vec![
            // a cell with 3 props near its center
            (Vec2::new(128.0, 128.0), vec![Vec2::new(120.0, 128.0); 3]),
            // a cell with 2 props, but its neighbor's 3 are within the radius too
            (Vec2::new(384.0, 128.0), vec![Vec2::new(470.0, 130.0); 2]),
            // far away, 4 props
            (Vec2::new(5000.0, 128.0), vec![Vec2::new(5000.0, 120.0); 4]),
        ];
        assert_eq!(
            densest_spot(&cells, 300.0, 256.0),
            Some((Vec2::new(384.0, 128.0), 5))
        );
        // within 100 m each counts only its own: the far cell wins
        assert_eq!(
            densest_spot(&cells, 100.0, 256.0),
            Some((Vec2::new(5000.0, 128.0), 4))
        );
        // ties go to the first cell
        let tied = vec![
            (Vec2::ZERO, vec![Vec2::ZERO]),
            (Vec2::X * 900.0, vec![Vec2::X * 900.0]),
        ];
        assert_eq!(densest_spot(&tied, 100.0, 256.0), Some((Vec2::ZERO, 1)));
        assert_eq!(densest_spot(&[], 100.0, 256.0), None);
    }

    /// `[check: stress scene tests]`: over the cooked test region the views are found the
    /// same every time: the densest spot a cell center inside the region, the summit inside
    /// it, the overview at the spawn.
    #[test]
    fn the_cooked_region_always_gives_the_same_views() {
        use crate::app::cooked::tests::cooked_test_region;

        let manifest = cooked_test_region();
        let views = stress_views(&cooked_root()).expect("the views");
        assert_eq!(views, stress_views(&cooked_root()).expect("the views"));
        let grid = manifest.grid();
        let names: Vec<&str> = views.iter().map(|view| view.name).collect();
        assert_eq!(
            names,
            [
                "densest spot, nearest zoom",
                "densest spot, farthest zoom",
                "summit, towards the horizon",
                "overview",
                "under a tree's crown",
                COMBAT_HUD,
                "200 characters, nearest zoom",
                "200 characters, farthest zoom",
            ]
        );
        let dense = views[0].start;
        let cell = grid.cell_of(dense.x, dense.y).expect("inside the region");
        assert_eq!(dense, grid.corner(cell) + Vec2::splat(grid.cell_size / 2.0));
        assert_eq!(views[1].start, dense);
        assert_eq!(
            (views[0].distance, views[1].distance),
            (CHASE_MIN_DISTANCE, CHASE_MAX_DISTANCE)
        );
        assert!(grid.cell_of(views[2].start.x, views[2].start.y).is_some());
        assert_eq!((views[3].start, views[3].mode), (SPAWN, ViewMode::Overview));
        // changed by design (milestone 11, D8 (a)): a fifth view, under the crown of a tree of
        // the cooked region, the nearest to the densest spot (within a ring's radius of it)
        let under = &views[4];
        assert_eq!(
            (under.distance, under.pitch, under.mode),
            (CHASE_MIN_DISTANCE, CHASE_MIN_PITCH, ViewMode::Character)
        );
        assert!(under.start.distance(dense) < RING.load_radius);
        let cell = grid
            .cell_of(under.start.x, under.start.y)
            .expect("inside the region");
        let tree = manifest
            .prop_kinds
            .iter()
            .position(|kind| kind.name == "tree")
            .expect("trees") as u16;
        let props = read_cell_props(&cooked_root(), REGION, manifest, cell).expect("its props");
        let corner = grid.corner(cell);
        assert!(props.iter().any(|prop| {
            prop.kind == tree
                && corner + Vec2::new(prop.position[0], prop.position[2]) == under.start
        }));
    }

    #[test]
    fn the_character_stress_views_place_200_instances() {
        use crate::app::cooked::tests::cooked_test_region;

        cooked_test_region();
        let views = stress_views(&cooked_root()).unwrap();
        let [near, far] = &views[6..] else {
            panic!("two character views")
        };
        assert_eq!(near.start, views[0].start);
        assert_eq!(near.start, far.start);
        assert!(near.crowd && far.crowd);
        assert_eq!(
            (near.distance, far.distance),
            (CHASE_MIN_DISTANCE, CHASE_MAX_DISTANCE)
        );
        let ground =
            rol_world::Heightmap::flat(129, 1.0, near.start - Vec2::splat(64.0), 0.0).unwrap();
        let mut a = Vec::new();
        let mut b = Vec::new();
        near.crowd().place(&ground, 0.5, &mut a);
        far.crowd().place(&ground, 0.5, &mut b);
        assert_eq!(a.len(), 200);
        assert_eq!(
            a.iter().map(|actor| actor.feet).collect::<Vec<_>>(),
            b.iter().map(|actor| actor.feet).collect::<Vec<_>>()
        );
        assert!(
            a.iter()
                .any(|actor| actor.look == crate::scene::animated_actors::Look::Player)
        );
        b.clear();
        far.crowd().place(&ground, 1.0, &mut b);
        assert!(a.iter().zip(&b).all(|(from, to)| from.id == to.id));
        assert!(
            a.iter()
                .zip(&b)
                .filter(|(from, to)| from.feet != to.feet)
                .count()
                > 190
        );
    }

    /// The summit is the highest sample (the first of equal ones), placed on the grid.
    #[test]
    fn the_summit_is_the_highest_sample() {
        let heights = [1.0, 5.0, 2.0, 5.0, 0.0, 4.0];
        assert_eq!(
            highest_point(&heights, 3, Vec2::new(-10.0, -20.0), 8.0),
            Some(Vec2::new(-2.0, -20.0))
        );
        let heights = [1.0, 2.0, 3.0, 9.0];
        assert_eq!(
            highest_point(&heights, 2, Vec2::ZERO, 8.0),
            Some(Vec2::new(8.0, 8.0))
        );
        assert_eq!(highest_point(&[], 2, Vec2::ZERO, 8.0), None);
    }

    /// The summit's camera looks towards the region's center.
    #[test]
    fn the_yaw_looks_towards_the_target() {
        for to in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y, Vec2::new(3.0, -4.0)] {
            let mut cameras = Cameras::default();
            StressView {
                name: "test",
                start: Vec2::ZERO,
                mode: ViewMode::Character,
                yaw: yaw_towards(Vec2::ZERO, to * 100.0),
                pitch: 0.0,
                distance: 10.0,
                crowd: false,
            }
            .configure(&mut cameras);
            let forward = cameras.character.orbit.viewpoint().forward;
            let along = Vec2::new(forward.x, forward.z);
            assert!(along.distance(to.normalize()) < 1e-5, "{to}: {forward}");
        }
        assert_eq!(yaw_towards(Vec2::ONE, Vec2::ONE), 0.0);
    }

    /// Nearest-rank percentiles: the median of 1..=10 ms is 5, the 95th 10, the longest 10.
    #[test]
    fn timings_are_the_median_the_95th_percentile_and_the_longest() {
        let times: Vec<Duration> = (1..=10).rev().map(|k| MS * k).collect();
        assert_eq!(
            Timing::of(&times),
            Some(Timing {
                samples: 10,
                median: MS * 5,
                p95: MS * 10,
                longest: MS * 10
            })
        );
        let times: Vec<Duration> = (1..=100).map(|k| MS * k).collect();
        let timing = Timing::of(&times).expect("times");
        assert_eq!((timing.median, timing.p95), (MS * 50, MS * 95));
        assert_eq!(Timing::of(&[MS]).map(|timing| timing.p95), Some(MS));
        assert_eq!(Timing::of(&[]), None);
    }

    fn report() -> StressReport {
        let view = StressView {
            name: "densest spot, nearest zoom",
            start: Vec2::new(-640.0, 384.0),
            mode: ViewMode::Character,
            yaw: 0.6,
            pitch: 0.5,
            distance: 2.0,
            crowd: false,
        };
        let counts = DrawCounts {
            post: KindCounts {
                draw_calls: 3,
                triangles: 3,
            },
            terrain: KindCounts {
                draw_calls: 12,
                triangles: 40_000,
            },
            props: KindCounts {
                draw_calls: 7,
                triangles: 6_000,
            },
            far_props: KindCounts {
                draw_calls: 3,
                triangles: 900,
            },
            impostors: KindCounts {
                draw_calls: 1,
                triangles: 400,
            },
            shadows: [
                ShadowCounts {
                    terrain: KindCounts {
                        draw_calls: 2,
                        triangles: 14_336,
                    },
                    meshes: KindCounts {
                        draw_calls: 3,
                        triangles: 952,
                    },
                },
                ShadowCounts::default(),
                ShadowCounts {
                    terrain: KindCounts {
                        draw_calls: 12,
                        triangles: 196_096,
                    },
                    meshes: KindCounts {
                        draw_calls: 10,
                        triangles: 57_488,
                    },
                },
                ShadowCounts::default(),
            ],
            ..DrawCounts::default()
        };
        StressReport {
            commit: "abc1234".into(),
            profile: "release",
            system: "macos aarch64".into(),
            adapter: "Apple M1 Pro (Metal, IntegratedGpu)".into(),
            width: 1920,
            height: 1080,
            warmup_frames: 120,
            measured_frames: 300,
            views: vec![
                ViewNumbers {
                    effects: Vec::new(),
                    view,
                    eye: Vec3::new(1.0, 2.0, 3.0),
                    forward: Vec3::NEG_Z,
                    cpu: Timing {
                        samples: 300,
                        median: MS,
                        p95: MS * 2,
                        longest: MS * 3,
                    },
                    gpu: Some(Timing {
                        samples: 300,
                        median: MS * 4,
                        p95: MS * 5,
                        longest: MS * 6,
                    }),
                    gpu_shadows: Some(Timing {
                        samples: 300,
                        median: MS,
                        p95: MS * 2,
                        longest: MS * 3,
                    }),
                    cpu_without_shadows: Timing {
                        samples: 300,
                        median: MS / 2,
                        p95: MS,
                        longest: MS * 2,
                    },
                    gpu_without_shadows: Some(Timing {
                        samples: 300,
                        median: MS * 3,
                        p95: MS * 4,
                        longest: MS * 5,
                    }),
                    counts,
                    memory: MemoryUsage {
                        textures: 1 << 20,
                        far_props: 2 << 20,
                        impostors: 1 << 20,
                        shadow_maps: 48 << 20,
                        ..MemoryUsage::default()
                    },
                    prop_kinds: 1 << 19,
                    crowd: None,
                },
                report_view_without_gpu(view),
            ],
        }
    }

    fn report_view_without_gpu(view: StressView) -> ViewNumbers {
        ViewNumbers {
            effects: Vec::new(),
            view: StressView {
                name: "overview",
                ..view
            },
            eye: Vec3::ZERO,
            forward: Vec3::X,
            cpu: Timing::default(),
            gpu: None,
            gpu_shadows: None,
            cpu_without_shadows: Timing::default(),
            gpu_without_shadows: None,
            counts: DrawCounts::default(),
            memory: MemoryUsage::default(),
            prop_kinds: 0,
            crowd: None,
        }
    }

    #[test]
    fn the_character_stress_report_records_pose_costs() {
        let mut report = report();
        let run = CrowdNumbers {
            animation: Timing::of(&[MS]).unwrap(),
            actors: CharacterCounts {
                posed: 200,
                visible: 173,
                casters: [72, 200, 199, 0],
            },
            draws: DrawCounts {
                skinned_main: KindCounts {
                    draw_calls: 3,
                    triangles: 9876,
                },
                ..DrawCounts::default()
            },
            memory: MemoryUsage {
                joint_palette: 98_765,
                joint_palette_buffer: 131_072,
                skin_weights: 789,
                ..MemoryUsage::default()
            },
        };
        report.views[0].crowd = Some([
            CrowdNumbers {
                actors: CharacterCounts {
                    casters: [0; 4],
                    ..run.actors
                },
                ..run
            },
            run,
        ]);
        let text = report.to_markdown();
        for expected in [
            "200 posed, 173 visible, [72, 200, 199, 0] casters",
            "200 posed, 173 visible, [0, 0, 0, 0] casters",
            "CPU animation median / p95 / longest (ms): 1.00 / 1.00 / 1.00",
            "3 / 9876 skinned",
            "Cascade 3 draws / triangles",
            "Palette upload: 98765 bytes. Palette buffer: 131072 bytes. Skin weights: 789 bytes.",
            "Valid GPU timestamp samples",
        ] {
            assert!(text.contains(expected), "missing {expected}");
        }
    }

    /// `[check: stress scene tests]`: the report names the machine and the code, and holds
    /// every view's times, draws and triangles by kind, memory by kind and position. Changed
    /// by design (milestone 11): the impostors are a kind of draw of their own, and their
    /// atlases are counted in the textures' memory. Changed by design (milestone 12): the shadow
    /// passes' time apart, the times without shadows, the shadow casters per cascade (the
    /// terrain's and the meshes') and the shadow maps' memory.
    #[test]
    fn the_report_holds_every_field() {
        let text = report().to_markdown();
        for expected in [
            "commit: abc1234",
            "profile: release",
            "system: macos aarch64",
            "adapter: Apple M1 Pro (Metal, IntegratedGpu)",
            "resolution: 1920 x 1080",
            "120 warm-up, 300 measured",
            "| densest spot, nearest zoom | 1.00 | 2.00 | 3.00 | 4.00 | 5.00 | 6.00 | 1.00 | 2.00 |",
            "| overview | 0.00 | 0.00 | 0.00 | n/a | n/a | n/a | n/a | n/a |",
            "| densest spot, nearest zoom | 0.50 | 1.00 | 2.00 | 3.00 | 4.00 | 5.00 |",
            "| overview | 0.00 | 0.00 | 0.00 | n/a | n/a | n/a |",
            "| densest spot, nearest zoom | 12 / 40000 | 7 / 6000 | 3 / 900 | 1 / 400 | 0 / 0 | 0 / 0 | 3 / 3 | 53 / 316175 |",
            "| densest spot, nearest zoom | 2 / 14336 + 3 / 952 | 0 / 0 + 0 / 0 | 12 / 196096 + 10 / 57488 | 0 / 0 + 0 / 0 | 27 / 268872 |",
            "| densest spot, nearest zoom | 2.0 | 1.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 2.0 | 0.5 | 48.0 |",
            "| densest spot, nearest zoom | -640.0, 384.0 | 1.0, 2.0, 3.0 | 0.000, 0.000, -1.000 |",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in\n{text}");
        }
    }
}
