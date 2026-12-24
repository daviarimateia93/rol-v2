//! A ray against the ground: where the mouse points (milestone 5), the chase camera
//! (milestone 6), line of sight on the server (milestone 14).
//!
//! The answer is exact, not a fixed-step march (milestone 5, D11), and **watertight**: no
//! ray can slip through the surface, not even exactly along a triangle edge or the
//! diagonal.
//!
//! - **Walking the grid (DDA)**: the ray is followed square by square through the grid,
//!   in order, the way a line is drawn on a grid of pixels (a *digital differential
//!   analyzer*): at each step it moves to the neighbor square whose border it crosses
//!   first. Only the squares the ray really crosses are visited, and the first hit found
//!   is the first along the ray: a thin ridge is never skipped.
//! - **The sign test**: inside each square the ray crosses at most two triangles (it may
//!   cross the diagonal once). Along the piece of ray inside one triangle, "the ray's
//!   height minus the triangle's plane" changes linearly; where it goes from positive
//!   (above the ground) to zero or below, the ray meets the ground, and the exact point is
//!   where that line crosses zero. The value at the end of one piece is reused as the
//!   start of the next, so the sequence of signs along the ray has no gaps: since the
//!   surface is continuous, a ray that goes from above to below must show a sign change
//!   somewhere. A generic ray-triangle test computes each triangle on its own and can let
//!   a ray pass exactly between two of them.
//! - Before walking, the ray is clipped to the box the heightmap occupies (its square in
//!   x and z, its range of heights in y): a ray passing above the terrain ends at once.

use glam::Vec3;

use super::heightmap::{Half, Heightmap};

/// Extra height above and below the heightmap's range kept in the clipping box, so a ray
/// is followed from a little above the highest point to a little below the lowest: the
/// sign at both ends is then certain, even on flat ground where the range is empty.
const HEIGHT_PADDING: f32 = 1.0;

/// Where a ray meets the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    /// The point on the ground, in world space.
    pub position: Vec3,
    /// From the ray's origin to the point, in meters.
    pub distance: f32,
    /// The surface normal there, as [`Heightmap::normal`] gives it.
    pub normal: Vec3,
}

/// A ray in the grid's space: x and z in samples from the corner, y in meters. The same
/// `t` gives the same point as in the world, so distances need no conversion.
struct GridRay {
    origin: Vec3,
    direction: Vec3,
}

impl GridRay {
    fn at(&self, t: f32) -> Vec3 {
        self.origin + self.direction * t
    }
}

impl Heightmap {
    /// The first point where the ray from `origin` along `direction` (any length; it is
    /// normalized) meets the ground, between `t_min` and `t_max` meters from the origin, or
    /// `None`. Only a ray coming from above counts: one starting below the ground (inside
    /// a hill) meets it only after coming out. A ray starting exactly on the ground hits
    /// at its start. The interval lets a region-level raycast (milestone 7) drive each
    /// cell's, and makes line of sight a segment.
    pub fn raycast(&self, origin: Vec3, direction: Vec3, t_min: f32, t_max: f32) -> Option<RayHit> {
        let direction = direction.try_normalize()?;
        if !origin.is_finite() || t_min.is_nan() || t_max.is_nan() || t_min > t_max {
            return None;
        }
        let t = self.raycast_piece(origin, direction, t_min, t_max, &mut None)?;
        let position = origin + direction * t;
        Some(RayHit {
            position,
            distance: t,
            normal: self.clamped_normal(position.x, position.z),
        })
    }

    /// The `t` of the first hit of the ray from `origin` along the unit `direction` between
    /// `t_start` and `t_end`, inside this heightmap. `previous` is the "height above the
    /// ground" where the ray's previous piece ended (`None` for a ray starting here): a
    /// region-level raycast (milestone 7) drives each cell's with it, so the value carried
    /// from square to square inside a cell is carried across cell borders too, and no
    /// sign change is lost between two cells. On return it holds the value where this piece
    /// ended, or `None` when the ray left the heights' box (the next piece starts fresh,
    /// at least the padding away from the ground).
    pub(crate) fn raycast_piece(
        &self,
        origin: Vec3,
        direction: Vec3,
        t_start: f32,
        t_end: f32,
        previous: &mut Option<f32>,
    ) -> Option<f32> {
        let spacing = self.spacing();
        let corner = self.corner();
        let ray = GridRay {
            origin: Vec3::new(
                (origin.x - corner.x) / spacing,
                origin.y,
                (origin.z - corner.y) / spacing,
            ),
            direction: Vec3::new(direction.x / spacing, direction.y, direction.z / spacing),
        };
        self.grid_raycast(&ray, t_start, t_end, previous)
    }

    /// The `t` of the first hit, walking the squares in order.
    fn grid_raycast(
        &self,
        ray: &GridRay,
        t_min: f32,
        t_max: f32,
        previous: &mut Option<f32>,
    ) -> Option<f32> {
        let squares = self.side() - 1;
        let last = squares as f32;
        let (low, high) = self.height_range();
        let box_min = Vec3::new(0.0, low - HEIGHT_PADDING, 0.0);
        let box_max = Vec3::new(last, high + HEIGHT_PADDING, last);

        // clip [t_min, t_max] to the box, one pair of parallel planes (a "slab") at a time:
        // first the heightmap's square in x and z, then its heights
        let slab = |axis: usize, (start, end): (f32, f32)| -> Option<(f32, f32)> {
            let (o, d) = (ray.origin[axis], ray.direction[axis]);
            if d == 0.0 {
                return (o >= box_min[axis] && o <= box_max[axis]).then_some((start, end));
            }
            let (a, b) = ((box_min[axis] - o) / d, (box_max[axis] - o) / d);
            Some((start.max(a.min(b)), end.min(a.max(b))))
        };
        let square = slab(2, slab(0, (t_min, t_max))?)?;
        if square.0 > square.1 || !square.0.is_finite() {
            return None;
        }
        // outside the heights' box the ray is clearly above (or below) the ground: no sign
        // change there, and the value carried over would belong to another point
        let Some((start, end)) =
            slab(1, square).filter(|&(low_t, high_t)| low_t <= high_t && low_t.is_finite())
        else {
            *previous = None;
            return None;
        };
        if start > square.0 {
            // the piece enters the heights' box past its start: start fresh at its edge
            *previous = None;
        }

        // the square where the clipped ray starts
        let entry = ray.at(start);
        let (dx, dz) = (ray.direction.x, ray.direction.z);
        let mut i = first_square(entry.x, dx, squares);
        let mut j = first_square(entry.z, dz, squares);

        let mut t = start;
        // "height above the ground" where the previous piece ended: the next piece starts
        // from the same value, so no sign change is lost between pieces
        let hit = loop {
            // where the ray leaves this square through an x or a z border
            let leave_x = border_crossing(ray.origin.x, dx, i);
            let leave_z = border_crossing(ray.origin.z, dz, j);
            let square_end = leave_x.min(leave_z).min(end).max(t);
            if let Some(hit) = self.walk_square(ray, i, j, t, square_end, previous) {
                break Some(hit);
            }
            if square_end >= end {
                break None;
            }
            // through a vertex both borders are crossed at once
            let mut moved = true;
            if leave_x <= leave_z {
                moved &= step(i, dx, squares).map(|next| i = next).is_some();
            }
            if leave_z <= leave_x {
                moved &= step(j, dz, squares).map(|next| j = next).is_some();
            }
            if !moved {
                break None;
            }
            t = square_end;
        };
        if hit.is_none() && end < square.1 {
            // the piece leaves the heights' box before the square's end
            *previous = None;
        }
        hit
    }

    /// Follows the ray across square `(i, j)` from `start` to `end`, through one or both of
    /// its triangles, and returns the `t` where it meets the ground, if it does.
    fn walk_square(
        &self,
        ray: &GridRay,
        i: u32,
        j: u32,
        start: f32,
        end: f32,
        previous: &mut Option<f32>,
    ) -> Option<f32> {
        let (fi, fj) = (i as f32, j as f32);
        // which side of the diagonal (fx - fz >= 0: the +x triangle)
        let side_of_diagonal = |t: f32| {
            let point = ray.at(t);
            (point.x - fi) - (point.z - fj)
        };
        let (g_start, g_end) = (side_of_diagonal(start), side_of_diagonal(end));
        let half = |g: f32| if g >= 0.0 { Half::PlusX } else { Half::PlusZ };

        let crosses = (g_start > 0.0 && g_end < 0.0) || (g_start < 0.0 && g_end > 0.0);
        let pieces = if crosses {
            let middle = (start + (end - start) * g_start / (g_start - g_end)).clamp(start, end);
            [
                Some((start, middle, half(g_start))),
                Some((middle, end, half(g_end))),
            ]
        } else {
            [Some((start, end, half(g_start + g_end))), None]
        };

        for (from, to, half) in pieces.into_iter().flatten() {
            let above = |t: f32| {
                let point = ray.at(t);
                point.y - self.triangle_height(i, j, half, point.x - fi, point.z - fj)
            };
            let first = previous.is_none();
            let above_from = previous.unwrap_or_else(|| above(from));
            if first && above_from == 0.0 {
                // the ray starts on the ground
                return Some(from);
            }
            let above_to = above(to);
            *previous = Some(above_to);
            if above_from > 0.0 && above_to <= 0.0 {
                // the height above the ground falls linearly along the piece: find its zero
                let fraction = above_from / (above_from - above_to);
                return Some((from + (to - from) * fraction).clamp(from, to));
            }
        }
        None
    }
}

/// The square a ray at grid coordinate `position` moving by `direction` per meter is in
/// (`squares` squares per side). On a border, the square it moves into.
fn first_square(position: f32, direction: f32, squares: u32) -> u32 {
    let floor = position.floor();
    let mut square = floor as i64;
    if direction < 0.0 && position == floor {
        square -= 1;
    }
    square.clamp(0, i64::from(squares) - 1) as u32
}

/// The `t` where a ray moving by `direction` per meter from `origin` crosses the border of
/// square `square` it is heading to, or infinity if it never does.
fn border_crossing(origin: f32, direction: f32, square: u32) -> f32 {
    if direction > 0.0 {
        ((square + 1) as f32 - origin) / direction
    } else if direction < 0.0 {
        (square as f32 - origin) / direction
    } else {
        f32::INFINITY
    }
}

/// The next square along `direction`, or `None` when the ray leaves the grid.
fn step(square: u32, direction: f32, squares: u32) -> Option<u32> {
    if direction > 0.0 {
        (square + 1 < squares).then_some(square + 1)
    } else {
        square.checked_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec2;

    use super::*;
    use crate::heightmap::tests::from_function;

    fn flat(height: f32) -> Heightmap {
        Heightmap::flat(9, 1.0, Vec2::new(-4.0, -4.0), height).expect("valid")
    }

    fn assert_hit(hit: Option<RayHit>, position: Vec3, distance: f32) {
        let hit = hit.unwrap_or_else(|| panic!("expected a hit at {position}"));
        assert!(
            hit.position.distance(position) < 1e-4,
            "hit at {}, expected {position}",
            hit.position
        );
        assert!(
            (hit.distance - distance).abs() < 1e-4,
            "distance {}, expected {distance}",
            hit.distance
        );
    }

    #[test]
    fn vertical_ray_hits_flat_ground_below_it() {
        let ground = flat(2.0);
        let hit = ground.raycast(Vec3::new(0.3, 10.0, -1.7), Vec3::NEG_Y, 0.0, f32::INFINITY);
        assert_hit(hit, Vec3::new(0.3, 2.0, -1.7), 8.0);
        assert_eq!(hit.expect("hit").normal, Vec3::Y);
        // exactly above a sample, and exactly above a border between squares
        let hit = ground.raycast(Vec3::new(1.0, 5.0, 1.0), Vec3::NEG_Y, 0.0, 100.0);
        assert_hit(hit, Vec3::new(1.0, 2.0, 1.0), 3.0);
        let hit = ground.raycast(Vec3::new(1.0, 5.0, 0.5), Vec3::NEG_Y, 0.0, 100.0);
        assert_hit(hit, Vec3::new(1.0, 2.0, 0.5), 3.0);
    }

    #[test]
    fn slanted_ray_hits_a_tilted_plane_at_the_exact_point() {
        let (a, b, c) = (0.25, -0.5, 3.0);
        let ground = from_function(17, 0.5, Vec2::new(-4.0, -4.0), |x, z| a * x + b * z + c);
        let origin = Vec3::new(-3.0, 20.0, 3.5);
        let direction = Vec3::new(0.4, -1.0, -0.3).normalize();
        // the ray's height minus the plane is linear in t: solve it in f64
        let (o, d) = (origin.as_dvec3(), direction.as_dvec3());
        let (a64, b64, c64) = (f64::from(a), f64::from(b), f64::from(c));
        let t = (a64 * o.x + b64 * o.z + c64 - o.y) / (d.y - a64 * d.x - b64 * d.z);
        let expected = (o + d * t).as_vec3();
        let hit = ground.raycast(origin, direction, 0.0, f32::INFINITY);
        assert_hit(hit, expected, t as f32);
        let normal = hit.expect("hit").normal;
        assert!(normal.distance(Vec3::new(-a, 1.0, -b).normalize()) < 1e-5);
    }

    /// A ridge between the ray and a lower valley: the near slope is hit, not the far one.
    #[test]
    fn ray_hits_the_near_side_of_a_ridge() {
        // a ridge 6 m high along x = 0, ground at 0 elsewhere
        let ground = from_function(17, 1.0, Vec2::new(-8.0, -8.0), |x, _| {
            (6.0 - 3.0 * x.abs()).max(0.0)
        });
        // from the -x side, aimed down at a point behind the ridge (x = 4, y = 0)
        let origin = Vec3::new(-7.0, 4.0, 0.25);
        let target = Vec3::new(4.0, 0.0, 0.25);
        let hit = ground
            .raycast(origin, target - origin, 0.0, f32::INFINITY)
            .expect("the ridge is in the way");
        assert!(hit.position.x < 0.0, "hit the far side: {}", hit.position);
        assert!(hit.position.x > -2.0, "{}", hit.position);
        let height = ground
            .height(hit.position.x, hit.position.z)
            .expect("inside");
        assert!((hit.position.y - height).abs() < 1e-4);
        // the near slope faces -x
        assert!(hit.normal.x < 0.0, "{}", hit.normal);
    }

    #[test]
    fn grazing_ray_hits_a_gentle_slope_far_away() {
        // rising 1 m every 50 m along +x
        let ground = from_function(65, 1.0, Vec2::new(0.0, 0.0), |x, _| x * 0.02);
        let origin = Vec3::new(0.0, 0.5, 10.3);
        // descending 1 m every 200 m: meets the slope where 0.5 - x/200 = x/50, x = 20
        let direction = Vec3::new(1.0, -0.005, 0.0);
        let hit = ground
            .raycast(origin, direction, 0.0, f32::INFINITY)
            .expect("hit");
        assert!((hit.position.x - 20.0).abs() < 1e-3, "{}", hit.position);
        assert!((hit.position.y - 0.4).abs() < 1e-4, "{}", hit.position);
    }

    #[test]
    fn ray_starting_outside_the_cell_enters_it() {
        let ground = flat(0.0);
        // from outside the -x edge, going down into the cell: 3 m down every 2 m along x
        let origin = Vec3::new(-10.0, 12.0, 1.5);
        let hit = ground.raycast(origin, Vec3::new(2.0, -3.0, 0.0), 0.0, f32::INFINITY);
        assert_hit(hit, Vec3::new(-2.0, 0.0, 1.5), 13.0_f32.sqrt() * 4.0);
        // from far outside a corner, diagonally
        let origin = Vec3::new(-14.0, 12.0, -14.0);
        let hit = ground.raycast(origin, Vec3::new(1.0, -1.2, 1.0), 0.0, f32::INFINITY);
        let travelled = Vec3::new(10.0, -12.0, 10.0);
        assert_hit(hit, origin + travelled, travelled.length());
    }

    #[test]
    fn rays_that_miss_return_none() {
        let ground = flat(0.0);
        let cases = [
            // above, going up
            (Vec3::new(0.0, 5.0, 0.0), Vec3::Y, f32::INFINITY),
            // horizontal, above the ground
            (Vec3::new(-10.0, 3.0, 0.0), Vec3::X, f32::INFINITY),
            // pointing away from the cell
            (
                Vec3::new(-10.0, 3.0, 0.0),
                Vec3::new(-1.0, -1.0, 0.0),
                f32::INFINITY,
            ),
            // too short to reach the ground
            (Vec3::new(0.0, 5.0, 0.0), Vec3::NEG_Y, 4.9),
            // passing beside the cell
            (Vec3::new(10.0, 5.0, 0.0), Vec3::NEG_Y, f32::INFINITY),
            // a zero direction
            (Vec3::new(0.0, 5.0, 0.0), Vec3::ZERO, f32::INFINITY),
        ];
        for (origin, direction, t_max) in cases {
            assert_eq!(
                ground.raycast(origin, direction, 0.0, t_max),
                None,
                "{origin} along {direction} up to {t_max}"
            );
        }
        // the interval also cuts the start: the ground is behind t_min
        assert_eq!(
            ground.raycast(Vec3::new(0.0, 5.0, 0.0), Vec3::NEG_Y, 6.0, 10.0),
            None
        );
    }

    #[test]
    fn ray_starting_below_the_ground_only_hits_after_coming_out() {
        // a hill 4 m high at the center
        let ground = from_function(17, 1.0, Vec2::new(-8.0, -8.0), |x, z| {
            (4.0 - (x.abs() + z.abs())).max(0.0)
        });
        // inside the hill, going up and out: no hit
        assert_eq!(
            ground.raycast(Vec3::new(0.0, 1.0, 0.0), Vec3::Y, 0.0, 100.0),
            None
        );
        // starting exactly on the ground: hits at its start
        let hit = ground.raycast(Vec3::new(6.0, 0.0, 0.5), Vec3::NEG_Y, 0.0, 100.0);
        assert_hit(hit, Vec3::new(6.0, 0.0, 0.5), 0.0);
    }

    #[test]
    fn the_hit_normal_is_the_query_normal_there() {
        let ground = from_function(17, 1.0, Vec2::new(-8.0, -8.0), |x, z| {
            0.1 * x * x - 0.05 * z * z + 0.3 * x * z
        });
        let hit = ground
            .raycast(
                Vec3::new(-2.3, 30.0, 1.7),
                Vec3::new(0.2, -1.0, 0.1),
                0.0,
                100.0,
            )
            .expect("hit");
        let normal = ground
            .normal(hit.position.x, hit.position.z)
            .expect("inside");
        assert!(hit.normal.distance(normal) < 1e-6);
    }

    /// A small deterministic generator for the tests (xorshift).
    struct Random(u64);

    impl Random {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 40) as f32 / (1u64 << 24) as f32
        }

        fn range(&mut self, low: f32, high: f32) -> f32 {
            low + (high - low) * self.next()
        }
    }

    /// How far above the ground a point is, or `None` outside the cell (no ground there).
    fn above(ground: &Heightmap, point: Vec3) -> Option<f32> {
        ground
            .height(point.x, point.z)
            .map(|height| point.y - height)
    }

    /// Checks one ray against a fine march along it: when the march finds a point clearly
    /// below the ground after having been clearly above it, the raycast must hit, on the
    /// ground and no later than that point; the raycast never hits off the ground. ("Clearly":
    /// by more than a rounding error, so a ray touching the ground exactly at the cell's
    /// edge, where the march and the clipping round differently, does not count.)
    fn check_against_march(ground: &Heightmap, origin: Vec3, direction: Vec3) -> bool {
        const STEP: f32 = 1e-3;
        const LENGTH: f32 = 30.0;
        const CLEARLY: f32 = 1e-4;
        let direction = direction.normalize();
        let hit = ground.raycast(origin, direction, 0.0, LENGTH);
        // a ray entering the cell through its side below the ground is not coming from above
        let mut first_below = None;
        let mut was_above = false;
        let mut step = 0;
        while step as f32 * STEP <= LENGTH {
            let t = step as f32 * STEP;
            match above(ground, origin + direction * t) {
                Some(height) if height < -CLEARLY && was_above => {
                    first_below = Some(t);
                    break;
                }
                Some(height) if height > CLEARLY => was_above = true,
                _ => {}
            }
            step += 1;
        }
        if let Some(hit) = hit {
            let on_ground = above(ground, hit.position).expect("a hit is inside the cell");
            assert!(
                on_ground.abs() < 1e-3,
                "ray {origin} {direction}: hit {on_ground} m off the ground"
            );
        }
        match (hit, first_below) {
            (Some(hit), Some(below)) => {
                assert!(
                    hit.distance <= below + 1e-4,
                    "ray {origin} {direction}: raycast at {}, but the march is below at {below}",
                    hit.distance
                );
                true
            }
            (None, Some(below)) => {
                panic!("ray {origin} {direction} slipped through: the march is below at {below}")
            }
            (Some(_), None) => true,
            (None, None) => false,
        }
    }

    /// The raycast agrees with a fine brute-force march on random heightmaps, for random
    /// rays and for the hard cases: rays exactly through vertices and along the diagonal.
    #[test]
    fn raycast_agrees_with_a_fine_march_on_random_heightmaps() {
        let mut random = Random(0x9E37_79B9_7F4A_7C15);
        let mut hits = 0;
        for map in 0..6 {
            let side = 9;
            let spacing = [1.0, 0.5, 2.0][map % 3];
            let corner = Vec2::new(random.range(-20.0, 20.0), random.range(-20.0, 20.0));
            let heights: Vec<f32> = (0..side * side).map(|_| random.range(-2.0, 3.0)).collect();
            let ground = Heightmap::new(side, side, spacing, corner, heights).expect("valid");
            let size = ground.size();

            for _ in 0..60 {
                let origin = Vec3::new(
                    corner.x + random.range(-0.2, 1.2) * size,
                    random.range(3.5, 8.0),
                    corner.y + random.range(-0.2, 1.2) * size,
                );
                let target = Vec3::new(
                    corner.x + random.range(0.0, 1.0) * size,
                    random.range(-3.0, 3.0),
                    corner.y + random.range(0.0, 1.0) * size,
                );
                hits += usize::from(check_against_march(&ground, origin, target - origin));
            }
            // straight down onto every vertex
            for j in 0..side {
                for i in 0..side {
                    let vertex = ground.sample_position(i, j);
                    let origin = vertex + Vec3::Y * 5.0;
                    assert!(check_against_march(&ground, origin, Vec3::NEG_Y));
                    // aimed exactly at a vertex from aside
                    let origin = vertex + Vec3::new(-1.3, 6.0, 0.7) * spacing;
                    hits += usize::from(check_against_march(&ground, origin, vertex - origin));
                }
            }
            // along the diagonals of the squares, through the vertices, from above
            for k in 0..side {
                let start = ground.sample_position(0, k);
                let origin = Vec3::new(start.x - spacing, 6.0, start.z - spacing);
                let toward = Vec3::new(1.0, -0.15, 1.0) * spacing;
                hits += usize::from(check_against_march(&ground, origin, toward));
                // and exactly along the diagonal, grazing from just above its height
                let along = ground.sample_position(k.min(side - 2), k.min(side - 2));
                let origin = Vec3::new(corner.x - spacing, along.y + 0.01, corner.y - spacing);
                hits += usize::from(check_against_march(
                    &ground,
                    origin,
                    Vec3::new(1.0, 0.0, 1.0),
                ));
            }
        }
        assert!(
            hits > 300,
            "only {hits} rays hit: the test checks too little"
        );
    }
}
