//! Orbit camera: circles a target point, like a third-person MMO camera.
//!
//! World convention (used everywhere in the game): right-handed, +Y up,
//! 1 unit = 1 meter. The camera produces one matrix, `view_proj`, that takes a
//! point in world space to clip space, which is what the vertex shader outputs.

use std::f32::consts::{FRAC_PI_4, TAU};

use glam::{Mat4, Vec3};

pub const MIN_DISTANCE: f32 = 2.0;
pub const MAX_DISTANCE: f32 = 30.0;
/// Just short of straight up/down: at exactly ±90° the view direction would be
/// parallel to the up vector and `look_at` has no defined "right" direction.
pub const MAX_PITCH: f32 = 1.45;

const VERTICAL_FOV: f32 = FRAC_PI_4;
const NEAR: f32 = 0.1;
const FAR: f32 = 200.0;
/// Radians turned per pixel of mouse drag.
const ORBIT_SENSITIVITY: f32 = 0.005;

#[derive(Debug, Clone, Copy)]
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
    /// Camera position in world space (spherical coordinates around the target).
    pub fn eye(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        let offset = Vec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw);
        self.target + offset * self.distance
    }

    /// World space to view space: moves and turns the world so the camera sits
    /// at the origin looking down -Z.
    pub fn view(&self) -> Mat4 {
        glam::camera::rh::view::look_at_mat4(self.eye(), self.target, Vec3::Y)
    }

    /// View space to clip space: perspective (far things get smaller) and depth
    /// mapped to [0, 1], the range wgpu (like DirectX, Metal and Vulkan) expects.
    pub fn projection(aspect_ratio: f32) -> Mat4 {
        glam::camera::rh::proj::directx::perspective(VERTICAL_FOV, aspect_ratio, NEAR, FAR)
    }

    /// Both steps in one matrix, so the shader does a single multiplication.
    /// Read right to left: first `view`, then `projection`.
    pub fn view_proj(&self, aspect_ratio: f32) -> Mat4 {
        Self::projection(aspect_ratio) * self.view()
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

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec4;

    fn to_ndc(view_proj: Mat4, world: Vec3) -> Vec3 {
        let clip = view_proj * Vec4::new(world.x, world.y, world.z, 1.0);
        clip.truncate() / clip.w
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
        let ndc = to_ndc(camera.view_proj(16.0 / 9.0), camera.target);
        assert!(ndc.x.abs() < 1e-5 && ndc.y.abs() < 1e-5, "ndc = {ndc}");
        assert!(
            (0.0..=1.0).contains(&ndc.z),
            "depth out of range: {}",
            ndc.z
        );
    }

    #[test]
    fn depth_grows_with_distance_and_stays_in_zero_to_one() {
        let camera = OrbitCamera {
            target: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            distance: 10.0,
        };
        // camera sits at +Z looking towards -Z
        let view_proj = camera.view_proj(1.0);
        let near_point = to_ndc(view_proj, Vec3::new(0.0, 0.0, 5.0));
        let far_point = to_ndc(view_proj, Vec3::new(0.0, 0.0, -50.0));
        assert!(near_point.z < far_point.z);
        assert!(near_point.z > 0.0 && far_point.z < 1.0);
    }

    #[test]
    fn up_in_the_world_is_up_on_screen() {
        let camera = OrbitCamera::default();
        let view_proj = camera.view_proj(1.0);
        let above = to_ndc(view_proj, camera.target + Vec3::Y);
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
        assert!(camera.view_proj(1.0).is_finite());
    }
}
