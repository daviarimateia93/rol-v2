//! The cascaded shadows' GPU acceptance tests (milestone 12). Each compares a capture with
//! shadows against the same capture without (`--no-shadows`) at world points the CPU classifies
//! (a ray toward the sun meets a caster or not), so the expected colors come from what the
//! scene draws, not from a stored image: a lit point shows the capture without shadows' color,
//! a shadowed one that color with the sun's term taken out (D7 (a): the ambient light only).

use glam::{Mat4, Vec2, Vec3};
use rol_world::LoadedCells;

use super::*;
use crate::app::cooked::tests::cooked_cell;
use crate::render::KindCounts;
use crate::render::shadow::{
    CASCADE_TINT_AMOUNT, CascadeChoice, LightBasis, ShadowSettings, ShadowUniform, ShadowView,
    cascade_tint, fit_cascades, sun_at_elevation,
};
use crate::scene::{BURIED_CUBE, Cameras, OrbitCamera, PILLAR, SPINNING_CUBE};

/// The 8-bit sRGB value a linear channel is stored as (not rounded).
fn srgb_byte(linear: f32) -> f32 {
    let value = if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.max(0.0).powf(1.0 / 2.4) - 0.055
    };
    value * 255.0
}

/// How many 8-bit sRGB steps apart two linear colors are, on their farthest channel.
fn steps_apart(found: Vec3, expected: Vec3) -> f32 {
    (0..3)
        .map(|channel| (srgb_byte(found[channel]) - srgb_byte(expected[channel])).abs())
        .fold(0.0, f32::max)
}

/// The hemisphere ambient a surface facing `normal` gets, and the sun it gets unshadowed.
fn light_parts(normal: Vec3, lighting: &Lighting) -> (Vec3, Vec3) {
    let sun = lighting.direction_to_sun.normalize();
    let direct = lighting.sun_color * normal.dot(sun).max(0.0);
    let ambient = lighting
        .ambient_ground
        .lerp(lighting.ambient_sky, normal.y * 0.5 + 0.5);
    (direct, ambient)
}

/// What a point whose unshadowed color is `lit` shows `shadow` of the way into the sun's shadow
/// (1 all of it): its sun's term taken out by that share (D7 (a)).
fn in_shadow(lit: Vec3, normal: Vec3, lighting: &Lighting, shadow: f32) -> Vec3 {
    let (direct, ambient) = light_parts(normal, lighting);
    lit * (direct * (1.0 - shadow) + ambient) / (direct + ambient)
}

/// The capture of `setup` and the same capture without shadows.
fn with_and_without(setup: Setup) -> (Capture, Capture) {
    let bare = capture_setup(Setup {
        shadows: false,
        ..setup
    });
    (capture_setup(setup), bare)
}

/// The scale of each of a model's axes.
fn axis_scales(model: Mat4) -> Vec3 {
    Vec3::new(
        model.x_axis.truncate().length(),
        model.y_axis.truncate().length(),
        model.z_axis.truncate().length(),
    )
}

/// Whether the ray from `origin` along `direction` meets, ahead of it, the 2 m cube placed by
/// `model` with its box grown by `grow` meters on every side (shrunk when negative).
fn ray_meets_cube(model: Mat4, origin: Vec3, direction: Vec3, grow: f32) -> bool {
    let inverse = model.inverse();
    let (o, d) = (
        inverse.transform_point3(origin),
        inverse.transform_vector3(direction),
    );
    let half = Vec3::ONE + Vec3::splat(grow) / axis_scales(model);
    let (mut enter, mut exit) = (1e-4_f32, f32::INFINITY);
    for axis in 0..3 {
        if d[axis].abs() < 1e-9 {
            if o[axis].abs() > half[axis] {
                return false;
            }
            continue;
        }
        let (a, b) = (
            (-half[axis] - o[axis]) / d[axis],
            (half[axis] - o[axis]) / d[axis],
        );
        enter = enter.max(a.min(b));
        exit = exit.min(a.max(b));
    }
    enter <= exit
}

/// Whether the segment from `from` to `to` passes through the cube placed by `model`, grown by
/// `grow` meters, before reaching `to`.
fn segment_meets_cube(model: Mat4, from: Vec3, to: Vec3, grow: f32) -> bool {
    let inverse = model.inverse();
    let (o, d) = (
        inverse.transform_point3(from),
        inverse.transform_vector3(to - from),
    );
    let half = Vec3::ONE + Vec3::splat(grow) / axis_scales(model);
    let (mut enter, mut exit) = (0.0_f32, 1.0_f32);
    for axis in 0..3 {
        if d[axis].abs() < 1e-9 {
            if o[axis].abs() > half[axis] {
                return false;
            }
            continue;
        }
        let (a, b) = (
            (-half[axis] - o[axis]) / d[axis],
            (half[axis] - o[axis]) / d[axis],
        );
        enter = enter.max(a.min(b));
        exit = exit.min(a.max(b));
    }
    enter <= exit && enter < 0.999
}

/// Whether the ray from `origin` along `direction` meets the box `low..high` grown by `grow`.
fn ray_meets_box(low: Vec3, high: Vec3, origin: Vec3, direction: Vec3, grow: f32) -> bool {
    let center = (low + high) / 2.0;
    let model = Mat4::from_translation(center)
        * Mat4::from_scale((high - low).max(Vec3::splat(1e-3)) / 2.0);
    ray_meets_cube(model, origin, direction, grow)
}

/// What a probe stands on, left out of the casters it is checked against.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Probed {
    Nothing,
    Object(usize),
    LeafCard,
}

/// Whether anything that casts a shadow near the origin (the test cubes, the leaf card, the
/// character, the ground) stands within `grow` meters of the ray from `point` toward the sun.
fn sun_blocked(scene: &Scene, point: Vec3, sun: Vec3, grow: f32) -> bool {
    sun_blocked_but(scene, point, sun, grow, Probed::Nothing)
}

/// [`sun_blocked`], `probed` (the surface the point lies on) left out.
fn sun_blocked_but(scene: &Scene, point: Vec3, sun: Vec3, grow: f32, probed: Probed) -> bool {
    let character = scene.character.instance();
    scene.objects.iter().enumerate().any(|(index, object)| {
        probed != Probed::Object(index) && ray_meets_cube(object.model, point, sun, grow)
    }) || (probed != Probed::LeafCard && {
        let (low, high) = scene.bounds(&scene.leaf_card);
        ray_meets_box(low, high, point, sun, grow)
    }) || {
        let (low, high) = scene.bounds(&character);
        ray_meets_box(low, high, point, sun, grow)
    } || scene
        .ground
        .raycast(point + Vec3::Y * 0.01, sun, 0.0, 2000.0)
        .is_some()
}

/// Whether `point` lies inside the cube placed by `model`, grown by `grow` meters.
fn inside_cube(model: Mat4, point: Vec3, grow: f32) -> bool {
    let local = model.inverse().transform_point3(point);
    let half = Vec3::ONE + Vec3::splat(grow) / axis_scales(model);
    local.abs().cmple(half).all()
}

/// Whether `pixel` lies within 3 pixels of a debug line of the scene (the axes at the origin,
/// each object's box, the sphere around the spinning cube), which no shadow darkens.
fn near_debug_lines(capture: &Capture, pixel: Vec2) -> bool {
    let near_segment = |a: Vec3, b: Vec3| {
        let (Some(a), Some(b)) = (capture.project_anywhere(a), capture.project_anywhere(b)) else {
            return false;
        };
        let along = (pixel - a).dot(b - a) / (b - a).length_squared().max(1e-6);
        pixel.distance(a + (b - a) * along.clamp(0.0, 1.0)) < 3.0
    };
    let scene = &capture.scene;
    let axes = [Vec3::X, Vec3::Y, Vec3::Z]
        .iter()
        .any(|&axis| near_segment(Vec3::ZERO, axis * crate::scene::AXES_LENGTH));
    let boxes = scene.objects.iter().any(|object| {
        let (low, high) = scene.bounds(object);
        let corner = |i: usize| {
            Vec3::new(
                if i & 1 == 0 { low.x } else { high.x },
                if i & 2 == 0 { low.y } else { high.y },
                if i & 4 == 0 { low.z } else { high.z },
            )
        };
        (0..8).any(|i| {
            [1, 2, 4]
                .iter()
                .any(|&bit| i & bit == 0 && near_segment(corner(i), corner(i | bit)))
        })
    });
    // the sphere: the whole disc it covers on screen
    let center = Vec3::new(0.0, 2.2, 0.0);
    let radius = 0.8 * 3.0_f32.sqrt();
    let sphere = capture.project_anywhere(center).is_some_and(|middle| {
        let eye = capture.camera.eye();
        let on_screen = radius / center.distance(eye) * pixels_per_meter_of(capture);
        pixel.distance(middle) < on_screen + 3.0
    });
    axes || boxes || sphere
}

/// Pixels per meter one meter away in a capture (its height over twice the tangent of half its
/// field of view).
fn pixels_per_meter_of(capture: &Capture) -> f32 {
    capture.image.height as f32 / (2.0 * (capture.camera.viewpoint().vertical_fov / 2.0).tan())
}

/// A ground or surface point worth probing: visible (no cube, hill or leaf card in front of it),
/// on screen, not under the text nor a debug line. Its pixel.
fn probe_pixel(capture: &Capture, point: Vec3) -> Option<Vec2> {
    let pixel = capture.visible_pixel(point)?;
    let eye = capture.camera.eye();
    let behind_the_card = card_uv(capture.scene.leaf_card.model, eye, point - eye)
        .is_some_and(|(_, along)| along < 0.999);
    // a pixel at a cube's silhouette sees some of the cube (MSAA)
    let at_a_silhouette = capture.scene.objects.iter().any(|object| {
        !inside_cube(object.model, point, 0.05)
            && segment_meets_cube(object.model, eye, point, 0.04)
    });
    (!behind_the_card && !at_a_silhouette && !near_debug_lines(capture, pixel)).then_some(pixel)
}

/// The capture's color at a pixel position between pixel centers, bilinear.
fn color_between(capture: &Capture, pixel: Vec2) -> Vec3 {
    let at = pixel - 0.5;
    let (x, y) = (at.x.floor(), at.y.floor());
    let (fx, fy) = (at.x - x, at.y - y);
    let color = |dx: f32, dy: f32| capture.color((x + dx) as u32, (y + dy) as u32);
    let top = color(0.0, 0.0).lerp(color(1.0, 0.0), fx);
    let bottom = color(0.0, 1.0).lerp(color(1.0, 1.0), fx);
    top.lerp(bottom, fy)
}

/// The main view's capture of the flat area (the test cubes, the leaf card), plain.
fn main_view() -> Setup {
    plain(ViewMode::Main)
}

/// A camera looking toward the sun over the shadow of something standing at `foot` (on the flat
/// area): from the shadow's side, so the caster does not hide it.
fn camera_over_the_shadow(foot: Vec3, out: f32, distance: f32, pitch: f32) -> OrbitCamera {
    let sun = Scene::default().lighting.direction_to_sun.normalize();
    let away = -Vec3::new(sun.x, 0.0, sun.z).normalize();
    OrbitCamera {
        target: Vec3::new(foot.x, 0.0, foot.z) + away * out,
        yaw: away.x.atan2(away.z),
        pitch,
        distance,
        max_distance: 1000.0,
    }
}

/// The main view looking over the half-buried cube's shadow from 8 m.
fn over_the_cubes_shadow() -> Setup {
    let cube = Scene::default().objects[BURIED_CUBE].model;
    Setup {
        camera: Some(camera_over_the_shadow(
            cube.transform_point3(Vec3::ZERO),
            1.4,
            8.0,
            0.6,
        )),
        ..main_view()
    }
}

/// Ground points of the flat area around `center` (a grid `half` meters each way, `step`
/// apart) visible in `capture`: the point and its pixel.
fn flat_ground_points(capture: &Capture, center: Vec3, half: f32, step: f32) -> Vec<(Vec3, Vec2)> {
    let steps = (half / step) as i32;
    let mut points = Vec::new();
    for j in -steps..=steps {
        for i in -steps..=steps {
            let point = Vec3::new(center.x + i as f32 * step, 0.0, center.z + j as f32 * step);
            if point.x.abs() > 28.0 || point.z.abs() > 28.0 {
                continue;
            }
            let under = capture
                .scene
                .objects
                .iter()
                .any(|object| inside_cube(object.model, point, 0.05));
            if let Some(pixel) = probe_pixel(capture, point)
                && !under
            {
                points.push((point, pixel));
            }
        }
    }
    points
}

/// `[accept: acceptance_objects_cast_shadows_on_the_ground]` (milestone 12): the half-buried
/// cube on the flat area. Ground points whose ray toward the sun meets the cube even shrunk by
/// 12 cm show the shadowed color (the color without shadows, its sun's term taken out: D7 (a));
/// points whose ray misses every caster grown by 12 cm show the color without shadows; and
/// points 3 cm from the cube's base on the side turned from the sun are shadowed (no detached
/// shadow).
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_objects_cast_shadows_on_the_ground() {
    let (shaded, bare) = with_and_without(over_the_cubes_shadow());
    // `--no-shadows` records no shadow pass and no shadow draw (the stress comparison's base)
    assert_eq!(bare.counts.shadow_casters(), KindCounts::default());
    assert!(shaded.counts.shadow_casters().draw_calls > 0);
    // the reach follows the cooked region's impostor distance (200 m), and moves with
    // `--impostor-distance` (`[check: shadow reach tests]`, the owner's addition to D1)
    assert_eq!(shaded.shadows.reach[1], 200.0);
    let moved = capture_setup(Setup {
        world: WorldOptions {
            impostor_distance: Some(150.0),
            capsule_actors: true,
            ..WorldOptions::default()
        },
        ..over_the_cubes_shadow()
    });
    assert_eq!(moved.shadows.reach[1], 150.0);
    let scene = &shaded.scene;
    let lighting = &scene.lighting;
    let sun = lighting.direction_to_sun.normalize();
    let cube = scene.objects[BURIED_CUBE].model;
    let center = cube.transform_point3(Vec3::ZERO);
    let (mut shadowed, mut lit, mut wrong) = (0, 0, Vec::new());
    for (point, pixel) in flat_ground_points(&shaded, center, 3.0, 0.05) {
        let in_cubes_shadow = ray_meets_cube(cube, point, sun, -0.12);
        let in_the_sun = !sun_blocked(scene, point, sun, 0.12);
        let base = bare.color_at(pixel);
        let expected = match (in_cubes_shadow, in_the_sun) {
            (true, _) => {
                shadowed += 1;
                in_shadow(base, Vec3::Y, lighting, 1.0)
            }
            (false, true) => {
                lit += 1;
                base
            }
            _ => continue,
        };
        let found = shaded.color_at(pixel);
        if steps_apart(found, expected) > 3.0 {
            wrong.push(format!("{point}: {found}, not {expected} (base {base})"));
        }
    }
    // the base: the side faces turned from the sun, 3 cm out, where they meet the ground
    let mut contact = 0;
    let sun_level = Vec3::new(sun.x, 0.0, sun.z).normalize();
    let normal_matrix = cube.inverse().transpose();
    for local_normal in [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z] {
        let normal = normal_matrix.transform_vector3(local_normal).normalize();
        if normal.dot(sun_level) > -0.2 {
            continue;
        }
        let along = Vec3::Y.cross(local_normal);
        for step in -4..=4 {
            // the face at ground level: the cube's center is 0.4 m up, unscaled
            let local = local_normal + along * (step as f32 * 0.18) - Vec3::Y * 0.4;
            let point = cube.transform_point3(local) + normal * 0.03;
            let Some(pixel) = probe_pixel(&shaded, point) else {
                continue;
            };
            assert!(
                ray_meets_cube(cube, point, sun, 0.0),
                "{point} is in its shadow"
            );
            contact += 1;
            let expected = in_shadow(bare.color_at(pixel), Vec3::Y, lighting, 1.0);
            let found = shaded.color_at(pixel);
            if steps_apart(found, expected) > 4.0 {
                wrong.push(format!(
                    "3 cm from the base, {point}: {found}, not {expected}"
                ));
            }
        }
    }
    assert!(
        shadowed >= 40 && lit >= 40 && contact >= 5,
        "{shadowed} shadowed, {lit} lit, {contact} at the base"
    );
    assert!(
        wrong.is_empty(),
        "{} wrong: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(10)]
    );
}

/// The ground of the cells within `radius` meters of `center`, as the cooked region holds them.
fn cooked_ground_around(center: Vec2, radius: f32) -> LoadedCells {
    let manifest = cooked_test_region();
    let grid = manifest.grid();
    let mut ground = LoadedCells::new(grid);
    for cell in manifest
        .extent
        .cells()
        .filter(|&cell| grid.distance_to(center, cell) <= radius)
    {
        let map = cooked_cell(cell)
            .heightmap(manifest.spacing, grid.corner(cell))
            .expect("a valid cell");
        ground.insert(cell, map).expect("its cell");
    }
    ground
}

/// Ground points within `radius` of `center` on a grid `step` apart, with their normals.
fn ground_points(ground: &LoadedCells, center: Vec2, radius: f32, step: f32) -> Vec<(Vec3, Vec3)> {
    let steps = (radius / step) as i32;
    let mut points = Vec::new();
    for j in -steps..=steps {
        for i in -steps..=steps {
            let at = center + Vec2::new(i as f32, j as f32) * step;
            if at.distance(center) > radius {
                continue;
            }
            if let (Some(height), Some(normal)) =
                (ground.height(at.x, at.y), ground.normal(at.x, at.y))
            {
                points.push((Vec3::new(at.x, height, at.y), normal));
            }
        }
    }
    points
}

/// Whether the terrain stands in the way of the sun from `point` (a ray from `lift` meters above
/// it along its normal), within `distance` meters.
fn terrain_blocks(ground: &LoadedCells, point: Vec3, normal: Vec3, sun: Vec3, lift: f32) -> bool {
    ground
        .raycast(point + normal * lift, sun, 0.0, 600.0)
        .is_some()
}

/// The camera looking at `target` from the sun's side, `distance` meters away, `pitch` up.
fn camera_from_the_sun(target: Vec3, sun: Vec3, distance: f32, pitch: f32) -> OrbitCamera {
    OrbitCamera {
        target,
        yaw: sun.x.atan2(sun.z),
        pitch,
        distance,
        max_distance: 1000.0,
    }
}

/// `[accept: acceptance_terrain_shadows_itself]` (milestone 12, D8 (a2)): under a low sun (20°
/// up, `--sun-elevation`; today's is too high for any slope of the region), ground points facing
/// the sun whose ray toward it meets the terrain (`rol-world`'s raycast, from them and their
/// neighbors) are shadowed; points nearby whose rays are free are lit. The props left out.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_terrain_shadows_itself() {
    const ELEVATION: f32 = 20.0;
    let sun = sun_at_elevation(Scene::default().lighting.direction_to_sun, ELEVATION);
    let spawn = crate::scene::character::SPAWN;
    let ground = &cooked_ground_around(spawn, 300.0);
    let neighbors = [
        Vec3::ZERO,
        Vec3::X * 0.5,
        -Vec3::X * 0.5,
        Vec3::Z * 0.5,
        -Vec3::Z * 0.5,
    ];
    let classify = |(point, normal): (Vec3, Vec3)| {
        if normal.dot(sun) < 0.3 {
            return None;
        }
        let around = |lift: f32| {
            neighbors.iter().map(move |&offset| {
                let at = point + offset;
                let height = ground.height(at.x, at.z).unwrap_or(at.y);
                terrain_blocks(ground, Vec3::new(at.x, height, at.z), normal, sun, lift)
            })
        };
        if around(0.4)
            .collect::<Vec<_>>()
            .iter()
            .all(|&blocked| blocked)
        {
            Some((point, normal, true))
        } else if around(0.02)
            .collect::<Vec<_>>()
            .iter()
            .all(|&blocked| !blocked)
        {
            Some((point, normal, false))
        } else {
            None
        }
    };
    let classified: Vec<(Vec3, Vec3, bool)> = ground_points(ground, spawn, 220.0, 2.0)
        .into_iter()
        .filter_map(classify)
        .collect();
    // the shadowed point with the most lit points within 12 m: the camera looks at it
    let target = classified
        .iter()
        .filter(|probe| probe.2)
        .max_by_key(|probe| {
            classified
                .iter()
                .filter(|other| !other.2 && other.0.distance(probe.0) < 12.0)
                .count()
        })
        .expect("a slope of the region in its own shadow under a 20° sun")
        .0;
    let setup = Setup {
        props: false,
        camera: Some(camera_from_the_sun(target, sun, 22.0, 0.55)),
        world: WorldOptions {
            sun_elevation: Some(ELEVATION),
            capsule_actors: true,
            ..WorldOptions::default()
        },
        ..main_view()
    };
    let (shaded, bare) = with_and_without(setup);
    let lighting = &shaded.scene.lighting;
    assert!(lighting.direction_to_sun.distance(sun) < 1e-5);
    let (mut shadowed, mut lit, mut wrong) = (0, 0, Vec::new());
    for &(point, normal, blocked) in classified
        .iter()
        .filter(|probe| probe.0.distance(target) < 14.0)
    {
        let Some(pixel) = probe_pixel(&shaded, point) else {
            continue;
        };
        let base = bare.color_at(pixel);
        let (expected, tolerance) = if blocked {
            shadowed += 1;
            (in_shadow(base, normal, lighting, 1.0), 6.0)
        } else {
            lit += 1;
            (base, 3.0)
        };
        let found = shaded.color_at(pixel);
        if steps_apart(found, expected) > tolerance {
            wrong.push(format!(
                "{point} ({}): {found}, not {expected}",
                if blocked { "shadowed" } else { "lit" }
            ));
        }
    }
    assert!(
        shadowed >= 3 && lit >= 3,
        "{shadowed} shadowed, {lit} lit near {target}"
    );
    assert!(
        wrong.is_empty(),
        "{} wrong: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(10)]
    );
}

/// Where the ray from `origin` along `direction` meets the leaf card placed by `model`: its
/// texture coordinates and how far along `direction` (in its lengths), if it meets the card
/// ahead (`None` off the card or behind).
fn card_uv(model: Mat4, origin: Vec3, direction: Vec3) -> Option<(Vec2, f32)> {
    use crate::scene::LEAF_CARD_SIZE;
    let inverse = model.inverse();
    let (o, d) = (
        inverse.transform_point3(origin),
        inverse.transform_vector3(direction),
    );
    if d.z.abs() < 1e-6 {
        return None;
    }
    let t = -o.z / d.z;
    let hit = o + d * t;
    let uv = Vec2::new(hit.x / LEAF_CARD_SIZE + 0.5, 1.0 - hit.y / LEAF_CARD_SIZE);
    (t > 0.0 && uv.cmpge(Vec2::ZERO).all() && uv.cmple(Vec2::ONE).all()).then_some((uv, t))
}

/// `[accept: acceptance_foliage_casts_cut_shadows]` (milestone 12, masked casters `discard`
/// below their cutoff): the leaf card on the flat ground. Ground points whose rays toward the
/// sun, from anywhere within the filter's footprint and the normal offset (9 cm across the
/// sun's view, planner review), all pass through opaque texels are shadowed; all through
/// transparent texels (or past the card), lit.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_foliage_casts_cut_shadows() {
    const FOOTPRINT: f32 = 0.09;
    let (shaded, bare) = with_and_without(Setup {
        camera: Some(camera_over_the_shadow(
            crate::scene::LEAF_CARD_POSITION,
            0.6,
            3.5,
            0.9,
        )),
        ..main_view()
    });
    let scene = &shaded.scene;
    let lighting = &scene.lighting;
    let sun = lighting.direction_to_sun.normalize();
    let card = scene.leaf_card.model;
    let (side, texels) = cooked_leaves();
    let basis = LightBasis::toward(sun);
    let around: Vec<Vec3> = std::iter::once(Vec3::ZERO)
        .chain((0..12).flat_map(|k| {
            let angle = k as f32 * std::f32::consts::TAU / 12.0;
            let (x, y) = (basis.x.as_vec3(), basis.y.as_vec3());
            [0.5, 1.0].map(|share| (x * angle.cos() + y * angle.sin()) * FOOTPRINT * share)
        }))
        .collect();
    let base_center = scene.leaf_card.model.transform_point3(Vec3::ZERO);
    let (mut leaf, mut hole, mut wrong) = (0, 0, Vec::new());
    for (point, pixel) in flat_ground_points(&shaded, base_center, 2.0, 0.03) {
        // the other casters well out of the way
        let others = scene
            .objects
            .iter()
            .any(|object| ray_meets_cube(object.model, point, sun, 0.15));
        if others {
            continue;
        }
        // the card's foot is left out: a leaf touching the ground is within the bias of it
        let foot = around.iter().any(|&offset| {
            card_uv(card, point + offset, sun)
                .is_some_and(|(uv, _)| (1.0 - uv.y) * crate::scene::LEAF_CARD_SIZE < 0.2)
        });
        if foot {
            continue;
        }
        let alphas: Vec<Option<f32>> = around
            .iter()
            .map(|&offset| {
                card_uv(card, point + offset, sun)
                    .map(|(uv, _)| sample_bilinear(side, &texels, uv)[3])
            })
            .collect();
        let opaque = alphas
            .iter()
            .all(|alpha| alpha.is_some_and(|alpha| alpha >= 0.98));
        let clear = alphas
            .iter()
            .all(|alpha| alpha.is_none_or(|alpha| alpha <= 0.02));
        let base = bare.color_at(pixel);
        let expected = match (opaque, clear) {
            (true, _) => {
                leaf += 1;
                in_shadow(base, Vec3::Y, lighting, 1.0)
            }
            (_, true) if alphas.iter().any(Option::is_some) => {
                hole += 1;
                base
            }
            _ => continue,
        };
        let found = shaded.color_at(pixel);
        if steps_apart(found, expected) > 4.0 {
            wrong.push(format!(
                "{point} ({}): {found}, not {expected}",
                if opaque {
                    "under a leaf"
                } else {
                    "under a hole"
                }
            ));
        }
    }
    assert!(
        leaf >= 5 && hole >= 5,
        "{leaf} under leaves, {hole} under holes"
    );
    assert!(
        wrong.is_empty(),
        "{} wrong: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(10)]
    );
}

/// The ratio of a shadowed capture's luminance to the bare one's at a point between pixels.
fn lit_share(shaded: &Capture, bare: &Capture, pixel: Vec2) -> f32 {
    luminance(color_between(shaded, pixel)) / luminance(color_between(bare, pixel)).max(1e-4)
}

/// `[accept: acceptance_shadows_hold_still_as_the_camera_moves]` (milestone 12, D2 (i)): two
/// captures of the main view, the camera moved by a few centimeters and turned by a degree. At
/// fixed world points in the soft edge of the half-buried cube's shadow (where the filtered value
/// is between 0 and 1: the only places a shift of under a texel shows), the share of light is the
/// same in both within a tight tolerance; without the stable fit (a test-only setting) some of
/// the same points differ, which shows the test can fail.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_shadows_hold_still_as_the_camera_moves() {
    // up close (4 m), so the penumbra spans tens of pixels and reading it between pixels is
    // precise; still in the first cascade
    let scene = Scene::default();
    let sun = scene.lighting.direction_to_sun.normalize();
    let cube = scene.objects[BURIED_CUBE].model;
    let first_camera = camera_over_the_shadow(cube.transform_point3(Vec3::ZERO), 1.4, 4.0, 0.8);
    let second_camera = OrbitCamera {
        target: first_camera.target + Vec3::new(0.03, -0.02, 0.04),
        yaw: first_camera.yaw + 1f32.to_radians(),
        ..first_camera
    };
    let setup = |camera: OrbitCamera, stable: bool| Setup {
        camera: Some(camera),
        shadow_settings: Some(ShadowSettings {
            stable,
            ..Scene::default().shadows
        }),
        ..main_view()
    };
    let (first, first_bare) = with_and_without(setup(first_camera, true));
    let (second, second_bare) = with_and_without(setup(second_camera, true));
    let center = cube.transform_point3(Vec3::ZERO);
    let choice = |capture: &Capture, point: Vec3| {
        let origin = capture.camera.viewpoint().render_origin();
        capture.shadows.choose(point - origin)
    };
    // the soft edge, found in the first capture: neither lit nor shadowed
    let edge: Vec<Vec3> = flat_ground_points(&first, center, 3.0, 0.01)
        .into_iter()
        .filter(|&(point, pixel)| {
            let share = lit_share(&first, &first_bare, pixel);
            ray_meets_cube(cube, point, sun, 0.3) && (0.45..0.85).contains(&share)
        })
        .map(|(point, _)| point)
        .filter(|&point| {
            // read from the same cascade, outside any band, in both
            let (a, b) = (choice(&first, point), choice(&second, point));
            a.is_some() && a == b && a.is_some_and(|a: CascadeChoice| a.blend == 0.0)
        })
        .collect();
    assert!(
        edge.len() >= 30,
        "only {} points in the soft edge",
        edge.len()
    );
    let differences = |a: (&Capture, &Capture), b: (&Capture, &Capture)| -> Vec<f32> {
        edge.iter()
            .filter_map(|&point| {
                let (pa, pb) = (probe_pixel(a.0, point)?, probe_pixel(b.0, point)?);
                Some((lit_share(a.0, a.1, pa) - lit_share(b.0, b.1, pb)).abs())
            })
            .collect()
    };
    let stable = differences((&first, &first_bare), (&second, &second_bare));
    let worst = stable.iter().copied().fold(0.0, f32::max);
    // without the stable fit the grid moves with the camera, and the edge with it
    let (loose_first, _) = with_and_without(setup(first_camera, false));
    let (loose_second, _) = with_and_without(setup(second_camera, false));
    let loose = differences((&loose_first, &first_bare), (&loose_second, &second_bare));
    let stats = |values: &[f32]| {
        let mut sorted = values.to_vec();
        sorted.sort_by(f32::total_cmp);
        let mean = values.iter().sum::<f32>() / values.len().max(1) as f32;
        (
            mean,
            sorted.get(sorted.len() * 95 / 100).copied(),
            sorted.last().copied(),
        )
    };
    // the share of light differs by under half a percent on average and under 1.5% at 99% of the
    // points (reading the image between pixels has an error of its own); without the stable
    // fit, by several percent
    let (mean, _, _) = stats(&stable);
    let mut sorted = stable.clone();
    sorted.sort_by(f32::total_cmp);
    let p99 = sorted[sorted.len() * 99 / 100];
    assert!(
        stable.len() >= 300 && mean < 0.005 && p99 < 0.015,
        "{} points: mean {mean}, 99% {p99}, worst {worst}",
        stable.len()
    );
    let (loose_mean, loose_p95, _) = stats(&loose);
    assert!(
        loose_mean > 4.0 * mean && loose_p95.is_some_and(|p95| p95 > 0.04),
        "without the stable fit: mean {loose_mean}, 95% {loose_p95:?}"
    );
}

/// The cascades the session fits to `camera`'s view, with `settings` and the default sun.
fn view_uniform(
    camera: &OrbitCamera,
    settings: &ShadowSettings,
    reach: f32,
) -> (ShadowUniform, Vec3) {
    let viewpoint = camera.viewpoint();
    let mut cascades = Vec::new();
    fit_cascades(
        &ShadowView {
            viewpoint,
            aspect_ratio: CAPTURE_WIDTH as f32 / CAPTURE_HEIGHT as f32,
            direction_to_sun: Scene::default().lighting.direction_to_sun.normalize(),
            reach,
            highest_shadow_caster: 40.0,
        },
        settings,
        &mut cascades,
    );
    let origin = viewpoint.render_origin();
    let uniform = ShadowUniform::new(&cascades, origin, settings, reach * 0.9, reach, false);
    (uniform, origin)
}

/// The half-buried cube's shadow on the flat area: ground points well inside it (30 cm from its
/// edges: the filter's footprint and the normal offset in the second cascade).
fn cube_shadow_points(scene: &Scene) -> Vec<Vec3> {
    let sun = scene.lighting.direction_to_sun.normalize();
    let cube = scene.objects[BURIED_CUBE].model;
    let center = cube.transform_point3(Vec3::ZERO);
    let mut points = Vec::new();
    for j in -40..=40 {
        for i in -40..=40 {
            let point = Vec3::new(center.x + i as f32 * 0.05, 0.0, center.z + j as f32 * 0.05);
            if ray_meets_cube(cube, point, sun, -0.3) && !inside_cube(cube, point, 0.05) {
                points.push(point);
            }
        }
    }
    points
}

/// `[accept: acceptance_cascades_meet_without_seams]` (milestone 12, D3 (ii), (2)): the reach
/// (`--shadow-reach`) chosen so that the edge of a cascade's box, with its blend band, crosses
/// the half-buried cube's shadow near the camera (found on the CPU, checked against the
/// capture's own cascades). The shadow is shadowed on both sides of the transition and inside
/// its band: no lit gap.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_cascades_meet_without_seams() {
    let scene = Scene::default();
    let setup = over_the_cubes_shadow();
    let camera = setup.camera.expect("a camera");
    let eye = camera.eye();
    let points = cube_shadow_points(&scene);
    let spread = |uniform: &ShadowUniform, origin: Vec3, reach: f32| {
        let (mut first, mut band, mut next) = (0, 0, 0);
        for &point in &points {
            if point.distance(eye) >= reach * 0.9 {
                return None;
            }
            match uniform.choose(point - origin) {
                Some(choice) if choice.cascade == 0 && choice.blend == 0.0 => first += 1,
                Some(choice) if choice.cascade == 0 && choice.blend < 1.0 => band += 1,
                Some(choice) if choice.cascade == 1 => next += 1,
                _ => {}
            }
        }
        (first > 10 && band > 10 && next > 10).then_some((first, band, next))
    };
    let reach = (40..=400)
        .map(|tenths| tenths as f32 * 0.5)
        .find(|&reach| {
            let (uniform, origin) = view_uniform(&camera, &scene.shadows, reach);
            spread(&uniform, origin, reach).is_some()
        })
        .expect("a reach putting the first cascade's edge across the cube's shadow");
    let (shaded, bare) = with_and_without(Setup {
        world: WorldOptions {
            shadow_reach: Some(reach),
            capsule_actors: true,
            ..WorldOptions::default()
        },
        ..setup
    });
    let origin = shaded.camera.viewpoint().render_origin();
    let counts = spread(&shaded.shadows, origin, reach).expect("the capture's own cascades agree");
    let lighting = &shaded.scene.lighting;
    let mut wrong = Vec::new();
    for &point in &points {
        let Some(pixel) = probe_pixel(&shaded, point) else {
            continue;
        };
        let expected = in_shadow(bare.color_at(pixel), Vec3::Y, lighting, 1.0);
        let found = shaded.color_at(pixel);
        if steps_apart(found, expected) > 4.0 {
            let choice = shaded.shadows.choose(point - origin);
            wrong.push(format!("{point} ({choice:?}): {found}, not {expected}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "reach {reach}, {counts:?}: {} wrong: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(10)]
    );
}

/// `[accept: acceptance_cascade_tint_matches_the_cpu_choice]` (milestone 12, planner review):
/// captured with `--cascade-tint` from the character's farthest zoom, at sunlit ground points
/// within the reach the tint is the cascade, or the blend of two, that the CPU twin chooses
/// (`ShadowUniform::choose`, from the capture's own cascades): the color without the tint mixed
/// halfway with that cascade's color before lighting.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_cascade_tint_matches_the_cpu_choice() {
    use crate::render::sky::{fog_color, fog_factor};
    use crate::scene::camera::CHASE_MAX_DISTANCE;
    let camera = OrbitCamera {
        distance: CHASE_MAX_DISTANCE,
        ..Cameras::default().character.orbit
    };
    let setup = Setup {
        props: false,
        camera: Some(camera),
        ..plain(ViewMode::Character)
    };
    let tinted = capture_setup(Setup {
        cascade_tint: true,
        ..setup
    });
    let plain_capture = capture_setup(setup);
    let scene = &tinted.scene;
    let lighting = &scene.lighting;
    let sun = lighting.direction_to_sun.normalize();
    let viewpoint = tinted.camera.viewpoint();
    let origin = viewpoint.render_origin();
    let reach = tinted.shadows.reach[1];
    let spawn = crate::scene::character::SPAWN;
    let (mut per_cascade, mut in_band, mut wrong) = ([0; 4], 0, Vec::new());
    for (point, normal) in ground_points(&scene.ground, spawn, 200.0, 1.5) {
        if point.distance(viewpoint.eye) >= reach || sun_blocked(scene, point, sun, 0.3) {
            continue;
        }
        // away from the debug lines: the axes at the origin and each object's box
        let near_lines = point.length() < 3.5
            || scene.objects.iter().any(|object| {
                let (low, high) = scene.bounds(object);
                point.cmpge(low - 0.8).all() && point.cmple(high + 0.8).all()
            });
        if near_lines {
            continue;
        }
        let Some(pixel) = probe_pixel(&tinted, point) else {
            continue;
        };
        let Some(choice) = tinted.shadows.choose(point - origin) else {
            continue;
        };
        let count = tinted.shadows.counts[0] as usize;
        let toward_next = if choice.cascade + 1 < count {
            choice.blend
        } else {
            0.0
        };
        // keep away from the band's edges, where a pixel spans two shares
        if toward_next > 0.0 && !(0.1..0.9).contains(&toward_next) {
            continue;
        }
        let tint = cascade_tint(choice.cascade as f32 + toward_next);
        // the plain capture's color without its fog, lit; tinted, then fogged again
        let to_point = point - viewpoint.eye;
        let fog = fog_factor(&scene.fog, viewpoint.eye.y, to_point.length(), to_point.y);
        let haze = fog_color(&scene.sky, sun, to_point.normalize());
        let unfogged = (plain_capture.color_at(pixel) - haze * fog) / (1.0 - fog);
        let (direct, ambient) = light_parts(normal, lighting);
        let light = direct + ambient;
        let albedo = unfogged / light;
        let expected = albedo.lerp(tint, CASCADE_TINT_AMOUNT) * light * (1.0 - fog) + haze * fog;
        let found = tinted.color_at(pixel);
        if toward_next > 0.0 {
            in_band += 1;
        } else {
            per_cascade[choice.cascade] += 1;
        }
        if steps_apart(found, expected) > 5.0 {
            wrong.push(format!("{point} ({choice:?}): {found}, not {expected}"));
        }
    }
    let count = tinted.shadows.counts[0] as usize;
    assert!(
        per_cascade[..count].iter().all(|&probes| probes >= 10) && in_band >= 10,
        "probes per cascade {per_cascade:?}, in a band {in_band}"
    );
    // too many probes to expect none at a pixel the terrain's edges or texture blur: 1%
    let total: usize = per_cascade.iter().sum::<usize>() + in_band;
    assert!(
        wrong.len() * 100 <= total,
        "{} of {total} wrong: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(10)]
    );
}

/// `[accept: acceptance_shadows_fade_at_their_reach]` (milestone 12, D1): with the reach put
/// near the camera (`--shadow-reach`), the half-buried cube's shadow is drawn where it is nearer
/// the eye than the fade's start, not drawn beyond the reach, and partly drawn between, as the
/// fade by the distance from the eye gives it.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_shadows_fade_at_their_reach() {
    let scene = Scene::default();
    let setup = over_the_cubes_shadow();
    let eye = setup.camera.expect("a camera").eye();
    let points = cube_shadow_points(&scene);
    let distances: Vec<f32> = points.iter().map(|point| point.distance(eye)).collect();
    let (nearest, farthest) = distances
        .iter()
        .fold((f32::MAX, f32::MIN), |(low, high), &d| {
            (low.min(d), high.max(d))
        });
    // the band in the middle of the shadow, narrowed (the shadow is about a meter deep seen
    // from the eye): some points before it, some in it, some beyond
    let settings = ShadowSettings {
        fade_share: 0.03,
        ..scene.shadows
    };
    let reach = (nearest + farthest) / 2.0 / (1.0 - settings.fade_share / 2.0);
    let fade_start = reach * (1.0 - settings.fade_share);
    let (shaded, bare) = with_and_without(Setup {
        world: WorldOptions {
            shadow_reach: Some(reach),
            capsule_actors: true,
            ..WorldOptions::default()
        },
        shadow_settings: Some(settings),
        ..setup
    });
    assert!(
        (shaded.shadows.reach[0] - fade_start).abs() < 1e-4 && shaded.shadows.reach[1] == reach
    );
    let lighting = &shaded.scene.lighting;
    let (mut before, mut between, mut beyond, mut wrong) = (0, 0, 0, Vec::new());
    for (&point, &distance) in points.iter().zip(&distances) {
        let Some(pixel) = probe_pixel(&shaded, point) else {
            continue;
        };
        // keep away from the band's ends, where a pixel spans two shares
        let faded = crate::render::shadow::fade(distance, fade_start, reach);
        let shadow = 1.0 - faded;
        match faded {
            0.0 if distance < fade_start - 0.05 => before += 1,
            1.0 if distance > reach + 0.05 => beyond += 1,
            faded if (0.1..0.9).contains(&faded) => between += 1,
            _ => continue,
        }
        let expected = in_shadow(bare.color_at(pixel), Vec3::Y, lighting, shadow);
        let found = shaded.color_at(pixel);
        if steps_apart(found, expected) > 4.0 {
            wrong.push(format!("{point} at {distance} m: {found}, not {expected}"));
        }
    }
    assert!(
        before >= 10 && between >= 10 && beyond >= 10,
        "reach {reach}: {before} before the fade, {between} in it, {beyond} beyond"
    );
    assert!(
        wrong.is_empty(),
        "{} wrong: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(10)]
    );
}

/// `[accept: acceptance_sunlit_surfaces_show_no_acne]` (milestone 12, D4): surfaces that both
/// cast and receive show no acne where the sun reaches them. Every probe on the test cubes'
/// sunlit faces (the half-buried cube's +x face meets the sun at a grazing angle, N·L about
/// 0.23), on the leaf card's sunlit texels and on sunlit open ground (the flat area, and a slope
/// a 30° sun meets at a grazing angle, found from the cooked data: the terrain casts, D8 (a2))
/// shows the color without shadows.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_sunlit_surfaces_show_no_acne() {
    let (shaded, bare) = with_and_without(main_view());
    let scene = &shaded.scene;
    let sun = scene.lighting.direction_to_sun.normalize();
    let eye = shaded.camera.eye();
    let mut wrong = Vec::new();
    let mut check = |what: &str, point: Vec3, pixel: Vec2, (shaded, bare): (&Capture, &Capture)| {
        let (found, expected) = (shaded.color_at(pixel), bare.color_at(pixel));
        if steps_apart(found, expected) > 3.0 {
            wrong.push(format!("{what} {point}: {found}, not {expected}"));
        }
    };
    // the cubes' sunlit faces
    let (mut faces, mut grazing) = (0, 0);
    for index in [BURIED_CUBE, PILLAR, SPINNING_CUBE] {
        let model = scene.objects[index].model;
        let normal_matrix = model.inverse().transpose();
        for local in [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ] {
            let normal = normal_matrix.transform_vector3(local).normalize();
            let facing = normal.dot(sun);
            if facing < 0.15 {
                continue;
            }
            let (u, v) = (
                local.any_orthonormal_vector(),
                local.cross(local.any_orthonormal_vector()),
            );
            for j in -5..=5 {
                for i in -5..=5 {
                    let face = local + u * (i as f32 * 0.16) + v * (j as f32 * 0.16);
                    let point = model.transform_point3(face);
                    if normal.dot(eye - point) <= 0.0 || point.y < 0.05 {
                        continue;
                    }
                    if sun_blocked_but(
                        scene,
                        point + normal * 0.02,
                        sun,
                        0.12,
                        Probed::Object(index),
                    ) {
                        continue;
                    }
                    let Some(pixel) = probe_pixel(&shaded, point) else {
                        continue;
                    };
                    faces += 1;
                    if facing < 0.3 {
                        grazing += 1;
                    }
                    check("cube face", point, pixel, (&shaded, &bare));
                }
            }
        }
    }
    // the leaf card's sunlit texels: its front faces the sun and the camera
    let card = scene.leaf_card.model;
    let card_normal = card.transform_vector3(Vec3::Z).normalize();
    assert!(
        card_normal.dot(sun) > 0.3
            && card_normal.dot(eye - card.transform_point3(Vec3::ZERO)) > 0.0
    );
    let (side, texels) = cooked_leaves();
    let mut leaves = 0;
    for j in 0..40 {
        for i in 0..40 {
            let uv = Vec2::new(i as f32 + 0.5, j as f32 + 0.5) / 40.0;
            let around = [Vec2::ZERO, Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y]
                .map(|offset| sample_bilinear(side, &texels, uv + offset * 0.012)[3]);
            if around.iter().any(|&alpha| alpha < 0.98) {
                continue;
            }
            let local = Vec3::new(
                (uv.x - 0.5) * crate::scene::LEAF_CARD_SIZE,
                (1.0 - uv.y) * crate::scene::LEAF_CARD_SIZE,
                0.0,
            );
            let point = card.transform_point3(local);
            if sun_blocked_but(
                scene,
                point + card_normal * 0.02,
                sun,
                0.12,
                Probed::LeafCard,
            ) {
                continue;
            }
            if let Some(pixel) = probe_pixel(&shaded, point) {
                leaves += 1;
                check("leaf", point, pixel, (&shaded, &bare));
            }
        }
    }
    // sunlit open ground: the flat area
    let mut ground = 0;
    for (point, pixel) in flat_ground_points(&shaded, Vec3::new(0.0, 0.0, 2.0), 8.0, 0.25) {
        if !sun_blocked(scene, point, sun, 0.15) {
            ground += 1;
            check("flat ground", point, pixel, (&shaded, &bare));
        }
    }
    assert!(
        faces >= 60 && grazing >= 5 && leaves >= 20 && ground >= 100,
        "{faces} face probes ({grazing} grazing), {leaves} leaf, {ground} ground"
    );
    // a slope a 30° sun meets at a grazing angle, its ray free: seen from the sun's side
    let low_sun = sun_at_elevation(sun, 30.0);
    let spawn = crate::scene::character::SPAWN;
    let cells = cooked_ground_around(spawn, 300.0);
    let grazing_ground: Vec<(Vec3, Vec3)> = ground_points(&cells, spawn, 200.0, 2.0)
        .into_iter()
        .filter(|&(point, normal)| {
            (0.15..0.35).contains(&normal.dot(low_sun))
                && !terrain_blocks(&cells, point, normal, low_sun, 0.02)
        })
        .collect();
    let target = grazing_ground
        .iter()
        .max_by_key(|probe| {
            grazing_ground
                .iter()
                .filter(|other| other.0.distance(probe.0) < 6.0)
                .count()
        })
        .expect("a slope the low sun grazes")
        .0;
    let (slope, slope_bare) = with_and_without(Setup {
        props: false,
        camera: Some(camera_from_the_sun(target, low_sun, 18.0, 0.5)),
        world: WorldOptions {
            sun_elevation: Some(30.0),
            capsule_actors: true,
            ..WorldOptions::default()
        },
        ..main_view()
    });
    let mut slopes = 0;
    for &(point, _) in grazing_ground
        .iter()
        .filter(|probe| probe.0.distance(target) < 8.0)
    {
        if let Some(pixel) = probe_pixel(&slope, point) {
            slopes += 1;
            check("grazed slope", point, pixel, (&slope, &slope_bare));
        }
    }
    assert!(
        slopes >= 3,
        "only {slopes} probes on the grazed slope near {target}"
    );
    assert!(
        wrong.is_empty(),
        "{} wrong: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(12)]
    );
}

/// The cells near the origin hold the test region's flat area (milestone 5): the tests above
/// probe the ground there at height 0.
#[test]
fn the_flat_area_is_at_height_zero() {
    let ground = cooked_ground_around(Vec2::ZERO, 10.0);
    for (x, z) in [(0.0, 0.0), (3.5, -1.5), (-1.0, 4.5), (5.0, 5.0)] {
        assert_eq!(ground.height(x, z), Some(0.0), "{x}, {z}");
    }
}
