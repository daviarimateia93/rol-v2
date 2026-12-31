//! GPU acceptance tests of milestones 3 to 11 (docs/milestones/03-groundwork-tools.md,
//! docs/milestones/04-textures-materials.md, docs/milestones/05-terrain-one-cell.md,
//! docs/milestones/06-walking-terrain.md, docs/milestones/07-streaming-cells-rings.md,
//! docs/milestones/08-terrain-lod-sky-fog.md, docs/milestones/09-asset-cooker-props.md,
//! docs/milestones/10-cooked-textures-hlod.md, docs/milestones/11-alpha-tested-foliage-impostors.md).
//!
//! Each test renders the scene offscreen at a fixed frame and size (the same
//! function as the verification mode), then checks pixels at positions found by
//! projecting known world points with the same camera, so the tests do not depend
//! on an exact image. Colors are compared in linear RGB with a tolerance.
//!
//! They need a GPU, so they are `#[ignore]`d: `cargo xtask check` skips them and
//! `cargo xtask accept` runs them (`cargo test -p rol-client acceptance_ -- --ignored`).
//! The ground palette test at the end needs no GPU and runs in the normal check.
//!
//! Since milestone 5 the ground is a cell of terrain: the milestone 3 and 4 tests read its
//! flat area (layer 0, milestone 4's ground texture), and the terrain's own tests look at
//! the whole cell from the overview, asking `rol_world`'s queries what each pixel shows.
//!
//! Milestone 6's tests walk the character to a point with a scripted walk (`--walk-to`'s
//! path) and look at it from the chase camera.
//!
//! Since milestone 7 the ground is the region's loaded cells (changed by design: the queries
//! the tests ask are the region's), streamed around the character; a capture waits for
//! every cell in flight, so it stays the same every run. The terrain tests look at the area
//! of milestone 5's test cell, around the origin, where four cells meet.
//!
//! Since milestone 8 the terrain reaches the region's edge: beyond the loaded cells it is
//! drawn from the horizon map, which the tests ask on the CPU too (its ground, 8 m between
//! samples: `horizon_ground`).

use glam::{Mat4, Vec2, Vec3};

use std::sync::OnceLock;

use rol_world::{CellCoord, CellLookup, LoadedCells};

use crate::app::assets::cooked_root;
use crate::app::capture::{
    CAPTURE_HEIGHT, CAPTURE_WIDTH, Capture, FRAME_STEP, RemoteWalk, SCRIPTED_OWN, SCRIPTED_REMOTE,
    SCRIPTED_WELCOME_TICK, Setup, render, render_frames,
};
use crate::app::cli::WorldOptions;
use crate::app::cooked::tests::{cooked_cell, cooked_test_region};
use crate::app::cooked::{REGION, read_horizon_map};
use crate::app::session::TEXT_COLOR;
use crate::debug::lines::{AXIS_X_COLOR, AXIS_Y_COLOR, AXIS_Z_COLOR};
use crate::render::sky::{fog_color, fog_factor, fogged, sky_color};
use crate::render::terrain::LAYER_COUNT;
use crate::render::text::LINE_HEIGHT;
use crate::render::{Fog, Lighting, Sky};
use crate::scene::camera::CHASE_START_DISTANCE;
use crate::scene::terrain::SAMPLES_PER_SIDE;
use crate::scene::{
    AXES_LENGTH, BOX_COLOR, BURIED_CUBE, BURIED_CUBE_COLOR, CHARACTER_COLOR, FAR_CUBE,
    FAR_CUBE_COLOR, PILLAR, Scene, ViewMode, cube_bounds, cube_corners,
};
use rol_assets::region::{GRASS_LAYER, ROCK_LAYER};
use rol_assets::textures::{QUADRANT_COLORS, dirt, ground, moss, rock};

mod effects;
mod shadows;
mod skills;
mod skinning;

/// One second in, at the fixed step of 1/60 s.
const FRAMES: u32 = 61;

fn capture(view: ViewMode) -> Capture {
    capture_with(view, true)
}

fn capture_with(view: ViewMode, mipmaps: bool) -> Capture {
    render_frames(FRAMES, CAPTURE_WIDTH, CAPTURE_HEIGHT, view, mipmaps)
        .expect("the acceptance tests need a GPU")
}

/// A capture of `view` as `setup` changes it (milestone 8: the sky's looks up, the crack
/// tests' have a dark sky).
fn capture_setup(setup: Setup) -> Capture {
    render(FRAMES, CAPTURE_WIDTH, CAPTURE_HEIGHT, setup).expect("the acceptance tests need a GPU")
}

/// The setup of a plain capture of `view`.
fn plain(view: ViewMode) -> Setup {
    Setup {
        view,
        mipmaps: true,
        walk_to: None,
        lod_tint: false,
        pitch: None,
        sky: None,
        fog: None,
        prop: None,
        props: true,
        start: None,
        camera: None,
        far_distance: None,
        leaf_card: None,
        shadows: true,
        cascade_tint: false,
        world: WorldOptions {
            capsule_actors: true,
            ..WorldOptions::default()
        },
        shadow_settings: None,
        online: None,
    }
}

/// No fog at all: what the fog's tests compare with (milestone 8).
const NO_FOG: Fog = Fog {
    density: 0.0,
    falloff: 0.02,
    end: f32::INFINITY,
};

/// A dark, even sky for the crack tests (milestone 8): what shows through a crack is then
/// unmistakable, as milestone 7's dark background was. The scene's light, bluish sky is
/// close to the color of rock and of the blue axis, which would read as cracks.
const CRACK_TEST_SKY: Sky = Sky {
    zenith: Vec3::new(0.04, 0.05, 0.08),
    horizon: Vec3::new(0.04, 0.05, 0.08),
    below: Vec3::new(0.04, 0.05, 0.08),
    sun_glow: Vec3::ZERO,
    glow_exponent: 1.0,
};

/// The horizon map's ground (8 m between samples), read once per test process: what the
/// terrain beyond the loaded cells is drawn from (milestone 8).
fn horizon_ground() -> &'static LoadedCells {
    static GROUND: OnceLock<LoadedCells> = OnceLock::new();
    GROUND.get_or_init(|| {
        let manifest = cooked_test_region();
        read_horizon_map(&cooked_root(), REGION, manifest)
            .expect("the horizon map reads")
            .ground(manifest.spacing)
    })
}

/// Whether two linear colors are the same 8-bit sRGB color, give or take the rounding of
/// each (a step and a half per channel): near 0.35 linear one step is about 0.005.
fn within_a_step(found: Vec3, expected: Vec3) -> bool {
    let encode = |linear: f32| {
        let value = if linear <= 0.003_130_8 {
            linear * 12.92
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        value * 255.0
    };
    (0..3).all(|channel| (encode(found[channel]) - encode(expected[channel])).abs() <= 1.5)
}

/// The center of pixel `(x, y)`.
fn center_of(x: u32, y: u32) -> Vec2 {
    Vec2::new(x as f32 + 0.5, y as f32 + 0.5)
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

/// The texels of terrain layer `layer`, in linear RGB (layer 0 is milestone 4's ground).
fn layer_texels(layer: usize) -> Vec<Vec3> {
    let rgba = match layer {
        0 => ground(),
        1 => dirt(),
        2 => rock(),
        _ => moss(),
    };
    rgba.as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, _]| srgb_color_to_linear([r, g, b]))
        .collect()
}

/// The average color of terrain layer `layer`, in linear RGB: what a mip-filtered pixel
/// of it tends to.
fn layer_average(layer: usize) -> Vec3 {
    let texels = layer_texels(layer);
    let sum: Vec3 = texels.iter().sum();
    sum / texels.len() as f32
}

/// The luminance of a linear RGB color (Rec. 709): how bright it looks.
fn luminance(color: Vec3) -> f32 {
    color.dot(Vec3::new(0.2126, 0.7152, 0.0722))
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

    /// Whether a cube or a hill hides `world` from the camera: a ray from the eye to the
    /// point enters a cube, or meets the ground, more than 2 cm before reaching it.
    fn occluded(&self, world: Vec3) -> bool {
        let eye = self.camera.eye();
        let length = world.distance(eye);
        // milestone 5: the terrain can hide points too (many checked points lie on the
        // ground itself, hence the tolerance)
        let behind_a_hill = self
            .scene
            .ground
            .raycast(eye, world - eye, 0.0, length)
            .is_some_and(|hit| hit.distance < length - 0.02);
        behind_a_hill
            || self.scene.objects.iter().any(|object| {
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
            capture.any_near(pixel, 2, |found| {
                found.distance(crate::render::tone_map(BOX_COLOR, 1.0)) < 0.2
            })
        });
        assert!(
            fraction >= 0.8,
            "box {index}: only {:.0}% of its visible edge points have the box color",
            fraction * 100.0
        );
        checked += 1;
    }
    // changed by design (milestone 5): the slab and its box are gone, every cube in view
    // is still checked
    assert!(checked >= 3, "only {checked} boxes were in view");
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
    // changed by design (milestone 8): the background is the sky, a gradient
    let is_background = |(x, y): (u32, u32)| {
        capture
            .color(x, y)
            .distance(capture.background_at(center_of(x, y)))
            < 0.01
    };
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
            if is_background(pixel) {
                if let [.., inside, edge] = walked[..] {
                    let background = capture.background_at(center_of(edge.0, edge.1));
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
    // texture is mip-filtered, so the pixel is close to its average color. Milestone 5:
    // the ground is the terrain's flat area, layer 0, the same texture
    let ground = layer_average(GRASS_LAYER);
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
    // what each quadrant's color looks like lit on this face, at its center
    let expected = QUADRANT_COLORS
        .map(|color| capture.lit_at(srgb_color_to_linear(color), face.normal, face.center));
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
    let orange = srgb_color_to_linear(QUADRANT_COLORS[0]);
    assert!((orange - Vec3::new(1.0, 0.216, 0.0)).length() < 0.001);
    let correct = capture.lit_at(orange, face.normal, face.center);
    let wrong = capture.lit_at(Vec3::new(1.0, 0.5, 0.0), face.normal, face.center);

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

    // the screen rectangles of every object, its debug box and a margin
    let excluded: Vec<(Vec2, Vec2)> = with
        .scene
        .objects
        .iter()
        .filter_map(|object| {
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

    // a grid on the ground (milestone 5: the terrain's flat area, which spans +-12 m)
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
/// different from the buried cube's. Changed by design (milestone 5): every texel of
/// every terrain layer is checked, since hills of every layer lie behind the debug lines
/// of the main view.
#[test]
fn ground_palette_keeps_the_color_checks_meaningful() {
    let scene = Scene::default();
    let lit_on_top = |color: Vec3| lit(color, Vec3::Y, &scene.lighting);
    for layer in 0..LAYER_COUNT {
        for texel in layer_texels(layer) {
            for shown in [texel, lit_on_top(texel)] {
                for axis in [AXIS_X_COLOR, AXIS_Y_COLOR, AXIS_Z_COLOR] {
                    assert!(
                        !mostly(shown, axis),
                        "layer {layer} color {shown} is mostly {axis}"
                    );
                }
                assert!(
                    shown.distance(BOX_COLOR) > 0.3,
                    "layer {layer} color {shown} is near the box color"
                );
                assert!(
                    shown.distance(TEXT_COLOR) > 0.3,
                    "layer {layer} color {shown} is near the text color"
                );
            }
        }
    }
    let average = lit_on_top(layer_average(GRASS_LAYER));
    assert!(
        !looks_like(average, BURIED_CUBE_COLOR)
            && average.normalize().dot(BURIED_CUBE_COLOR.normalize()) < 0.95,
        "the ground's average {average} has the buried cube's hue"
    );

    // `acceptance_boxes_surround_the_cubes` reads debug-line pixels that MSAA mixes
    // with the ground under them; its tolerance was set with milestone 3's flat
    // ground, so the textured ground must stay about that bright. Layer 0 (the flat
    // area under the cubes) keeps milestone 3's color; every layer keeps its brightness.
    const MILESTONE_3_GROUND: Vec3 = Vec3::new(0.30, 0.45, 0.25);
    let grass = layer_average(GRASS_LAYER);
    assert!(
        (grass - MILESTONE_3_GROUND).abs().max_element() < 0.05,
        "the ground's average {grass} drifted from milestone 3's {MILESTONE_3_GROUND}"
    );
    for layer in 0..LAYER_COUNT {
        let brightness = luminance(layer_average(layer));
        let expected = luminance(MILESTONE_3_GROUND);
        assert!(
            (brightness - expected).abs() < 0.05,
            "layer {layer} averages a luminance of {brightness}, milestone 3's ground {expected}"
        );
    }
}

// Milestone 5: the terrain, seen from the overview.

/// The screen rectangles of every object and its debug box, with a margin: pixels the
/// terrain tests leave alone.
fn object_rectangles(capture: &Capture) -> Vec<(Vec2, Vec2)> {
    capture
        .scene
        .objects
        .iter()
        .filter_map(|object| {
            let (min, max) = cube_bounds(object.model);
            let corners: Option<Vec<Vec2>> = (0..8)
                .map(|i| {
                    capture.project_anywhere(Vec3::new(
                        if i & 1 == 0 { min.x } else { max.x },
                        if i & 2 == 0 { min.y } else { max.y },
                        if i & 4 == 0 { min.z } else { max.z },
                    ))
                })
                .collect();
            let corners = corners?;
            let low = corners.iter().fold(Vec2::MAX, |a, &b| a.min(b));
            let high = corners.iter().fold(Vec2::MIN, |a, &b| a.max(b));
            Some((low - 8.0, high + 8.0))
        })
        .collect()
}

fn inside_any(rectangles: &[(Vec2, Vec2)], pixel: Vec2) -> bool {
    rectangles
        .iter()
        .any(|&(low, high)| pixel.cmpge(low).all() && pixel.cmple(high).all())
}

impl Capture {
    fn image_size(&self) -> Vec2 {
        Vec2::new(self.image.width as f32, self.image.height as f32)
    }

    /// Where the ray through `pixel` meets the ground (`rol_world`'s raycast), if it does.
    fn ground_at_pixel(&self, pixel: Vec2) -> Option<Vec3> {
        let viewpoint = self.camera.viewpoint();
        let direction = viewpoint.ray_through_pixel(pixel, self.image_size());
        self.scene
            .ground
            .raycast(viewpoint.eye, direction, 0.0, f32::INFINITY)
            .map(|hit| hit.position)
    }

    /// The background at `pixel` (milestone 8): the sky's CPU twin in the direction of the
    /// ray through it. Changed by design: the sky replaced milestone 3's one background
    /// color (`CLEAR_COLOR`), so what "nothing drawn here" looks like depends on the pixel.
    fn background_at(&self, pixel: Vec2) -> Vec3 {
        let viewpoint = self.camera.viewpoint();
        let direction = viewpoint.ray_through_pixel(pixel, self.image_size());
        let lighting = &self.scene.lighting;
        sky_color(
            &self.scene.sky,
            lighting.direction_to_sun.normalize(),
            direction,
        )
    }

    /// The color the shaders give a surface of color `base` facing `normal` at `point`: lit
    /// (`lit`), then fogged (milestone 8: the fog's CPU twin, as the mesh and terrain
    /// shaders apply it). Changed by design: the fog changes every surface's color a little,
    /// more the farther and lower it is.
    fn lit_at(&self, base: Vec3, normal: Vec3, point: Vec3) -> Vec3 {
        let lighting = &self.scene.lighting;
        fogged(
            lit(base, normal, lighting),
            point,
            self.camera.eye(),
            &self.scene.sky,
            &self.scene.fog,
            lighting.direction_to_sun.normalize(),
        )
    }

    /// What the terrain drawn at `pixel` is, asked on the CPU (milestone 8): the loaded
    /// cells where the ray meets them, the horizon map (8 m between samples) beyond them.
    /// `None` where the ray meets neither.
    fn terrain_at_pixel(&self, pixel: Vec2) -> Option<(Vec3, bool)> {
        if let Some(cells) = self.ground_at_pixel(pixel) {
            return Some((cells, false));
        }
        let viewpoint = self.camera.viewpoint();
        let direction = viewpoint.ray_through_pixel(pixel, self.image_size());
        horizon_ground()
            .raycast(viewpoint.eye, direction, 0.0, f32::INFINITY)
            .map(|hit| (hit.position, true))
    }
}

/// The cells around the origin, where milestone 5's test cell was.
const CENTRAL_CELLS: [CellCoord; 4] = [
    CellCoord::new(-1, -1),
    CellCoord::new(0, -1),
    CellCoord::new(-1, 0),
    CellCoord::new(0, 0),
];

/// Points of milestone 5's test cell area (128 m around the origin) where one layer has
/// nearly all the weight: height samples whose own and 8 neighbors' splat weights give
/// `layer` at least 95%, so the filtered splat map gives it that much all around. With
/// each, its pixel in the overview, when that pixel shows the point (the ray through it
/// meets the ground within 0.7 m) and nothing else is drawn over it.
///
/// Since milestone 8 some of these points (up to about 190 m from the character) lie in
/// level 0's morph band or at level 1, where odd vertices slide by up to 2 m. Kept as they
/// are, by reason: the colors these tests compare come per pixel from textures, not from
/// the vertices (the splat map at the drawn position, whose 3 x 3 single-layer area
/// absorbs the slide, and the normal map's normal, which does not depend on the level),
/// and the 0.7 m "shows it" check rejects any pixel the morph moved off its point.
fn single_layer_pixels(capture: &Capture, layer: usize) -> Vec<(Vec3, Vec2)> {
    let excluded = object_rectangles(capture);
    let mut found = Vec::new();
    for coord in CENTRAL_CELLS {
        let map = capture
            .scene
            .ground
            .get(coord)
            .expect("the cells around the origin are loaded");
        let cell = cooked_cell(coord);
        let texels = cell.splat().expect("the cell has a splat map");
        let weight = |i: u32, j: u32| {
            f32::from(texels[((j * SAMPLES_PER_SIDE + i) * 4) as usize + layer]) / 255.0
        };
        for j in (1..SAMPLES_PER_SIDE - 1).step_by(2) {
            for i in (1..SAMPLES_PER_SIDE - 1).step_by(2) {
                let point = map.sample_position(i, j);
                if point.x.abs() > 128.0 || point.z.abs() > 128.0 {
                    continue;
                }
                let single =
                    (j - 1..=j + 1).all(|nj| (i - 1..=i + 1).all(|ni| weight(ni, nj) >= 0.95));
                if !single {
                    continue;
                }
                let Some(pixel) = capture.project(point) else {
                    continue;
                };
                let pixel = pixel.floor() + 0.5;
                if capture.under_text(pixel) || inside_any(&excluded, pixel) {
                    continue;
                }
                let shows_it = capture.ground_at_pixel(pixel).is_some_and(|seen| {
                    Vec2::new(seen.x - point.x, seen.z - point.z).length() < 0.7
                });
                if shows_it {
                    found.push((point, pixel));
                }
            }
        }
    }
    found
}

/// The overview: the ray through each pixel decides "terrain" or "background", and the
/// image agrees. Pixels on a silhouette (where a neighbor's ray disagrees) are skipped.
/// Changed by design (milestone 8): beyond the loaded cells the image shows the horizon
/// map's terrain instead of the background, so "terrain" is a hit on the cells or on the
/// horizon map, and the view, which now reaches the region's edge 4 km away, must show
/// the horizon map's terrain (not the background) beyond the ring.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_terrain_matches_the_ground_query() {
    let capture = capture(ViewMode::Overview);
    let excluded = object_rectangles(&capture);
    let (width, height) = (capture.image.width, capture.image.height);
    let (mut terrain, mut beyond_cells, mut sky) = (0, 0, 0);
    let mut wrong = Vec::new();
    for y in (4..height - 4).step_by(8) {
        for x in (4..width - 4).step_by(8) {
            let pixel = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            if capture.under_text(pixel) || inside_any(&excluded, pixel) {
                continue;
            }
            let seen = capture.terrain_at_pixel(pixel);
            let hits = seen.is_some();
            let silhouette = [(-3.0, 0.0), (3.0, 0.0), (0.0, -3.0), (0.0, 3.0)]
                .iter()
                .any(|&(dx, dy)| {
                    capture
                        .terrain_at_pixel(pixel + Vec2::new(dx, dy))
                        .is_some()
                        != hits
                });
            if silhouette {
                continue;
            }
            let color = capture.color(x, y);
            let shows_background = color.distance(capture.background_at(pixel)) < 0.01;
            match seen {
                Some((_, true)) => beyond_cells += 1,
                Some((_, false)) => terrain += 1,
                None => sky += 1,
            }
            if hits == shows_background {
                wrong.push((x, y, hits, color));
            }
        }
    }
    // no lower bound on sky pixels any more: the overview looks down at terrain that now
    // reaches the region's edge 4 km away, so it may see none; the sky's own test
    // (`acceptance_sky_is_drawn`) checks pixels that hit nothing
    assert!(
        terrain >= 1000 && beyond_cells >= 200,
        "{terrain} pixels of the cells, {beyond_cells} of the horizon map, {sky} of sky"
    );
    assert!(
        wrong.is_empty(),
        "{} of {} pixels disagree with the ground query (x, y, query hits, color): {:?}",
        wrong.len(),
        terrain + beyond_cells + sky,
        &wrong[..wrong.len().min(10)]
    );
}

/// The color a pixel of `layer` should have, lit with the normal at `point`.
fn expected_layer_color(capture: &Capture, layer: usize, point: Vec3) -> Vec3 {
    let normal = capture
        .scene
        .ground
        .normal(point.x, point.z)
        .expect("a point of the cell");
    capture.lit_at(layer_average(layer), normal, point)
}

/// Where the splat map gives one layer almost all the weight, the terrain shows that
/// layer: the pixel has the hue of the layer's average color, lit with `normal(x, z)`
/// (the texture is mip-filtered that far away), and no other layer's.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_terrain_shows_its_layers() {
    let capture = capture(ViewMode::Overview);
    for layer in [GRASS_LAYER, ROCK_LAYER] {
        let points = single_layer_pixels(&capture, layer);
        assert!(
            points.len() >= 100,
            "layer {layer}: only {} visible points",
            points.len()
        );
        let hue = |color: Vec3| color.normalize();
        let mut passed = 0;
        for &(point, pixel) in &points {
            let color = capture.color_at(pixel);
            let expected: Vec<Vec3> = (0..LAYER_COUNT)
                .map(|other| expected_layer_color(&capture, other, point))
                .collect();
            let nearest = (0..LAYER_COUNT)
                .min_by(|&a, &b| {
                    hue(color)
                        .distance(hue(expected[a]))
                        .total_cmp(&hue(color).distance(hue(expected[b])))
                })
                .expect("four layers");
            if nearest == layer && looks_like(color, expected[layer]) {
                passed += 1;
            }
        }
        let fraction = passed as f32 / points.len() as f32;
        assert!(
            fraction >= 0.9,
            "layer {layer}: only {:.0}% of {} points show its hue",
            fraction * 100.0,
            points.len()
        );
    }
}

/// Slopes are lit by their normals: on rock, the pixels of slopes facing the sun and of
/// slopes facing away match the mesh shader's lighting computed with `normal(x, z)`.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_terrain_is_lit_by_its_normals() {
    let capture = capture(ViewMode::Overview);
    let sun = capture.scene.lighting.direction_to_sun;
    let sun_across = Vec3::new(sun.x, 0.0, sun.z).normalize();
    let ground = &capture.scene.ground;
    let (mut facing, mut away) = (Vec::new(), Vec::new());
    for (point, pixel) in single_layer_pixels(&capture, ROCK_LAYER) {
        let normal = ground
            .normal(point.x, point.z)
            .expect("a point of the cell");
        let across = Vec3::new(normal.x, 0.0, normal.z)
            .normalize_or_zero()
            .dot(sun_across);
        if across > 0.5 {
            facing.push((point, pixel));
        } else if across < -0.5 {
            away.push((point, pixel));
        }
    }
    let mut brightness = Vec::new();
    for (name, points) in [("facing the sun", &facing), ("facing away", &away)] {
        assert!(
            points.len() >= 30,
            "only {} rock points {name}",
            points.len()
        );
        let mut passed = 0;
        let mut total = 0.0;
        for &(point, pixel) in points {
            let color = capture.color_at(pixel);
            let expected = expected_layer_color(&capture, ROCK_LAYER, point);
            total += luminance(color);
            if color.distance(expected) < 0.15 * expected.length() {
                passed += 1;
            }
        }
        let fraction = passed as f32 / points.len() as f32;
        assert!(
            fraction >= 0.9,
            "rock {name}: only {:.0}% of {} points are lit as their normal says",
            fraction * 100.0,
            points.len()
        );
        brightness.push(total / points.len() as f32);
    }
    assert!(
        brightness[0] > 1.5 * brightness[1],
        "slopes facing the sun ({}) should be clearly brighter than those facing away ({})",
        brightness[0],
        brightness[1]
    );
}

// Milestone 6: walking on the terrain, seen from the chase camera.

/// A point on a slope of the test cell (about 22°) that the character reaches from its
/// spawn point in a straight line, in 46 ticks.
const SLOPE_GOAL: Vec2 = Vec2::new(12.0, 24.0);
/// A point near the origin where a hill lies between the character and the chase camera
/// at its default yaw and distance, looking down at 17°; reached in 204 ticks. The
/// default 30° looks down too steeply for any hill there to come in between. Changed by
/// design (milestone 7): the region's hills keep their places but are 8% lower (one
/// constant slope factor, 0.7, instead of the test cell's 0.764), so the camera looks from
/// 17° instead of milestone 6's 20°.
const BEHIND_THE_HILL: Vec2 = Vec2::new(-34.0, -14.0);
const HILL_PITCH: f32 = 0.3;

/// The character view after `frames` frames of a walk to `goal` that started at frame 0.
fn capture_walk(frames: u32, goal: Vec2, pitch: Option<f32>) -> Capture {
    let setup = Setup {
        view: ViewMode::Character,
        mipmaps: true,
        walk_to: Some(goal),
        lod_tint: false,
        pitch,
        sky: None,
        fog: None,
        prop: None,
        props: true,
        start: None,
        camera: None,
        far_distance: None,
        leaf_card: None,
        shadows: true,
        cascade_tint: false,
        world: WorldOptions {
            capsule_actors: true,
            ..WorldOptions::default()
        },
        shadow_settings: None,
        online: None,
    };
    render(frames, CAPTURE_WIDTH, CAPTURE_HEIGHT, setup).expect("the acceptance tests need a GPU")
}

/// Whether a color has the capsule's hue (lighting changes its brightness, not much its
/// hue), and none of the terrain layers'.
fn looks_like_the_capsule(color: Vec3) -> bool {
    let hue = |color: Vec3| color.normalize_or_zero();
    let capsule = hue(color).distance(hue(CHARACTER_COLOR));
    capsule < 0.2
        && (0..LAYER_COUNT).all(|layer| hue(color).distance(hue(layer_average(layer))) > capsule)
}

/// The simulation has the character on the goal, standing on the ground, and it is drawn
/// there (once arrived, the last two states are the same).
fn assert_arrived(capture: &Capture, goal: Vec2) -> Vec3 {
    let state = capture.scene.character.simulation().character();
    assert!(!state.is_walking(), "still walking at {}", state.position());
    let position = state.position();
    assert_eq!(Vec2::new(position.x, position.z), goal);
    assert_eq!(
        capture.scene.ground.height(position.x, position.z),
        Some(position.y)
    );
    assert_eq!(capture.scene.character.drawn(), position);
    position
}

/// After a scripted walk to a point on a slope, the capsule is drawn where the simulation
/// says, standing on the ground: the pixels at the projections of points on its axis, from
/// just above its base to just below its top, show the capsule, and on its cylinder they
/// have the color the mesh shader gives it there.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_character_stands_on_the_ground() {
    // 60 ticks, 46 to arrive
    let capture = capture_walk(180, SLOPE_GOAL, None);
    let feet = assert_arrived(&capture, SLOPE_GOAL);
    let slope = capture
        .scene
        .ground
        .gradient(feet.x, feet.z)
        .expect("on the cell")
        .length();
    assert!(
        slope > 0.3,
        "the goal should be on a slope, it rises {slope} per meter"
    );

    let eye = capture.camera.eye();
    for k in 0..=16 {
        let height = 0.1 + 1.6 * k as f32 / 16.0;
        let point = feet + Vec3::Y * height;
        let pixel = capture.project(point).expect("the character is in view");
        let color = capture.color_at(pixel);
        assert!(
            looks_like_the_capsule(color),
            "{height} m up its axis, pixel {pixel} shows {color}, not the capsule"
        );
    }
    // on the cylinder (between its half-spheres, 0.35 to 1.45 m) the ray through an axis
    // point meets the side whose normal points horizontally towards the eye
    let toward_eye = Vec3::new(eye.x - feet.x, 0.0, eye.z - feet.z).normalize();
    let expected = capture.lit_at(CHARACTER_COLOR, toward_eye, feet + Vec3::Y * 0.8);
    for height in [0.2, 0.5, 0.8, 1.1] {
        let pixel = capture
            .project(feet + Vec3::Y * height)
            .expect("the character is in view");
        let color = capture.color_at(pixel);
        assert!(
            color.distance(expected) < 0.15 * expected.length(),
            "{height} m up its axis: {color}, expected about {expected}"
        );
    }
}

/// Milestone 13: a remote player is drawn where the server puts it. A capture online, fed by
/// a script instead of a server (the client may not start one), has a remote player walk in
/// front of the chase camera; since milestone 14 the script's welcome tells the walk once (D1
/// (b)) and nothing more arrives. At the last frame its mirror stands where the walk is at the
/// time drawn (the welcome's tick plus the capture's fixed time, no pong ever arriving, minus the
/// mirrors' delay), on the ground, and the pixels up its axis show the capsule.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_remote_player_is_drawn_where_the_server_puts_it() {
    // in front of the chase camera, which looks from +x +z (yaw 0.6) at the spawn (9, 13)
    let walk = RemoteWalk {
        from: Vec2::new(5.0, 9.5),
        to: Vec2::new(7.0, 7.0),
        speed: 2.0,
    };
    let capture = capture_setup(Setup {
        online: Some(walk),
        ..plain(ViewMode::Character)
    });
    let mirrors = capture.mirrors.as_ref().expect("the capture is online");
    // the time drawn at the last frame: the clock never moved off the welcome, so the
    // welcome's tick, the fixed step's time and the delay without a measured network
    let elapsed = (FRAME_STEP * (FRAMES - 1)).as_secs_f64() / rol_sim::TICK.as_secs_f64();
    let time = SCRIPTED_WELCOME_TICK as f64 + elapsed - (1.0 + rol_sim::MIRROR_MARGIN);
    assert!(
        (mirrors.time() - time).abs() < 1e-6,
        "{} drawn",
        mirrors.time()
    );
    // the walk at that time, by rol-sim's arithmetic: between its two ticks around it
    let followed = walk.walk(0.0);
    let tick = time.floor() as u64;
    let fraction = (time - tick as f64) as f32;
    let along = followed
        .horizontal_at(tick)
        .lerp(followed.horizontal_at(tick + 1), fraction);
    assert!(along != walk.from && along != walk.to, "mid-walk: {along}");
    let height = capture
        .scene
        .ground
        .height(along.x, along.y)
        .expect("loaded ground");
    let expected = Vec3::new(along.x, height, along.y);
    let feet = mirrors
        .get(SCRIPTED_REMOTE)
        .expect("the remote player")
        .drawn();
    assert!(
        feet.distance(expected) < 1e-3,
        "drawn at {feet}, expected {expected}"
    );
    // the own player stands at the spawn
    let own = mirrors.get(SCRIPTED_OWN).expect("the own player").drawn();
    let spawn = crate::scene::character::SPAWN;
    assert_eq!((own.x, own.z), (spawn.x, spawn.y));
    // up its axis, the points not under the debug text (its backdrop reaches down to the
    // capsule's head since milestone 14's network line)
    let mut checked = 0;
    for k in 0..=8 {
        let point = feet + Vec3::Y * (0.2 + 1.4 * k as f32 / 8.0);
        let pixel = capture
            .project(point)
            .expect("the remote player is in view");
        if capture.under_text(pixel) {
            continue;
        }
        checked += 1;
        let color = capture.color_at(pixel);
        assert!(
            looks_like_the_capsule(color),
            "{point}: pixel {pixel} shows {color}, not the capsule"
        );
    }
    assert!(
        checked >= 5,
        "only {checked} points of the capsule out of the text"
    );
}

fn capture_monster(selected: bool, struck: bool) -> (Capture, f32) {
    use crate::app::assets::asset_root;
    use crate::app::capture::{render_with, scripted_welcome};
    use crate::app::online::Online;
    use crate::net::ScriptedLink;
    use crate::ui::{Catalogs, Language};

    let root = asset_root();
    let tables = rol_data::Tables::read_with(rol_sim::TICK, |file| {
        std::fs::read(root.join("tables").join(file))
    })
    .expect("combat tables");
    let english =
        std::fs::read_to_string(root.join("text").join("en.ftl")).expect("English catalog");
    let portuguese =
        std::fs::read_to_string(root.join("text").join("pt-BR.ftl")).expect("Portuguese catalog");
    let texts = Catalogs::parse(&english, &portuguese).expect("valid catalogs");
    let walk = RemoteWalk {
        from: Vec2::new(5.0, 9.5),
        to: Vec2::new(5.0, 9.5),
        speed: 2.0,
    };
    let kind = &tables.monsters()[0];
    let capture = render_with(
        6,
        CAPTURE_WIDTH,
        CAPTURE_HEIGHT,
        plain(ViewMode::Character),
        |session| {
            let mut welcome = scripted_welcome(session, walk);
            let monster = &mut welcome.actors[1];
            monster.what = rol_protocol::ActorKind::Monster { kind: kind.id };
            monster.health = kind.combat.health;
            monster.maximum_health = kind.combat.health;
            let (link, script) = ScriptedLink::new();
            let mut online = Online::new(Box::new(link), "script".into(), &welcome);
            online.set_combat_presentation(&tables, &texts, Language::BrazilianPortuguese)?;
            if selected {
                online.select(Some(SCRIPTED_REMOTE));
            }
            if struck {
                script.push(rol_protocol::ServerMessage::Strike {
                    attacker: SCRIPTED_OWN,
                    defender: SCRIPTED_REMOTE,
                    presentation: rol_protocol::MeleePresentation {
                        visual: None,
                        interval_ticks: 15,
                    },
                    outcome: rol_protocol::MeleeOutcome::Hit {
                        damage: kind.combat.health / 2,
                        health: kind.combat.health / 2,
                    },
                    tick: SCRIPTED_WELCOME_TICK,
                });
            }
            session.go_online(online);
            Ok(())
        },
    )
    .expect("the acceptance tests need a GPU");
    (capture, kind.combat.radius)
}

/// Milestone 15, D11: the selection ring is painted on the ground where the monster is drawn.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_selection_circle_lies_under_the_target() {
    let (selected, radius) = capture_monster(true, false);
    let (unselected, _) = capture_monster(false, false);
    let at = selected
        .mirrors
        .as_ref()
        .unwrap()
        .get(SCRIPTED_REMOTE)
        .unwrap()
        .drawn();
    let is_ring = |color: Vec3| color.x > 0.80 && color.y > 0.48 && color.z < 0.50;
    let hits = (0..16)
        .filter(|index| {
            let angle = *index as f32 * std::f32::consts::TAU / 16.0;
            let (x, z) = angle.sin_cos();
            let point = at + Vec3::new(x * radius, 0.0, z * radius);
            let point = point.with_y(selected.scene.ground.height(point.x, point.z).unwrap());
            let Some(pixel) = selected.project(point) else {
                return false;
            };
            !selected.under_text(pixel)
                && selected.any_near(pixel, 2, is_ring)
                && !unselected.any_near(pixel, 2, is_ring)
        })
        .count();
    assert!(
        hits >= 4,
        "only {hits} projected points on the selection ring"
    );
}

/// Both health bars are drawn, and a strike changes the target bar and shows damage.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_hud_shows_health_and_damage() {
    let (before, _) = capture_monster(true, false);
    let (after, _) = capture_monster(true, true);
    let green = |color: Vec3| color.distance(Vec3::new(0.39, 0.74, 0.30)) < 0.035;
    let target_left = Vec2::new(CAPTURE_WIDTH as f32 - 210.0, 45.0);
    let target_right = target_left + Vec2::X * 140.0;
    let own_bar = Vec2::new(45.0, CAPTURE_HEIGHT as f32 - 42.0);
    assert!(green(before.color_at(target_left)));
    assert!(green(before.color_at(target_right)));
    assert!(green(after.color_at(target_left)));
    assert!(!green(after.color_at(target_right)));
    assert!(green(after.color_at(own_bar)));

    let monster = after
        .mirrors
        .as_ref()
        .unwrap()
        .get(SCRIPTED_REMOTE)
        .unwrap();
    let pixel = after.project(monster.drawn() + Vec3::Y * 1.45).unwrap() + Vec2::Y * 5.0;
    let gold = |color: Vec3| color.x > 0.88 && color.y > 0.68 && color.z < 0.28;
    assert!(
        after.any_near(pixel, 12, gold),
        "no damage number near {pixel}"
    );
    assert!(!before.any_near(pixel, 12, gold));
}

/// Milestone 14 (D4): the own character predicted ahead of the server is drawn where the
/// prediction puts it. A capture online through a scripted link that never answers clicks
/// towards a point: at the last frame the own capsule has walked several meters towards it,
/// drawn there (the pixels up its axis show the capsule), while the server's word, the own
/// mirror, still stands at the spawn.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_own_character_moves_before_the_server_answers() {
    let spawn = crate::scene::character::SPAWN;
    let goal = Vec2::new(spawn.x, spawn.y + 20.0);
    // the remote player stands far aside
    let aside = Vec2::new(spawn.x + 30.0, spawn.y - 20.0);
    let capture = capture_setup(Setup {
        online: Some(RemoteWalk {
            from: aside,
            to: aside,
            speed: 1.0,
        }),
        walk_to: Some(goal),
        ..plain(ViewMode::Character)
    });
    let own = capture.own.expect("the capture is online");
    let walked = Vec2::new(own.x, own.z) - spawn;
    assert!(
        walked.y > 3.0 && walked.x.abs() < 1e-3,
        "the own capsule walked {walked} towards {goal}"
    );
    let height = capture
        .scene
        .ground
        .height(own.x, own.z)
        .expect("loaded ground");
    assert!((own.y - height).abs() < 1e-3, "on the ground: {own}");
    let mirrors = capture.mirrors.as_ref().expect("online");
    let word = mirrors.get(SCRIPTED_OWN).expect("the own mirror").drawn();
    assert_eq!(
        (word.x, word.z),
        (spawn.x, spawn.y),
        "the server never answered"
    );
    let mut checked = 0;
    for k in 0..=8 {
        let point = own + Vec3::Y * (0.2 + 1.4 * k as f32 / 8.0);
        let pixel = capture.project(point).expect("the own capsule is in view");
        if capture.under_text(pixel) {
            continue;
        }
        checked += 1;
        let color = capture.color_at(pixel);
        assert!(
            looks_like_the_capsule(color),
            "{point}: pixel {pixel} shows {color}, not the capsule"
        );
    }
    assert!(
        checked >= 5,
        "only {checked} points of the capsule out of the text"
    );
}

/// After a scripted walk that leaves a hill between the character and where the camera
/// would be, the chase camera has moved closer: the ground is between the aim point and
/// the wanted eye, the camera's distance is shorter than the wanted one, the aim point
/// projects to the image's center and the center pixel shows the capsule, not the terrain.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_chase_camera_sees_past_the_hill() {
    // 213 ticks, 204 to arrive
    let capture = capture_walk(640, BEHIND_THE_HILL, Some(HILL_PITCH));
    assert_arrived(&capture, BEHIND_THE_HILL);
    let chase = capture.chase;
    let aim = capture.scene.character.aim_point();
    assert_eq!(chase.orbit.target, aim);
    assert_eq!(chase.wanted_distance, CHASE_START_DISTANCE);
    assert_eq!(chase.orbit.yaw, crate::scene::camera::CHASE_START_YAW);

    let toward_eye = (chase.orbit.eye() - aim).normalize();
    let hill = capture
        .scene
        .ground
        .raycast(aim, toward_eye, 0.0, chase.wanted_distance);
    assert!(
        hill.is_some(),
        "no ground between the aim point and the wanted eye"
    );
    assert!(
        chase.orbit.distance < chase.wanted_distance - 2.0,
        "the camera is {} m away, it wants {}",
        chase.orbit.distance,
        chase.wanted_distance
    );
    // nothing between the aim point and the eye
    assert!(
        capture
            .scene
            .ground
            .raycast(aim, toward_eye, 0.0, chase.orbit.distance)
            .is_none()
    );

    let center = capture.image_size() / 2.0;
    let projected = capture.project(aim).expect("the aim point is in view");
    assert!(
        projected.distance(center) < 1.0,
        "the aim point projects to {projected}"
    );
    let color = capture.color_at(center);
    assert!(
        looks_like_the_capsule(color),
        "the center shows {color}, not the capsule"
    );
}

// Milestone 7: streaming cells in rings.

/// Seen from the overview, where four cells meet at the origin: every pixel along the
/// projected borders x = 0 and z = 0 that shows the border (its ray meets the ground there,
/// both sides loaded, no test object or text over it) has the terrain's color, not pulled
/// towards the background compared with its neighbors off the border. A crack covering one
/// of the four MSAA samples blends about 25% of the background in; the existing "distance <
/// 0.01 from the background" check would miss it.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_cells_meet_without_cracks() {
    // changed by design (milestone 8): the dark sky of the crack tests, as milestone 7's
    // background; (milestone 9) without props, which would hide the borders it checks
    let capture = capture_setup(Setup {
        sky: Some(CRACK_TEST_SKY),
        props: false,
        ..plain(ViewMode::Overview)
    });
    let ground = &capture.scene.ground;
    let excluded = object_rectangles(&capture);
    let loaded = |x: f32, z: f32| matches!(ground.locate(x, z), CellLookup::Loaded(_));
    let (mut checked, mut worst) = (0, (0.0_f32, Vec2::ZERO));
    let mut cracks = Vec::new();
    for along_z in [true, false] {
        for k in 0..=1920 {
            let t = -480.0 + k as f32 * 0.5;
            let (x, z) = if along_z { (0.0, t) } else { (t, 0.0) };
            let across = if along_z { Vec2::X } else { Vec2::Y };
            let (low, high) = (Vec2::new(x, z) - across, Vec2::new(x, z) + across);
            if !loaded(low.x, low.y) || !loaded(high.x, high.y) {
                continue;
            }
            let Some(height) = ground.height(x, z) else {
                continue;
            };
            let point = Vec3::new(x, height, z);
            let Some(pixel) = capture.project(point) else {
                continue;
            };
            let pixel = pixel.floor() + 0.5;
            if capture.under_text(pixel) || inside_any(&excluded, pixel) {
                continue;
            }
            // the pixel shows the border (no hill in front of it)
            let shows_it = capture
                .ground_at_pixel(pixel)
                .is_some_and(|seen| Vec2::new(seen.x - x, seen.z - z).length() < 1.5);
            if !shows_it {
                continue;
            }
            // off the border on screen: across the border line's projection, 3 pixels away
            let along = if along_z { Vec3::Z } else { Vec3::X };
            let Some(next) = capture.project_anywhere(point + along) else {
                continue;
            };
            let direction = (next - pixel).normalize_or_zero();
            let off = Vec2::new(-direction.y, direction.x) * 3.0;
            let sides = [pixel + off, pixel - off];
            if sides.iter().any(|&side| {
                capture.pixel_at(side).is_none()
                    || capture.ground_at_pixel(side).is_none()
                    || capture.under_text(side)
                    || inside_any(&excluded, side)
            }) {
                continue;
            }
            let reference = (capture.color_at(sides[0]) + capture.color_at(sides[1])) / 2.0;
            // a crack shows what is behind the ground there: the sky (milestone 8)
            let toward_background = capture.background_at(pixel) - reference;
            let pull = (capture.color_at(pixel) - reference).dot(toward_background)
                / toward_background.length_squared();
            checked += 1;
            if pull > worst.0 {
                worst = (pull, pixel);
            }
            if pull > 0.15 {
                cracks.push((pixel, pull));
            }
        }
    }
    assert!(checked >= 300, "only {checked} border pixels checked");
    assert!(
        cracks.is_empty(),
        "{} of {checked} border pixels are pulled towards the background (pixel, fraction): \
         {:?}",
        cracks.len(),
        &cracks[..cracks.len().min(10)]
    );
    // the worst seen stays well below a quarter of the background
    assert!(worst.0 < 0.15, "worst pull {} at {}", worst.0, worst.1);
}

/// A point of cell (-1, 0), across the border x = 0 from the spawn point (cell (0, 0)), on
/// the flat area: reached in a straight line in 62 ticks.
const ACROSS_THE_BORDER: Vec2 = Vec2::new(-6.0, 16.0);

/// After a scripted walk from the spawn point to a point in a neighbor cell, seen from the
/// chase camera: the character stands on the goal, on the region's ground, and the pixels
/// on its axis show the capsule.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_character_walks_across_a_cell_border() {
    // 80 ticks, 62 to arrive
    let capture = capture_walk(240, ACROSS_THE_BORDER, None);
    let ground = &capture.scene.ground;
    let grid = ground.grid();
    let spawn = crate::scene::character::SPAWN;
    assert_eq!(grid.cell_of(spawn.x, spawn.y), Some(CellCoord::new(0, 0)));
    assert_eq!(
        grid.cell_of(ACROSS_THE_BORDER.x, ACROSS_THE_BORDER.y),
        Some(CellCoord::new(-1, 0))
    );
    let feet = assert_arrived(&capture, ACROSS_THE_BORDER);
    // the spawn's ring was loaded before the first frame: nothing left to load
    assert_eq!(capture.streaming.loading, 0);
    assert_eq!(capture.streaming.loaded, ground.len());
    assert!(matches!(
        ground.locate(feet.x, feet.z),
        CellLookup::Loaded(CellCoord { x: -1, z: 0 })
    ));
    for k in 0..=16 {
        let height = 0.1 + 1.6 * k as f32 / 16.0;
        let pixel = capture
            .project(feet + Vec3::Y * height)
            .expect("the character is in view");
        let color = capture.color_at(pixel);
        assert!(
            looks_like_the_capsule(color),
            "{height} m up its axis, pixel {pixel} shows {color}, not the capsule"
        );
    }
    let eye = capture.camera.eye();
    let toward_eye = Vec3::new(eye.x - feet.x, 0.0, eye.z - feet.z).normalize();
    let expected = capture.lit_at(CHARACTER_COLOR, toward_eye, feet + Vec3::Y * 0.8);
    let center = capture
        .project(feet + Vec3::Y * 0.8)
        .expect("the character is in view");
    let color = capture.color_at(center);
    assert!(
        color.distance(expected) < 0.15 * expected.length(),
        "its cylinder shows {color}, expected about {expected}"
    );
}

// Milestone 8: terrain LOD up to the horizon, sky and fog.

/// `[accept: acceptance_sky_is_drawn]`: in the far view (the cube 8 km away, outside the
/// region: sky above the horizon and below it), every pixel whose ray meets nothing (no
/// cell, no horizon map, no object, no text) shows the sky's CPU twin at its direction, and
/// the sky is visibly different near the horizon and higher up.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_sky_is_drawn() {
    // looking up at the far cube, from below it: the sky above the horizon and below it
    let capture = capture_setup(Setup {
        pitch: Some(-0.25),
        ..plain(ViewMode::Far)
    });
    let excluded = object_rectangles(&capture);
    let (width, height) = (capture.image.width, capture.image.height);
    let (mut checked, mut wrong) = (0, Vec::new());
    let (mut highest, mut nearest_horizon) = ((f32::MIN, Vec3::ZERO), (f32::MAX, Vec3::ZERO));
    let viewpoint = capture.camera.viewpoint();
    for y in (2..height - 2).step_by(6) {
        for x in (2..width - 2).step_by(6) {
            let pixel = center_of(x, y);
            if capture.under_text(pixel)
                || inside_any(&excluded, pixel)
                || capture.terrain_at_pixel(pixel).is_some()
            {
                continue;
            }
            let expected = crate::render::tone_map(capture.background_at(pixel), 1.0);
            let color = capture.color(x, y);
            checked += 1;
            if color.distance(expected) > 0.012 {
                wrong.push((x, y, color, expected));
            }
            let up = viewpoint.ray_through_pixel(pixel, capture.image_size()).y;
            if up > highest.0 {
                highest = (up, color);
            }
            if up.abs() < nearest_horizon.0.abs() {
                nearest_horizon = (up, color);
            }
        }
    }
    assert!(checked >= 5000, "only {checked} sky pixels");
    assert!(
        wrong.is_empty(),
        "{} of {checked} sky pixels differ from the sky's twin (x, y, color, twin): {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(10)]
    );
    assert!(
        highest.0 > 0.1 && nearest_horizon.0.abs() < 0.01,
        "the view sees from {} to {} up",
        nearest_horizon.0,
        highest.0
    );
    assert!(
        highest.1.distance(nearest_horizon.1) > 0.05,
        "the sky at the horizon {} and higher up {} look the same",
        nearest_horizon.1,
        highest.1
    );
}

/// `[check: sky palette keeps the color checks meaningful]`: no color of the sky, in any
/// direction (sun glow included), passes for a color milestone 3's checks look for: an
/// axis, the boxes, the text, the far cube. Otherwise a check could pass on sky pixels.
#[test]
fn sky_palette_keeps_the_color_checks_meaningful() {
    let scene = Scene::default();
    let sun = scene.lighting.direction_to_sun.normalize();
    for elevation in (-90..=90).step_by(2) {
        for azimuth in (0..360).step_by(10) {
            let (elevation, azimuth) = (
                (elevation as f32).to_radians(),
                (azimuth as f32).to_radians(),
            );
            let direction = Vec3::new(
                elevation.cos() * azimuth.cos(),
                elevation.sin(),
                elevation.cos() * azimuth.sin(),
            );
            let shown = sky_color(&scene.sky, sun, direction);
            for axis in [AXIS_X_COLOR, AXIS_Y_COLOR, AXIS_Z_COLOR] {
                assert!(
                    !mostly(shown, axis),
                    "sky {shown} at {direction} is mostly {axis}"
                );
            }
            assert!(
                shown.distance(BOX_COLOR) > 0.3,
                "sky {shown} is near the box color"
            );
            assert!(
                shown.distance(TEXT_COLOR) > 0.3,
                "sky {shown} is near the text color"
            );
            assert!(
                !looks_like(shown, FAR_CUBE_COLOR),
                "sky {shown} at {direction} has the far cube's hue"
            );
        }
    }
}

/// A summit 300 m north of the spawn, 30 m up, reached in a straight line on walkable ground
/// (found by a search of the test region: the highest such point within 300 m).
const SUMMIT: Vec2 = Vec2::new(13.0, 313.0);
/// Frames until the character stands on the summit: 300 m at 5 m/s is 60 s, 3 600 frames,
/// and a second more to arrive and settle.
const SUMMIT_FRAMES: u32 = 3_700;

/// The character view looking towards the horizon from the summit: the character walks
/// there (62 s at 5 m/s), and the chase camera's pitch is a little above level (3°). From
/// the spawn the chase camera's eye is about 2 m up and the nearby hills hide every terrain
/// pixel beyond 1 km; from the summit about 1 100 lie beyond 1 km and 300 beyond 2 km. With
/// the scene's fog, or `fog` instead.
fn horizon_view(fog: Option<Fog>) -> Capture {
    render(
        SUMMIT_FRAMES,
        CAPTURE_WIDTH,
        CAPTURE_HEIGHT,
        Setup {
            walk_to: Some(SUMMIT),
            pitch: Some(0.05),
            fog,
            // changed by design (milestone 9): the bare terrain, which these tests check;
            // props in front of it would read as wrong terrain pixels
            props: false,
            ..plain(ViewMode::Character)
        },
    )
    .expect("the acceptance tests need a GPU")
}

/// A terrain pixel of the horizon view seen by both captures (fogged and without fog): its
/// distance and the fog's CPU twin there.
struct FoggedPixel {
    pixel: (u32, u32),
    distance: f32,
    /// How much fog the twin says (0 to 1).
    factor: f32,
    /// The fog's color in the pixel's direction.
    fog: Vec3,
    fogged: Vec3,
    clear: Vec3,
}

/// The terrain pixels of a view, every 4th, away from objects, the text and any silhouette:
/// every neighbor 4 pixels away shows terrain at about the same distance (within 5%), not
/// the sky nor a ridge in front or behind. The CPU's 8 m horizon map and the coarser levels
/// drawn far away differ a little at silhouettes, which may then show another ridge.
fn fogged_pixels(fogged: &Capture, clear: &Capture) -> Vec<FoggedPixel> {
    let excluded = object_rectangles(fogged);
    let eye = fogged.camera.eye();
    let sun = fogged.scene.lighting.direction_to_sun.normalize();
    let (width, height) = (fogged.image.width, fogged.image.height);
    let mut found = Vec::new();
    for y in (6..height - 6).step_by(4) {
        for x in (6..width - 6).step_by(4) {
            let pixel = center_of(x, y);
            if fogged.under_text(pixel) || inside_any(&excluded, pixel) {
                continue;
            }
            let Some((point, _)) = fogged.terrain_at_pixel(pixel) else {
                continue;
            };
            let to_point = point - eye;
            let distance = to_point.length();
            let edge = [(-4.0, 0.0), (4.0, 0.0), (0.0, -4.0), (0.0, 4.0)]
                .iter()
                .any(|&(dx, dy)| {
                    fogged
                        .terrain_at_pixel(pixel + Vec2::new(dx, dy))
                        .is_none_or(|(seen, _)| {
                            (seen.distance(eye) - distance).abs() > 0.05 * distance
                        })
                });
            if edge {
                continue;
            }
            found.push(FoggedPixel {
                pixel: (x, y),
                distance,
                factor: fog_factor(&fogged.scene.fog, eye.y, distance, to_point.y),
                fog: fog_color(&fogged.scene.sky, sun, to_point / distance),
                fogged: fogged.color(x, y),
                clear: clear.color(x, y),
            });
        }
    }
    found
}

/// `[accept: acceptance_terrain_reaches_the_horizon]`: seen from the character view looking
/// towards the horizon (from a summit: `horizon_view`), the pixels whose ray meets the terrain (the loaded cells, or the
/// horizon map beyond them, asked on the CPU) between 1 km and where the fog's twin reaches
/// 0.8, 4 pixels from any silhouette, show fogged terrain, not the sky: the same pixel
/// without fog blended towards the fog's color as the twin says, and not the sky's color.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_terrain_reaches_the_horizon() {
    let fogged = horizon_view(None);
    let clear = horizon_view(Some(NO_FOG));
    let (mut checked, mut farthest, mut wrong) = (0, 0.0_f32, Vec::new());
    for seen in fogged_pixels(&fogged, &clear) {
        if seen.distance < 1000.0 || seen.factor >= 0.8 {
            continue;
        }
        let expected = seen.clear.lerp(seen.fog, seen.factor);
        let sky = fogged.background_at(center_of(seen.pixel.0, seen.pixel.1));
        checked += 1;
        farthest = farthest.max(seen.distance);
        if seen.fogged.distance(expected) > 0.03 || seen.fogged.distance(sky) < 0.02 {
            wrong.push((seen.pixel, seen.distance, seen.fogged, expected, sky));
        }
    }
    assert!(checked >= 200, "only {checked} terrain pixels beyond 1 km");
    assert!(farthest > 2000.0, "the terrain seen ends {farthest} m away");
    assert!(
        wrong.is_empty(),
        "{} of {checked} far terrain pixels are not the fogged terrain (pixel, distance, \
         color, expected, sky): {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(8)]
    );
}

/// `[accept: acceptance_fog_fades_distant_terrain]`: terrain pixels near the character
/// (seen from the character view at the spawn, within the chase camera's 30 m) keep their
/// color without fog (the twin is below 1% there), and farther ones (seen towards the
/// horizon from the summit, beyond 300 m) move towards the fog's color by as much as the
/// fog's twin says.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_fog_fades_distant_terrain() {
    let (mut near, mut far, mut wrong) = (0, 0, Vec::new());
    let character = |fog| {
        capture_setup(Setup {
            fog,
            // changed by design (milestone 9): the bare terrain, as the horizon view's
            props: false,
            ..plain(ViewMode::Character)
        })
    };
    for seen in fogged_pixels(&character(None), &character(Some(NO_FOG))) {
        if seen.distance < 30.0 {
            near += 1;
            // under 1% of fog, the color is the twin's within the 8-bit image's rounding
            let expected = seen.clear.lerp(seen.fog, seen.factor);
            if seen.factor >= 0.01 || !within_a_step(seen.fogged, expected) {
                wrong.push((seen.pixel, seen.distance, seen.factor, -1.0));
            }
        }
    }
    for seen in fogged_pixels(&horizon_view(None), &horizon_view(Some(NO_FOG))) {
        if seen.distance > 300.0 && seen.factor < 0.95 {
            // how far the pixel moved from its clear color towards the fog's
            let towards = seen.fog - seen.clear;
            if towards.length() < 0.1 {
                continue;
            }
            let measured = (seen.fogged - seen.clear).dot(towards) / towards.length_squared();
            far += 1;
            if (measured - seen.factor).abs() > 0.06 {
                wrong.push((seen.pixel, seen.distance, seen.factor, measured));
            }
        }
    }
    assert!(
        near >= 300 && far >= 300,
        "{near} near and {far} far pixels"
    );
    assert!(
        wrong.is_empty(),
        "{} pixels disagree with the fog's twin (pixel, distance, twin, measured): {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(8)]
    );
}

/// `[accept: acceptance_lod_levels_meet_without_cracks]`: seen from the overview, which
/// looks across levels 0 to 5, every pixel on a node border (the lines x = 16 k and
/// z = 16 k: every node's edges lie on them, quarters included) where the terrain is seen,
/// away from objects and text, has the terrain's color, not pulled towards what shows
/// through a crack (the dark test sky) compared with its neighbors off the line, as
/// milestone 7's crack test does for cell borders. Its neighbors must show the same surface
/// (about the same distance): across a crest, the terrain behind is not a reference.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_lod_levels_meet_without_cracks() {
    // changed by design (milestone 9): without props, which would hide the node borders it
    // checks
    let capture = capture_setup(Setup {
        sky: Some(CRACK_TEST_SKY),
        props: false,
        ..plain(ViewMode::Overview)
    });
    let excluded = object_rectangles(&capture);
    let eye = capture.camera.eye();
    let (mut checked, mut worst, mut cracks) = (0, 0.0_f32, Vec::new());
    for line in -64..=64 {
        let at = line as f32 * 16.0;
        for along_z in [true, false] {
            for k in 0..=512 {
                let t = -1024.0 + k as f32 * 4.0;
                let (x, z) = if along_z { (at, t) } else { (t, at) };
                let height = capture
                    .scene
                    .ground
                    .height(x, z)
                    .or_else(|| horizon_ground().height(x, z));
                let Some(height) = height else {
                    continue;
                };
                let point = Vec3::new(x, height, z);
                let Some(pixel) = capture.project(point) else {
                    continue;
                };
                let pixel = pixel.floor() + 0.5;
                if capture.under_text(pixel) || inside_any(&excluded, pixel) {
                    continue;
                }
                // the pixel shows the line (no hill in front of it), within the coarser
                // levels' difference from the queries far away
                let tolerance = 1.5 + 0.004 * point.distance(eye);
                let shows_it = capture.terrain_at_pixel(pixel).is_some_and(|(seen, _)| {
                    Vec2::new(seen.x - x, seen.z - z).length() < tolerance
                });
                if !shows_it {
                    continue;
                }
                let along = if along_z { Vec3::Z } else { Vec3::X };
                let Some(next) = capture.project_anywhere(point + along) else {
                    continue;
                };
                let direction = (next - pixel).normalize_or_zero();
                let off = Vec2::new(-direction.y, direction.x) * 3.0;
                let sides = [pixel + off, pixel - off];
                // both sides show the same surface as the line: no ridge in between, where
                // the terrain behind a crest (farther, fogged, lit otherwise) would read as
                // a crack
                let distance = point.distance(eye);
                if sides.iter().any(|&side| {
                    capture.pixel_at(side).is_none()
                        || capture.under_text(side)
                        || inside_any(&excluded, side)
                        || capture.terrain_at_pixel(side).is_none_or(|(seen, _)| {
                            (seen.distance(eye) - distance).abs() > 0.05 * distance
                        })
                }) {
                    continue;
                }
                let reference = (capture.color_at(sides[0]) + capture.color_at(sides[1])) / 2.0;
                let toward_background = capture.background_at(pixel) - reference;
                let pull = (capture.color_at(pixel) - reference).dot(toward_background)
                    / toward_background.length_squared();
                checked += 1;
                worst = worst.max(pull);
                if pull > 0.15 {
                    cracks.push((pixel, pull));
                }
            }
        }
    }
    assert!(checked >= 2000, "only {checked} node border pixels checked");
    assert!(
        cracks.is_empty(),
        "{} of {checked} node border pixels are pulled towards the sky (pixel, fraction): {:?}",
        cracks.len(),
        &cracks[..cracks.len().min(10)]
    );
    assert!(worst < 0.15, "worst pull {worst}");
}

// Milestone 9: the props.

/// A prop of the loaded cells, read from the cooked cells, in world space.
struct PlacedProp {
    kind: usize,
    model: Mat4,
    low: Vec3,
    high: Vec3,
}

/// Every prop of the capture's loaded cells, from the cooked files (not from what was drawn),
/// and each kind's products (bounds, materials) as the client reads them.
fn placed_props(capture: &Capture) -> (Vec<PlacedProp>, Vec<crate::app::props::PropKindProducts>) {
    use crate::app::props::{CookedFiles, load_prop_kind};
    use crate::scene::props::placement_model;
    let manifest = cooked_test_region();
    let source = CookedFiles {
        root: cooked_root(),
    };
    let kinds: Vec<_> = manifest
        .prop_kinds
        .iter()
        .map(|kind| load_prop_kind(&source, &kind.name).expect("the prop kind loads"))
        .collect();
    let mut props = Vec::new();
    for (coord, _) in capture.scene.ground.cells() {
        let cell = cooked_cell(coord);
        let corner = manifest.grid().corner(coord);
        for prop in cell.props().expect("the cooked cells have props") {
            let kind = usize::from(prop.kind);
            let model = placement_model(prop, corner);
            let (low, high) = crate::render::transformed_bounds(model, kinds[kind].bounds);
            props.push(PlacedProp {
                kind,
                model,
                low,
                high,
            });
        }
    }
    (props, kinds)
}

/// Whether the segment from `from` to `to` crosses the box `low..high` (slab test).
fn segment_crosses_box(from: Vec3, to: Vec3, low: Vec3, high: Vec3) -> bool {
    let direction = to - from;
    let (mut enter, mut exit) = (0.0_f32, 1.0_f32);
    for axis in 0..3 {
        let (o, d) = (from[axis], direction[axis]);
        if d.abs() < 1e-9 {
            if o < low[axis] || o > high[axis] {
                return false;
            }
            continue;
        }
        let (a, b) = ((low[axis] - o) / d, (high[axis] - o) / d);
        enter = enter.max(a.min(b));
        exit = exit.min(a.max(b));
    }
    enter <= exit
}

/// `[accept: acceptance_props_stand_where_placed]`: seen from the overview, for the props
/// read from the cooked cells (rocks and trees: the bushes' draw distance ends before the
/// overview's), the pixel of a point inside each one's main material (a rock's stone, a
/// tree's crown), away from its silhouette and in front of the terrain and of every other
/// prop, shows that material's color within its range of lighting (between its darkest
/// ambient and fully lit), fogged by the fog's twin; and the pixel of the ground a little in
/// front of each one, towards the camera, shows the terrain (the capture without props): the
/// props are drawn where their cells say, standing on the ground.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_props_stand_where_placed() {
    let with = capture_setup(plain(ViewMode::Overview));
    let without = capture_setup(Setup {
        props: false,
        ..plain(ViewMode::Overview)
    });
    let (props, kinds) = placed_props(&with);
    let manifest = cooked_test_region();
    let names: Vec<&str> = manifest
        .prop_kinds
        .iter()
        .map(|kind| kind.name.as_str())
        .collect();
    // a point inside each kind's main material, in object space, and that material
    let probe = |kind: usize| match names[kind] {
        "rock" => Some((Vec3::new(0.0, 0.35, 0.0), 0)),
        "tree" => Some((Vec3::new(0.0, 3.6, 0.0), 1)),
        _ => None,
    };
    let eye = with.camera.eye();
    let lighting = with.scene.lighting;
    let excluded = object_rectangles(&with);
    let hidden = |from: Vec3, to: Vec3, own: usize| {
        let length = to.distance(from);
        let behind_a_hill = with
            .scene
            .ground
            .raycast(from, to - from, 0.0, length)
            .is_some_and(|hit| hit.distance < length - 0.05);
        behind_a_hill
            || props.iter().enumerate().any(|(index, other)| {
                index != own && segment_crosses_box(from, to, other.low, other.high)
            })
    };
    let differs = |pixel: Vec2| with.color_at(pixel).distance(without.color_at(pixel)) > 0.02;
    let (mut checked_props, mut checked_ground, mut wrong) = (0, 0, Vec::new());
    for (index, prop) in props.iter().enumerate() {
        let Some((local, material)) = probe(prop.kind) else {
            continue;
        };
        let draw_distance = manifest.prop_kinds[prop.kind].draw_distance;
        let point = prop.model.transform_point3(local);
        if point.distance(eye) > draw_distance - 20.0 {
            continue;
        }
        // the prop's own pixel
        if let Some(pixel) = with.project(point)
            && !with.under_text(pixel)
            && !inside_any(&excluded, pixel)
            && !hidden(eye, point, index)
        {
            // away from its silhouette: the prop covers the pixels around too
            let around = [-2.0, 0.0, 2.0];
            let covered = around
                .iter()
                .all(|&dx| around.iter().all(|&dy| differs(pixel + Vec2::new(dx, dy))));
            if covered {
                checked_props += 1;
                // changed by design (milestone 10): the material's color is its tint times
                // its texture, anywhere between the texture's darkest and brightest texels
                let (_, low, high) = material_colors(&kinds[prop.kind].materials[material].1);
                let dark = fogged(
                    low * lighting.ambient_ground,
                    point,
                    eye,
                    &with.scene.sky,
                    &with.scene.fog,
                    lighting.direction_to_sun,
                );
                let bright = fogged(
                    high * (lighting.ambient_sky + lighting.sun_color),
                    point,
                    eye,
                    &with.scene.sky,
                    &with.scene.fog,
                    lighting.direction_to_sun,
                );
                let color = with.color_at(pixel);
                let tolerance = Vec3::splat(0.01);
                let inside = color.cmpge(dark.min(bright) - tolerance).all()
                    && color.cmple(dark.max(bright) + tolerance).all();
                if !inside {
                    wrong.push(format!(
                        "{} at {point}: pixel {pixel} is {color}, not between {dark} and {bright}",
                        names[prop.kind]
                    ));
                }
            }
        }
        // the ground in front of it, towards the camera, clear of where the prop's box
        // lands on screen (3 pixels of margin: its silhouette's anti-aliasing): a prop drawn
        // elsewhere would cover it. Tried a little farther each time until clear
        let foot = prop.model.transform_point3(Vec3::ZERO);
        let across = Vec3::new(eye.x - foot.x, 0.0, eye.z - foot.z).normalize_or_zero();
        let radius = (prop.high - prop.low).x.max((prop.high - prop.low).z) / 2.0;
        let corners: Option<Vec<Vec2>> = (0..8)
            .map(|corner| {
                let pick =
                    |bit: u32, low: f32, high: f32| if corner & bit == 0 { low } else { high };
                with.project_anywhere(Vec3::new(
                    pick(1, prop.low.x, prop.high.x),
                    pick(2, prop.low.y, prop.high.y),
                    pick(4, prop.low.z, prop.high.z),
                ))
            })
            .collect();
        let Some(corners) = corners else {
            continue;
        };
        let (low, high) = corners
            .iter()
            .fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(low, high), &p| {
                (low.min(p), high.max(p))
            });
        let clear = [1.5, 3.0, 5.0, 8.0, 12.0].iter().find_map(|&step| {
            let reach = foot + across * (radius + step);
            let height = with.scene.ground.height(reach.x, reach.z)?;
            let ground = Vec3::new(reach.x, height, reach.z);
            let pixel = with.project(ground)?;
            (!inside_any(&[(low - 3.0, high + 3.0)], pixel)).then_some((ground, pixel))
        });
        let Some((ground, pixel)) = clear else {
            continue;
        };
        if with.under_text(pixel) || inside_any(&excluded, pixel) || hidden(eye, ground, usize::MAX)
        {
            continue;
        }
        checked_ground += 1;
        if differs(pixel) {
            wrong.push(format!(
                "the ground in front of a {} at {foot} ({ground}, pixel {pixel}) is covered",
                names[prop.kind]
            ));
        }
    }
    assert!(checked_props >= 20, "only {checked_props} props checked");
    assert!(
        checked_ground >= 20,
        "only {checked_ground} ground points checked"
    );
    assert!(
        wrong.is_empty(),
        "{} of {} checks failed: {:#?}",
        wrong.len(),
        checked_props + checked_ground,
        &wrong[..wrong.len().min(8)]
    );
}

/// `[accept: acceptance_prop_levels_switch_unnoticed]`: the test tree drawn alone (the test
/// setup of scope item 11) against the sky, at the distance where the selection switches
/// between two of its levels (for each pair drawn within its draw distance), with its level
/// forced to each: away from the silhouette (more than a pixel from the finer level's edge),
/// the two images differ beyond a color tolerance of 0.1 in under 2% of the tree's pixels,
/// so a switch at the selection's distance is barely visible. Within a pixel of the finer
/// level's silhouette they may differ: a level's error is a pixel there by construction
/// (D11), and a pixel's shift of a dark crown against the sky is a large color change for
/// that pixel (measured: 4% of the tree's pixels at 93 m, 13% at 317 m, the share growing as
/// the tree gets smaller). A coarser level drawn more than a pixel from the finer one's edge
/// differs away from it, so a displaced level fails.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_prop_levels_switch_unnoticed() {
    use crate::app::capture::FixedProp;
    use crate::app::props::{CookedFiles, load_prop_kind};
    use crate::scene::props::{ERROR_THRESHOLD, pixels_per_meter};

    let manifest = cooked_test_region();
    let tree = manifest
        .prop_kinds
        .iter()
        .find(|kind| kind.name == "tree")
        .expect("a tree kind");
    let products = load_prop_kind(
        &CookedFiles {
            root: cooked_root(),
        },
        "tree",
    )
    .expect("the tree loads");
    let errors = &products.level_errors;
    // changed by design (milestone 11, D4 (b)): the leaf cards stay in every level, so the
    // tree's chain is short (its trunk alone simplified): one switch, its cards the same on
    // both sides
    assert!(errors.len() >= 2, "{errors:?}");
    // looking up from the character, the props of the region left out
    let setup = |prop| Setup {
        pitch: Some(-0.25),
        props: false,
        prop,
        ..plain(ViewMode::Character)
    };
    let empty = capture_setup(setup(None));
    let viewpoint = empty.camera.viewpoint();
    let center = (products.bounds.0 + products.bounds.1) / 2.0;
    let radius = (products.bounds.1 - products.bounds.0).length() / 2.0;
    let mut checked = 0;
    for level in 0..errors.len() - 1 {
        // the selection switches to the coarser level where its error covers the threshold
        let distance =
            errors[level + 1] * pixels_per_meter(viewpoint.vertical_fov) / ERROR_THRESHOLD;
        if distance + radius > tree.draw_distance {
            continue;
        }
        // the tree's sphere `distance` meters from the eye (its surface), on the ray through
        // a pixel of sky right of the character
        let ray = viewpoint.ray_through_pixel(Vec2::new(960.0, 300.0), empty.image_size());
        let at = viewpoint.eye + ray * (distance + radius) - center;
        let capture = |forced: u32| {
            capture_setup(setup(Some(FixedProp {
                kind: "tree",
                model: Mat4::from_translation(at),
                level: forced,
                fade: 1.0,
                impostor: None,
            })))
        };
        let (fine, coarse) = (capture(level as u32), capture(level as u32 + 1));
        let (width, height) = (empty.image.width as i32, empty.image.height as i32);
        // where each level draws the tree (the overlay's numbers change with the triangles)
        let covers = |image: &Capture, x: i32, y: i32| {
            x >= 0
                && y >= 0
                && x < width
                && y < height
                && !image.under_text(center_of(x as u32, y as u32))
                && image
                    .color(x as u32, y as u32)
                    .distance(empty.color(x as u32, y as u32))
                    > 0.02
        };
        let (mut tree_pixels, mut differing, mut inside) = (0, 0, 0);
        for y in 0..height {
            for x in 0..width {
                if fine.under_text(center_of(x as u32, y as u32)) {
                    continue;
                }
                let (a, b) = (covers(&fine, x, y), covers(&coarse, x, y));
                if !a && !b {
                    continue;
                }
                tree_pixels += 1;
                let (fine_color, coarse_color) = (
                    fine.color(x as u32, y as u32),
                    coarse.color(x as u32, y as u32),
                );
                if fine_color.distance(coarse_color) <= 0.1 {
                    continue;
                }
                differing += 1;
                // within a pixel of the fine level's silhouette: the shift the error allows.
                // Only the fine level's edge counts, so a coarse level drawn more than a pixel
                // away from it differs "inside" and fails
                let on_silhouette =
                    (-1..=1).any(|dy| (-1..=1).any(|dx| covers(&fine, x + dx, y + dy) != a));
                if !on_silhouette {
                    inside += 1;
                }
            }
        }
        assert!(
            tree_pixels > 20,
            "level {level}: the tree covers {tree_pixels} pixels"
        );
        let share = inside as f32 / tree_pixels as f32;
        assert!(
            share < 0.02,
            "levels {level} and {} at {distance} m: {inside} of the tree's {tree_pixels} pixels \
             differ away from its silhouette ({differing} in all)",
            level + 1
        );
        checked += 1;
    }
    assert!(checked >= 1, "only {checked} switches checked");
}

/// `[accept: acceptance_props_are_tinted_by_level]`: the overview with `--lod-tint`: the
/// pixel of a point inside each prop's main material (away from its silhouette, in front of
/// everything else) has the color of the level the selection gives it at its distance (its
/// material mixed with that level's tint, lit and fogged), nearer it than any other level's;
/// at least two levels show, and the finer ones are nearer the eye. Changed by design
/// (milestone 11): a tree beyond its impostor distance is its impostor, tinted with the
/// impostors' own color (its last level, checked as one more); one in the cross-fade's band
/// shows both and is left out.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_props_are_tinted_by_level() {
    use crate::render::terrain::{LOD_TINT_AMOUNT, lod_tint};
    use crate::scene::far_props::IMPOSTOR_TINT;
    use crate::scene::props::{FADE_SHARE, pixels_per_meter};

    let tinted = capture_setup(Setup {
        lod_tint: true,
        ..plain(ViewMode::Overview)
    });
    // the terrain tinted too: only the props differ
    let bare = capture_setup(Setup {
        lod_tint: true,
        props: false,
        ..plain(ViewMode::Overview)
    });
    let (props, kinds) = placed_props(&tinted);
    let manifest = cooked_test_region();
    let names: Vec<&str> = manifest
        .prop_kinds
        .iter()
        .map(|kind| kind.name.as_str())
        .collect();
    let probe = |kind: usize| match names[kind] {
        "rock" => Some((Vec3::new(0.0, 0.35, 0.0), 0)),
        "tree" => Some((Vec3::new(0.0, 3.6, 0.0), 1)),
        _ => None,
    };
    let viewpoint = tinted.camera.viewpoint();
    let eye = viewpoint.eye;
    let scale = pixels_per_meter(viewpoint.vertical_fov);
    let lighting = tinted.scene.lighting;
    let excluded = object_rectangles(&tinted);
    // each kind's checked distances, by level
    let mut distances = vec![vec![Vec::new(); 8]; names.len()];
    let (mut checked, mut wrong) = (0, Vec::new());
    for (index, prop) in props.iter().enumerate() {
        let Some((local, material)) = probe(prop.kind) else {
            continue;
        };
        let point = prop.model.transform_point3(local);
        let products = &kinds[prop.kind];
        // the level the selection gives it: from the eye to its sphere
        let center = (products.bounds.0 + products.bounds.1) / 2.0;
        let radius = (products.bounds.1 - products.bounds.0).length() / 2.0;
        let scale_of = prop.model.x_axis.truncate().length();
        let sphere = prop.model.transform_point3(center);
        let distance = (sphere.distance(eye) - radius * scale_of).max(0.0);
        if distance > manifest.prop_kinds[prop.kind].draw_distance - 20.0 {
            continue;
        }
        // past its mesh levels: its impostor (milestone 11)
        let impostor_level = products.level_errors.len();
        let impostor_from = manifest.prop_kinds[prop.kind].impostor_distance;
        if impostor_from.is_some_and(|from| {
            distance >= from * (1.0 - FADE_SHARE) - 2.0 && distance < from + 2.0
        }) {
            continue;
        }
        let expected = if impostor_from.is_some_and(|from| distance >= from) {
            impostor_level
        } else {
            products
                .level_errors
                .iter()
                .rposition(|&error| error * scale <= distance)
                .unwrap_or(0)
        };
        let Some(pixel) = tinted.project(point) else {
            continue;
        };
        let clear = !tinted.under_text(pixel)
            && !inside_any(&excluded, pixel)
            && !tinted
                .scene
                .ground
                .raycast(eye, point - eye, 0.0, point.distance(eye))
                .is_some_and(|hit| hit.distance < point.distance(eye) - 0.05)
            && !props.iter().enumerate().any(|(other, box_)| {
                other != index && segment_crosses_box(eye, point, box_.low, box_.high)
            })
            && [-2.0, 0.0, 2.0].iter().all(|&dx| {
                [-2.0, 0.0, 2.0].iter().all(|&dy| {
                    let around = pixel + Vec2::new(dx, dy);
                    tinted.color_at(around).distance(bare.color_at(around)) > 0.02
                })
            });
        if !clear {
            continue;
        }
        checked += 1;
        distances[prop.kind][expected].push(distance);
        // how far the pixel is from each level's range of colors (dark to lit, fogged);
        // changed by design (milestone 10): the material's color is its tint times its
        // texture's average, what a distant prop shows through its small mip levels
        let (base, _, _) = material_colors(&products.materials[material].1);
        let color = tinted.color_at(pixel);
        let gap = |level: usize| {
            let tint = if level == impostor_level {
                IMPOSTOR_TINT
            } else {
                lod_tint(level as f32)
            };
            let surface = base.lerp(tint, LOD_TINT_AMOUNT);
            let fog = |light: Vec3| {
                fogged(
                    surface * light,
                    point,
                    eye,
                    &tinted.scene.sky,
                    &tinted.scene.fog,
                    lighting.direction_to_sun,
                )
            };
            let (dark, bright) = (
                fog(lighting.ambient_ground),
                fog(lighting.ambient_sky + lighting.sun_color),
            );
            // the nearest point of the segment from dark to bright
            let along = bright - dark;
            let t = ((color - dark).dot(along) / along.length_squared()).clamp(0.0, 1.0);
            color.distance(dark + along * t)
        };
        let candidates = products.level_errors.len() + usize::from(impostor_from.is_some());
        let nearest = (0..candidates)
            .min_by(|&a, &b| gap(a).total_cmp(&gap(b)))
            .expect("levels");
        if nearest != expected {
            wrong.push(format!(
                "a {} {distance:.0} m away (pixel {pixel}, {color}) looks like level {nearest}, \
                 not {expected}",
                names[prop.kind]
            ));
        }
    }
    assert!(checked >= 20, "only {checked} props checked");
    assert!(
        wrong.is_empty(),
        "{} of {checked} props: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(8)]
    );
    // for each kind, the finer levels nearer; at least two levels in all
    let mut levels_seen = 0;
    for (kind, by_level) in distances.iter().enumerate() {
        let averages: Vec<(usize, f32)> = by_level
            .iter()
            .enumerate()
            .filter(|(_, seen)| !seen.is_empty())
            .map(|(level, seen)| (level, seen.iter().sum::<f32>() / seen.len() as f32))
            .collect();
        levels_seen += averages.len();
        assert!(
            averages.windows(2).all(|pair| pair[0].1 < pair[1].1),
            "{}: the finer levels are not nearer: {averages:?}",
            names[kind]
        );
    }
    assert!(levels_seen >= 2, "only {levels_seen} levels seen");
}

/// A prop material's colors, linear (milestone 10: its tint times its texture): the texture's
/// average, and its darkest and brightest texel by channel. A flat material's are its tint.
fn material_colors(material: &rol_cooked::CookedMaterial) -> (Vec3, Vec3, Vec3) {
    use rol_cooked::texture::srgb_byte_to_linear;

    let tint = Vec3::from(material.tint);
    let Some(key) = &material.base_color else {
        return (tint, tint, tint);
    };
    let (_, rgba) = rol_assets::textures::generated()
        .into_iter()
        .find(|(generated, _)| generated == key)
        .unwrap_or_else(|| panic!("{key} is not a generated texture"));
    let texels: Vec<Vec3> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, _]| {
            Vec3::new(
                srgb_byte_to_linear(r),
                srgb_byte_to_linear(g),
                srgb_byte_to_linear(b),
            )
        })
        .collect();
    let mean = texels.iter().sum::<Vec3>() / texels.len() as f32;
    let low = texels
        .iter()
        .fold(Vec3::INFINITY, |low, &texel| low.min(texel));
    let high = texels
        .iter()
        .fold(Vec3::NEG_INFINITY, |high, &texel| high.max(texel));
    (tint * mean, tint * low, tint * high)
}

/// `[accept: acceptance_stress_scene_reports_its_numbers]` (milestone 10, D11): the stress
/// mode renders each of its views (a few frames here, at the stress scene's resolution) and
/// reports, for every view, the CPU frame time, the GPU frame time where the GPU can time
/// passes, the triangles and draws by kind (terrain everywhere, props at the densest spot)
/// and the memory by kind; the report names the machine and the code. Changed by design
/// (milestone 12, scope item 6): the GPU time includes the shadow passes, whose own time is
/// apart; every view is measured without shadows too; the shadow casters (each cascade's terrain
/// and meshes) are a kind of their own, and the shadow maps' memory a column.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_stress_scene_reports_its_numbers() {
    use crate::app::stress::{STRESS_HEIGHT, STRESS_WIDTH, measure, stress_views};

    cooked_test_region();
    crate::app::props::tests::cooked_props();
    let views = stress_views(&cooked_root()).expect("the views are found");
    // Milestone 16 adds both character zooms to the six existing views.
    assert_eq!(views.len(), 8);
    assert_eq!(views[5].name, "combat with HUD");
    let report = measure(&views, (STRESS_WIDTH, STRESS_HEIGHT), 5, 10, "test", None)
        .expect("the acceptance tests need a GPU");
    let timestamps = crate::render::GpuContext::headless()
        .expect("a GPU")
        .device
        .features()
        .contains(wgpu::Features::TIMESTAMP_QUERY);
    assert_eq!(report.views.len(), views.len());
    for numbers in &report.views {
        let name = numbers.view.name;
        assert!(
            numbers.cpu.median > std::time::Duration::ZERO,
            "{name}: no cpu time"
        );
        assert!(
            numbers.cpu.median <= numbers.cpu.p95 && numbers.cpu.p95 <= numbers.cpu.longest,
            "{name}: {:?}",
            numbers.cpu
        );
        // An adapter may support timestamps and still return invalid pairs for a pass.
        assert_eq!(
            numbers.gpu_shadows.is_some(),
            timestamps,
            "{name}: shadow time"
        );
        for timing in [numbers.gpu, numbers.gpu_without_shadows]
            .into_iter()
            .flatten()
        {
            assert!(timestamps, "{name}: timestamps were unavailable");
            assert!((1..=10).contains(&timing.samples), "{name}: {timing:?}");
            assert!(
                timing.median <= timing.p95 && timing.p95 <= timing.longest,
                "{name}: {timing:?}"
            );
        }
        assert!(numbers.cpu_without_shadows.median > std::time::Duration::ZERO);
        assert!(
            numbers.counts.shadow_casters().triangles > 0
                && numbers.counts.shadows[2].terrain.triangles > 0,
            "{name}: no shadow casters: {:?}",
            numbers.counts.shadows
        );
        assert_eq!(numbers.memory.shadow_maps, 3 * 2048 * 2048 * 4, "{name}");
        assert!(numbers.counts.terrain.triangles > 0, "{name}: no terrain");
        assert!(numbers.counts.other.draw_calls > 0, "{name}: no sky");
        assert!(
            numbers.memory.terrain_cells > 0 && numbers.memory.terrain_horizon > 0,
            "{name}: {:?}",
            numbers.memory
        );
        assert!(
            numbers.eye.is_finite() && numbers.forward.is_normalized(),
            "{name}"
        );
    }
    for dense in &report.views[..2] {
        assert!(
            dense.counts.props.triangles > 0,
            "{}: no props",
            dense.view.name
        );
        assert!(dense.prop_kinds > 0, "{}: no prop kinds", dense.view.name);
    }
    let text = report.to_markdown();
    for heading in [
        "commit: test",
        "profile: dev",
        "adapter: ",
        "resolution: 1920 x 1080",
        "## Frame times (ms)",
        "## Draws / triangles",
        "Valid GPU timestamp samples (of 10 frames per series)",
        "## Shadow casters",
        "Without shadows",
        "## GPU memory (MiB)",
        "## Views",
    ] {
        assert!(text.contains(heading), "missing {heading:?} in\n{text}");
    }
    for numbers in &report.views {
        assert_eq!(
            text.matches(numbers.view.name).count(),
            7 + usize::from(numbers.view.crowd) + usize::from(!numbers.effects.is_empty()),
            "{text}"
        );
    }
}

/// `[accept: acceptance_props_show_their_textures]` (milestone 10): the test tree drawn alone
/// 5 m in front of the camera, looking level: its trunk shows its bark texture. The bark has
/// `BARK_BANDS` bands around the trunk, dark and light, each over two of the trunk's 16
/// faces; at a band's edge turned towards the camera, the pixel of the face on the dark side
/// shows a dark band's color and the one on the light side a light band's (each within its
/// texels' range, from the ground's ambient to fully lit, fogged), the light one clearly
/// brighter (two faces side by side are lit alike).
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_props_show_their_textures() {
    use std::f32::consts::TAU;

    use crate::app::capture::FixedProp;
    use rol_assets::textures::{BARK_BANDS, BARK_DARK, BARK_LIGHT};
    use rol_cooked::texture::srgb_byte_to_linear;

    // where on the trunk, and its radius there (the generator's 0.2 m at 0.6 m, 0.18 m at
    // 1.3 m); the probes a little inside the surface
    const HEIGHT: f32 = 1.0;
    const RADIUS: f32 = 0.19;
    const FACES: u32 = 16;
    let setup = |prop| Setup {
        pitch: Some(0.0),
        props: false,
        prop,
        ..plain(ViewMode::Character)
    };
    let empty = capture_setup(setup(None));
    let viewpoint = empty.camera.viewpoint();
    let ray = viewpoint.ray_through_pixel(Vec2::new(900.0, 420.0), empty.image_size());
    let axis = viewpoint.eye + ray * 5.0;
    let capture = capture_setup(setup(Some(FixedProp {
        kind: "tree",
        model: Mat4::from_translation(axis - Vec3::Y * HEIGHT),
        level: 0,
        fade: 1.0,
        impostor: None,
    })));
    // face k lies between the trunk's directions k and k + 1, from +z towards +x
    let normal = |k: u32| {
        let angle = (k % FACES) as f32 * TAU / FACES as f32 + TAU / FACES as f32 / 2.0;
        Vec3::new(angle.sin(), 0.0, angle.cos())
    };
    let to_eye = (viewpoint.eye - axis).with_y(0.0).normalize();
    // a band's edge lies between faces 2b + 1 and 2b + 2: the one whose two faces look most
    // towards the eye
    let edge = (0..BARK_BANDS)
        .map(|band| 2 * band + 1)
        .max_by(|&a, &b| {
            let facing = |k: u32| normal(k).dot(to_eye).min(normal(k + 1).dot(to_eye));
            facing(a).total_cmp(&facing(b))
        })
        .expect("bands");
    assert!(normal(edge).dot(to_eye) > 0.5 && normal(edge + 1).dot(to_eye) > 0.5);
    let lighting = capture.scene.lighting;
    let linear = |[r, g, b]: [u8; 3]| {
        Vec3::new(
            srgb_byte_to_linear(r),
            srgb_byte_to_linear(g),
            srgb_byte_to_linear(b),
        )
    };
    // each band's texels between its two colors (the grain mixes them)
    let (dark_low, dark_high) = (linear(BARK_DARK), linear([86, 56, 32]));
    let (light_low, light_high) = (linear([150, 104, 68]), linear(BARK_LIGHT));
    let mut seen = Vec::new();
    for face in [edge, edge + 1] {
        let point = axis + normal(face) * RADIUS * 0.85;
        let pixel = capture.project(point).expect("in view").floor() + 0.5;
        assert!(!capture.under_text(pixel), "{pixel}");
        // the band face `face` shows: band (face / 2), dark when even
        let dark = ((face % FACES) / 2).is_multiple_of(2);
        let (low, high) = if dark {
            (dark_low, dark_high)
        } else {
            (light_low, light_high)
        };
        let fog = |color: Vec3| {
            fogged(
                color,
                point,
                viewpoint.eye,
                &capture.scene.sky,
                &capture.scene.fog,
                lighting.direction_to_sun,
            )
        };
        let (lowest, highest) = (
            fog(low * lighting.ambient_ground),
            fog(high * (lighting.ambient_sky + lighting.sun_color)),
        );
        let color = capture.color_at(pixel);
        let tolerance = Vec3::splat(0.01);
        assert!(
            color.cmpge(lowest - tolerance).all() && color.cmple(highest + tolerance).all(),
            "face {face} ({}) at pixel {pixel} is {color}, not between {lowest} and {highest}",
            if dark { "dark" } else { "light" }
        );
        seen.push((dark, color));
    }
    let (dark, light) = match seen[..] {
        [(true, dark), (false, light)] | [(false, light), (true, dark)] => (dark, light),
        _ => panic!("a band's edge has a dark and a light side: {seen:?}"),
    };
    assert!(
        light.y > 2.0 * dark.y && light.x > 2.0 * dark.x,
        "the light band {light} is not clearly brighter than the dark one {dark}"
    );
}

/// Every prop material's range of colors (milestone 10): from its texels' darkest under the
/// ground's ambient light to their brightest fully lit, for a prop at most as far as `point`
/// from `eye` (a nearer prop in front of it shows less fog): from unfogged to fogged there.
fn prop_color_ranges(capture: &Capture, point: Vec3, eye: Vec3) -> Vec<(Vec3, Vec3)> {
    use crate::app::props::{CookedFiles, load_prop_kind};

    let lighting = capture.scene.lighting;
    let mut ranges = Vec::new();
    for kind in ["tree", "rock", "bush"] {
        let products = load_prop_kind(
            &CookedFiles {
                root: cooked_root(),
            },
            kind,
        )
        .expect("the kind loads");
        for (_, material) in &products.materials {
            let (_, low, high) = material_colors(material);
            let fog = |color: Vec3| {
                fogged(
                    color,
                    point,
                    eye,
                    &capture.scene.sky,
                    &capture.scene.fog,
                    lighting.direction_to_sun,
                )
            };
            let (dark, bright) = (
                low * lighting.ambient_ground,
                high * (lighting.ambient_sky + lighting.sun_color),
            );
            ranges.push((
                dark.min(fog(dark)).min(bright).min(fog(bright)),
                dark.max(fog(dark)).max(bright).max(fog(bright)),
            ));
        }
    }
    ranges
}

/// `[accept: acceptance_props_reach_beyond_the_ring]` (milestone 10): from the stress scene's
/// summit, looking across the region, the pixels of the trees of cells beyond the ring
/// (their cells never loaded), closer than where they fade, covered by a prop (they and
/// their neighbors differ from the capture without props), show a prop's colors (its
/// texels' range, lit, fogged at most as much as at the tree: a nearer prop may hide it),
/// not the terrain's: the far props draw them.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_props_reach_beyond_the_ring() {
    use crate::app::far_props::read_far_props;
    use crate::app::streaming::RING;
    use crate::app::stress::stress_views;
    use crate::scene::OrbitCamera;
    use crate::scene::camera::CHASE_MAX_DISTANCE;
    use rol_world::CellCoord;

    let manifest = cooked_test_region();
    let summit = stress_views(&cooked_root()).expect("the stress views")[2];
    let setup = |props| Setup {
        start: Some(summit.start),
        camera: Some(OrbitCamera {
            target: Vec3::ZERO,
            yaw: summit.yaw,
            pitch: summit.pitch,
            distance: summit.distance,
            max_distance: CHASE_MAX_DISTANCE,
        }),
        props,
        ..plain(ViewMode::Character)
    };
    let (with, bare) = (capture_setup(setup(true)), capture_setup(setup(false)));
    let eye = with.camera.eye();
    let far = read_far_props(&cooked_root(), REGION, manifest).expect("the far props");
    let tree = manifest
        .prop_kinds
        .iter()
        .position(|kind| kind.name == "tree")
        .expect("trees") as u16;
    let fade_start = manifest.prop_kinds[usize::from(tree)]
        .far_distance
        .expect("trees reach far")
        * 0.9;
    let grid = manifest.grid();
    let (mut checked, mut wrong) = (0, Vec::new());
    for cell in &far.cells {
        let coord = CellCoord::new(cell.x, cell.z);
        // beyond the ring: never loaded from the summit
        if grid.distance_to(summit.start, coord) <= RING.unload_radius {
            continue;
        }
        let corner = grid.corner(coord);
        for prop in cell.props.iter().filter(|prop| prop.kind == tree) {
            // the crown's middle
            let point = Vec3::new(
                corner.x + prop.position[0],
                prop.position[1] + 3.6 * prop.scale,
                corner.y + prop.position[2],
            );
            if point.distance(eye) > fade_start {
                continue;
            }
            let Some(pixel) = with.project(point) else {
                continue;
            };
            let pixel = pixel.floor() + 0.5;
            if with.under_text(pixel) {
                continue;
            }
            let covered = [-1.0, 0.0, 1.0].iter().all(|&dx| {
                [-1.0, 0.0, 1.0].iter().all(|&dy| {
                    let around = pixel + Vec2::new(dx, dy);
                    with.color_at(around).distance(bare.color_at(around)) > 0.02
                })
            });
            if !covered {
                continue;
            }
            checked += 1;
            let color = with.color_at(pixel);
            let tolerance = Vec3::splat(0.02);
            let a_prop = prop_color_ranges(&with, point, eye)
                .iter()
                .any(|&(dark, bright)| {
                    color.cmpge(dark.min(bright) - tolerance).all()
                        && color.cmple(dark.max(bright) + tolerance).all()
                });
            if !a_prop {
                wrong.push(format!(
                    "a tree {:.0} m away at {pixel} shows {color}, no prop's colors",
                    point.distance(eye)
                ));
            }
        }
    }
    assert!(checked >= 10, "only {checked} far trees checked");
    assert!(
        wrong.is_empty(),
        "{} of {checked}: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(8)]
    );
}

/// `[accept: acceptance_trees_do_not_pop_at_the_ring_edge]` (milestone 10): the same camera
/// looks at a tree about 520 m away, its cell loaded (the character at the camera: the
/// near path draws it, at its own level) and then unloaded (the character 2 km away: the far
/// props draw it, at its cell's level). The tree covers nearly the same pixels (its
/// pixels, where each capture differs from the same capture without props, overlap by at
/// least 70%) and its common pixels differ on average by under a level switch's error.
/// Changed by design (milestone 11): the tree is its impostor on both paths; its pixels are
/// looked for within its bounding sphere's projection (a fifth more), since the near path also
/// draws the bushes the far props never do, and their leaf cards reach further than milestone
/// 10's lumps (one in front of the tree came into the old window).
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_trees_do_not_pop_at_the_ring_edge() {
    use crate::app::far_props::read_far_props;
    use crate::app::streaming::RING;
    use crate::scene::OrbitCamera;
    use crate::scene::character::SPAWN;
    use crate::scene::props::pixels_per_meter;
    use rol_world::CellCoord;

    let manifest = cooked_test_region();
    let far = read_far_props(&cooked_root(), REGION, manifest).expect("the far props");
    let tree = manifest
        .prop_kinds
        .iter()
        .position(|kind| kind.name == "tree")
        .expect("trees") as u16;
    let grid = manifest.grid();
    // looking at a crown from above the spawn, a little down
    let camera_at = |crown: Vec3| {
        let towards_spawn = (SPAWN - Vec2::new(crown.x, crown.z)).normalize();
        OrbitCamera {
            target: crown,
            yaw: towards_spawn.x.atan2(towards_spawn.y),
            pitch: 0.04,
            distance: Vec2::new(crown.x, crown.z).distance(SPAWN),
            max_distance: 1000.0,
        }
    };
    // a tree 500 to 540 m from the spawn whose cell the spawn's ring loads, the first found
    let (crown, cell) = far
        .cells
        .iter()
        .flat_map(|cell| {
            let coord = CellCoord::new(cell.x, cell.z);
            let corner = grid.corner(coord);
            cell.props
                .iter()
                .filter(|prop| prop.kind == tree)
                .map(move |prop| {
                    let crown = Vec3::new(
                        corner.x + prop.position[0],
                        prop.position[1] + 3.0 * prop.scale,
                        corner.y + prop.position[2],
                    );
                    (crown, coord)
                })
        })
        .find(|&(crown, coord)| {
            let away = Vec2::new(crown.x, crown.z).distance(SPAWN);
            // changed by design (milestone 11): one the camera sees, no hill in between (the
            // first found before was behind one, and the test measured other props)
            let eye = camera_at(crown).eye();
            let length = crown.distance(eye);
            let seen = horizon_ground()
                .raycast(eye, crown - eye, 0.0, length)
                .is_none_or(|hit| hit.distance > length - 3.0);
            (500.0..540.0).contains(&away)
                && grid.distance_to(SPAWN, coord) <= RING.load_radius - 20.0
                && seen
        })
        .expect("a tree at the ring's edge");
    let distance = Vec2::new(crown.x, crown.z).distance(SPAWN);
    let camera = camera_at(crown);
    let towards_spawn = (SPAWN - Vec2::new(crown.x, crown.z)).normalize();
    let setup = |start, props| Setup {
        start: Some(start),
        camera: Some(camera),
        props,
        ..plain(ViewMode::Main)
    };
    // the character 2 km away on the other side: the tree's cell unloaded
    let away = SPAWN - towards_spawn * 2000.0;
    assert!(grid.distance_to(away, cell) > RING.unload_radius);
    let loaded = (
        capture_setup(setup(SPAWN, true)),
        capture_setup(setup(SPAWN, false)),
    );
    let unloaded = (
        capture_setup(setup(away, true)),
        capture_setup(setup(away, false)),
    );
    let center = loaded.0.project(crown).expect("the tree in view");
    assert!(!loaded.0.under_text(center), "{center}");
    // the tree's sphere (its radius at the largest scale, 1.2) seen from the camera, a fifth more
    let (low, high) = crate::app::props::load_prop_kind(
        &crate::app::props::CookedFiles {
            root: cooked_root(),
        },
        "tree",
    )
    .expect("the tree loads")
    .bounds;
    let radius = (high - low).length() / 2.0;
    let reach = 1.2 * radius * 1.2 * pixels_per_meter(camera.viewpoint().vertical_fov) / distance;
    let reach = reach.max(6.0) as i32;
    let tree_pixels = |(with, bare): &(Capture, Capture)| {
        let mut pixels = std::collections::BTreeSet::new();
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                if dx * dx + dy * dy > reach * reach {
                    continue;
                }
                let pixel = center + Vec2::new(dx as f32, dy as f32);
                if let Some((x, y)) = with.pixel_at(pixel)
                    && with.color(x, y).distance(bare.color(x, y)) > 0.03
                {
                    pixels.insert((x, y));
                }
            }
        }
        pixels
    };
    let (near, far_drawn) = (tree_pixels(&loaded), tree_pixels(&unloaded));
    assert!(near.len() >= 15, "the tree covers {} pixels", near.len());
    let common: Vec<_> = near.intersection(&far_drawn).copied().collect();
    let union = near.union(&far_drawn).count();
    assert!(
        common.len() as f32 >= 0.7 * union as f32,
        "near {} pixels, far {}, in common {}",
        near.len(),
        far_drawn.len(),
        common.len()
    );
    let difference: f32 = common
        .iter()
        .map(|&(x, y)| loaded.0.color(x, y).distance(unloaded.0.color(x, y)))
        .sum::<f32>()
        / common.len() as f32;
    assert!(
        difference < 0.05,
        "the tree's pixels differ by {difference} on average"
    );
}

/// Compares a fade's captures over the pixels within `reach` of `center` that the whole
/// surface fully covers (they and their neighbors differ from `bare`, the capture without it),
/// away from edges in the surface or behind it:
/// the half faded one shows the average of the whole one and `bare` (half of each pixel's
/// samples, complementary over a 2 x 2 block) and the faded out one only `bare`. Returns how
/// many pixels it compared and what it found wrong.
fn compare_fade(
    [whole, half, none, bare]: [&Capture; 4],
    three_quarters: Option<&Capture>,
    center: Vec2,
    reach: (i32, i32),
) -> (usize, Vec<String>) {
    let (mut covered, mut wrong) = (0, Vec::new());
    for dy in -reach.1..=reach.1 {
        for dx in -reach.0..=reach.0 {
            let pixel = center + Vec2::new(dx as f32, dy as f32);
            let Some((x, y)) = whole.pixel_at(pixel) else {
                continue;
            };
            if whole.under_text(pixel) {
                continue;
            }
            // the fade shows nothing of it
            let gone = none.color(x, y).distance(bare.color(x, y));
            if gone > 0.01 {
                wrong.push(format!(
                    "{x}, {y}: faded out, still {gone} from the background"
                ));
            }
            // fully covered: it and its neighbors differ from the background; and away from
            // edges, in the surface or behind it (its neighbors' colors close to its own in
            // both): there a pixel's samples see two surfaces, and the half its fade keeps
            // need not be half of each
            let neighbors = [(-1, 0), (1, 0), (0, -1), (0, 1)]
                .map(|(ox, oy)| ((x as i32 + ox) as u32, (y as i32 + oy) as u32));
            let full = whole.color(x, y).distance(bare.color(x, y)) > 0.05
                && neighbors.iter().all(|&(nx, ny)| {
                    whole.color(nx, ny).distance(bare.color(nx, ny)) > 0.05
                        && whole.color(nx, ny).distance(whole.color(x, y)) < 0.05
                        && bare.color(nx, ny).distance(bare.color(x, y)) < 0.05
                });
            // milestone 11: a porous surface (an impostor's crown) covers a pixel's samples only
            // in part even where its neighbors look even; one fully covered shows three
            // quarters of the way to the surface at three quarters of its fade
            let full = full
                && three_quarters.is_none_or(|quarters| {
                    let expected = bare.color(x, y) + (whole.color(x, y) - bare.color(x, y)) * 0.75;
                    quarters.color(x, y).distance(expected) < 0.02
                });
            if !full {
                continue;
            }
            covered += 1;
            let expected = (whole.color(x, y) + bare.color(x, y)) / 2.0;
            let found = half.color(x, y);
            if found.distance(expected) > 0.03 {
                wrong.push(format!("{x}, {y}: half faded {found}, not {expected}"));
            }
        }
    }
    (covered, wrong)
}

/// `[accept: acceptance_far_props_fade_at_their_end]` (milestone 10, D16 (b)): a prop
/// covering all, half and none of each pixel (its fade at the start, the middle and the end
/// of its band), on both paths: a bush drawn alone (the near path's copies) and a tree of a
/// cell not loaded (the far props, the character 2 km away), its kind's far distance set so
/// that the tree, 30 m from the camera, is at each point of its band. Over the pixels it
/// fully covers, the half one shows the average of the whole prop and the background, and the
/// faded out one shows only the background (`compare_fade`).
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_far_props_fade_at_their_end() {
    use crate::app::capture::FixedProp;

    // the near path: a bush drawn alone. Changed by design (milestone 12, scope item 7):
    // without shadows, the subject being the fade: a fading bush casts fully until its end
    // (D5 (1)), so its shadow on the ground behind it would be in the half faded capture and
    // not in the bare one
    let setup = |prop| Setup {
        pitch: Some(0.0),
        props: false,
        shadows: false,
        prop,
        ..plain(ViewMode::Character)
    };
    let bare = capture_setup(setup(None));
    let viewpoint = bare.camera.viewpoint();
    let ray = viewpoint.ray_through_pixel(Vec2::new(900.0, 480.0), bare.image_size());
    let at = viewpoint.eye + ray * 4.0 - Vec3::Y * 0.4;
    let bush = |fade| {
        capture_setup(setup(Some(FixedProp {
            kind: "bush",
            model: Mat4::from_translation(at),
            level: 0,
            fade,
            impostor: None,
        })))
    };
    let (whole, half, none) = (bush(1.0), bush(0.5), bush(0.0));
    let center = whole.project(at + Vec3::Y * 0.35).expect("in view");
    let (covered, wrong) = compare_fade([&whole, &half, &none, &bare], None, center, (40, 30));
    assert!(covered >= 200, "only {covered} pixels covered by the bush");
    assert!(
        wrong.is_empty(),
        "the bush: {} wrong: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(8)]
    );

    // the far path: a tree of a cell not loaded
    let (tree, setup) = far_tree_in_the_open();
    let at_band = |far| capture_setup(setup(true, Some(far)));
    let bare = capture_setup(setup(false, None));
    // the band of a far distance F runs from 0.9 F to F (FADE_SHARE)
    let (whole, half, none) = (
        at_band(tree.distance / 0.85),
        at_band(tree.distance / 0.95),
        at_band(tree.distance * 0.98),
    );
    // changed by design (milestone 11): the far tree is its impostor, its crown porous; three
    // quarters of its fade tell the pixels it covers whole
    let three_quarters = at_band(tree.distance / 0.925);
    let center = whole.project(tree.sphere).expect("the tree in view");
    let (covered, wrong) = compare_fade(
        [&whole, &half, &none, &bare],
        Some(&three_quarters),
        center,
        (90, 120),
    );
    assert!(covered >= 200, "only {covered} pixels covered by the tree");
    assert!(
        wrong.is_empty(),
        "the far tree: {} wrong: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(8)]
    );
}

/// A far tree seen 30 m away with no other far prop near the camera: its sphere's center and
/// its distance from the eye as the far path measures it (to its sphere), and the setup that
/// shows it from the Main view, the character 2 km away (its cell not loaded), with props or
/// not and a far distance.
struct FarTree {
    sphere: Vec3,
    distance: f32,
}

fn far_tree_in_the_open() -> (FarTree, impl Fn(bool, Option<f32>) -> Setup) {
    use crate::app::far_props::read_far_props;
    use crate::app::props::{CookedFiles, load_prop_kind};
    use crate::app::streaming::RING;
    use crate::scene::OrbitCamera;
    use rol_world::CellCoord;

    const DISTANCE: f32 = 30.0;
    const PITCH: f32 = 0.3;
    let manifest = cooked_test_region();
    let grid = manifest.grid();
    let far = read_far_props(&cooked_root(), REGION, manifest).expect("the far props");
    let kind = manifest
        .prop_kinds
        .iter()
        .position(|kind| kind.name == "tree")
        .expect("trees") as u16;
    let (low, high) = load_prop_kind(
        &CookedFiles {
            root: cooked_root(),
        },
        "tree",
    )
    .expect("the tree loads")
    .bounds;
    // the far path's sphere: around the mesh's box (`PropKindDrawn::sphere`)
    let (center, radius) = ((low + high) / 2.0, (high - low).length() / 2.0);
    let world = |cell: &rol_cooked::far_props::FarCell, prop: &rol_cooked::far_props::FarProp| {
        let corner = grid.corner(CellCoord::new(cell.x, cell.z));
        Vec3::new(
            corner.x + prop.position[0],
            prop.position[1],
            corner.y + prop.position[2],
        )
    };
    let everything: Vec<Vec3> = far
        .cells
        .iter()
        .flat_map(|cell| cell.props.iter().map(move |prop| world(cell, prop)))
        .collect();
    let (sphere, scale, coord, camera) = far
        .cells
        .iter()
        .flat_map(|cell| {
            cell.props
                .iter()
                .filter(|prop| prop.kind == kind)
                .map(move |prop| (cell, prop))
        })
        .flat_map(|(cell, prop)| {
            let sphere =
                world(cell, prop) + glam::Quat::from_rotation_y(prop.yaw) * (center * prop.scale);
            (0..8).map(move |turn| {
                let camera = OrbitCamera {
                    target: sphere,
                    yaw: turn as f32 * std::f32::consts::FRAC_PI_4,
                    pitch: PITCH,
                    distance: DISTANCE,
                    max_distance: 1000.0,
                };
                (sphere, prop.scale, CellCoord::new(cell.x, cell.z), camera)
            })
        })
        .find(|&(sphere, _, _, camera)| {
            // the only far prop within 60 m of the camera, in the region's middle
            let eye = camera.eye();
            let alone = everything
                .iter()
                .filter(|&&other| other.distance(eye) < 60.0)
                .count()
                == 1;
            alone && sphere.x.abs() < 1500.0 && sphere.z.abs() < 1500.0
        })
        .expect("a far tree in the open");
    let eye = camera.eye();
    let distance = sphere.distance(eye) - radius * scale;
    // 2 km away along x, inside the region: the tree's cell not loaded
    let away = Vec2::new(sphere.x - 2000.0_f32.copysign(sphere.x), sphere.z);
    assert!(grid.distance_to(away, coord) > RING.unload_radius);
    let setup = move |props, far_distance| Setup {
        start: Some(away),
        camera: Some(camera),
        props,
        far_distance,
        ..plain(ViewMode::Main)
    };
    (FarTree { sphere, distance }, setup)
}

// Milestone 11 (docs/milestones/11-alpha-tested-foliage-impostors.md).

/// Where the foliage tests' leaf card stands: high above the flat area (its center 30 m up),
/// facing +z, so a camera below it looking up sees only the sky around it, a background that
/// is blue where the leaves are green.
const FOLIAGE_CARD_CENTER: Vec3 = Vec3::new(0.0, 30.0, 0.0);
/// The foliage tests' camera looks up at the card from this pitch.
const FOLIAGE_PITCH: f32 = -0.45;

/// The leaf card standing with its center at [`FOLIAGE_CARD_CENTER`], facing +z.
fn foliage_card_model() -> Mat4 {
    use crate::scene::LEAF_CARD_SIZE;
    Mat4::from_translation(FOLIAGE_CARD_CENTER - Vec3::Y * (LEAF_CARD_SIZE / 2.0))
}

/// A capture of the leaf card from `distance` meters in front of and below it, the region's
/// props left out; with `present: false` the card is buried far under the ground, to give
/// the background alone.
fn foliage_capture(distance: f32, present: bool) -> Capture {
    use crate::scene::OrbitCamera;
    let model = if present {
        foliage_card_model()
    } else {
        Mat4::from_translation(Vec3::new(0.0, -500.0, 0.0))
    };
    capture_setup(Setup {
        props: false,
        camera: Some(OrbitCamera {
            target: FOLIAGE_CARD_CENTER,
            yaw: 0.0,
            pitch: FOLIAGE_PITCH,
            distance,
            max_distance: 1000.0,
        }),
        leaf_card: Some(model),
        ..plain(ViewMode::Main)
    })
}

/// The leaf texture as cooked (level 0 decoded back from BC7), linear RGB and alpha, with
/// its side: what the card samples up close.
fn cooked_leaves() -> (u32, Vec<[f32; 4]>) {
    use crate::scene::LEAVES_TEXTURE;
    use rol_cooked::keys::{cooked_texture_key, resolve};
    let path = resolve(&cooked_root(), &cooked_texture_key(LEAVES_TEXTURE)).expect("a key");
    let bytes = std::fs::read(&path).expect("the leaf texture is cooked");
    let texture = rol_cooked::texture::CookedTexture::decode(&bytes)
        .expect("a cooked texture")
        .layer(0);
    let side = texture.width;
    let texels = rol_assets::texture_cook::decompress_bc7(&texture.levels[0], side, side)
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, a]| {
            let color = srgb_color_to_linear([r, g, b]);
            [color.x, color.y, color.z, f32::from(a) / 255.0]
        })
        .collect();
    (side, texels)
}

/// The texture at `uv` with bilinear filtering and repeat addressing (the sampler's level 0).
fn sample_bilinear(side: u32, texels: &[[f32; 4]], uv: Vec2) -> [f32; 4] {
    let at = uv * side as f32 - 0.5;
    let (x0, y0) = (at.x.floor(), at.y.floor());
    let (fx, fy) = (at.x - x0, at.y - y0);
    let texel = |x: f32, y: f32| {
        let wrap = |value: f32| (value as i64).rem_euclid(i64::from(side)) as usize;
        texels[wrap(y) * side as usize + wrap(x)]
    };
    let mut result = [0.0; 4];
    for (channel, value) in result.iter_mut().enumerate() {
        let top = texel(x0, y0)[channel] * (1.0 - fx) + texel(x0 + 1.0, y0)[channel] * fx;
        let bottom =
            texel(x0, y0 + 1.0)[channel] * (1.0 - fx) + texel(x0 + 1.0, y0 + 1.0)[channel] * fx;
        *value = top * (1.0 - fy) + bottom * fy;
    }
    result
}

/// Where the ray through `pixel` meets the foliage card's plane, as the card's texture
/// coordinates (inside the card for both in 0..1).
fn foliage_card_uv(capture: &Capture, pixel: Vec2) -> Vec2 {
    use crate::scene::LEAF_CARD_SIZE;
    let viewpoint = capture.camera.viewpoint();
    let direction = viewpoint.ray_through_pixel(pixel, capture.image_size());
    let along = (FOLIAGE_CARD_CENTER.z - viewpoint.eye.z) / direction.z;
    let point = viewpoint.eye + direction * along - FOLIAGE_CARD_CENTER;
    Vec2::new(
        point.x / LEAF_CARD_SIZE + 0.5,
        0.5 - point.y / LEAF_CARD_SIZE,
    )
}

/// The pixels whose centers lie on the foliage card, `inset` (in texture coordinates) away
/// from its edges, not under the debug text.
fn foliage_card_pixels(capture: &Capture, inset: f32) -> Vec<(u32, u32)> {
    use crate::scene::LEAF_CARD_SIZE;
    let half = LEAF_CARD_SIZE / 2.0;
    let corners: Vec<Vec2> = [(-half, -half), (half, -half), (-half, half), (half, half)]
        .iter()
        .map(|&(x, y)| {
            capture
                .project(FOLIAGE_CARD_CENTER + Vec3::new(x, y, 0.0))
                .expect("the card's corners in view")
        })
        .collect();
    let low = corners.iter().fold(Vec2::INFINITY, |a, &b| a.min(b)).ceil();
    let high = corners
        .iter()
        .fold(Vec2::NEG_INFINITY, |a, &b| a.max(b))
        .floor();
    let mut pixels = Vec::new();
    for y in low.y as u32..high.y as u32 {
        for x in low.x as u32..high.x as u32 {
            let pixel = center_of(x, y);
            let uv = foliage_card_uv(capture, pixel);
            let inside =
                uv.cmpge(Vec2::splat(inset)).all() && uv.cmple(Vec2::splat(1.0 - inset)).all();
            if inside && !capture.under_text(pixel) {
                pixels.push((x, y));
            }
        }
    }
    pixels
}

/// `[accept: acceptance_foliage_is_cut_by_its_alpha]` (milestone 11, D1 (a'1)): the leaf card
/// drawn alone up close, against the sky. Where the texture's alpha is 0 all around a pixel,
/// the pixel shows the background exactly (the capture without the card); where it is 1 all
/// around, the leaf's lit color; and of the pixels the cut crosses (alpha at the cutoff
/// somewhere inside the pixel), at least half show an in-between share of the leaf over the
/// background, the soft edge MSAA gives a triangle's edge (a plain alpha
/// test would show all or nothing of each pixel there).
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_foliage_is_cut_by_its_alpha() {
    const DISTANCE: f32 = 2.6;
    let (card, bare) = (
        foliage_capture(DISTANCE, true),
        foliage_capture(DISTANCE, false),
    );
    let (side, texels) = cooked_leaves();
    let lighting = card.scene.lighting;
    let (mut clear, mut leaf, mut edge, mut in_between) = (0, 0, 0, 0);
    let mut wrong = Vec::new();
    for (x, y) in foliage_card_pixels(&card, 0.01) {
        let pixel = center_of(x, y);
        // the texture's alpha at the pixel and its 8 neighbors
        let alphas: Vec<f32> = (-1..=1)
            .flat_map(|dy| (-1..=1).map(move |dx| Vec2::new(dx as f32, dy as f32)))
            .map(|offset| sample_bilinear(side, &texels, foliage_card_uv(&card, pixel + offset))[3])
            .collect();
        let [r, g, b, _] = sample_bilinear(side, &texels, foliage_card_uv(&card, pixel));
        let surface = lit(Vec3::new(r, g, b), Vec3::Z, &lighting);
        let (found, background) = (card.color(x, y), bare.color(x, y));
        if alphas.iter().all(|&alpha| alpha <= 0.02) {
            clear += 1;
            if found.distance(background) > 0.01 {
                wrong.push(format!(
                    "{x}, {y}: transparent, {found} not the background {background}"
                ));
            }
        } else if alphas.iter().all(|&alpha| alpha >= 0.98) {
            leaf += 1;
            if found.distance(surface) > 0.05 {
                wrong.push(format!("{x}, {y}: opaque, {found} not the leaf {surface}"));
            }
        } else if surface.distance(background) > 0.2 {
            // the cut (alpha at the cutoff) crosses the pixel: its corners lie on both sides
            let corners: Vec<f32> = [(-0.5, -0.5), (0.5, -0.5), (-0.5, 0.5), (0.5, 0.5)]
                .iter()
                .map(|&(dx, dy)| {
                    let uv = foliage_card_uv(&card, pixel + Vec2::new(dx, dy));
                    sample_bilinear(side, &texels, uv)[3]
                })
                .collect();
            let cutoff = crate::scene::LEAF_CARD_CUTOFF;
            let crossed = corners.iter().any(|&alpha| alpha < cutoff)
                && corners.iter().any(|&alpha| alpha > cutoff);
            if !crossed {
                continue;
            }
            edge += 1;
            // the share of the leaf over the background the pixel shows
            let share = (found - background).dot(surface - background)
                / (surface - background).length_squared();
            if !(-0.15..=1.15).contains(&share) {
                wrong.push(format!(
                    "{x}, {y}: on an edge, {found} is no mix of {surface} and {background}"
                ));
            }
            if (0.1..0.9).contains(&share) {
                in_between += 1;
            }
        }
    }
    assert!(
        clear >= 5000 && leaf >= 5000 && edge >= 300,
        "{clear} transparent, {leaf} opaque, {edge} edge pixels"
    );
    assert!(
        wrong.is_empty(),
        "{} wrong: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(8)]
    );
    assert!(
        in_between * 2 >= edge,
        "only {in_between} of {edge} pixels the cut crosses show an in-between share"
    );
}

/// How much of the foliage card's projected rectangle shows a leaf: over its pixels, the
/// share of the leaf over the sky each shows, measured on the blue channel (the sky's is
/// many times the leaves'), summed and divided by the pixels.
fn foliage_card_coverage(card: &Capture, bare: &Capture, leaf_blue: f32) -> f32 {
    let pixels = foliage_card_pixels(card, 0.0);
    let sum: f32 = pixels
        .iter()
        .map(|&(x, y)| {
            let (found, background) = (card.color(x, y).z, bare.color(x, y).z);
            (background - found) / (background - leaf_blue)
        })
        .sum();
    sum / pixels.len() as f32
}

/// `[accept: acceptance_foliage_keeps_its_coverage_far_away]` (milestone 11, scope item 2): the
/// leaf card against the sky at 2.6 m and at eight times that, where it samples a mip level
/// 3 levels down: it covers the same share of its rectangle within 4 points, and about the
/// texture's own coverage: its leaves do not thin out with distance.
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_foliage_keeps_its_coverage_far_away() {
    const NEAR: f32 = 2.6;
    let (side, texels) = cooked_leaves();
    let lighting = Scene::default().lighting;
    // the leaves' lit blue, averaged over their drawn texels
    let drawn: Vec<&[f32; 4]> = texels.iter().filter(|texel| texel[3] >= 0.5).collect();
    let leaf_blue = drawn
        .iter()
        .map(|&&[r, g, b, _]| lit(Vec3::new(r, g, b), Vec3::Z, &lighting).z)
        .sum::<f32>()
        / drawn.len() as f32;
    let texture_coverage = drawn.len() as f32 / (side * side) as f32;
    let coverage = |distance: f32| {
        foliage_card_coverage(
            &foliage_capture(distance, true),
            &foliage_capture(distance, false),
            leaf_blue,
        )
    };
    let (near, far) = (coverage(NEAR), coverage(NEAR * 8.0));
    assert!(
        (near - texture_coverage).abs() <= 0.04,
        "near: {near} covered, the texture {texture_coverage}"
    );
    assert!(
        (far - near).abs() <= 0.04,
        "far: {far} covered, near {near}: the leaves thin out"
    );
}

/// Where the impostor tests' tree stands: on the flat area around the origin, away from the
/// test objects (the camera looks at it from the far side, the objects behind it).
const IMPOSTOR_TREE_AT: Vec3 = Vec3::new(12.0, 0.0, -10.0);

/// A capture of the tree alone at [`IMPOSTOR_TREE_AT`], seen from `distance` meters at `pitch`
/// (radians), the region's props left out: as its mesh (`impostor: None`), or a cross-fade at
/// an amount (`Some(0.0)`: the impostor alone); `tree: false` for the background alone.
/// Changed by design (milestone 12, scope item 7): without shadows, the subject being the bake:
/// at 50 m the mesh's crown shadows itself and its shadow falls behind it, while the impostor
/// neither casts nor receives (D1 (b)).
fn impostor_capture(distance: f32, pitch: f32, tree: bool, impostor: Option<f32>) -> Capture {
    use crate::app::capture::FixedProp;
    use crate::scene::OrbitCamera;
    // the tree's sphere center is about 2.3 m up
    let target = IMPOSTOR_TREE_AT + Vec3::Y * 2.3;
    let away = Vec2::new(IMPOSTOR_TREE_AT.x, IMPOSTOR_TREE_AT.z).normalize();
    capture_setup(Setup {
        props: false,
        shadows: false,
        camera: Some(OrbitCamera {
            target,
            yaw: away.x.atan2(away.y),
            pitch,
            distance,
            max_distance: 1000.0,
        }),
        prop: tree.then_some(FixedProp {
            kind: "tree",
            model: crate::scene::props::prop_model(IMPOSTOR_TREE_AT, 0.4, 1.0),
            level: 0,
            fade: 1.0,
            impostor,
        }),
        ..plain(ViewMode::Main)
    })
}

/// The pixels where `capture` differs from `bare` (the tree's), not under the text.
fn silhouette(capture: &Capture, bare: &Capture) -> Vec<(u32, u32)> {
    let mut pixels = Vec::new();
    for y in 0..capture.image.height {
        for x in 0..capture.image.width {
            if !capture.under_text(center_of(x, y))
                && capture.color(x, y).distance(bare.color(x, y)) > 0.03
            {
                pixels.push((x, y));
            }
        }
    }
    pixels
}

/// `[accept: acceptance_impostor_matches_its_tree]` (milestone 11, D5, D6, D7): the tree drawn
/// as its mesh and as its impostor, at 50 m (about 87 pixels tall, the impostor forced by the
/// cross-fade's amount) and at the impostor distance (200 m), level and from a summit's
/// elevation: their silhouettes differ in under a stated share of their pixels, and their mean
/// colors, over the pixels either covers, by under a stated amount. Changed by design (the
/// leaf cards, D9 (b)): the thresholds fixed on the opaque crown are fixed again on the porous
/// one, and the mean is taken over the union of both silhouettes (over each one's own, the
/// impostor's softer fringe, mostly background, would count twice: in its size and its color).
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_impostor_matches_its_tree() {
    let mut wrong = Vec::new();
    for (distance, pitch) in [(50.0, 0.05), (50.0, 0.6), (200.0, 0.05), (200.0, 0.6)] {
        let bare = impostor_capture(distance, pitch, false, None);
        let mesh = impostor_capture(distance, pitch, true, None);
        let impostor = impostor_capture(distance, pitch, true, Some(0.0));
        let mesh_set: std::collections::BTreeSet<_> =
            silhouette(&mesh, &bare).into_iter().collect();
        let impostor_set: std::collections::BTreeSet<_> =
            silhouette(&impostor, &bare).into_iter().collect();
        let differ = mesh_set.symmetric_difference(&impostor_set).count();
        let union: Vec<(u32, u32)> = mesh_set.union(&impostor_set).copied().collect();
        let mean = |capture: &Capture| {
            union
                .iter()
                .map(|&(x, y)| capture.color(x, y))
                .sum::<Vec3>()
                / union.len() as f32
        };
        let (mesh_mean, impostor_mean) = (mean(&mesh), mean(&impostor));
        let shares = (
            differ as f32 / union.len() as f32,
            mesh_mean.distance(impostor_mean),
        );
        let (silhouette_limit, color_limit) = if distance < 100.0 {
            (SILHOUETTE_DIFFERENCE_NEAR, MEAN_COLOR_DIFFERENCE_NEAR)
        } else {
            (SILHOUETTE_DIFFERENCE, MEAN_COLOR_DIFFERENCE)
        };
        if mesh_set.len() < 100 || shares.0 > silhouette_limit || shares.1 > color_limit {
            wrong.push(format!(
                "{distance} m at a pitch of {pitch}: {} mesh pixels, {} impostor pixels, \
                 {differ} of {} differ, mean colors {mesh_mean} and {impostor_mean}",
                mesh_set.len(),
                impostor_set.len(),
                union.len(),
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// How much the tree's silhouettes as its mesh and as its impostor may differ at the impostor
/// distance (200 m), a share of their union: 35%, measured with the leaf cards (22% level, 32%
/// from above, where the tree is about 25 pixels tall: the impostor's edge is softer and, from
/// above, blends frames 30 degrees apart, a wider union; more frames are the next step if the
/// switch shows, D5's expert view). On the opaque crown it was 10% (8.3, 4.3%).
const SILHOUETTE_DIFFERENCE: f32 = 0.35;
/// How far their mean colors over the union may be at 200 m (linear RGB): 0.08, measured with
/// the leaf cards (0.060, 0.069: the impostor covers 14% and 23% more than the mesh, whose
/// distant cards read the leaf texture's smallest levels). On the opaque crown it was 0.04 over
/// each one's own silhouette.
const MEAN_COLOR_DIFFERENCE: f32 = 0.08;
/// The same at 50 m, the impostor forced (review of PR #24: the nearer comparison is the
/// telling one, so it has its own, tighter limits): 25% and 0.03, measured with the leaf cards
/// (silhouettes 18% level and 22% from above, mean colors 0.012 and 0.009).
const SILHOUETTE_DIFFERENCE_NEAR: f32 = 0.25;
const MEAN_COLOR_DIFFERENCE_NEAR: f32 = 0.03;

/// `[accept: acceptance_cross_fade_leaves_no_holes]` (milestone 11, D7 (ii)): the tree 50 m
/// away drawn with the cross-fade's amount forced to 0, 0.5 and 1: over the pixels that both
/// its mesh alone and its impostor alone fully cover (them and their neighbors, with even
/// colors), the cross-faded tree shows a mix of the two and no background: every sample is
/// offered to the mesh or to the impostor (complementary masks of one number).
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_cross_fade_leaves_no_holes() {
    const DISTANCE: f32 = 50.0;
    const PITCH: f32 = 0.05;
    let bare = impostor_capture(DISTANCE, PITCH, false, None);
    let mesh = impostor_capture(DISTANCE, PITCH, true, None);
    let impostor = impostor_capture(DISTANCE, PITCH, true, Some(0.0));
    let full = |capture: &Capture, x: u32, y: u32| {
        let color = capture.color(x, y);
        [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)]
            .iter()
            .all(|&(dx, dy)| {
                let (nx, ny) = ((x as i32 + dx) as u32, (y as i32 + dy) as u32);
                capture.color(nx, ny).distance(bare.color(nx, ny)) > 0.05
                    && capture.color(nx, ny).distance(color) < 0.05
            })
    };
    let covered: Vec<(u32, u32)> = silhouette(&mesh, &bare)
        .into_iter()
        .filter(|&(x, y)| full(&mesh, x, y) && full(&impostor, x, y))
        .collect();
    assert!(
        covered.len() >= 300,
        "only {} pixels fully covered by both",
        covered.len()
    );
    let mut wrong = Vec::new();
    for amount in [0.0, 0.5, 1.0] {
        let faded = impostor_capture(DISTANCE, PITCH, true, Some(amount));
        for &(x, y) in &covered {
            // the distance from the found color to the segment between the mesh's and the
            // impostor's: a sample left to the background would pull it towards the background
            let (a, b, found) = (mesh.color(x, y), impostor.color(x, y), faded.color(x, y));
            let along = (found - a).dot(b - a) / (b - a).length_squared().max(1e-9);
            let nearest = a + (b - a) * along.clamp(0.0, 1.0);
            let off = found.distance(nearest);
            if off > CROSS_FADE_OFF {
                wrong.push(format!(
                    "{amount}: {x}, {y}: {found}, not between {a} and {b} (background {})",
                    bare.color(x, y)
                ));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(8)]
    );
}

/// How far a cross-faded pixel's color may be from the segment between the mesh's and the
/// impostor's (linear RGB): 0.03, measured (0.009 at most over about 2 200 pixels; a quarter
/// of a pixel's samples left to the background would move it by about a quarter of the
/// background's distance, many times more).
const CROSS_FADE_OFF: f32 = 0.03;

/// A capture of the leaf card high up against the sky, turned `turn` radians from facing the
/// sun (its front's normal towards the sun's horizontal direction), seen from the sun's side;
/// `present: false` for the sky alone.
fn sun_side_capture(turn: f32, present: bool) -> Capture {
    use crate::scene::{LEAF_CARD_SIZE, OrbitCamera};
    let sun = Scene::default().lighting.direction_to_sun;
    // a turn of `facing` about +y brings the card's +z to the sun's horizontal direction
    let facing = sun.x.atan2(sun.z);
    let model = if present {
        Mat4::from_translation(FOLIAGE_CARD_CENTER - Vec3::Y * (LEAF_CARD_SIZE / 2.0))
            * Mat4::from_rotation_y(facing + turn)
    } else {
        Mat4::from_translation(Vec3::new(0.0, -500.0, 0.0))
    };
    capture_setup(Setup {
        props: false,
        camera: Some(OrbitCamera {
            target: FOLIAGE_CARD_CENTER,
            yaw: facing,
            pitch: FOLIAGE_PITCH,
            distance: 2.6,
            max_distance: 1000.0,
        }),
        leaf_card: Some(model),
        ..plain(ViewMode::Main)
    })
}

/// `[accept: acceptance_double_sided_foliage_shows_its_back_face]` (milestone 11, D1 (1)): the
/// double-sided leaf card turned so its front faces the sun, and turned half around so its
/// back does, each seen from the sun's side: the back face is drawn (not culled) and, its
/// normal reversed by glTF's rule, its leaves show the same lit color as the front's (not the
/// shade of a face turned away from the sun).
#[test]
#[ignore = "needs a GPU: run with cargo xtask accept"]
fn acceptance_double_sided_foliage_shows_its_back_face() {
    let bare = sun_side_capture(0.0, false);
    let leaves = |capture: &Capture| {
        let pixels: Vec<Vec3> = (0..capture.image.height)
            .flat_map(|y| (0..capture.image.width).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                !capture.under_text(center_of(x, y))
                    && capture.color(x, y).distance(bare.color(x, y)) > 0.2
            })
            .map(|(x, y)| capture.color(x, y))
            .collect();
        (
            pixels.len(),
            pixels.iter().sum::<Vec3>() / pixels.len().max(1) as f32,
        )
    };
    let (front_pixels, front) = leaves(&sun_side_capture(0.0, true));
    let (back_pixels, back) = leaves(&sun_side_capture(std::f32::consts::PI, true));
    assert!(
        front_pixels > 5000,
        "the front shows {front_pixels} leaf pixels"
    );
    // the back face is drawn: about as many leaf pixels (the texture mirrored)
    assert!(
        (back_pixels as f32 - front_pixels as f32).abs() < 0.1 * front_pixels as f32,
        "front {front_pixels}, back {back_pixels} leaf pixels"
    );
    // lit alike: the back's leaves as bright as the front's (a face turned away from the sun
    // would get the ambient light alone)
    assert!(
        front.distance(back) < 0.03,
        "the front's leaves {front}, the back's {back}"
    );
}
