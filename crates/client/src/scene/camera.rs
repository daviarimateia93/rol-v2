//! Camera control: how the camera moves. The renderer only receives the
//! resulting [`Viewpoint`] (where the camera is and where it looks).
//!
//! The orbit camera circles a target point, like a third-person MMO camera. The
//! ROSE-style **chase camera** (milestone 6) is an orbit camera around the character's
//! head that keeps out of the ground; it produces a `Viewpoint` the same way, without
//! touching the renderer.

use std::f32::consts::{FRAC_PI_4, FRAC_PI_6, TAU};

use glam::Vec3;
use rol_world::Ground;

use super::FAR_CUBE_CENTER;
use super::character::{AIM_HEIGHT, SPAWN};
use crate::render::Viewpoint;

pub const MIN_DISTANCE: f32 = 2.0;
/// How far the main view zooms out: about 300 m, enough to look over the cell of
/// terrain around the origin (milestone 5).
pub const MAX_DISTANCE: f32 = 300.0;
/// How far the far view zooms out (unchanged since milestone 3: there is only the far
/// cube to look at there).
pub const FAR_MAX_DISTANCE: f32 = 30.0;
/// The overview around the origin: from above at an angle, far enough that milestone 5's
/// 256 m test cell, hills included, fits in a 16:9 image, with the background visible
/// beyond the loaded cells. It looks across the sunlight (the sun shines from its right), so slopes facing
/// the sun and slopes facing away are both in view. Fixed, so the acceptance tests know
/// what it shows.
pub const OVERVIEW: OrbitCamera = OrbitCamera {
    target: Vec3::ZERO,
    yaw: -0.6,
    pitch: 0.55,
    distance: 450.0,
    max_distance: 600.0,
};
/// Just short of straight up/down: at exactly ±90° the view direction would be
/// parallel to the up vector and the view rotation has no defined "right" direction.
pub const MAX_PITCH: f32 = 1.45;
pub const VERTICAL_FOV: f32 = FRAC_PI_4;
/// Radians turned per pixel of mouse drag.
const ORBIT_SENSITIVITY: f32 = 0.005;
/// How fast the far view's camera circles by itself, in radians per second.
pub const FAR_ORBIT_SPEED: f32 = 0.3;

// The chase camera's numbers (docs/DESIGN.md, section 4; provisional feel numbers).
/// How close and how far the wheel zooms, in meters. The maximum bounds what must be drawn
/// in detail around the character (zoom as an LOD parameter, docs/PLAN.md, section 2).
pub const CHASE_MIN_DISTANCE: f32 = 2.0;
pub const CHASE_MAX_DISTANCE: f32 = 30.0;
pub const CHASE_START_DISTANCE: f32 = 12.0;
/// Looking down at 30° (roseonline-like's default) from behind the spawn.
pub const CHASE_START_PITCH: f32 = FRAC_PI_6;
pub const CHASE_START_YAW: f32 = 0.6;
/// About 20° below the horizon (roseonline-like's chase camera allows -20°); up to the
/// orbit camera's [`MAX_PITCH`] above it.
pub const CHASE_MIN_PITCH: f32 = -0.35;
/// How fast the camera goes back out after a hill pulled it in, in meters per second
/// (roseonline-like's `CollidableChaseCamera`).
pub const CHASE_RETURN_SPEED: f32 = 10.0;
/// How far above the ground the line from the aim point to the eye stays, in meters
/// (roseonline-like's `COLLISION_BUFFER`). The near plane is 0.1 m from the eye and its
/// corners about 0.131 m away at 16:9 (0.145 m at 21:9); on the test cell's steepest
/// slope, 48°, they need about 0.131 / cos 48° = 0.20 m of vertical clearance.
pub const CHASE_GROUND_MARGIN: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrbitCamera {
    pub target: Vec3,
    /// Rotation around the vertical axis, in radians. 0 = camera on the +Z side.
    pub yaw: f32,
    /// Angle above the horizon, in radians. Positive = looking down at the target.
    pub pitch: f32,
    pub distance: f32,
    /// How far zooming out goes.
    pub max_distance: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            target: Vec3::new(0.0, 1.0, 0.0),
            yaw: 0.6,
            pitch: 0.45,
            distance: 12.0,
            max_distance: MAX_DISTANCE,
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
        self.distance =
            (self.distance * 0.9_f32.powf(lines)).clamp(MIN_DISTANCE, self.max_distance);
    }
}

/// The ROSE-style chase camera: an orbit around the character's head (the **aim point**),
/// turned by dragging and zoomed by the wheel, that never goes into the ground.
///
/// Every frame, after the character is placed, [`Self::follow`] casts **one ray against
/// the ground raised by a margin**: `rol-world`'s exact raycast from the aim point lowered
/// by the margin, along the direction to the wanted eye, which is the same ray against
/// `height(x, z) + margin`. The eye stops at the hit. The aim point is above that raised
/// surface (1.6 m against 0.5 m), so the whole segment from the aim point to the eye stays
/// at least a margin above the ground: a hill between the character and the camera, or
/// ground just behind it, pulls the eye **closer along the same line**. It is never lifted
/// straight up, which would move the aim point off the image's center; the view's
/// direction keeps coming from the angles (milestone 3's rule, [`OrbitCamera::viewpoint`]).
/// Pulling in is immediate (the camera is never inside a hill, even for one frame); going
/// back out is gradual, at [`CHASE_RETURN_SPEED`], so the view does not jump.
///
/// Presentation: it reads the ground, it never changes the simulation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChaseCamera {
    /// The orbit this frame: its target is the aim point, its distance the one the ground
    /// allows (may be shorter than [`CHASE_MIN_DISTANCE`], or the camera would enter a hill
    /// close behind the character).
    pub orbit: OrbitCamera,
    /// The distance the wheel chose, from [`CHASE_MIN_DISTANCE`] to [`CHASE_MAX_DISTANCE`].
    pub wanted_distance: f32,
    /// Whether the ground held the camera closer than wanted last frame: then it goes back
    /// out gradually.
    pulled_in: bool,
}

impl Default for ChaseCamera {
    fn default() -> Self {
        Self {
            orbit: OrbitCamera {
                target: Vec3::new(SPAWN.x, AIM_HEIGHT, SPAWN.y),
                yaw: CHASE_START_YAW,
                pitch: CHASE_START_PITCH,
                distance: CHASE_START_DISTANCE,
                max_distance: CHASE_MAX_DISTANCE,
            },
            wanted_distance: CHASE_START_DISTANCE,
            pulled_in: false,
        }
    }
}

impl ChaseCamera {
    /// Mouse drag in pixels, like the orbit camera, within the chase camera's pitch limits.
    pub fn orbit(&mut self, delta_x: f32, delta_y: f32) {
        self.orbit.orbit(delta_x, delta_y);
        self.orbit.pitch = self.orbit.pitch.clamp(CHASE_MIN_PITCH, MAX_PITCH);
    }

    /// Scroll wheel in "lines": changes the wanted distance, not the pulled-in one.
    pub fn zoom(&mut self, lines: f32) {
        self.wanted_distance = (self.wanted_distance * 0.9_f32.powf(lines))
            .clamp(CHASE_MIN_DISTANCE, CHASE_MAX_DISTANCE);
    }

    /// Follows the aim point (the character's head, where it was drawn this frame) and
    /// keeps the line to the eye out of the ground; `dt` is the frame's time in seconds.
    pub fn follow(&mut self, aim: Vec3, ground: &(impl Ground + ?Sized), dt: f32) {
        self.orbit.target = aim;
        let clear = self.clear_distance(ground);
        self.orbit.distance = if self.pulled_in {
            (self.orbit.distance + CHASE_RETURN_SPEED * dt).min(clear)
        } else {
            clear
        };
        self.pulled_in = self.orbit.distance < self.wanted_distance;
    }

    /// How far from the aim point the eye may be along the view's line: the wanted
    /// distance, or less where the line would come within the margin of the ground. Where
    /// there is no ground (outside the loaded cells) the ray is the only check there.
    pub fn clear_distance(&self, ground: &(impl Ground + ?Sized)) -> f32 {
        let start = self.orbit.target - Vec3::Y * CHASE_GROUND_MARGIN;
        ground
            .raycast(
                start,
                self.orbit.offset_direction(),
                0.0,
                self.wanted_distance,
            )
            .map_or(self.wanted_distance, |hit| hit.distance)
    }
}

/// What the camera looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    /// The chase camera following the character: the game.
    Character,
    /// The test objects on the terrain's flat area.
    Main,
    /// The area around the origin, from above at an angle.
    Overview,
    /// The cube 8 km from the origin.
    Far,
}

impl ViewMode {
    /// How the statistics overlay names this view and the `F` key's effect.
    pub fn label(self) -> &'static str {
        match self {
            Self::Character => "character (F: main scene)",
            Self::Main => "main scene (F: overview)",
            Self::Overview => "overview around the origin (F: far view)",
            Self::Far => "far view, 8 km from the origin (F: character)",
        }
    }

    /// The view `F` switches to.
    pub fn next(self) -> Self {
        match self {
            Self::Character => Self::Main,
            Self::Main => Self::Overview,
            Self::Overview => Self::Far,
            Self::Far => Self::Character,
        }
    }
}

/// One camera per view; `F` cycles through them. The character view is the game and the
/// start view; the others are developer views.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cameras {
    pub character: ChaseCamera,
    pub main: OrbitCamera,
    pub overview: OrbitCamera,
    pub far: OrbitCamera,
    pub view: ViewMode,
}

impl Default for Cameras {
    fn default() -> Self {
        Self {
            character: ChaseCamera::default(),
            main: OrbitCamera::default(),
            overview: OVERVIEW,
            far: OrbitCamera {
                target: FAR_CUBE_CENTER,
                max_distance: FAR_MAX_DISTANCE,
                ..OrbitCamera::default()
            },
            view: ViewMode::Character,
        }
    }
}

impl Cameras {
    /// The active view's orbit (for the chase camera, its orbit this frame).
    pub fn active(&self) -> &OrbitCamera {
        match self.view {
            ViewMode::Character => &self.character.orbit,
            ViewMode::Main => &self.main,
            ViewMode::Overview => &self.overview,
            ViewMode::Far => &self.far,
        }
    }

    /// The `F` key: character, main, overview, far, character...
    pub fn cycle(&mut self) {
        self.view = self.view.next();
    }

    /// Mouse drag in pixels: turns the active camera.
    pub fn orbit(&mut self, delta_x: f32, delta_y: f32) {
        match self.view {
            ViewMode::Character => self.character.orbit(delta_x, delta_y),
            ViewMode::Main => self.main.orbit(delta_x, delta_y),
            ViewMode::Overview => self.overview.orbit(delta_x, delta_y),
            ViewMode::Far => self.far.orbit(delta_x, delta_y),
        }
    }

    /// Scroll wheel in "lines": zooms the active camera.
    pub fn zoom(&mut self, lines: f32) {
        match self.view {
            ViewMode::Character => self.character.zoom(lines),
            ViewMode::Main => self.main.zoom(lines),
            ViewMode::Overview => self.overview.zoom(lines),
            ViewMode::Far => self.far.zoom(lines),
        }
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
    use rol_world::Heightmap;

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

    /// Milestone 5: the main view zooms out to about 300 m, enough to look over the cell.
    /// (Changed by design in milestone 6: the start view is the character's, so the test
    /// selects the main view.)
    #[test]
    fn main_view_zooms_out_to_about_300_m() {
        let mut cameras = Cameras {
            view: ViewMode::Main,
            ..Cameras::default()
        };
        cameras.zoom(-1000.0);
        assert!(
            (280.0..=320.0).contains(&cameras.main.distance),
            "{}",
            cameras.main.distance
        );
        // the far view keeps its milestone 3 limit
        cameras.view = ViewMode::Far;
        cameras.zoom(-1000.0);
        assert_eq!(cameras.far.distance, FAR_MAX_DISTANCE);
        // and the overview, already further away, zooms on from where it is
        cameras.view = ViewMode::Overview;
        cameras.zoom(1.0);
        assert!((cameras.overview.distance - OVERVIEW.distance * 0.9).abs() < 1e-3);
    }

    /// Changed by design (milestone 6, D5): the character view starts the cycle.
    #[test]
    fn f_cycles_character_main_overview_far() {
        let mut cameras = Cameras::default();
        let mut seen = vec![cameras.view];
        for _ in 0..4 {
            cameras.cycle();
            seen.push(cameras.view);
        }
        assert_eq!(
            seen,
            [
                ViewMode::Character,
                ViewMode::Main,
                ViewMode::Overview,
                ViewMode::Far,
                ViewMode::Character
            ]
        );
        for view in [
            ViewMode::Character,
            ViewMode::Main,
            ViewMode::Overview,
            ViewMode::Far,
        ] {
            assert!(view.label().contains("F: "), "{view:?}");
        }
    }

    /// The spawn point is outside what the main view's default camera sees (milestone 6,
    /// D5), so the acceptance tests of milestones 3 to 5 see no capsule: every corner of
    /// the capsule's box projects outside the image or behind the eye.
    #[test]
    fn the_spawn_point_is_outside_the_main_view() {
        use super::super::character::{CHARACTER_HEIGHT, CHARACTER_RADIUS};
        let viewpoint = Cameras::default().main.viewpoint();
        for aspect_ratio in [16.0 / 9.0, 21.0 / 9.0, 4.0 / 3.0] {
            for corner in 0..8 {
                let pick =
                    |bit: u32, low: f32, high: f32| if corner & bit == 0 { low } else { high };
                let point = Vec3::new(
                    SPAWN.x + pick(1, -CHARACTER_RADIUS, CHARACTER_RADIUS),
                    pick(2, 0.0, CHARACTER_HEIGHT),
                    SPAWN.y + pick(4, -CHARACTER_RADIUS, CHARACTER_RADIUS),
                );
                let clip = viewpoint.view_proj_relative(aspect_ratio)
                    * (point - viewpoint.eye).extend(1.0);
                let ndc = clip.truncate() / clip.w;
                assert!(
                    clip.w <= 0.0 || ndc.x.abs() > 1.0 || ndc.y.abs() > 1.0,
                    "{point} projects to {ndc} at aspect {aspect_ratio}"
                );
            }
        }
    }

    fn flat() -> Heightmap {
        Heightmap::flat(129, 1.0, glam::Vec2::new(-64.0, -64.0), 0.0).expect("valid")
    }

    /// On flat ground nothing is pulled in, whatever the angle above the margin's reach.
    #[test]
    fn on_flat_ground_the_chase_camera_stays_at_the_wanted_distance() {
        let ground = flat();
        let mut chase = ChaseCamera::default();
        chase.follow(Vec3::new(0.0, AIM_HEIGHT, 0.0), &ground, 1.0 / 60.0);
        assert_eq!(chase.orbit.distance, CHASE_START_DISTANCE);
        assert_eq!(chase.orbit.target, Vec3::new(0.0, AIM_HEIGHT, 0.0));
        // looking up from low down the line meets the raised ground: at -20° the eye
        // stops where the line from 1.1 m above the ground (1.6 - 0.5) reaches it
        chase.orbit(0.0, -1_000_000.0);
        chase.follow(Vec3::new(0.0, AIM_HEIGHT, 0.0), &ground, 1.0 / 60.0);
        let expected = (AIM_HEIGHT - CHASE_GROUND_MARGIN) / (-CHASE_MIN_PITCH).sin();
        assert!(
            (chase.orbit.distance - expected).abs() < 1e-3,
            "{}",
            chase.orbit.distance
        );
    }

    /// A wall of ground behind the character pulls the camera in at once; once the wall
    /// is gone, it goes back out at its rate, never beyond the wanted distance.
    #[test]
    fn a_wall_pulls_the_camera_in_at_once_and_it_eases_back_out() {
        // a wall 20 m high from 4 m behind the character (the camera is on its +z side at
        // yaw 0) outwards
        let wall = Heightmap::new(
            65,
            65,
            1.0,
            glam::Vec2::new(-32.0, -32.0),
            (0..65 * 65)
                .map(|index| if index / 65 >= 32 + 4 { 20.0 } else { 0.0 })
                .collect(),
        )
        .expect("valid");
        let mut chase = ChaseCamera::default();
        chase.orbit.yaw = 0.0;
        let aim = Vec3::new(0.0, AIM_HEIGHT, 0.0);
        let dt = 0.1;
        chase.follow(aim, &wall, dt);
        let pulled = chase.orbit.distance;
        assert!(pulled < 4.0 / CHASE_START_PITCH.cos(), "{pulled}");
        assert!(pulled < CHASE_MIN_DISTANCE * 3.0);
        // the wall is gone: back out at 10 m/s, one step per frame
        let ground = flat();
        chase.follow(aim, &ground, dt);
        assert!((chase.orbit.distance - (pulled + CHASE_RETURN_SPEED * dt)).abs() < 1e-5);
        for _ in 0..100 {
            chase.follow(aim, &ground, dt);
        }
        assert_eq!(chase.orbit.distance, CHASE_START_DISTANCE);
    }

    #[test]
    fn chase_zoom_and_pitch_are_clamped() {
        let mut chase = ChaseCamera::default();
        chase.zoom(1000.0);
        assert_eq!(chase.wanted_distance, CHASE_MIN_DISTANCE);
        chase.zoom(-1000.0);
        assert_eq!(chase.wanted_distance, CHASE_MAX_DISTANCE);
        chase.orbit(0.0, 1_000_000.0);
        assert_eq!(chase.orbit.pitch, MAX_PITCH);
        chase.orbit(0.0, -1_000_000.0);
        assert_eq!(chase.orbit.pitch, CHASE_MIN_PITCH);
        // the wheel changes the wanted distance only; the frame's comes from `follow`
        assert_eq!(chase.orbit.distance, CHASE_START_DISTANCE);
        // the cameras send the character view's input to the chase camera
        let mut cameras = Cameras::default();
        cameras.zoom(1000.0);
        assert_eq!(cameras.character.wanted_distance, CHASE_MIN_DISTANCE);
        assert_eq!(cameras.main, OrbitCamera::default());
    }

    /// The overview sees the area around the origin, milestone 5's test cell: its corners,
    /// at the lowest and highest heights the hills may have, project inside the image (16:9,
    /// the capture's shape). Changed by design (milestone 7): the terrain is a region of
    /// cells streamed around the character, so the top of the image must look past the
    /// cells the spawn's ring loads (at the horizon map's terrain since milestone 8).
    #[test]
    fn overview_sees_the_area_around_the_origin_and_beyond_the_ring() {
        let camera = Cameras::default().overview;
        for x in [-128.0, 128.0] {
            for z in [-128.0, 128.0] {
                for y in [-20.0, 60.0] {
                    let ndc = project(&camera, 16.0 / 9.0, Vec3::new(x, y, z));
                    assert!(
                        ndc.x.abs() < 0.95 && ndc.y.abs() < 0.95,
                        "corner ({x}, {y}, {z}) projects to {ndc}"
                    );
                }
            }
        }
        // the top of the image meets the ground plane beyond every cell the spawn's ring
        // loads: at most the unload radius from the spawn, plus a cell's diagonal
        let top_pitch = camera.pitch - VERTICAL_FOV / 2.0;
        assert!(top_pitch > 0.0);
        let eye = camera.eye();
        let reach = eye.y / top_pitch.tan();
        let ring = SPAWN.length() + 600.0 + 256.0 * 2.0_f32.sqrt();
        let farthest = eye.x.hypot(eye.z) + ring;
        assert!(
            reach > farthest,
            "the top of the image meets the ground {reach} m away, inside the loaded cells"
        );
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

        cameras.view = ViewMode::Far;
        assert_eq!(cameras.active().target, FAR_CUBE_CENTER);
        let yaw = cameras.far.yaw;
        cameras.advance(1.0);
        assert!((cameras.far.yaw - (yaw + FAR_ORBIT_SPEED)).abs() < 1e-6);
        assert_eq!(cameras.far.distance, OrbitCamera::default().distance);
    }
}
