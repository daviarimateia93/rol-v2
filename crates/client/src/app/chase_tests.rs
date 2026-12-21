//! The character and its chase camera over the real test cell: the committed heightmap,
//! read as milestone 5's tests read it (only `app` opens files, so these tests live here).

use std::f32::consts::TAU;

use glam::Vec3;

use super::assets::{asset_root, load_heightmap};
use super::generated_terrain::FLAT_RADIUS;
use super::generated_textures::hash;
use crate::scene::camera::{
    CHASE_GROUND_MARGIN, CHASE_MAX_DISTANCE, CHASE_MIN_DISTANCE, CHASE_MIN_PITCH, MAX_PITCH,
};
use crate::scene::character::{AIM_HEIGHT, CHARACTER_RADIUS, SPAWN};
use crate::scene::{ChaseCamera, TerrainDescription};

/// The near plane's distance from the eye (`render::Viewpoint`'s projection).
const NEAR: f32 = 0.1;

/// A seeded number in [0, 1).
fn uniform(index: u32, seed: u32) -> f32 {
    (hash(index, 0, seed) >> 8) as f32 / (1u32 << 24) as f32
}

/// For many seeded positions, yaws, pitches and wanted distances over the test cell: the
/// eye is never below the ground plus the margin where it is over the cell, the ray from
/// the aim point to the eye meets no ground, and the aim point projects to the image's
/// center.
#[test]
fn the_chase_camera_keeps_out_of_the_test_cell_and_centered_on_the_character() {
    let ground = load_heightmap(&asset_root(), &TerrainDescription::test_cell())
        .expect("the committed heightmap loads");
    let (mut pulled_in, mut checked_center) = (0, 0);
    for index in 0..3000 {
        let x = -126.0 + 252.0 * uniform(index, 1);
        let z = -126.0 + 252.0 * uniform(index, 2);
        let feet = ground.height(x, z).expect("inside the cell");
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

/// The spawn point is on the test cell's flat area at height 0: the committed heightmap is
/// exactly 0 and flat under the whole capsule, which stands inside the generator's flat
/// radius.
#[test]
fn the_spawn_point_is_on_the_flat_area_of_the_test_cell() {
    let ground = load_heightmap(&asset_root(), &TerrainDescription::test_cell())
        .expect("the committed heightmap loads");
    assert!(SPAWN.length() + CHARACTER_RADIUS < FLAT_RADIUS);
    for dx in [-CHARACTER_RADIUS, 0.0, CHARACTER_RADIUS] {
        for dz in [-CHARACTER_RADIUS, 0.0, CHARACTER_RADIUS] {
            let (x, z) = (SPAWN.x + dx, SPAWN.y + dz);
            assert_eq!(ground.height(x, z), Some(0.0), "({x}, {z})");
            assert_eq!(ground.gradient(x, z), Some(glam::Vec2::ZERO), "({x}, {z})");
        }
    }
}
