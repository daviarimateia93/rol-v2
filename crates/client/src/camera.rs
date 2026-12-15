//! Orbit camera: circles a target point, like a third-person MMO camera.
//!
//! World convention (used everywhere in the game): right-handed, +Y up,
//! 1 unit = 1 meter.
//!
//! Two techniques keep a large world precise:
//!
//! - **Camera-relative rendering.** Positions stay in world space on the CPU, but the
//!   camera position is subtracted *before* anything reaches the GPU, so the GPU only
//!   ever sees small numbers (meters away from the camera, not kilometers away from the
//!   origin). The view matrix then only rotates: [`OrbitCamera::view_proj_relative`].
//!   Subtracting two nearby `f32` values is exact; multiplying a matrix by a point 8 km
//!   away is not (each product rounds at the scale of 8000, about half a millimeter),
//!   and that rounding changes every frame as the camera moves: vertex jitter.
//! - **Reversed-Z with an infinite far plane.** Depth is 1 at the near plane and goes
//!   towards 0 far away (`depth = near / distance`), never reaching 0 at any finite
//!   distance. A normal projection spends almost all of the [0, 1] range right in front
//!   of the camera; floats are far more precise near 0 than near 1, so putting the far
//!   distances near 0 spreads the precision evenly. The depth buffer is cleared to 0 and
//!   compared with `Greater` (closer = bigger).
//!
//! The projection matches what wgpu (like DirectX, Metal and Vulkan) expects:
//! clip-space depth in [0, 1].

use std::f32::consts::{FRAC_PI_4, TAU};

use glam::{Mat4, Vec3};

pub const MIN_DISTANCE: f32 = 2.0;
pub const MAX_DISTANCE: f32 = 30.0;
/// Just short of straight up/down: at exactly ±90° the view direction would be
/// parallel to the up vector and `look_to` has no defined "right" direction.
pub const MAX_PITCH: f32 = 1.45;

pub const VERTICAL_FOV: f32 = FRAC_PI_4;
/// The near plane, in meters. Depth is exactly 1 here.
pub const NEAR: f32 = 0.1;
/// Radians turned per pixel of mouse drag.
const ORBIT_SENSITIVITY: f32 = 0.005;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrbitCamera {
    pub target: Vec3,
    /// Rotation around the vertical axis, in radians. 0 = camera on the +Z side.
    pub yaw: f32,
    /// Angle above the horizon, in radians. Positive = looking down at the target.
    pub pitch: f32,
    pub distance: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            target: Vec3::new(0.0, 1.0, 0.0),
            yaw: 0.6,
            pitch: 0.45,
            distance: 12.0,
        }
    }
}

impl OrbitCamera {
    /// Unit vector from the target towards the camera (spherical coordinates).
    fn offset_direction(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        Vec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw)
    }

    /// Camera position in world space.
    pub fn eye(&self) -> Vec3 {
        self.target + self.offset_direction() * self.distance
    }

    /// Unit vector the camera looks along. Computed from the angles, not as
    /// `target - eye`: far from the origin `eye` is rounded to about half a
    /// millimeter, and that rounding would tilt the view a little every frame.
    pub fn forward(&self) -> Vec3 {
        -self.offset_direction()
    }

    /// The camera's rotation only: turns world directions so the camera looks
    /// down -Z. Applied to positions already made relative to [`Self::eye`].
    pub fn view_rotation(&self) -> Mat4 {
        glam::camera::rh::view::look_to_mat4(Vec3::ZERO, self.forward(), Vec3::Y)
    }

    /// View space to clip space: perspective (far things get smaller) with
    /// reversed-Z and no far plane.
    pub fn projection(aspect_ratio: f32) -> Mat4 {
        glam::camera::rh::proj::directx::perspective_infinite_reverse(
            VERTICAL_FOV,
            aspect_ratio,
            NEAR,
        )
    }

    /// Camera-relative view-projection: takes `world_position - eye` (not a world
    /// position) to clip space. Read right to left: rotate, then project.
    pub fn view_proj_relative(&self, aspect_ratio: f32) -> Mat4 {
        Self::projection(aspect_ratio) * self.view_rotation()
    }

    /// Mouse drag in pixels. Horizontal circles around the target; dragging down
    /// raises the camera so it looks more from above.
    pub fn orbit(&mut self, delta_x: f32, delta_y: f32) {
        self.yaw = (self.yaw - delta_x * ORBIT_SENSITIVITY).rem_euclid(TAU);
        self.pitch = (self.pitch + delta_y * ORBIT_SENSITIVITY).clamp(-MAX_PITCH, MAX_PITCH);
    }

    /// Scroll wheel in "lines". Positive = zoom in. Multiplicative, so zoom feels
    /// the same near and far.
    pub fn zoom(&mut self, lines: f32) {
        self.distance = (self.distance * 0.9_f32.powf(lines)).clamp(MIN_DISTANCE, MAX_DISTANCE);
    }
}

/// Makes an object's model matrix camera-relative: the same scale and rotation,
/// with the translation measured from the camera instead of the world origin.
/// The subtraction is the only step that sees world-sized numbers, and it is exact.
pub fn relative_to_eye(model: Mat4, eye: Vec3) -> Mat4 {
    let mut relative = model;
    relative.w_axis = (model.w_axis.truncate() - eye).extend(1.0);
    relative
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{DVec3, Vec4};

    fn to_ndc(clip: Vec4) -> Vec3 {
        clip.truncate() / clip.w
    }

    /// NDC position of a world point, through the camera-relative path.
    fn project(camera: &OrbitCamera, aspect_ratio: f32, world: Vec3) -> Vec3 {
        let relative = world - camera.eye();
        to_ndc(camera.view_proj_relative(aspect_ratio) * relative.extend(1.0))
    }

    #[test]
    fn eye_is_at_distance_from_target() {
        let camera = OrbitCamera::default();
        let distance = camera.eye().distance(camera.target);
        assert!((distance - camera.distance).abs() < 1e-4);
    }

    #[test]
    fn target_lands_in_the_center_of_the_screen() {
        let camera = OrbitCamera::default();
        let ndc = project(&camera, 16.0 / 9.0, camera.target);
        assert!(ndc.x.abs() < 1e-5 && ndc.y.abs() < 1e-5, "ndc = {ndc}");
        assert!(
            (0.0..=1.0).contains(&ndc.z),
            "depth out of range: {}",
            ndc.z
        );
    }

    /// A camera at the origin looking down -Z, to test depth along the view axis.
    fn camera_looking_down_minus_z() -> OrbitCamera {
        OrbitCamera {
            target: Vec3::new(0.0, 0.0, -10.0),
            yaw: 0.0,
            pitch: 0.0,
            distance: 10.0,
        }
    }

    #[test]
    fn reversed_z_puts_the_near_plane_at_depth_one() {
        let camera = camera_looking_down_minus_z();
        let depth = project(&camera, 1.0, Vec3::new(0.0, 0.0, -NEAR)).z;
        assert!(
            (depth - 1.0).abs() < 1e-6,
            "depth at the near plane = {depth}"
        );
    }

    #[test]
    fn reversed_z_depth_shrinks_with_distance() {
        let camera = camera_looking_down_minus_z();
        let depths: Vec<f32> = [0.5, 2.0, 10.0, 100.0, 1_000.0, 8_000.0]
            .iter()
            .map(|&distance| project(&camera, 1.0, Vec3::new(0.0, 0.0, -distance)).z)
            .collect();
        for pair in depths.windows(2) {
            assert!(pair[0] > pair[1], "depth does not shrink: {depths:?}");
        }
    }

    #[test]
    fn reversed_z_depth_stays_above_zero_at_any_finite_distance() {
        let camera = camera_looking_down_minus_z();
        for distance in [1e3, 1e5, 1e7, 1e9] {
            let depth = project(&camera, 1.0, Vec3::new(0.0, 0.0, -distance)).z;
            assert!(depth > 0.0, "depth at {distance} m = {depth}");
        }
    }

    #[test]
    fn up_in_the_world_is_up_on_screen() {
        let camera = OrbitCamera::default();
        let above = project(&camera, 1.0, camera.target + Vec3::Y);
        assert!(above.y > 0.0);
    }

    #[test]
    fn pitch_and_distance_are_clamped() {
        let mut camera = OrbitCamera::default();
        camera.orbit(0.0, 1_000_000.0);
        assert_eq!(camera.pitch, MAX_PITCH);
        camera.orbit(0.0, -1_000_000.0);
        assert_eq!(camera.pitch, -MAX_PITCH);

        camera.zoom(1000.0);
        assert_eq!(camera.distance, MIN_DISTANCE);
        camera.zoom(-1000.0);
        assert_eq!(camera.distance, MAX_DISTANCE);
    }

    #[test]
    fn view_proj_stays_finite_at_extreme_pitch() {
        let mut camera = OrbitCamera::default();
        camera.orbit(0.0, 1_000_000.0);
        assert!(camera.view_proj_relative(1.0).is_finite());
    }

    // Camera-relative rendering.

    /// The usual way: a view matrix that contains the camera position, applied to
    /// world positions. What the GPU computed before this milestone.
    fn absolute_view(camera: &OrbitCamera) -> Mat4 {
        glam::camera::rh::view::look_to_mat4(camera.eye(), camera.forward(), Vec3::Y)
    }

    #[test]
    fn relative_and_absolute_paths_agree_near_the_origin() {
        let camera = OrbitCamera::default();
        let model = Mat4::from_translation(Vec3::new(1.5, 0.5, -2.0)) * Mat4::from_rotation_y(0.7);
        let view_proj_absolute = OrbitCamera::projection(1.5) * absolute_view(&camera);
        let view_proj_relative = camera.view_proj_relative(1.5);
        let model_relative = relative_to_eye(model, camera.eye());
        for corner in [Vec3::ONE, Vec3::NEG_ONE, Vec3::new(1.0, -1.0, 1.0)] {
            let point = corner.extend(1.0);
            let absolute = view_proj_absolute * (model * point);
            let relative = view_proj_relative * (model_relative * point);
            assert!(
                (absolute - relative).abs().max_element() < 1e-4,
                "{absolute} vs {relative}"
            );
        }
    }

    /// The exact view-space position of `model * corner`, computed in f64 from the
    /// same f32 inputs: the reference both f32 paths are compared against.
    fn exact_view_position(camera: &OrbitCamera, model: Mat4, corner: Vec3) -> DVec3 {
        let (sin_yaw, cos_yaw) = (camera.yaw as f64).sin_cos();
        let (sin_pitch, cos_pitch) = (camera.pitch as f64).sin_cos();
        let forward = -DVec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw);
        let view =
            glam::dcamera::rh::view::look_to_mat4(camera.eye().as_dvec3(), forward, DVec3::Y);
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
        for distance in [MIN_DISTANCE, 12.0, MAX_DISTANCE] {
            for pitch in [-0.3, 0.45, 1.2] {
                for step in 0..360 {
                    let camera = OrbitCamera {
                        target: center,
                        yaw: step as f32 * TAU / 360.0,
                        pitch,
                        distance,
                    };
                    let model =
                        Mat4::from_translation(center) * Mat4::from_rotation_y(step as f32 * 0.05);
                    let absolute_view = absolute_view(&camera);
                    let relative_view = camera.view_rotation();
                    let model_relative = relative_to_eye(model, camera.eye());
                    for &corner in &corners {
                        let exact = exact_view_position(&camera, model, corner);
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

    #[test]
    fn exact_reference_matches_f64_matrices() {
        // sanity check of the reference itself, near the origin where f32 is fine
        let camera = OrbitCamera::default();
        let model = Mat4::from_rotation_x(0.3);
        let exact = exact_view_position(&camera, model, Vec3::ONE);
        let f32_path = absolute_view(&camera).transform_point3(model.transform_point3(Vec3::ONE));
        assert!(exact.distance(f32_path.as_dvec3()) < 1e-5);
    }
}
