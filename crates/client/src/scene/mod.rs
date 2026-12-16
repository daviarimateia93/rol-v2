//! Layer 3, presentation: what the world looks like (docs/CONVENTIONS.md, section 7.1).
//!
//! For now the test scene: the cubes of milestone 2, a spinning cube 8 km from the
//! origin (the far-origin view), their debug shapes, and the cameras that look at
//! them. Later this is where the visual mirrors of server entities, the terrain's
//! presentation and the character's camera live. No GPU types here: the scene
//! hands plain render data ([`MeshInstance`]) to the renderer.
//!
//! Everything here is plain data driven by a time in seconds, so the window (clock
//! time) and the verification mode (fixed time step) show exactly the same scene
//! for the same time.

pub mod camera;

use glam::{Mat4, Vec3};

pub use camera::{Cameras, OrbitCamera, ViewMode};

use crate::debug::DebugLines;
use crate::render::{Lighting, MeshInstance};

// Indices into `Scene::objects`.
pub const GROUND: usize = 0;
pub const BURIED_CUBE: usize = 1;
pub const PILLAR: usize = 2;
pub const SPINNING_CUBE: usize = 3;
pub const FAR_CUBE: usize = 4;
const OBJECT_COUNT: usize = 5;

/// The far-origin test object, 8 km from the origin. Neither coordinate is round,
/// so both carry the rounding of large floats.
pub const FAR_CUBE_CENTER: Vec3 = Vec3::new(5000.0, 2.0, -6245.0);
const SPINNING_CUBE_CENTER: Vec3 = Vec3::new(0.0, 2.2, 0.0);
const SPINNING_CUBE_SCALE: f32 = 0.8;

pub const AXES_LENGTH: f32 = 3.0;
// Colors, linear RGB.
pub const BOX_COLOR: Vec3 = Vec3::new(1.0, 0.85, 0.1);
pub const SPHERE_COLOR: Vec3 = Vec3::new(0.2, 0.9, 1.0);
pub const GROUND_COLOR: Vec3 = Vec3::new(0.30, 0.45, 0.25);
pub const BURIED_CUBE_COLOR: Vec3 = Vec3::new(0.80, 0.55, 0.30);
pub const FAR_CUBE_COLOR: Vec3 = Vec3::new(0.15, 0.65, 0.70);

/// Every object is the 2 m cube reshaped by its model matrix (world space).
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// While the scene is this simple it holds render data directly, and the
    /// frame's extract step only borrows it (docs/CONVENTIONS.md, section 7.1).
    pub objects: Vec<MeshInstance>,
    pub lighting: Lighting,
}

impl Default for Scene {
    fn default() -> Self {
        let mut objects = [MeshInstance {
            model: Mat4::IDENTITY,
            color: Vec3::ZERO,
        }; OBJECT_COUNT];
        // `translation * rotation * scale` reads right to left: scale first, then
        // rotate, then move into place.

        // 20 x 0.2 x 20 m slab whose top face is at y = 0
        objects[GROUND] = MeshInstance {
            model: Mat4::from_translation(Vec3::new(0.0, -0.1, 0.0))
                * Mat4::from_scale(Vec3::new(10.0, 0.1, 10.0)),
            color: GROUND_COLOR,
        };
        // half sunk into the ground: the depth buffer cuts it exactly at y = 0
        objects[BURIED_CUBE] = MeshInstance {
            model: Mat4::from_translation(Vec3::new(3.5, 0.4, -1.5)) * Mat4::from_rotation_y(0.5),
            color: BURIED_CUBE_COLOR,
        };
        // non-uniform scale: tests the normal matrix
        objects[PILLAR] = MeshInstance {
            model: Mat4::from_translation(Vec3::new(-3.0, 2.0, 1.0))
                * Mat4::from_scale(Vec3::new(0.5, 2.0, 0.5)),
            color: Vec3::new(0.55, 0.55, 0.65),
        };
        // the spinning cubes get their transforms from `set_time`
        objects[SPINNING_CUBE].color = Vec3::new(0.85, 0.25, 0.20);
        objects[FAR_CUBE].color = FAR_CUBE_COLOR;

        let mut scene = Self {
            objects: objects.to_vec(),
            // a warm sun from above, a cool sky and a dark ground bounce
            lighting: Lighting {
                direction_to_sun: Vec3::new(0.5, 1.0, 0.35).normalize(),
                sun_color: Vec3::new(1.0, 0.95, 0.85),
                ambient_sky: Vec3::new(0.22, 0.26, 0.34),
                ambient_ground: Vec3::new(0.10, 0.08, 0.06),
            },
        };
        scene.set_time(0.0);
        scene
    }
}

fn spinning(center: Vec3, scale: f32, seconds: f32) -> Mat4 {
    Mat4::from_translation(center)
        * Mat4::from_rotation_y(seconds * 0.8)
        * Mat4::from_rotation_x(seconds * 0.5)
        * Mat4::from_scale(Vec3::splat(scale))
}

impl Scene {
    /// Moves the animated objects to where they are `seconds` after the start.
    pub fn set_time(&mut self, seconds: f32) {
        self.objects[SPINNING_CUBE].model =
            spinning(SPINNING_CUBE_CENTER, SPINNING_CUBE_SCALE, seconds);
        self.objects[FAR_CUBE].model = spinning(FAR_CUBE_CENTER, 1.0, seconds);
    }

    /// This frame's debug shapes: axes at the origin, a box around each cube and a
    /// sphere around the spinning one.
    pub fn draw_debug(&self, lines: &mut DebugLines) {
        lines.axes(Vec3::ZERO, AXES_LENGTH);
        for object in &self.objects {
            let (min, max) = cube_bounds(object.model);
            lines.aabb(min, max, BOX_COLOR);
        }
        // a cube's corners are sqrt(3) from its center
        lines.sphere(
            SPINNING_CUBE_CENTER,
            SPINNING_CUBE_SCALE * 3.0_f32.sqrt(),
            SPHERE_COLOR,
        );
    }
}

/// The 8 corners of the 2 m cube in object space.
pub fn cube_corners() -> [Vec3; 8] {
    std::array::from_fn(|i| {
        Vec3::new(
            if i & 1 == 0 { -1.0 } else { 1.0 },
            if i & 2 == 0 { -1.0 } else { 1.0 },
            if i & 4 == 0 { -1.0 } else { 1.0 },
        )
    })
}

/// The axis-aligned bounding box (min, max) of the cube transformed by `model`.
pub fn cube_bounds(model: Mat4) -> (Vec3, Vec3) {
    cube_corners()
        .iter()
        .map(|&corner| model.transform_point3(corner))
        .fold(
            (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
            |(min, max), point| (min.min(point), max.max(point)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_of_an_untransformed_cube_are_minus_one_to_one() {
        assert_eq!(cube_bounds(Mat4::IDENTITY), (Vec3::NEG_ONE, Vec3::ONE));
    }

    #[test]
    fn bounds_contain_a_rotated_cube() {
        let model = Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0)) * Mat4::from_rotation_y(0.7);
        let (min, max) = cube_bounds(model);
        for corner in cube_corners() {
            let point = model.transform_point3(corner);
            assert!(point.cmpge(min - 1e-5).all() && point.cmple(max + 1e-5).all());
        }
        // a rotated cube's box is wider than the cube
        assert!(max.x - min.x > 2.0);
    }

    #[test]
    fn far_cube_is_8_km_from_the_origin() {
        let scene = Scene::default();
        let center = scene.objects[FAR_CUBE].model.transform_point3(Vec3::ZERO);
        assert!((center.length() - 8000.0).abs() < 1.0, "{center}");
    }

    #[test]
    fn same_time_gives_the_same_scene() {
        let mut first = Scene::default();
        let mut second = Scene::default();
        first.set_time(1.5);
        second.set_time(0.3);
        second.set_time(1.5);
        assert_eq!(first, second);
    }
}
