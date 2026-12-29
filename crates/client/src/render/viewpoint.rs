//! Where a frame is seen from, and how 3D positions become screen positions.
//!
//! A [`Viewpoint`] is all the renderer needs to know about "the camera": a position,
//! a direction and a field of view. How the camera moves (orbiting, zooming,
//! following a character) is game behavior and lives in `scene::camera`.
//!
//! World convention (used everywhere in the game): right-handed, +Y up,
//! 1 unit = 1 meter.
//!
//! Two techniques keep a large world precise:
//!
//! - **Camera-relative rendering.** Positions stay in world space on the CPU, but the
//!   eye position is subtracted *before* anything reaches the GPU ([`relative_to_eye`]),
//!   so the GPU only ever sees small numbers (meters away from the camera, not
//!   kilometers away from the origin). The view matrix then only rotates:
//!   [`Viewpoint::view_proj_relative`]. Subtracting two nearby `f32` values is exact;
//!   multiplying a matrix by a point 8 km away is not (each product rounds at the
//!   scale of 8000, about half a millimeter), and that rounding changes every frame
//!   as the camera moves: vertex jitter.
//! - **A render origin** (milestone 8, D8 (a)): what the renderer uploads is measured not
//!   from the eye itself but from the eye **snapped to the meter** ([`Viewpoint::render_origin`],
//!   each coordinate rounded down). The terrain's vertices sit on whole meters (node corners
//!   and samples), so measured from a whole-meter origin they stay whole numbers, exact in
//!   `f32`: a vertex shared by two nodes, or by a cell and the horizon map, is computed
//!   from identical numbers in both and lands on the same bits, where `corner - eye` would
//!   round differently for each corner (cracks of a fraction of a millimeter between
//!   pieces drawn separately). The remainder, `origin - eye` (under 1 m on each axis), goes
//!   into the view-projection matrix ([`Viewpoint::view_proj_from`]).
//! - **Reversed-Z with an infinite far plane.** Depth is 1 at the near plane and goes
//!   towards 0 far away (`depth = near / distance`), never reaching 0 at any finite
//!   distance. A normal projection spends almost all of the [0, 1] range right in front
//!   of the camera; floats are far more precise near 0 than near 1, so putting the far
//!   distances near 0 spreads the precision evenly. The depth buffer is cleared to 0 and
//!   compared with `Greater` (closer = bigger).
//!
//! The projection matches what wgpu (like DirectX, Metal and Vulkan) expects:
//! clip-space depth in [0, 1].
//!
//! **Unprojection** goes the other way: from a pixel back to the 3D ray of points that
//! land on it (what the mouse points at), through the *inverse* of the projection
//! ([`Viewpoint::ray_through_pixel`]).

use glam::{Mat4, Vec2, Vec3, Vec4};

/// The near plane, in meters. Depth is exactly 1 here.
pub const NEAR: f32 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewpoint {
    /// The camera position in world space.
    pub eye: Vec3,
    /// Unit vector the camera looks along.
    pub forward: Vec3,
    /// Vertical field of view, in radians.
    pub vertical_fov: f32,
}

impl Viewpoint {
    /// The camera's rotation only: turns world directions so the camera looks
    /// down -Z. Applied to positions already made relative to the eye.
    pub fn rotation(&self) -> Mat4 {
        glam::camera::rh::view::look_to_mat4(Vec3::ZERO, self.forward, Vec3::Y)
    }

    /// View space to clip space: perspective (far things get smaller) with
    /// reversed-Z and no far plane.
    pub fn projection(&self, aspect_ratio: f32) -> Mat4 {
        glam::camera::rh::proj::directx::perspective_infinite_reverse(
            self.vertical_fov,
            aspect_ratio,
            NEAR,
        )
    }

    /// Camera-relative view-projection: takes `world_position - eye` (not a world
    /// position) to clip space. Read right to left: rotate, then project.
    pub fn view_proj_relative(&self, aspect_ratio: f32) -> Mat4 {
        self.projection(aspect_ratio) * self.rotation()
    }

    /// The render origin: the eye snapped to the meter (each coordinate rounded down).
    pub fn render_origin(&self) -> Vec3 {
        self.eye.floor()
    }

    /// The view-projection of positions measured from `origin` (`world_position - origin`):
    /// first moved by `origin - eye` (the small remainder) so they are measured from the eye,
    /// then rotated and projected.
    pub fn view_proj_from(&self, origin: Vec3, aspect_ratio: f32) -> Mat4 {
        self.view_proj_relative(aspect_ratio) * Mat4::from_translation(origin - self.eye)
    }

    /// The direction (world space, unit length) of the ray from the eye through `pixel`
    /// (in pixels from the image's top-left corner) of an image of `image_size` pixels:
    /// every point `eye + direction * t`, `t > 0`, projects onto that pixel.
    ///
    /// The pixel becomes normalized device coordinates, and the inverse of the
    /// view-projection takes that point back to camera-relative space. With reversed-Z and
    /// an infinite far plane, depth 0 is infinitely far and cannot be unprojected (its w is
    /// 0), so the point taken is the one on the near plane, depth 1.
    pub fn ray_through_pixel(&self, pixel: Vec2, image_size: Vec2) -> Vec3 {
        let ndc = Vec2::new(
            pixel.x / image_size.x * 2.0 - 1.0,
            // pixels grow downwards, NDC y grows upwards
            1.0 - pixel.y / image_size.y * 2.0,
        );
        let inverse = self
            .view_proj_relative(image_size.x / image_size.y)
            .inverse();
        let on_near_plane = inverse * Vec4::new(ndc.x, ndc.y, 1.0, 1.0);
        // camera-relative: the eye is at the origin, so the point is also the direction
        (on_near_plane.truncate() / on_near_plane.w).normalize()
    }

    /// The screen position in pixels of a world point in front of the eye.
    pub fn project(&self, world: Vec3, image_size: Vec2) -> Option<Vec2> {
        let clip =
            self.view_proj_relative(image_size.x / image_size.y) * (world - self.eye).extend(1.0);
        if clip.w <= 0.0 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        Some(Vec2::new(ndc.x + 1.0, 1.0 - ndc.y) * image_size * 0.5)
    }
}

/// Makes an object's model matrix relative to `origin` (the eye, or the render origin): the
/// same scale and rotation, with the translation measured from `origin` instead of the
/// world origin. The subtraction is the only step that sees world-sized numbers.
pub fn relative_to(model: Mat4, origin: Vec3) -> Mat4 {
    let mut relative = model;
    relative.w_axis = (model.w_axis.truncate() - origin).extend(1.0);
    relative
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_4, TAU};

    use super::*;
    use glam::{DVec3, Vec4};

    /// NDC position of a world point, through the camera-relative path.
    fn project(viewpoint: &Viewpoint, aspect_ratio: f32, world: Vec3) -> Vec3 {
        let clip = viewpoint.view_proj_relative(aspect_ratio) * (world - viewpoint.eye).extend(1.0);
        clip.truncate() / clip.w
    }

    /// A camera at the origin looking down -Z, to test depth along the view axis.
    fn looking_down_minus_z() -> Viewpoint {
        Viewpoint {
            eye: Vec3::ZERO,
            forward: Vec3::NEG_Z,
            vertical_fov: FRAC_PI_4,
        }
    }

    #[test]
    fn reversed_z_puts_the_near_plane_at_depth_one() {
        let depth = project(&looking_down_minus_z(), 1.0, Vec3::new(0.0, 0.0, -NEAR)).z;
        assert!(
            (depth - 1.0).abs() < 1e-6,
            "depth at the near plane = {depth}"
        );
    }

    #[test]
    fn reversed_z_depth_shrinks_with_distance() {
        let viewpoint = looking_down_minus_z();
        let depths: Vec<f32> = [0.5, 2.0, 10.0, 100.0, 1_000.0, 8_000.0]
            .iter()
            .map(|&distance| project(&viewpoint, 1.0, Vec3::new(0.0, 0.0, -distance)).z)
            .collect();
        for pair in depths.windows(2) {
            assert!(pair[0] > pair[1], "depth does not shrink: {depths:?}");
        }
    }

    #[test]
    fn reversed_z_depth_stays_above_zero_at_any_finite_distance() {
        let viewpoint = looking_down_minus_z();
        for distance in [1e3, 1e5, 1e7, 1e9] {
            let depth = project(&viewpoint, 1.0, Vec3::new(0.0, 0.0, -distance)).z;
            assert!(depth > 0.0, "depth at {distance} m = {depth}");
        }
    }

    #[test]
    fn the_point_looked_at_lands_in_the_center_and_up_stays_up() {
        let viewpoint = Viewpoint {
            eye: Vec3::new(3.0, 4.0, 5.0),
            forward: Vec3::new(-3.0, -3.0, -5.0).normalize(),
            vertical_fov: FRAC_PI_4,
        };
        let looked_at = viewpoint.eye + viewpoint.forward * 7.0;
        let center = project(&viewpoint, 16.0 / 9.0, looked_at);
        assert!(center.x.abs() < 1e-5 && center.y.abs() < 1e-5, "{center}");
        assert!(project(&viewpoint, 16.0 / 9.0, looked_at + Vec3::Y).y > 0.0);
    }

    // Camera-relative rendering.

    /// A viewpoint orbiting `target`, like the orbit camera (computed here so the
    /// renderer's tests do not depend on the scene's camera).
    fn orbiting(target: Vec3, yaw: f32, pitch: f32, distance: f32) -> Viewpoint {
        let (sin_yaw, cos_yaw) = yaw.sin_cos();
        let (sin_pitch, cos_pitch) = pitch.sin_cos();
        let offset = Vec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw);
        Viewpoint {
            eye: target + offset * distance,
            forward: -offset,
            vertical_fov: FRAC_PI_4,
        }
    }

    /// The usual way: a view matrix that contains the eye position, applied to
    /// world positions. What the GPU computed before milestone 3.
    fn absolute_view(viewpoint: &Viewpoint) -> Mat4 {
        glam::camera::rh::view::look_to_mat4(viewpoint.eye, viewpoint.forward, Vec3::Y)
    }

    #[test]
    fn relative_and_absolute_paths_agree_near_the_origin() {
        let viewpoint = orbiting(Vec3::Y, 0.6, 0.45, 12.0);
        let model = Mat4::from_translation(Vec3::new(1.5, 0.5, -2.0)) * Mat4::from_rotation_y(0.7);
        let view_proj_absolute = viewpoint.projection(1.5) * absolute_view(&viewpoint);
        let view_proj_relative = viewpoint.view_proj_relative(1.5);
        let model_relative = relative_to(model, viewpoint.eye);
        for corner in [Vec3::ONE, Vec3::NEG_ONE, Vec3::new(1.0, -1.0, 1.0)] {
            let point = corner.extend(1.0);
            let absolute: Vec4 = view_proj_absolute * (model * point);
            let relative = view_proj_relative * (model_relative * point);
            assert!(
                (absolute - relative).abs().max_element() < 1e-4,
                "{absolute} vs {relative}"
            );
        }
    }

    /// The exact view-space position of `model * corner`, computed in f64 from the
    /// same f32 inputs (the eye, and the angles the direction comes from): the
    /// reference both f32 paths are compared against.
    fn exact_view_position(eye: Vec3, yaw: f32, pitch: f32, model: Mat4, corner: Vec3) -> DVec3 {
        let (sin_yaw, cos_yaw) = f64::from(yaw).sin_cos();
        let (sin_pitch, cos_pitch) = f64::from(pitch).sin_cos();
        let forward = -DVec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw);
        let view = glam::dcamera::rh::view::look_to_mat4(eye.as_dvec3(), forward, DVec3::Y);
        let world = model.as_dmat4().transform_point3(corner.as_dvec3());
        view.transform_point3(world)
    }

    /// The worst view-space error, in meters, of each f32 path while the camera orbits
    /// (several distances and heights) around a spinning cube 8 km from the origin:
    /// (absolute, relative).
    fn worst_errors_8_km_from_the_origin() -> (f64, f64) {
        let center = Vec3::new(5000.0, 2.0, -6245.0);
        assert!(
            (center.length() - 8000.0).abs() < 1.0,
            "the test is about 8 km"
        );
        let corners: Vec<Vec3> = (0..8)
            .map(|i| {
                Vec3::new(
                    if i & 1 == 0 { -1.0 } else { 1.0 },
                    if i & 2 == 0 { -1.0 } else { 1.0 },
                    if i & 4 == 0 { -1.0 } else { 1.0 },
                )
            })
            .collect();
        let (mut worst_absolute, mut worst_relative) = (0.0_f64, 0.0_f64);
        // the orbit camera's distance limits and a range of heights
        for distance in [2.0, 12.0, 30.0] {
            for pitch in [-0.3, 0.45, 1.2] {
                for step in 0..360 {
                    let yaw = step as f32 * TAU / 360.0;
                    let viewpoint = orbiting(center, yaw, pitch, distance);
                    let model =
                        Mat4::from_translation(center) * Mat4::from_rotation_y(step as f32 * 0.05);
                    let absolute_view = absolute_view(&viewpoint);
                    let relative_view = viewpoint.rotation();
                    let model_relative = relative_to(model, viewpoint.eye);
                    for &corner in &corners {
                        let exact = exact_view_position(viewpoint.eye, yaw, pitch, model, corner);
                        // what the GPU does in each path: model first, then the view
                        let absolute =
                            absolute_view.transform_point3(model.transform_point3(corner));
                        let relative =
                            relative_view.transform_point3(model_relative.transform_point3(corner));
                        worst_absolute = worst_absolute.max(absolute.as_dvec3().distance(exact));
                        worst_relative = worst_relative.max(relative.as_dvec3().distance(exact));
                    }
                }
            }
        }
        (worst_absolute, worst_relative)
    }

    #[test]
    fn camera_relative_keeps_sub_millimeter_precision_8_km_from_the_origin() {
        let (worst_absolute, worst_relative) = worst_errors_8_km_from_the_origin();
        assert!(
            worst_relative < 0.001,
            "relative path is off by {worst_relative} m"
        );
        assert!(
            worst_absolute > 0.001,
            "the absolute path was expected to lose precision, worst error {worst_absolute} m"
        );
    }

    /// The pixel a camera-relative point lands on, in an image of `size` pixels.
    fn pixel_of(viewpoint: &Viewpoint, size: Vec2, relative: Vec3) -> Vec2 {
        let clip = viewpoint.view_proj_relative(size.x / size.y) * relative.extend(1.0);
        let ndc = clip.truncate() / clip.w;
        Vec2::new((ndc.x + 1.0) / 2.0 * size.x, (1.0 - ndc.y) / 2.0 * size.y)
    }

    /// The ray through a pixel, projected back at any distance, lands on that pixel: for
    /// the image's center and corners, near the origin and 8 km away.
    #[test]
    fn ray_through_a_pixel_projects_back_onto_it() {
        let size = Vec2::new(1280.0, 720.0);
        let viewpoints = [
            orbiting(Vec3::Y, 0.6, 0.45, 12.0),
            orbiting(Vec3::new(5000.0, 2.0, -6245.0), 2.3, 1.2, 300.0),
            orbiting(Vec3::new(5000.0, 2.0, -6245.0), 4.0, -0.3, 2.0),
        ];
        let pixels = [
            size / 2.0,
            Vec2::ZERO,
            Vec2::new(size.x, 0.0),
            Vec2::new(0.0, size.y),
            size,
            Vec2::new(123.4, 567.8),
        ];
        for viewpoint in &viewpoints {
            for pixel in pixels {
                let direction = viewpoint.ray_through_pixel(pixel, size);
                assert!((direction.length() - 1.0).abs() < 1e-5);
                for distance in [NEAR, 1.0, 37.0, 1000.0] {
                    let found = pixel_of(viewpoint, size, direction * distance);
                    assert!(
                        found.distance(pixel) < 0.01,
                        "{pixel} at {distance} m projects to {found} (eye {})",
                        viewpoint.eye
                    );
                }
            }
            // the center of the image looks straight ahead
            let center = viewpoint.ray_through_pixel(size / 2.0, size);
            assert!(center.distance(viewpoint.forward) < 1e-5);
        }
    }

    /// D8 (a), `[check: render origin test]`: measured from the render origin, every node
    /// corner of a 32 x 32 region (every 16 m, the smallest quarter node) and every patch
    /// vertex offset from it (whole meters for a cell, 8 m steps for the horizon map, up to
    /// a 2 km root) is exact in `f32` (equal to the f64 difference), for eyes anywhere over
    /// the region, whole or fractional; and the origin's view-projection agrees with the
    /// eye's.
    #[test]
    fn positions_from_the_render_origin_are_exact_over_a_32_by_32_region() {
        let eyes = [
            Vec3::new(9.0, 1.6, 13.0),
            Vec3::new(-4095.73, 312.9, 4093.18),
            Vec3::new(4094.999, -30.25, -2048.5),
            Vec3::new(1234.567, 88.8, -3210.123),
            Vec3::new(-0.3, 0.7, -0.9),
        ];
        let offsets: Vec<f32> = (0..=256)
            .map(|step| step as f32)
            .chain((0..=256).map(|step| step as f32 * 8.0))
            .collect();
        for eye in eyes {
            let viewpoint = Viewpoint {
                eye,
                forward: Vec3::new(0.3, -0.2, -0.9).normalize(),
                vertical_fov: FRAC_PI_4,
            };
            let origin = viewpoint.render_origin();
            assert_eq!(origin, eye.floor());
            assert!((eye - origin).max_element() < 1.0 && (eye - origin).min_element() >= 0.0);
            for z in (-4096..=4096).step_by(16) {
                for x in (-4096..=4096).step_by(16) {
                    let corner = Vec3::new(x as f32, 0.0, z as f32);
                    let relative = corner - origin;
                    let exact = corner.as_dvec3() - origin.as_dvec3();
                    assert_eq!(relative.as_dvec3(), exact, "corner {corner}");
                }
            }
            // a patch vertex: a corner plus whole-meter offsets, then its height
            for &dx in &offsets {
                for &dz in offsets.iter().step_by(37) {
                    let corner = Vec3::new(-4096.0, 0.0, -4096.0) - origin;
                    let vertex = corner + Vec3::new(dx, 12.5625, dz);
                    let exact = DVec3::new(-4096.0, 0.0, -4096.0) - origin.as_dvec3()
                        + DVec3::new(f64::from(dx), 12.5625, f64::from(dz));
                    assert_eq!(vertex.as_dvec3(), exact, "offset ({dx}, {dz})");
                }
            }
            // the same clip position from the origin as from the eye
            let point = Vec3::new(37.0, 5.0, -120.0) + eye;
            let from_eye = viewpoint.view_proj_relative(1.5) * (point - eye).extend(1.0);
            let from_origin = viewpoint.view_proj_from(origin, 1.5) * (point - origin).extend(1.0);
            assert!(
                (from_eye - from_origin).abs().max_element() < 1e-3,
                "{from_eye} vs {from_origin}"
            );
        }
    }

    #[test]
    fn exact_reference_matches_f64_matrices() {
        // sanity check of the reference itself, near the origin where f32 is fine
        let (yaw, pitch) = (0.6, 0.45);
        let viewpoint = orbiting(Vec3::Y, yaw, pitch, 12.0);
        let model = Mat4::from_rotation_x(0.3);
        let exact = exact_view_position(viewpoint.eye, yaw, pitch, model, Vec3::ONE);
        let f32_path =
            absolute_view(&viewpoint).transform_point3(model.transform_point3(Vec3::ONE));
        assert!(exact.distance(f32_path.as_dvec3()) < 1e-5);
    }
}
