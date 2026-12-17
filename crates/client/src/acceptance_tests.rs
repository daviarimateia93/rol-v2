//! GPU acceptance tests of milestones 3 and 4 (docs/milestones/03-groundwork-tools.md,
//! docs/milestones/04-textures-materials.md).
//!
//! Each test renders the scene offscreen at a fixed frame and size (the same
//! function as the verification mode), then checks pixels at positions found by
//! projecting known world points with the same camera, so the tests do not depend
//! on an exact image. Colors are compared in linear RGB with a tolerance.
//!
//! They need a GPU, so they are `#[ignore]`d: `cargo xtask check` skips them and
//! `cargo xtask accept` runs them (`cargo test -p rol-client acceptance_ -- --ignored`).
//! The ground palette test at the end needs no GPU and runs in the normal check.

use glam::{Mat4, Vec2, Vec3};

use crate::app::capture::{CAPTURE_HEIGHT, CAPTURE_WIDTH, Capture, render_frames};
use crate::app::generated_textures::{QUADRANT_COLORS, ground};
use crate::app::session::TEXT_COLOR;
use crate::debug::lines::{AXIS_X_COLOR, AXIS_Y_COLOR, AXIS_Z_COLOR};
use crate::render::text::LINE_HEIGHT;
use crate::render::{CLEAR_COLOR, Lighting};
use crate::scene::{
    AXES_LENGTH, BOX_COLOR, BURIED_CUBE, BURIED_CUBE_COLOR, FAR_CUBE, FAR_CUBE_COLOR, GROUND,
    PILLAR, Scene, ViewMode, cube_bounds, cube_corners,
};

/// One second in, at the fixed step of 1/60 s.
const FRAMES: u32 = 61;

fn capture(view: ViewMode) -> Capture {
    capture_with(view, true)
}

fn capture_with(view: ViewMode, mipmaps: bool) -> Capture {
    render_frames(FRAMES, CAPTURE_WIDTH, CAPTURE_HEIGHT, view, mipmaps)
        .expect("the acceptance tests need a GPU")
}

fn background() -> Vec3 {
    Vec3::new(
        CLEAR_COLOR.r as f32,
        CLEAR_COLOR.g as f32,
        CLEAR_COLOR.b as f32,
    )
}

/// sRGB-encoded byte (what the image stores) to linear (what the shaders compute).
fn srgb_to_linear(byte: u8) -> f32 {
    let value = f32::from(byte) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// sRGB bytes (as an image file stores them) to linear RGB.
fn srgb_color_to_linear([r, g, b]: [u8; 3]) -> Vec3 {
    Vec3::new(srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b))
}

/// The color the mesh shader gives a surface of color `base` facing `normal`
/// (mesh.wgsl: Lambert sun plus hemisphere ambient).
fn lit(base: Vec3, normal: Vec3, lighting: &Lighting) -> Vec3 {
    let sun_amount = normal.dot(lighting.direction_to_sun.normalize()).max(0.0);
    let up_amount = normal.y * 0.5 + 0.5;
    let ambient = lighting
        .ambient_ground
        .lerp(lighting.ambient_sky, up_amount);
    base * (lighting.sun_color * sun_amount + ambient)
}

/// The ground texture's texels in linear RGB.
fn ground_texels() -> Vec<Vec3> {
    ground()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, _]| srgb_color_to_linear([r, g, b]))
        .collect()
}

/// The average of the ground's color (texture times tint), in linear RGB: what a
/// mip-filtered pixel of the ground tends to.
fn ground_average(scene: &Scene) -> Vec3 {
    let texels = ground_texels();
    let sum: Vec3 = texels.iter().sum();
    sum / texels.len() as f32 * scene.materials[GROUND].tint
}

/// A side face of a box, in world space, as seen from outside: its center, its
/// outward normal and its right and up directions (half the face's width and
/// height), so `center + right * a + up * b` with `a, b` in -1..1 covers it.
struct SideFace {
    center: Vec3,
    normal: Vec3,
    right: Vec3,
    up: Vec3,
}

/// The side face of the cube transformed by `model` (turned only around Y, scaled
/// along the axes) that looks most towards `eye`.
fn side_face_towards(model: Mat4, eye: Vec3) -> SideFace {
    let normal_matrix = model.inverse().transpose();
    [Vec3::X, Vec3::NEG_X, Vec3::Z, Vec3::NEG_Z]
        .map(|normal| {
            // seen from outside, a side face's right is up × normal
            let right = Vec3::Y.cross(normal);
            SideFace {
                center: model.transform_point3(normal),
                normal: normal_matrix.transform_vector3(normal).normalize(),
                right: model.transform_vector3(right),
                up: model.transform_vector3(Vec3::Y),
            }
        })
        .into_iter()
        .max_by(|a, b| {
            let facing = |face: &SideFace| face.normal.dot((eye - face.center).normalize());
            facing(a).total_cmp(&facing(b))
        })
        .expect("four faces")
}

impl Capture {
    /// The pixel where a world point lands, or `None` if it is behind the camera.
    fn project_anywhere(&self, world: Vec3) -> Option<Vec2> {
        let (width, height) = (self.image.width as f32, self.image.height as f32);
        let viewpoint = self.camera.viewpoint();
        let relative = world - viewpoint.eye;
        let clip = viewpoint.view_proj_relative(width / height) * relative.extend(1.0);
        if clip.w <= 0.0 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        Some(Vec2::new(
            (ndc.x + 1.0) / 2.0 * width,
            (1.0 - ndc.y) / 2.0 * height,
        ))
    }

    /// The pixel where a world point lands, or `None` if it is behind the camera
    /// or off screen (with a margin, so neighbors can be read).
    fn project(&self, world: Vec3) -> Option<Vec2> {
        let (width, height) = (self.image.width as f32, self.image.height as f32);
        let pixel = self.project_anywhere(world)?;
        let margin = 4.0;
        let inside = pixel.x >= margin
            && pixel.y >= margin
            && pixel.x < width - margin
            && pixel.y < height - margin;
        inside.then_some(pixel)
    }

    fn color(&self, x: u32, y: u32) -> Vec3 {
        let [r, g, b, _] = self.image.pixel(x, y);
        Vec3::new(srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b))
    }

    /// The integer pixel containing `position`, if it is inside the image.
    fn pixel_at(&self, position: Vec2) -> Option<(u32, u32)> {
        let inside = position.x >= 0.0
            && position.y >= 0.0
            && position.x < self.image.width as f32
            && position.y < self.image.height as f32;
        inside.then_some((position.x as u32, position.y as u32))
    }

    fn color_at(&self, pixel: Vec2) -> Vec3 {
        self.color(pixel.x as u32, pixel.y as u32)
    }

    /// Whether any pixel within `radius` of `pixel` satisfies `predicate`. Lines are
    /// one pixel wide and anti-aliased, so the exact projected pixel may only be
    /// partly covered.
    fn any_near(&self, pixel: Vec2, radius: i32, predicate: impl Fn(Vec3) -> bool) -> bool {
        let (cx, cy) = (pixel.x as i32, pixel.y as i32);
        (-radius..=radius).any(|dy| {
            (-radius..=radius).any(|dx| {
                let (x, y) = (cx + dx, cy + dy);
                x >= 0
                    && y >= 0
                    && (x as u32) < self.image.width
                    && (y as u32) < self.image.height
                    && predicate(self.color(x as u32, y as u32))
            })
        })
    }

    /// Whether a cube hides `world` from the camera: a ray from the eye to the point
    /// enters a cube more than 2 cm before reaching it.
    fn occluded(&self, world: Vec3) -> bool {
        let eye = self.camera.eye();
        let length = world.distance(eye);
        self.scene.objects.iter().any(|object| {
            // in the cube's own space it is the box from -1 to 1 on every axis
            let inverse = object.model.inverse();
            let origin = inverse.transform_point3(eye);
            let direction = inverse.transform_vector3(world - eye);
            let (mut enter, mut exit) = (0.0_f32, 1.0_f32);
            for axis in 0..3 {
                let (o, d) = (origin[axis], direction[axis]);
                if d.abs() < 1e-9 {
                    if o.abs() > 1.0 {
                        return false;
                    }
                    continue;
                }
                let (a, b) = ((-1.0 - o) / d, (1.0 - o) / d);
                enter = enter.max(a.min(b));
                exit = exit.min(a.max(b));
            }
            enter <= exit && (1.0 - enter) * length > 0.02
        })
    }

    /// Whether a pixel is under the debug text (excluded from scene checks).
    fn under_text(&self, pixel: Vec2) -> bool {
        self.text_bounds
            .is_some_and(|(min, max)| pixel.cmpge(min - 4.0).all() && pixel.cmple(max + 4.0).all())
    }

    /// A world point worth checking: on screen, visible, not under the text.
    fn visible_pixel(&self, world: Vec3) -> Option<Vec2> {
        let pixel = self.project(world)?;
        (!self.occluded(world) && !self.under_text(pixel)).then_some(pixel)
    }
}

/// Whether `color` is a lit version of `base`: the same hue (direction in RGB),
/// any brightness from shadow to full sun, and not near black.
fn looks_like(color: Vec3, base: Vec3) -> bool {
    color.length() > 0.15 * base.length() && color.normalize().dot(base.normalize()) > 0.98
}

/// Whether `color` is mostly the single channel `axis` is (red, green or blue).
fn mostly(color: Vec3, axis_color: Vec3) -> bool {
    let channel = color.dot(axis_color);
    let others = color - axis_color * channel;
    channel > 0.4 && others.max_element() < channel * 0.5
}

/// The fraction of `points` (world) that pass `check`, among those visible.
/// Asserts that at least `minimum` were visible, so the test cannot pass empty.
fn visible_fraction(
    capture: &Capture,
    points: impl IntoIterator<Item = Vec3>,
    minimum: usize,
    what: &str,
    check: impl Fn(Vec2) -> bool,
) -> f32 {
    let pixels: Vec<Vec2> = points
        .into_iter()
        .filter_map(|point| capture.visible_pixel(point))
        .collect();
    assert!(
        pixels.len() >= minimum,
        "{what}: only {} visible sample points, expected at least {minimum}",
        pixels.len()
    );
    let passed = pixels.iter().filter(|&&pixel| check(pixel)).count();
    passed as f32 / pixels.len() as f32
}

/// Scope item 9: a capture of frame N is the same every run (fixed time step,
/// and no measured times in the overlay).
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_capture_is_the_same_every_run() {
    let first = capture(ViewMode::Main);
    let second = capture(ViewMode::Main);
    assert!(
        first.image == second.image,
        "two captures of frame {FRAMES} differ"
    );
}

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_axes_are_drawn() {
    let capture = capture(ViewMode::Main);
    let axes = [
        ("X", Vec3::X, AXIS_X_COLOR),
        ("Y", Vec3::Y, AXIS_Y_COLOR),
        ("Z", Vec3::Z, AXIS_Z_COLOR),
    ];
    for (name, direction, color) in axes {
        // away from the ends: the origin is shared and the tip may touch other things
        let points = (0..40).map(|i| direction * AXES_LENGTH * (0.05 + 0.9 * i as f32 / 39.0));
        let fraction = visible_fraction(&capture, points, 4, name, |pixel| {
            capture.any_near(pixel, 2, |found| mostly(found, color))
        });
        assert!(
            fraction >= 0.8,
            "axis {name}: only {:.0}% of its visible points are {color}",
            fraction * 100.0
        );
    }
}

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_boxes_surround_the_cubes() {
    let capture = capture(ViewMode::Main);
    let mut checked = 0;
    for (index, object) in capture.scene.objects.iter().enumerate() {
        let (min, max) = cube_bounds(object.model);
        if capture.project((min + max) / 2.0).is_none() {
            continue; // the far cube is not in the main view
        }
        let corner = |i: usize| {
            Vec3::new(
                if i & 1 == 0 { min.x } else { max.x },
                if i & 2 == 0 { min.y } else { max.y },
                if i & 4 == 0 { min.z } else { max.z },
            )
        };
        // nine points along each of the 12 edges (big boxes are partly off screen)
        let points = (0..8).flat_map(|i| {
            [1, 2, 4]
                .into_iter()
                .filter(move |bit| i & bit == 0)
                .flat_map(move |bit| {
                    let (from, to) = (corner(i), corner(i | bit));
                    (1..10).map(move |i| from.lerp(to, i as f32 / 10.0))
                })
        });
        let fraction = visible_fraction(&capture, points, 4, &format!("box {index}"), |pixel| {
            capture.any_near(pixel, 2, |found| found.distance(BOX_COLOR) < 0.2)
        });
        assert!(
            fraction >= 0.8,
            "box {index}: only {:.0}% of its visible edge points have the box color",
            fraction * 100.0
        );
        checked += 1;
    }
    assert!(checked >= 4, "only {checked} boxes were in view");
}

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_debug_text_is_drawn() {
    let capture = capture(ViewMode::Main);
    let (min, max) = capture.text_bounds.expect("the overlay has text");
    assert!(
        min.x < 50.0 && min.y < 50.0,
        "the text starts in the top-left corner, not at {min}"
    );
    let is_text = |color: Vec3| color.distance(TEXT_COLOR) < 0.1;
    let line_height = (LINE_HEIGHT * capture.text_scale) as f32;
    let glyph_height = (8 * capture.text_scale) as f32;
    let lines = ((max.y - min.y) / line_height).round() as u32;
    assert!(
        lines >= 5,
        "expected the 5 lines of statistics, found {lines}"
    );

    let columns = min.x as u32..max.x as u32;
    let rows = |from: f32, to: f32| from as u32..to as u32;
    for line in 0..lines {
        let top = min.y + line as f32 * line_height;
        let text_pixels = rows(top, top + glyph_height)
            .flat_map(|y| columns.clone().map(move |x| (x, y)))
            .filter(|&(x, y)| is_text(capture.color(x, y)))
            .count();
        assert!(
            text_pixels > 100,
            "line {line} has only {text_pixels} text pixels"
        );

        // the gap below each line (2 font rows) is background
        let gap = rows(top + glyph_height, top + line_height);
        for y in gap {
            for x in columns.clone() {
                assert!(
                    !is_text(capture.color(x, y)),
                    "text color at ({x}, {y}), between lines"
                );
            }
        }
    }
}

/// The colors that fill large areas of the image: the background, each lit face
/// (one sun and flat faces give each face exactly one color) and the debug colors.
/// Without anti-aliasing every pixel has one of them; with MSAA, edge pixels mix
/// them into colors of their own.
fn area_colors(capture: &Capture) -> Vec<[u8; 4]> {
    let mut counts = std::collections::BTreeMap::new();
    for &pixel in capture.image.rgba.as_chunks::<4>().0 {
        *counts.entry(pixel).or_insert(0_u32) += 1;
    }
    counts
        .into_iter()
        .filter(|&(_, count)| count >= 100)
        .map(|(color, _)| color)
        .collect()
}

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_msaa_smooths_edges() {
    // the far cube is alone against the background: clean silhouettes
    let capture = capture(ViewMode::Far);
    let center = capture
        .project(
            capture.scene.objects[FAR_CUBE]
                .model
                .transform_point3(Vec3::ZERO),
        )
        .expect("the far cube is in view");
    let background = background();
    let is_background = |color: Vec3| color.distance(background) < 0.01;
    let area_colors = area_colors(&capture);
    let is_area_color = |(x, y): (u32, u32)| {
        let pixel = capture.image.pixel(x, y);
        area_colors
            .iter()
            .any(|color| (0..3).all(|channel| pixel[channel].abs_diff(color[channel]) <= 2))
    };

    // walk from the cube's center outwards in many directions until reaching the
    // background, and look at the last two pixels before it
    let mut transitions = 0;
    let mut smooth = 0;
    for step in 0..32 {
        let (sin, cos) = (step as f32 * std::f32::consts::TAU / 32.0).sin_cos();
        let direction = Vec2::new(cos, sin);
        let mut walked: Vec<(u32, u32)> = Vec::new();
        for distance in 0..400 {
            let position = center + direction * distance as f32;
            let Some(pixel) = capture.pixel_at(position) else {
                break;
            };
            if walked.last() == Some(&pixel) {
                continue; // a diagonal step can stay in the same pixel
            }
            if is_background(capture.color(pixel.0, pixel.1)) {
                if let [.., inside, edge] = walked[..] {
                    let inside_color = capture.color(inside.0, inside.1);
                    let edge_color = capture.color(edge.0, edge.1);
                    if looks_like(inside_color, FAR_CUBE_COLOR) {
                        transitions += 1;
                        // strictly between the cube and the background, in every
                        // channel, and not just another face of the cube
                        let low = inside_color.min(background) - 0.01;
                        let high = inside_color.max(background) + 0.01;
                        let between = edge_color.cmpge(low).all() && edge_color.cmple(high).all();
                        if between && !is_area_color(edge) {
                            smooth += 1;
                        }
                    }
                }
                break;
            }
            walked.push(pixel);
        }
    }
    assert!(
        transitions >= 8,
        "only {transitions} cube-to-background edges found"
    );
    // a few edges may be crossed exactly where a pixel is fully in or out
    assert!(
        smooth * 2 >= transitions,
        "only {smooth} of {transitions} cube edges have a blended pixel: hard edges"
    );
}

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_far_view_renders_the_far_cube() {
    let capture = capture(ViewMode::Far);
    let far_cube = capture.scene.objects[FAR_CUBE].model;
    let center = capture
        .project(far_cube.transform_point3(Vec3::ZERO))
        .expect("the far cube is in view");
    let color = capture.color_at(center);
    assert!(
        looks_like(color, FAR_CUBE_COLOR),
        "the far cube's center shows {color}, expected a shade of {FAR_CUBE_COLOR}"
    );
    // and its corners are on screen around it: the whole cube is there, not a speck
    let corners = cube_corners().map(|corner| capture.project(far_cube.transform_point3(corner)));
    assert!(
        corners.iter().all(Option::is_some),
        "a far cube corner is off screen"
    );
}

#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_depth_cuts_at_the_ground() {
    let capture = capture(ViewMode::Main);
    let model = capture.scene.objects[BURIED_CUBE].model;
    // the side face that looks most towards the camera (the cube only turns around Y)
    let face = side_face_towards(model, capture.camera.eye());

    let above = Vec3::new(face.center.x, 0.15, face.center.z);
    let below = Vec3::new(face.center.x, -0.15, face.center.z);
    let above_color = capture.color_at(capture.project(above).expect("on screen"));
    let below_color = capture.color_at(capture.project(below).expect("on screen"));
    assert!(
        looks_like(above_color, BURIED_CUBE_COLOR),
        "just above the ground the cube should show, found {above_color}"
    );
    // changed by design (milestone 4): the ground is textured; that far away the
    // texture is mip-filtered, so the pixel is close to its average color
    let ground = ground_average(&capture.scene);
    assert!(
        looks_like(below_color, ground),
        "just below the ground the ground ({ground}) should hide the cube, found {below_color}"
    );
}

/// Milestone 4: the pillar's test texture shows each quadrant where it belongs on
/// the face that looks most towards the camera: upright and not mirrored.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_texture_is_upright() {
    let capture = capture(ViewMode::Main);
    let face = side_face_towards(capture.scene.objects[PILLAR].model, capture.camera.eye());
    let lighting = &capture.scene.lighting;
    // what each quadrant's color looks like lit on this face
    let expected =
        QUADRANT_COLORS.map(|color| lit(srgb_color_to_linear(color), face.normal, lighting));
    // quadrant centers as seen from outside: top-left, top-right, bottom-left, bottom-right
    let centers = [(-0.5, 0.5), (0.5, 0.5), (-0.5, -0.5), (0.5, -0.5)];
    let names = ["top-left", "top-right", "bottom-left", "bottom-right"];

    for (quadrant, (right, up)) in centers.into_iter().enumerate() {
        let world = face.center + face.right * right + face.up * up;
        let pixel = capture
            .visible_pixel(world)
            .unwrap_or_else(|| panic!("the {} quadrant is not visible", names[quadrant]));
        let color = capture.color_at(pixel);
        let nearest = (0..4)
            .min_by(|&a, &b| {
                color
                    .distance(expected[a])
                    .total_cmp(&color.distance(expected[b]))
            })
            .expect("four quadrants");
        assert_eq!(
            nearest, quadrant,
            "the {} quadrant shows {color}, the color of the {} one",
            names[quadrant], names[nearest]
        );
        assert!(
            color.distance(expected[quadrant]) < 0.05,
            "the {} quadrant shows {color}, expected {}",
            names[quadrant],
            expected[quadrant]
        );
    }
}

/// Milestone 4: the orange quadrant (sRGB 255, 128, 0) renders as linear (1.0,
/// 0.216, 0.0), the correct sRGB decode, and not as (1.0, 0.5, 0.0), which is what
/// a texture uploaded without its sRGB format would give.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_srgb_texture_is_decoded() {
    let capture = capture(ViewMode::Main);
    let face = side_face_towards(capture.scene.objects[PILLAR].model, capture.camera.eye());
    let lighting = &capture.scene.lighting;
    let orange = srgb_color_to_linear(QUADRANT_COLORS[0]);
    assert!((orange - Vec3::new(1.0, 0.216, 0.0)).length() < 0.001);
    let correct = lit(orange, face.normal, lighting);
    let wrong = lit(Vec3::new(1.0, 0.5, 0.0), face.normal, lighting);

    // a 3 x 3 grid inside the top-left quadrant
    let mut checked = 0;
    for right in [-0.75, -0.5, -0.25] {
        for up in [0.25, 0.5, 0.75] {
            let world = face.center + face.right * right + face.up * up;
            let Some(pixel) = capture.visible_pixel(world) else {
                continue;
            };
            let color = capture.color_at(pixel);
            let (to_correct, to_wrong) = (color.distance(correct), color.distance(wrong));
            assert!(
                to_correct < 0.04 && to_correct * 2.0 < to_wrong,
                "orange shows {color}: expected the hue of linear (1.0, 0.216, 0.0) lit, \
                 {correct}, not that of (1.0, 0.5, 0.0) lit, {wrong}"
            );
            checked += 1;
        }
    }
    assert!(checked >= 6, "only {checked} orange points were visible");
}

/// Milestone 4: far away, the ground's fine texture is averaged by mipmaps; with
/// them off, every pixel picks an unrelated texel and neighbors differ a lot (the
/// noise that shimmers when the camera moves).
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_mipmaps_smooth_the_distant_ground() {
    let with = capture_with(ViewMode::Main, true);
    let without = capture_with(ViewMode::Main, false);
    let eye = with.camera.eye();

    // the screen rectangles of every other object, its debug box and a margin
    let excluded: Vec<(Vec2, Vec2)> = with
        .scene
        .objects
        .iter()
        .enumerate()
        .filter(|&(index, _)| index != GROUND)
        .filter_map(|(_, object)| {
            let (min, max) = cube_bounds(object.model);
            let (min, max) = (min - 0.5, max + 0.5);
            let corners: Option<Vec<Vec2>> = (0..8)
                .map(|i| {
                    with.project_anywhere(Vec3::new(
                        if i & 1 == 0 { min.x } else { max.x },
                        if i & 2 == 0 { min.y } else { max.y },
                        if i & 4 == 0 { min.z } else { max.z },
                    ))
                })
                .collect();
            let corners = corners?;
            let low = corners.iter().fold(Vec2::MAX, |a, &b| a.min(b));
            let high = corners.iter().fold(Vec2::MIN, |a, &b| a.max(b));
            Some((low - 3.0, high + 3.0))
        })
        .collect();
    let is_excluded = |pixel: Vec2| {
        excluded
            .iter()
            .any(|&(low, high)| pixel.cmpge(low).all() && pixel.cmple(high).all())
    };

    // a grid on the ground's top face, away from its edges (and its debug box)
    let points = (0..=68).flat_map(|i| {
        (0..=68).map(move |j| Vec3::new(-8.5 + i as f32 * 0.25, 0.0, -8.5 + j as f32 * 0.25))
    });
    let pixels: Vec<Vec2> = points
        .filter(|point| point.distance(eye) > 15.0)
        .filter_map(|point| with.visible_pixel(point))
        .filter(|&pixel| !is_excluded(pixel))
        .collect();
    assert!(
        pixels.len() >= 200,
        "only {} distant ground points to compare",
        pixels.len()
    );

    // the average difference between a pixel and its right and lower neighbors
    let roughness = |capture: &Capture| {
        let total: f32 = pixels
            .iter()
            .map(|pixel| {
                let (x, y) = (pixel.x as u32, pixel.y as u32);
                let center = capture.color(x, y);
                center.distance(capture.color(x + 1, y)) + center.distance(capture.color(x, y + 1))
            })
            .sum();
        total / pixels.len() as f32
    };
    let (smooth, noisy) = (roughness(&with), roughness(&without));
    assert!(
        noisy >= 3.0 * smooth,
        "neighboring pixels of the distant ground differ by {smooth:.4} with mipmaps and \
         {noisy:.4} without: expected at least 3 times less with them"
    );
}

/// Milestone 4 (no GPU): the ground texture keeps milestone 3's color checks
/// meaningful. No texel can pass for an axis line ("mostly" one channel), the box
/// color or the white text, and the ground's average lit color has a hue clearly
/// different from the buried cube's.
#[test]
fn ground_palette_keeps_the_color_checks_meaningful() {
    let scene = Scene::default();
    let tint = scene.materials[GROUND].tint;
    let lit_on_top = |color: Vec3| lit(color, Vec3::Y, &scene.lighting);
    for texel in ground_texels() {
        let color = texel * tint;
        for shown in [color, lit_on_top(color)] {
            for axis in [AXIS_X_COLOR, AXIS_Y_COLOR, AXIS_Z_COLOR] {
                assert!(
                    !mostly(shown, axis),
                    "ground color {shown} is mostly {axis}"
                );
            }
            assert!(
                shown.distance(BOX_COLOR) > 0.3,
                "ground color {shown} is near the box color"
            );
            assert!(
                shown.distance(TEXT_COLOR) > 0.3,
                "ground color {shown} is near the text color"
            );
        }
    }
    let average = lit_on_top(ground_average(&scene));
    assert!(
        !looks_like(average, BURIED_CUBE_COLOR)
            && average.normalize().dot(BURIED_CUBE_COLOR.normalize()) < 0.95,
        "the ground's average {average} has the buried cube's hue"
    );

    // `acceptance_boxes_surround_the_cubes` reads debug-line pixels that MSAA mixes
    // with the ground under them; its tolerance was set with milestone 3's flat
    // ground, so the textured ground must stay about that bright
    const MILESTONE_3_GROUND: Vec3 = Vec3::new(0.30, 0.45, 0.25);
    let unlit = ground_average(&scene);
    assert!(
        (unlit - MILESTONE_3_GROUND).abs().max_element() < 0.05,
        "the ground's average {unlit} drifted from milestone 3's {MILESTONE_3_GROUND}"
    );
}
