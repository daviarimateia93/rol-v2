//! `[check: cascade tests]` and `[check: shadow lookup tests]` (milestone 12): the cascades'
//! fit and snapping, and the CPU twins of the shader's lookup.

use std::f32::consts::FRAC_PI_4;

use super::*;

/// The settings of D2 (a), D3 (b) and D4 as the scene's: three cascades of 2048, Castaño's 5 x 5.
fn settings() -> ShadowSettings {
    ShadowSettings {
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
    }
}

const SUN: Vec3 = Vec3::new(0.5, 1.0, 0.35);

fn view(eye: Vec3, forward: Vec3) -> ShadowView {
    ShadowView {
        viewpoint: Viewpoint {
            eye,
            forward: forward.normalize(),
            vertical_fov: FRAC_PI_4,
        },
        aspect_ratio: 16.0 / 9.0,
        direction_to_sun: SUN.normalize(),
        reach: 200.0,
        highest_shadow_caster: 80.0,
    }
}

fn fitted(view: &ShadowView) -> Vec<Cascade> {
    let mut cascades = Vec::new();
    fit_cascades(view, &settings(), &mut cascades);
    cascades
}

/// Eyes near the origin and 4 km from it, looking in several directions.
fn views() -> Vec<ShadowView> {
    let mut views = Vec::new();
    for eye in [
        Vec3::new(9.0, 13.6, 25.0),
        Vec3::new(-3987.25, 61.3, 4012.6),
        Vec3::new(4011.7, 22.0, -2.4),
    ] {
        for forward in [
            Vec3::new(0.3, -0.5, -0.8),
            Vec3::new(-1.0, -0.2, 0.1),
            Vec3::new(0.0, -0.95, 0.2),
            Vec3::new(0.7, 0.1, 0.7),
        ] {
            views.push(view(eye, forward));
        }
    }
    views
}

/// The corners of the slice of `view` from `near` to `far` meters (world space).
fn slice_corners(view: &ShadowView, near: f32, far: f32) -> Vec<DVec3> {
    let viewpoint = view.viewpoint;
    let forward = viewpoint.forward.as_dvec3().normalize();
    let right = forward.cross(DVec3::Y).normalize();
    let up = right.cross(forward);
    let tan_y = f64::from(viewpoint.vertical_fov * 0.5).tan();
    let tan_x = tan_y * f64::from(view.aspect_ratio);
    let mut corners = Vec::new();
    for distance in [f64::from(near), f64::from(far)] {
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            corners.push(
                viewpoint.eye.as_dvec3()
                    + forward * distance
                    + right * (sx * distance * tan_x)
                    + up * (sy * distance * tan_y),
            );
        }
    }
    corners
}

/// The splits of D2 (a): three cascades to a 200 m reach with λ = 0.75 end at about 17.6, 45.2
/// and 200 m; λ = 0 is the uniform split, 1 the logarithmic one.
#[test]
fn the_splits_follow_the_practical_split() {
    let splits = split_distances(NEAR, 200.0, 3, 0.75);
    for (found, expected) in splits[..4].iter().zip([NEAR, 17.6, 45.2, 200.0]) {
        assert!((found - expected).abs() < 0.1, "{splits:?}");
    }
    let uniform = split_distances(NEAR, 200.0, 4, 0.0);
    for (i, split) in uniform[..5].iter().enumerate() {
        let expected = NEAR + (200.0 - NEAR) * i as f32 / 4.0;
        assert!((split - expected).abs() < 1e-3, "{uniform:?}");
    }
    let logarithmic = split_distances(1.0, 16.0, 4, 1.0);
    for (split, expected) in logarithmic.iter().zip([1.0, 2.0, 4.0, 8.0, 16.0]) {
        assert!((split - expected).abs() < 1e-4, "{logarithmic:?}");
    }
    // one cascade: the near plane to the reach
    assert_eq!(&split_distances(NEAR, 150.0, 1, 0.75)[..2], &[NEAR, 150.0]);
}

/// Each cascade's sphere holds its slice of the view; its box holds the sphere, then the blend
/// band, then the margin (D2 (i), D3), so every point of the slice reads this cascade outside
/// its band; the box is a whole number of texels of a size rounded to the quantum.
#[test]
fn each_box_holds_its_slice_its_band_and_its_margin() {
    let settings = settings();
    for view in views() {
        let cascades = fitted(&view);
        assert_eq!(cascades.len(), 3);
        assert_eq!(cascades[0].near, NEAR);
        assert_eq!(cascades[2].far, 200.0);
        for (i, cascade) in cascades.iter().enumerate() {
            if i > 0 {
                assert_eq!(cascade.near, cascades[i - 1].far, "the slices meet");
            }
            let quanta = cascade.texel / TEXEL_QUANTUM;
            assert_eq!(
                quanta,
                quanta.round(),
                "a texel is a whole number of quanta"
            );
            assert_eq!(cascade.half_size * 2.0, cascade.texel * 2048.0);
            let center = cascade.basis.of(cascade.center);
            let snapped = cascade.light_center;
            let on_grid = snapped / cascade.texel;
            assert!(
                (on_grid - on_grid.round()).abs().max_element() < 1e-9,
                "{on_grid}"
            );
            // the slice in the sphere
            for corner in slice_corners(&view, cascade.near, cascade.far) {
                assert!(
                    corner.distance(cascade.center) <= cascade.radius * (1.0 + 1e-6),
                    "cascade {i}: a corner is outside its sphere"
                );
            }
            // the sphere inside the box less its margin and band, wherever the snapping put
            // the box
            let inner =
                cascade.half_size * (1.0 - f64::from(cascade.margin) - f64::from(cascade.band));
            for axis in [center.x - snapped.x, center.y - snapped.y] {
                assert!(axis.abs() + cascade.radius <= inner, "cascade {i}");
            }
            assert!(
                f64::from(cascade.margin) * cascade.half_size
                    >= f64::from(settings.margin_texels()) * cascade.texel * (1.0 - 1e-6)
            );
            // and the depth: from beyond the sphere to past it toward the sun
            let (toward_sun, far) = cascade.light_depth;
            assert!(far <= center.z - cascade.radius && toward_sun >= center.z + cascade.radius);
        }
    }
}

/// The texel sizes of D2 (a) at a 200 m reach: about 1.6, 3.9 and 17 cm (the spec's 1.5, 3.7
/// and 16.5 for the sphere alone, before the band and the margin).
#[test]
fn the_texels_are_the_sizes_the_spec_gives() {
    let cascades = fitted(&view(
        Vec3::new(9.0, 13.6, 25.0),
        Vec3::new(0.3, -0.5, -0.8),
    ));
    for (cascade, expected) in cascades.iter().zip([0.0150, 0.0370, 0.1650]) {
        let sphere_only = cascade.radius * 2.0 / 2048.0;
        assert!((sphere_only - expected).abs() < 0.0015, "{sphere_only}");
        assert!(cascade.texel > sphere_only && cascade.texel < sphere_only * 1.2);
    }
}

/// D4 (i): every caster standing over a box's footprint, up to the highest caster, is inside
/// the box toward the sun.
#[test]
fn each_box_reaches_the_highest_caster_toward_the_sun() {
    for elevation in [58.6, 35.0, 20.0] {
        let mut view = view(Vec3::new(9.0, 13.6, 25.0), Vec3::new(0.3, -0.5, -0.8));
        view.direction_to_sun = sun_at_elevation(SUN, elevation);
        for cascade in fitted(&view) {
            let LightBasis { x, y, z } = cascade.basis;
            for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let corner = cascade.light_center + DVec2::new(a, b) * cascade.half_size;
                // the point over this corner of the footprint at the highest caster's height
                let along =
                    (f64::from(view.highest_shadow_caster) - corner.x * x.y - corner.y * y.y) / z.y;
                assert!(
                    along <= cascade.light_depth.0 + 1e-6,
                    "{elevation}°: a caster at {along} beyond the box's end {}",
                    cascade.light_depth.0
                );
            }
        }
    }
}

/// D2 (i): moving the eye by less than a texel and turning the camera by a degree leave each
/// cascade's texel grid where it was against the world: the texel's size is the same bits, its
/// origin moves by whole texels, and a world point keeps the fraction of its texel coordinate;
/// near the origin and 4 km away.
#[test]
fn the_grid_holds_still_as_the_eye_moves_and_turns() {
    for before in views() {
        let mut after = before;
        after.viewpoint.eye += Vec3::new(0.004, -0.003, 0.005);
        let turn = glam::Quat::from_rotation_y(1f32.to_radians());
        after.viewpoint.forward = turn * before.viewpoint.forward;
        let (first, second) = (fitted(&before), fitted(&after));
        for (a, b) in first.iter().zip(&second) {
            assert_eq!(a.texel, b.texel, "the size of a texel");
            let moved = (b.grid_origin() - a.grid_origin()) / a.texel;
            assert!(
                (moved - moved.round()).abs().max_element() < 1e-6,
                "the grid moved by {moved} texels"
            );
            // a point both boxes hold
            let point = a.center.lerp(b.center, 0.5) + DVec3::new(0.37, -0.21, 0.11);
            let (ta, _) = a.texel_of(point);
            let (tb, _) = b.texel_of(point);
            let shift = tb - ta;
            assert!(
                (shift - shift.round()).abs().max_element() < 1e-6,
                "the point moved by {shift} texels"
            );
        }
    }
}

/// The cascades' matrices relative to the render origin, rounded to `f32`, place a world point
/// where the light's space of the world does (within a hundredth of a texel, a millionth of
/// depth), near the origin and 4 km away.
#[test]
fn the_matrices_from_the_render_origin_agree_with_the_world() {
    for view in views() {
        let origin = view.viewpoint.render_origin();
        for cascade in fitted(&view) {
            for offset in [
                DVec3::ZERO,
                DVec3::new(3.3, -1.7, 2.9),
                DVec3::new(-0.4, 0.8, -0.9) * cascade.radius,
            ] {
                let point = cascade.center + offset;
                let (exact, depth) = cascade.texel_of(point);
                let (gpu, gpu_depth) = gpu_texel_of(&cascade, origin, point, 2048);
                assert!(
                    (gpu.as_dvec2() - exact).abs().max_element() < 0.01,
                    "{gpu} vs {exact}"
                );
                assert!((f64::from(gpu_depth) - depth).abs() < 1e-6);
            }
        }
    }
}

/// D3 (b): the filter's weights sum to 1 wherever the point is, and a map that answers the
/// same everywhere filters to that answer.
#[test]
fn the_filters_weights_sum_to_one() {
    for size in [2, 3, 5] {
        for step in 0..=40 {
            let texel = Vec2::new(100.0 + step as f32 * 0.0731, 57.0 + step as f32 * 0.0419);
            let (taps, count) = filter_taps(size, texel);
            assert_eq!(
                count,
                if size == 2 {
                    1
                } else if size == 3 {
                    4
                } else {
                    9
                }
            );
            let sum: f32 = taps[..count].iter().map(|tap| tap.weight).sum();
            assert!((sum - 1.0).abs() < 1e-5, "size {size}: {sum}");
            let constant: f32 = taps[..count]
                .iter()
                .map(|tap| tap.weight * compare_tap(tap.at, |_, _| 0.25))
                .sum();
            assert!((constant - 0.25).abs() < 1e-5);
        }
    }
}

/// D3 (b): at a texel's center the 5 x 5 kernel weighs the texels 1, 3, 4, 3, 1 (by 12) along
/// each axis around it, and the 3 x 3 one 1, 2, 1 (by 4): a tent centered on the point.
#[test]
fn the_kernel_is_a_tent_centered_on_the_point() {
    for (size, expected) in [(5, vec![1.0, 3.0, 4.0, 3.0, 1.0]), (3, vec![1.0, 2.0, 1.0])] {
        let total: f32 = expected.iter().sum();
        let half = (expected.len() / 2) as i32;
        let center = 20;
        let (taps, count) = filter_taps(size, Vec2::new(20.5, 30.5));
        for (offset, weight) in expected.iter().enumerate() {
            let texel = center - half + offset as i32;
            // the weight of one column of texels: the kernel read from a map lit only there
            let found: f32 = taps[..count]
                .iter()
                .map(|tap| tap.weight * compare_tap(tap.at, |x, _| f32::from(u8::from(x == texel))))
                .sum();
            assert!(
                (found - weight / total).abs() < 1e-5,
                "size {size}, texel {texel}: {found}"
            );
        }
    }
}

/// D3 (b): the filtered answer moves smoothly as the point does, across texel boundaries
/// included (a kernel whose taps jumped would show steps along a shadow's edge).
#[test]
fn the_filtered_shadow_is_continuous_as_the_point_moves() {
    // a shadow's edge: texels left of 40 shadowed, the rest lit
    let edge = |x: i32, _y: i32| f32::from(u8::from(x >= 40));
    for size in [2, 3, 5] {
        let mut previous = None;
        for step in 0..=2000 {
            let texel = Vec2::new(35.0 + step as f32 * 0.005, 12.3);
            let (taps, count) = filter_taps(size, texel);
            let value: f32 = taps[..count]
                .iter()
                .map(|tap| tap.weight * compare_tap(tap.at, edge))
                .sum();
            assert!((0.0..=1.0 + 1e-6).contains(&value));
            if let Some(previous) = previous {
                let jump: f32 = value - previous;
                assert!(
                    jump.abs() < 0.01,
                    "size {size} at {texel}: {previous} -> {value}"
                );
            }
            previous = Some(value);
        }
    }
}

fn uniform_of(view: &ShadowView) -> (ShadowUniform, Vec<Cascade>, Vec3) {
    let cascades = fitted(view);
    let origin = view.viewpoint.render_origin();
    let uniform = ShadowUniform::new(&cascades, origin, &settings(), 180.0, 200.0, false);
    (uniform, cascades, origin)
}

/// D3 (2): a point reads the finest cascade whose box, less its margin, holds it; every point
/// of a cascade's slice reads that cascade or a finer one, outside the blend band.
#[test]
fn a_point_reads_the_finest_cascade_whose_box_holds_it() {
    for view in views() {
        let (uniform, cascades, origin) = uniform_of(&view);
        let viewpoint = view.viewpoint;
        for distance in [0.5, 5.0, 12.0, 17.0, 30.0, 44.0, 60.0, 120.0, 199.0] {
            let world = viewpoint.eye + viewpoint.forward * distance;
            let relative = world - origin;
            let choice = uniform.choose(relative).expect("in view within the reach");
            let slice = cascades
                .iter()
                .position(|cascade| distance <= cascade.far)
                .expect("within the reach");
            assert!(choice.cascade <= slice, "{distance} m: {choice:?}");
            if choice.cascade == slice {
                assert_eq!(
                    choice.blend, 0.0,
                    "{distance} m: the slice is outside the band"
                );
            }
            for finer in 0..choice.cascade {
                let clip =
                    Mat4::from_cols_array_2d(&uniform.cascades[finer]) * relative.extend(1.0);
                let edge = clip.x.abs().max(clip.y.abs());
                assert!(
                    edge > 1.0 - uniform.texels[finer][2] || !(0.0..=1.0).contains(&clip.z),
                    "{distance} m: cascade {finer} holds it"
                );
            }
        }
        // beyond every box: no cascade
        let far_away = viewpoint.eye + Vec3::new(5000.0, 0.0, 0.0) - origin;
        assert_eq!(uniform.choose(far_away), None);
    }
}

/// D3 (ii): walking a point out of a cascade's box, the share of the next cascade rises from 0
/// to 1 across the band, then the next cascade takes over: `cascade + blend` never jumps.
#[test]
fn the_blend_between_cascades_is_continuous() {
    let view = view(Vec3::new(9.0, 13.6, 25.0), Vec3::new(0.3, -0.5, -0.8));
    let (uniform, cascades, origin) = uniform_of(&view);
    let basis = cascades[0].basis;
    let start = cascades[0].center;
    let mut previous: Option<f32> = None;
    let mut seen_band = false;
    for step in 0..4000 {
        // along the light's x, from the first sphere's center outward
        let world = start + basis.x * (step as f64 * 0.01);
        let Some(choice) = uniform.choose((world - origin.as_dvec3()).as_vec3()) else {
            break;
        };
        let position = choice.cascade as f32 + choice.blend;
        if choice.blend > 0.0 && choice.blend < 1.0 {
            seen_band = true;
        }
        if let Some(previous) = previous {
            assert!(
                (position - previous).abs() < 0.02,
                "{previous} -> {position} at step {step}"
            );
        }
        previous = Some(position);
    }
    assert!(seen_band && previous.unwrap_or(0.0) >= 1.0, "{previous:?}");
}

/// D4: the normal offset is the offset in texels times the texel of the cascade read, mixed
/// toward the next cascade's across the band.
#[test]
fn the_normal_offset_follows_the_cascades_texel() {
    let view = view(Vec3::new(9.0, 13.6, 25.0), Vec3::new(0.3, -0.5, -0.8));
    let (uniform, cascades, _) = uniform_of(&view);
    let texels = settings().offset_texels();
    assert!(
        (texels - 1.5).abs() < 1e-6,
        "0.6 per texel of a 2.5 texel radius"
    );
    for (i, cascade) in cascades.iter().enumerate() {
        let inside = CascadeChoice {
            cascade: i,
            blend: 0.0,
        };
        let expected = cascade.texel as f32 * texels;
        assert!((uniform.normal_offset(inside) - expected).abs() < 1e-6);
    }
    let halfway = uniform.normal_offset(CascadeChoice {
        cascade: 0,
        blend: 0.5,
    });
    let expected = (cascades[0].texel + cascades[1].texel) as f32 / 2.0 * texels;
    assert!((halfway - expected).abs() < 1e-6);
    // a double-sided back face is moved along its reversed normal, the one it is lit by, as
    // mesh.wgsl's `shade` passes `normal * facing` to the lookup
    let point = Vec3::new(3.0, 1.0, -2.0);
    let front_normal = Vec3::new(0.6, 0.0, 0.8);
    let inside = CascadeChoice {
        cascade: 0,
        blend: 0.0,
    };
    let offset = uniform.normal_offset(inside);
    let front = uniform.lookup_point(point, front_normal, true, inside);
    let back = uniform.lookup_point(point, front_normal, false, inside);
    assert!(front.distance(point + front_normal * offset) < 1e-6);
    assert!(back.distance(point - front_normal * offset) < 1e-6);
    let mesh = include_str!("../../../shaders/mesh.wgsl");
    assert!(
        mesh.contains("let normal = normalize(input.world_normal) * facing;")
            && mesh.contains("shadow_lookup(input.relative_position, normal)"),
        "the lookup reads the normal the surface is lit by"
    );
    // the last cascade has no next: its own texel
    let last = uniform.normal_offset(CascadeChoice {
        cascade: 2,
        blend: 0.7,
    });
    assert!((last - cascades[2].texel as f32 * texels).abs() < 1e-6);
}

/// D1: the shadows fade by the point's distance from the eye: none before the band, all at the
/// reach, continuous between, the same at a distance whatever the direction.
#[test]
fn the_fade_goes_by_the_distance_from_the_eye() {
    let view = view(Vec3::new(9.0, 13.6, 25.0), Vec3::new(0.3, -0.5, -0.8));
    let (uniform, _, origin) = uniform_of(&view);
    let eye = view.viewpoint.eye - origin;
    assert_eq!(fade(100.0, 180.0, 200.0), 0.0);
    assert_eq!(fade(180.0, 180.0, 200.0), 0.0);
    assert!((fade(190.0, 180.0, 200.0) - 0.5).abs() < 1e-6);
    assert_eq!(fade(200.0, 180.0, 200.0), 1.0);
    assert_eq!(fade(250.0, 180.0, 200.0), 1.0);
    for distance in [10.0_f32, 185.0, 195.0] {
        let values: Vec<f32> = [Vec3::X, Vec3::NEG_Z, Vec3::new(0.6, -0.2, 0.77)]
            .iter()
            .map(|direction| uniform.fade_at(eye + direction.normalize() * distance, eye))
            .collect();
        for value in &values {
            assert!((value - values[0]).abs() < 1e-4, "{distance}: {values:?}");
        }
    }
    let mut previous = 0.0;
    for step in 0..=400 {
        let value = fade(170.0 + step as f32 * 0.1, 180.0, 200.0);
        assert!(value >= previous && value - previous < 0.006);
        previous = value;
    }
}

/// `--sun-elevation` (D8): the sun at that elevation, its horizontal direction kept.
#[test]
fn the_sun_keeps_its_azimuth_at_a_new_elevation() {
    for elevation in [20.0_f32, 35.0, 58.6, 89.0] {
        let sun = sun_at_elevation(SUN.normalize(), elevation);
        assert!((sun.length() - 1.0).abs() < 1e-6);
        assert!((sun.y.asin().to_degrees() - elevation).abs() < 1e-3);
        let (before, after) = (
            Vec2::new(SUN.x, SUN.z).normalize(),
            Vec2::new(sun.x, sun.z).normalize(),
        );
        assert!(before.distance(after) < 1e-5);
    }
    // today's sun is about 58.6° up
    let today = SUN.normalize().y.asin().to_degrees();
    assert!((today - 58.6).abs() < 0.1, "{today}");
}

/// `K` (milestone 12): one color per cascade, blended toward the next across the band (as
/// `cascade_tint` in common.wgsl, whose palette is the same).
#[test]
fn each_cascade_has_its_tint() {
    assert_eq!(cascade_tint(0.0), CASCADE_TINTS[0]);
    assert_eq!(cascade_tint(2.0), CASCADE_TINTS[2]);
    let halfway = cascade_tint(1.5);
    assert!(halfway.distance((CASCADE_TINTS[1] + CASCADE_TINTS[2]) / 2.0) < 1e-6);
    assert_eq!(cascade_tint(7.0), CASCADE_TINTS[3]);
    assert!((0.0..1.0).contains(&CASCADE_TINT_AMOUNT));
    let common = include_str!("../../../shaders/common.wgsl");
    for tint in CASCADE_TINTS {
        let wgsl = format!("vec3<f32>({:?}, {:?}, {:?})", tint.x, tint.y, tint.z);
        assert!(
            common.contains(&wgsl),
            "{wgsl} is not common.wgsl's palette"
        );
    }
    assert!(common.contains(&format!(
        "CASCADE_TINT_AMOUNT: f32 = {CASCADE_TINT_AMOUNT:?};"
    )));
}

/// The lookup's map coordinate is the cascade's texel coordinate over its resolution.
#[test]
fn the_map_coordinate_is_the_texel_over_the_resolution() {
    let view = view(Vec3::new(9.0, 13.6, 25.0), Vec3::new(0.3, -0.5, -0.8));
    let (uniform, cascades, origin) = uniform_of(&view);
    for (i, cascade) in cascades.iter().enumerate() {
        let point = cascade.center + DVec3::new(1.25, 0.5, -2.0);
        let (coordinate, depth) = uniform.map_coordinate(i, (point - origin.as_dvec3()).as_vec3());
        let (texel, gpu_depth) = gpu_texel_of(cascade, origin, point, 2048);
        assert!((coordinate * 2048.0).distance(texel) < 1e-3);
        assert!((depth - gpu_depth).abs() < 1e-7);
    }
}
