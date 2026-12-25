//! The character and its chase camera over the real test region: the cooked cells around
//! the origin, read as the game reads them (only `app` opens files, so these tests live
//! here). Changed by design (milestone 7): milestone 6's test cell became the four cells
//! around the origin, so the camera's rays cross cell borders too.

use std::f32::consts::TAU;

use glam::Vec3;
use rol_world::{CellCoord, CellRect, LoadedCells};

use rol_assets::noise::hash;
use rol_assets::terrain::FLAT_RADIUS;

use super::cooked::tests::cooked_ground;
use crate::scene::ChaseCamera;
use crate::scene::camera::{
    CHASE_GROUND_MARGIN, CHASE_MAX_DISTANCE, CHASE_MIN_DISTANCE, CHASE_MIN_PITCH, MAX_PITCH,
};
use crate::scene::character::{AIM_HEIGHT, CHARACTER_RADIUS, SPAWN};

/// The four cells around the origin.
fn central_ground() -> LoadedCells {
    cooked_ground(CellRect::new(CellCoord::new(-1, -1), 2, 2))
}

/// The near plane's distance from the eye (`render::Viewpoint`'s projection).
const NEAR: f32 = 0.1;

/// A seeded number in [0, 1).
fn uniform(index: u32, seed: u32) -> f32 {
    (hash(index, 0, seed) >> 8) as f32 / (1u32 << 24) as f32
}

/// For many seeded positions, yaws, pitches and wanted distances over the four cells around
/// the origin: the eye is never below the ground plus the margin where it is over them, the
/// ray from the aim point to the eye meets no ground, and the aim point projects to the
/// image's center.
#[test]
fn the_chase_camera_keeps_out_of_the_region_and_centered_on_the_character() {
    let ground = central_ground();
    let (mut pulled_in, mut checked_center) = (0, 0);
    for index in 0..3000 {
        let x = -250.0 + 500.0 * uniform(index, 1);
        let z = -250.0 + 500.0 * uniform(index, 2);
        let feet = ground.height(x, z).expect("inside the cells");
        let aim = Vec3::new(x, feet + AIM_HEIGHT, z);
        let mut chase = ChaseCamera::default();
        chase.orbit.yaw = TAU * uniform(index, 3);
        chase.orbit.pitch = CHASE_MIN_PITCH + (MAX_PITCH - CHASE_MIN_PITCH) * uniform(index, 4);
        chase.wanted_distance =
            CHASE_MIN_DISTANCE + (CHASE_MAX_DISTANCE - CHASE_MIN_DISTANCE) * uniform(index, 5);
        chase.follow(aim, &ground, 1.0 / 60.0);

        let distance = chase.orbit.distance;
        assert!(distance <= chase.wanted_distance, "case {index}");
        if distance < chase.wanted_distance {
            pulled_in += 1;
        }
        let eye = chase.orbit.eye();
        if let Some(height) = ground.height(eye.x, eye.z) {
            assert!(
                eye.y >= height + CHASE_GROUND_MARGIN - 1e-3,
                "case {index}: the eye at {eye} is {} m above the ground",
                eye.y - height
            );
        }
        let to_eye = eye - aim;
        if let Some(hit) = ground.raycast(aim, to_eye, 0.0, to_eye.length()) {
            panic!(
                "case {index}: ground between the aim point and the eye at {}",
                hit.position
            );
        }
        // in front of the near plane, the aim point is at the image's center
        if distance > NEAR {
            let viewpoint = chase.orbit.viewpoint();
            let clip = viewpoint.view_proj_relative(16.0 / 9.0) * (aim - viewpoint.eye).extend(1.0);
            let ndc = clip.truncate() / clip.w;
            assert!(
                ndc.x.abs() < 1e-4 && ndc.y.abs() < 1e-4,
                "case {index}: the aim point projects to {ndc}"
            );
            checked_center += 1;
        }
    }
    // the cases exercise the pulling in, and almost all of them the centering
    assert!(pulled_in > 100, "only {pulled_in} cases were pulled in");
    assert!(
        checked_center > 2900,
        "only {checked_center} cases had the aim point in view"
    );
}

/// The spawn point is on the region's flat area at height 0: the cooked cells are exactly 0
/// and flat under the whole capsule, which stands inside the generator's flat radius.
#[test]
fn the_spawn_point_is_on_the_flat_area_of_the_region() {
    let ground = central_ground();
    assert!(SPAWN.length() + CHARACTER_RADIUS < FLAT_RADIUS);
    for dx in [-CHARACTER_RADIUS, 0.0, CHARACTER_RADIUS] {
        for dz in [-CHARACTER_RADIUS, 0.0, CHARACTER_RADIUS] {
            let (x, z) = (SPAWN.x + dx, SPAWN.y + dz);
            assert_eq!(ground.height(x, z), Some(0.0), "({x}, {z})");
            assert_eq!(ground.gradient(x, z), Some(glam::Vec2::ZERO), "({x}, {z})");
        }
    }
}
