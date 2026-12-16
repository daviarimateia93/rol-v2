//! Camera control: how the camera moves. The renderer only receives the
//! resulting [`Viewpoint`] (where the camera is and where it looks).
//!
//! The orbit camera circles a target point, like a third-person MMO camera. The
//! ROSE-style chase camera of milestone 6 will be another controller producing a
//! `Viewpoint` the same way, without touching the renderer.

use std::f32::consts::{FRAC_PI_4, TAU};

use glam::Vec3;

use super::FAR_CUBE_CENTER;
use crate::render::Viewpoint;

pub const MIN_DISTANCE: f32 = 2.0;
pub const MAX_DISTANCE: f32 = 30.0;
/// Just short of straight up/down: at exactly ±90° the view direction would be
/// parallel to the up vector and the view rotation has no defined "right" direction.
pub const MAX_PITCH: f32 = 1.45;
pub const VERTICAL_FOV: f32 = FRAC_PI_4;
/// Radians turned per pixel of mouse drag.
const ORBIT_SENSITIVITY: f32 = 0.005;
/// How fast the far view's camera circles by itself, in radians per second.
pub const FAR_ORBIT_SPEED: f32 = 0.3;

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

    /// What the renderer needs. The direction comes from the angles, not from
    /// `target - eye`: far from the origin `eye` is rounded to about half a
    /// millimeter, and that rounding would tilt the view a little every frame.
    pub fn viewpoint(&self) -> Viewpoint {
        Viewpoint {
            eye: self.eye(),
            forward: -self.offset_direction(),
            vertical_fov: VERTICAL_FOV,
        }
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

/// Which object the camera looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Main,
    Far,
}

impl ViewMode {
    /// How the statistics overlay names this view and the `F` key's effect.
    pub fn label(self) -> &'static str {
        match self {
            Self::Main => "main scene (F: far view)",
            Self::Far => "far view, 8 km from the origin (F: main scene)",
        }
    }
}

/// One orbit camera per view; `F` switches between them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cameras {
    pub main: OrbitCamera,
    pub far: OrbitCamera,
    pub view: ViewMode,
}

impl Default for Cameras {
    fn default() -> Self {
        Self {
            main: OrbitCamera::default(),
            far: OrbitCamera {
                target: FAR_CUBE_CENTER,
                ..OrbitCamera::default()
            },
            view: ViewMode::Main,
        }
    }
}

impl Cameras {
    pub fn active(&self) -> &OrbitCamera {
        match self.view {
            ViewMode::Main => &self.main,
            ViewMode::Far => &self.far,
        }
    }

    pub fn active_mut(&mut self) -> &mut OrbitCamera {
        match self.view {
            ViewMode::Main => &mut self.main,
            ViewMode::Far => &mut self.far,
        }
    }

    pub fn toggle(&mut self) {
        self.view = match self.view {
            ViewMode::Main => ViewMode::Far,
            ViewMode::Far => ViewMode::Main,
        };
    }

    /// Advances the camera motion that depends on time: in the far view the
    /// camera circles by itself, so jitter would show without touching the mouse.
    pub fn advance(&mut self, dt: f32) {
        if self.view == ViewMode::Far {
            self.far.yaw = (self.far.yaw + dt * FAR_ORBIT_SPEED).rem_euclid(TAU);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// NDC position of a world point seen by `camera`.
    fn project(camera: &OrbitCamera, aspect_ratio: f32, world: Vec3) -> Vec3 {
        let viewpoint = camera.viewpoint();
        let clip = viewpoint.view_proj_relative(aspect_ratio) * (world - viewpoint.eye).extend(1.0);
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
        let ndc = project(&camera, 16.0 / 9.0, camera.target);
        assert!(ndc.x.abs() < 1e-5 && ndc.y.abs() < 1e-5, "ndc = {ndc}");
        assert!(
            (0.0..=1.0).contains(&ndc.z),
            "depth out of range: {}",
            ndc.z
        );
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

    /// 8 km from the origin the eye is rounded to about half a millimeter. The
    /// view direction must come from the angles, or that rounding would tilt the
    /// view a little every frame (the renderer's precision tests take a correct
    /// `Viewpoint` for granted; this checks the camera gives one).
    #[test]
    fn viewpoint_direction_comes_from_the_angles_not_the_rounded_eye() {
        let (mut worst_viewpoint, mut worst_naive) = (0.0_f64, 0.0_f64);
        for step in 0..360 {
            let camera = OrbitCamera {
                target: FAR_CUBE_CENTER,
                yaw: step as f32 * TAU / 360.0,
                ..OrbitCamera::default()
            };
            let viewpoint = camera.viewpoint();
            assert_eq!(viewpoint.eye, camera.eye());

            let (sin_yaw, cos_yaw) = f64::from(camera.yaw).sin_cos();
            let (sin_pitch, cos_pitch) = f64::from(camera.pitch).sin_cos();
            let exact = -glam::DVec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw);
            let naive = (camera.target - camera.eye()).normalize();
            worst_viewpoint = worst_viewpoint.max(viewpoint.forward.as_dvec3().distance(exact));
            worst_naive = worst_naive.max(naive.as_dvec3().distance(exact));
        }
        assert!(
            worst_viewpoint < 3e-7,
            "viewpoint direction off by {worst_viewpoint}"
        );
        assert!(
            worst_naive > 10.0 * worst_viewpoint,
            "the naive direction was expected to be worse: {worst_naive} vs {worst_viewpoint}"
        );
    }

    #[test]
    fn view_proj_stays_finite_at_extreme_pitch() {
        let mut camera = OrbitCamera::default();
        camera.orbit(0.0, 1_000_000.0);
        assert!(camera.viewpoint().view_proj_relative(1.0).is_finite());
    }

    #[test]
    fn far_view_orbits_by_itself_and_the_main_view_does_not() {
        let mut cameras = Cameras::default();
        cameras.advance(1.0);
        assert_eq!(cameras, Cameras::default());

        cameras.toggle();
        assert_eq!(cameras.view, ViewMode::Far);
        assert_eq!(cameras.active().target, FAR_CUBE_CENTER);
        let yaw = cameras.far.yaw;
        cameras.advance(1.0);
        assert!((cameras.far.yaw - (yaw + FAR_ORBIT_SPEED)).abs() < 1e-6);
        assert_eq!(cameras.far.distance, OrbitCamera::default().distance);
    }
}
