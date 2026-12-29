//! The terrain's level of detail over the real test region (milestone 8): what the spawn's
//! view costs, with the cells of the spawn's ring and the horizon map cooked by the
//! generator. No GPU.

use std::collections::BTreeMap;

use glam::Vec3;
use rol_world::{CellCoord, LoadedCells, RangePyramid};

use super::assets::cooked_root;
use super::cooked::tests::cooked_test_region;
use super::cooked::{REGION, read_cell, read_horizon_map};
use super::streaming::RING;
use crate::render::{TerrainCellId, TerrainHorizonId};
use crate::scene::character::SPAWN;
use crate::scene::lod::{Frustum, LodSettings, LodSources, TerrainLod};
use crate::scene::terrain::cell_pyramid;
use crate::scene::{Cameras, OfflineCharacter};

/// Milestone 7's spawn ring drew every loaded cell whole: 18 cells of 131 072 triangles.
const MILESTONE_7_TRIANGLES: u32 = 2_359_296;

/// The spawn's ring loaded (its ground and its pyramids) and the horizon map's pyramid.
fn spawn_ring() -> (
    LoadedCells,
    BTreeMap<CellCoord, (TerrainCellId, RangePyramid)>,
    RangePyramid,
) {
    ring_around(SPAWN)
}

/// The ring around `center` loaded (its ground and its pyramids) and the horizon map's
/// pyramid.
fn ring_around(
    center: glam::Vec2,
) -> (
    LoadedCells,
    BTreeMap<CellCoord, (TerrainCellId, RangePyramid)>,
    RangePyramid,
) {
    let root = cooked_root();
    let manifest = cooked_test_region();
    let grid = manifest.grid();
    let mut ground = LoadedCells::new(grid);
    let mut loaded = BTreeMap::new();
    for (number, cell) in manifest
        .extent
        .cells()
        .filter(|&cell| grid.distance_to(center, cell) <= RING.load_radius)
        .enumerate()
    {
        let read = read_cell(&root, REGION, manifest, cell).expect("the cell reads");
        let map = read
            .heightmap(manifest.spacing, grid.corner(cell))
            .expect("a valid cell");
        loaded.insert(
            cell,
            (TerrainCellId::from_raw(number as u64), cell_pyramid(&map)),
        );
        ground.insert(cell, map).expect("its cell");
    }
    let horizon = read_horizon_map(&root, REGION, manifest).expect("the horizon map reads");
    (ground, loaded, horizon.pyramid())
}

/// `[check: terrain triangle budget test]`: in the spawn's character view the selected
/// nodes draw under a quarter of milestone 7's triangles, and so does the whole region
/// around the spawn without any culling (every node a view could select).
#[test]
fn the_spawns_terrain_draws_under_a_quarter_of_milestone_7s_triangles() {
    let (ground, loaded, horizon) = spawn_ring();
    assert_eq!(loaded.len(), 18, "milestone 7's spawn ring");
    let sources = LodSources {
        grid: *ground.grid(),
        horizon: TerrainHorizonId::from_raw(0),
        horizon_pyramid: &horizon,
        cell: |cell: CellCoord| loaded.get(&cell).map(|(id, pyramid)| (*id, pyramid)),
    };
    let character = OfflineCharacter::spawn(&ground).expect("ground at the spawn");
    let mut cameras = Cameras::default();
    cameras
        .character
        .follow(character.aim_point(), &ground, 1.0 / 60.0);
    let center = Vec3::new(
        SPAWN.x,
        ground.height(SPAWN.x, SPAWN.y).expect("ground"),
        SPAWN.y,
    );
    let mut lod = TerrainLod::new(LodSettings::default());
    let frustum = Frustum::of_view(&cameras.character.orbit.viewpoint(), 16.0 / 9.0);
    lod.select(&sources, &frustum, center);
    let in_view = lod.triangles();
    lod.select(&sources, &Frustum::everything(), center);
    let everything = lod.triangles();
    assert!(
        in_view < MILESTONE_7_TRIANGLES / 4 && everything < MILESTONE_7_TRIANGLES / 4,
        "the character view draws {in_view} triangles, the whole region around the spawn \
         {everything}; milestone 7 drew {MILESTONE_7_TRIANGLES}"
    );
    assert!(in_view > 0 && in_view < everything);
}

/// `[check: terrain cell data and registry tests]`: the test region's horizon map, drawn,
/// costs about 12 MiB (1 025 x 1 025: heights 4 MiB, splat 4 MiB and its mipmaps, normals
/// 2 MiB and theirs), counted as its own kind of memory outside the cells' budget.
#[test]
fn the_horizon_map_costs_about_12_mib_as_its_own_kind() {
    use crate::render::Registrar;
    use crate::render::Registry;
    use crate::render::terrain::LayerArray;
    use crate::scene::TerrainDescription;
    use crate::scene::terrain::horizon_source;

    let manifest = cooked_test_region();
    let horizon =
        read_horizon_map(&cooked_root(), REGION, manifest).expect("the horizon map reads");
    let repeat_lengths = TerrainDescription::from_manifest(manifest)
        .expect("drawable")
        .repeat_lengths;
    let (data, _) = horizon_source(&horizon, manifest.spacing, repeat_lengths).expect("valid");
    let mib = data.gpu_bytes() as f64 / f64::from(1 << 20);
    assert!((11.5..12.5).contains(&mib), "{mib} MiB");
    assert_eq!(data.heights.width, 1025);
    let mut registry = Registry::default();
    let layers = registry.add_terrain_layers(
        &LayerArray::new(vec![crate::render::TextureData::white(); 4]).expect("valid"),
    );
    registry.add_terrain_horizon(&data, layers);
    assert_eq!(registry.memory().terrain_horizon, data.gpu_bytes());
    assert_eq!(registry.memory().terrain_cells, 0);
}

/// The terrain acceptance tests need places where one layer has nearly all the weight,
/// near the origin: grass and rock, and rock slopes facing towards and away from the sun.
/// Moved from the generator's tests when it went to the cooker (milestone 9): it needs the
/// scene's sun, which the cooker does not know.
#[test]
fn every_terrain_test_case_has_enough_single_layer_samples() {
    use rol_assets::region::{GRASS_LAYER, ROCK_LAYER, SAMPLE_SPACING, SAMPLES_PER_SIDE};
    use rol_assets::terrain::{generate_cell, splat_weights};

    let sun = crate::scene::Scene::default().lighting.direction_to_sun;
    let sun_across = Vec3::new(sun.x, 0.0, sun.z).normalize();
    let (mut grass, mut rock, mut rock_facing_sun, mut rock_facing_away) = (0, 0, 0, 0);
    for coord in [(-1, -1), (0, -1), (-1, 0), (0, 0)].map(|(x, z)| CellCoord::new(x, z)) {
        let cell = generate_cell(coord);
        let corner = cooked_test_region().grid().corner(coord);
        let ground = cell.heightmap(SAMPLE_SPACING, corner).expect("valid");
        let splat = cell.splat().expect("a splat map");
        for j in 0..SAMPLES_PER_SIDE {
            for i in 0..SAMPLES_PER_SIDE {
                let weights = splat_weights(splat, i, j);
                if weights[GRASS_LAYER] >= 0.95 {
                    grass += 1;
                }
                if weights[ROCK_LAYER] >= 0.95 {
                    rock += 1;
                    let normal = ground.sample_normal(i, j);
                    let facing = Vec3::new(normal.x, 0.0, normal.z)
                        .normalize()
                        .dot(sun_across);
                    if facing > 0.5 {
                        rock_facing_sun += 1;
                    } else if facing < -0.5 {
                        rock_facing_away += 1;
                    }
                }
            }
        }
    }
    assert!(grass >= 5000, "only {grass} grass samples");
    assert!(rock >= 2000, "only {rock} rock samples");
    assert!(
        rock_facing_sun >= 300,
        "only {rock_facing_sun} rock samples face the sun"
    );
    assert!(
        rock_facing_away >= 300,
        "only {rock_facing_away} rock samples face away"
    );
}

/// What the props of a view draw: the near path's selection, its triangles and draws, and
/// the far props' (milestone 10).
struct Seen {
    stats: crate::scene::props::PropStats,
    triangles: u32,
    draws: usize,
    far_props: u32,
    far_triangles: u32,
    far_draws: usize,
    /// The impostors drawn (milestone 11), their triangles (two a copy) and draws.
    impostors: u32,
    impostor_triangles: u32,
    impostor_draws: usize,
    /// Each shadow cascade's casters (milestone 12): the props' triangles and draws, and the
    /// terrain's, selected with the cascade's box and the LOD center `center`.
    casters: Vec<CascadeShadowCasters>,
}

/// What one cascade's shadow pass draws (milestone 12), counted on the CPU.
#[derive(Debug)]
struct CascadeShadowCasters {
    prop_triangles: u32,
    prop_draws: usize,
    terrain_triangles: u32,
    terrain_draws: usize,
}

/// The props of the ring around `center` as the game streams them (the real loader threads,
/// the cooked files), and the region's far props, seen from `viewpoint` as the session
/// selects them: what they draw. And the shadow casters of each cascade fitted to the view as
/// the session fits them (milestone 12), the terrain's selected with the LOD center
/// `lod_center`.
fn props_seen_from(
    viewpoint: &crate::render::Viewpoint,
    center: glam::Vec2,
    lod_center: Vec3,
) -> Seen {
    use std::sync::Arc;

    use super::far_props::{PropSelection, read_far_props, register_far_props};
    use super::props::{CookedFiles, load_prop_kind};
    use super::streaming::{CookedCells, Streamer, StreamingSettings, ThreadedLoader};
    use crate::render::Registry;
    use crate::render::terrain::LayerArray;
    use crate::scene::batch::MeshBatchBuilder;
    use crate::scene::props::{PropView, pixels_per_meter};

    super::props::tests::cooked_props();
    let manifest = cooked_test_region().clone();
    let mut registry = Registry::default();
    let layers = registry.push_terrain_layers(
        &LayerArray::new(vec![crate::render::TextureData::white(); 4]).expect("valid"),
    );
    let kinds = manifest.prop_kinds.clone();
    let names: Vec<String> = kinds.iter().map(|kind| kind.name.clone()).collect();
    let source = Arc::new(CookedCells {
        root: cooked_root(),
        region: REGION.to_owned(),
        manifest: manifest.clone(),
        repeat_lengths: [1.0, 2.0, 4.0, 2.0],
    });
    let assets = Arc::new(CookedFiles {
        root: cooked_root(),
    });
    let mut streamer = Streamer::new(
        ThreadedLoader::with_props(source, assets, names.clone(), 2),
        manifest.grid(),
        StreamingSettings::default(),
        layers,
    )
    .with_prop_kinds(kinds);
    let far = read_far_props(&cooked_root(), REGION, &manifest).expect("the far props");
    let far_kinds = register_far_props(&far, &manifest, &mut registry);
    for kind in &far_kinds {
        streamer.hold_prop_kind(kind.kind);
    }
    let mut ground = LoadedCells::new(manifest.grid());
    streamer.load_ring_now(center, &mut ground, &mut registry);
    let mut batch = MeshBatchBuilder::default();
    let frustum = Frustum::of_view(viewpoint, 16.0 / 9.0);
    let view = PropView {
        frustum: &frustum,
        eye: viewpoint.eye,
        pixels_per_meter: pixels_per_meter(viewpoint.vertical_fov),
    };
    // the shadow cascades as the session fits them (milestone 12)
    let (_, loaded, horizon) = ring_around(center);
    let scene = crate::scene::Scene::default();
    let reach = manifest
        .prop_kinds
        .iter()
        .filter_map(|kind| kind.impostor_distance)
        .fold(f32::INFINITY, f32::min);
    let mut cascades = Vec::new();
    crate::render::shadow::fit_cascades(
        &crate::render::shadow::ShadowView {
            viewpoint: *viewpoint,
            aspect_ratio: 16.0 / 9.0,
            direction_to_sun: scene.lighting.direction_to_sun.normalize(),
            reach,
            highest_shadow_caster: streamer
                .highest_loaded()
                .expect("cells")
                .max(horizon.whole().1),
        },
        &scene.shadows,
        &mut cascades,
    );
    let origin = viewpoint.render_origin();
    let frusta: Vec<Frustum> = cascades
        .iter()
        .map(|cascade| Frustum::of_cascade(cascade, origin))
        .collect();
    let mut shadow_caster_batches: Vec<MeshBatchBuilder> =
        frusta.iter().map(|_| MeshBatchBuilder::default()).collect();
    // as the session selects them
    let mut selection = PropSelection::default();
    let (stats, far_stats) = selection.select(
        &streamer,
        &far_kinds,
        &view,
        false,
        &mut batch,
        &[],
        Some(crate::scene::props::ShadowCasting {
            view: crate::scene::props::ShadowCasterView {
                cascades: &frusta,
                reach,
            },
            batches: &mut shadow_caster_batches,
        }),
    );
    batch.finish();
    let sources = LodSources {
        grid: manifest.grid(),
        horizon: TerrainHorizonId::from_raw(0),
        horizon_pyramid: &horizon,
        cell: |cell: CellCoord| loaded.get(&cell).map(|(id, pyramid)| (*id, pyramid)),
    };
    // each mesh's parts, to count the triangles the draws draw
    let parts: BTreeMap<crate::render::MeshId, Vec<std::ops::Range<u32>>> = (0..names.len() as u16)
        .filter_map(|kind| {
            let (drawn, _) = streamer.prop_kind(kind)?;
            let products = load_prop_kind(
                &CookedFiles {
                    root: cooked_root(),
                },
                &names[kind as usize],
            )
            .expect("loads");
            Some((drawn.mesh, products.mesh.parts))
        })
        .collect();
    let triangles_of =
        |mesh: crate::render::MeshId, part: u32, instances: &std::ops::Range<u32>| {
            let part = &parts[&mesh][part as usize];
            (part.end - part.start) / 3 * (instances.end - instances.start)
        };
    let frame = selection.far_frame();
    let casters = frusta
        .iter()
        .zip(&mut shadow_caster_batches)
        .map(|(frustum, casting)| {
            casting.finish();
            let mut lod = TerrainLod::new(LodSettings::default());
            lod.select(&sources, frustum, lod_center);
            CascadeShadowCasters {
                prop_triangles: casting
                    .batch()
                    .draws
                    .iter()
                    .map(|draw| triangles_of(draw.mesh, draw.part, &draw.instances))
                    .sum(),
                prop_draws: casting.batch().draws.len(),
                terrain_triangles: lod.triangles(),
                terrain_draws: lod
                    .batches()
                    .iter()
                    .map(|batch| usize::from(batch.whole.1 > 0) + usize::from(batch.quarters.1 > 0))
                    .sum(),
            }
        })
        .collect();
    Seen {
        casters,
        stats,
        triangles: batch
            .batch()
            .draws
            .iter()
            .map(|draw| triangles_of(draw.mesh, draw.part, &draw.instances))
            .sum(),
        draws: batch.batch().draws.len(),
        far_props: far_stats.drawn,
        far_triangles: frame
            .draws
            .iter()
            .map(|draw| triangles_of(draw.mesh, draw.part, &draw.instances))
            .sum(),
        far_draws: frame.draws.len(),
        impostors: far_stats.impostors,
        impostor_triangles: frame
            .impostors
            .iter()
            .map(|draw| 2 * (draw.instances.end - draw.instances.start))
            .sum(),
        impostor_draws: frame.impostors.len(),
    }
}

/// The props' budgets (milestone 9, kept by milestone 10): the triangles and draw calls the
/// props of the loaded cells may draw in one view.
const PROP_TRIANGLE_BUDGET: u32 = 300_000;
const PROP_DRAW_BUDGET: usize = 50;
/// The far props' budgets (milestone 10): the triangles and draw calls the far props drawn as
/// meshes may draw in one view. Measured in milestone 10: the summit drew the most, 7 787 far
/// props in 482 532 triangles and 10 draws. Changed by design (milestone 11): the far trees
/// are impostors, so only rocks are far meshes: the summit draws 55 056 triangles in 2 draws,
/// the overview 56 496 in 2.
const FAR_TRIANGLE_BUDGET: u32 = 100_000;
const FAR_DRAW_BUDGET: usize = 20;
/// The impostors' budgets (milestone 11): two triangles a copy, one draw per kind with an
/// impostor. Measured: the summit draws 6 792 impostors (the near path's trees beyond 200 m
/// and the far trees) in 13 584 triangles and 1 draw.
const IMPOSTOR_TRIANGLE_BUDGET: u32 = 40_000;
const IMPOSTOR_DRAW_BUDGET: usize = 2;

/// The shadow casters' budgets (milestone 12), counted on the CPU per cascade: the terrain's and
/// the props' triangles and draws one shadow pass may draw, and the triangles of all of them.
/// Measured with three cascades to 200 m (the most in the densest spot's views: 14 + 1, 39 + 9
/// and 197 + 57 thousand triangles, the terrain's then the props', the last cascade drawing 22
/// draws; the overview's last cascade draws 117 thousand of terrain, its nearest visible ground
/// beyond the reach).
const SHADOW_CASCADE_TRIANGLE_BUDGET: u32 = 300_000;
const SHADOW_CASCADE_DRAW_BUDGET: usize = 30;
const SHADOW_TRIANGLE_BUDGET: u32 = 400_000;

/// `[check: prop budget test]`: the props drawn from the spawn's character view stay under
/// the budgets, with every kind loaded; so do the far props (milestone 10) and the impostors
/// (milestone 11). So do they from the overview (515 584 triangles at
/// level 0 alone: the levels of detail bring them under) and from every view of the stress
/// scene (milestone 10: the densest spot at both zooms, the summit), found from the cooked
/// region as `cargo xtask stress` finds them. `[check: shadow caster budget test]` (milestone
/// 12): so do each view's shadow casters, per cascade and all of them.
#[test]
fn the_props_draw_under_the_budget_in_the_test_and_stress_views() {
    use crate::app::stress::stress_views;

    let mut views = vec![("spawn".to_owned(), SPAWN, Cameras::default())];
    super::props::tests::cooked_props();
    cooked_test_region();
    for view in stress_views(&cooked_root()).expect("the stress views") {
        let mut cameras = Cameras::default();
        view.configure(&mut cameras);
        views.push((view.name.to_owned(), view.start, cameras));
    }
    let mut over = Vec::new();
    for (name, start, mut cameras) in views {
        let (ground, _, _) = ring_around(start);
        let character = OfflineCharacter::spawn_at(&ground, start).expect("ground at the start");
        cameras
            .character
            .follow(character.aim_point(), &ground, 1.0 / 60.0);
        let mut viewpoints = vec![("", cameras.active().viewpoint())];
        if name == "spawn" {
            viewpoints = vec![
                (" (character)", cameras.character.orbit.viewpoint()),
                (" (overview)", cameras.overview.viewpoint()),
            ];
        }
        let lod_center = character.simulation().character().position();
        for (which, viewpoint) in viewpoints {
            let seen = props_seen_from(&viewpoint, start, lod_center);
            let total: u32 = seen
                .casters
                .iter()
                .map(|cascade| cascade.prop_triangles + cascade.terrain_triangles)
                .sum();
            let within = total < SHADOW_TRIANGLE_BUDGET
                && seen.casters.iter().all(|cascade| {
                    cascade.prop_triangles + cascade.terrain_triangles
                        < SHADOW_CASCADE_TRIANGLE_BUDGET
                        && cascade.prop_draws + cascade.terrain_draws < SHADOW_CASCADE_DRAW_BUDGET
                });
            if !within {
                over.push(format!("{name}{which}: the casters {:?}", seen.casters));
            }
            assert!(seen.stats.drawn() > 0, "no prop in the {name}{which} view");
            assert!(
                seen.triangles < PROP_TRIANGLE_BUDGET && seen.draws < PROP_DRAW_BUDGET,
                "{name}{which}: {} props draw {} triangles in {} draws",
                seen.stats.drawn(),
                seen.triangles,
                seen.draws
            );
            if seen.far_triangles >= FAR_TRIANGLE_BUDGET
                || seen.far_draws >= FAR_DRAW_BUDGET
                || seen.impostor_triangles >= IMPOSTOR_TRIANGLE_BUDGET
                || seen.impostor_draws > IMPOSTOR_DRAW_BUDGET
            {
                over.push(format!(
                    "{name}{which}: {} far props draw {} triangles in {} draws; {} impostors \
                     {} triangles in {} draws",
                    seen.far_props,
                    seen.far_triangles,
                    seen.far_draws,
                    seen.impostors,
                    seen.impostor_triangles,
                    seen.impostor_draws
                ));
            }
        }
    }
    assert!(over.is_empty(), "{over:#?}");
}

/// The scatter keeps props other than rocks off ground the character cannot walk on: its
/// slope limit is the walking rule's (the cooker cannot depend on `rol-sim`, so the client,
/// which knows both, compares them).
#[test]
fn the_scatters_slope_limit_is_the_walking_rules() {
    assert_eq!(rol_assets::scatter::WALKABLE_SLOPE, rol_sim::WALKABLE_SLOPE);
}
