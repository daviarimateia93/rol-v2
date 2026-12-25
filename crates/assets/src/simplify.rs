//! The levels of detail of a mesh (milestone 9, D4 (b)): our own simplifier, by **half-edge
//! collapses** ordered by **quadric error metrics** (Garland and Heckbert, 1997), and each
//! level's error **measured** after simplifying.
//!
//! - **Quadrics**: every point keeps the sum of the planes of the triangles around it, as a
//!   4 x 4 symmetric matrix `Q`; `pᵀQp` is the sum of the squared distances from `p` to
//!   those planes. Collapsing an edge sums the two points' quadrics.
//! - **Half-edge collapses**: an edge `u -> v` disappears by moving `u` onto `v`, a point
//!   that already exists, at the cost `vᵀ(Qu + Qv)v`. No new position: every level's
//!   vertices are level 0's, so one vertex buffer serves the whole chain.
//! - **A priority queue with lazy invalidation**: the cheapest collapse first; when a collapse
//!   changes a neighborhood, its points' versions go up and the older entries in the queue
//!   are thrown away when they come out.
//! - **What stays in place** (scope item 4): a point on the border of an open surface moves
//!   only along a straight border, onto its neighbor on it (so the border's shape is kept);
//!   a point where texture coordinates or normals differ for the same position (a seam:
//!   several vertices welded by position for the topology) and a point between two
//!   materials (submeshes) never move.
//! - **Legal collapses only**: the **link condition** (the two points share only the
//!   neighbors of the triangles on their edge, else the surface would pinch into a
//!   non-manifold) and no triangle around may flip or flatten to nothing.
//! - **The error is measured**, not estimated (expert review on D4): a quadric sums distances
//!   to *planes*, which bounds nothing about the distance to the *surface*. After simplifying,
//!   each level's error is the **two-way Hausdorff distance** between its surface and level
//!   0's, estimated by sampling every triangle of each and finding the nearest point on the
//!   other (a uniform grid of triangles keeps that fast). The selection (the client) turns it
//!   into pixels, so it trusts a real number.
//!
//! Deterministic: the same mesh gives the same levels (ties broken by point indices).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};

use glam::{DVec3, Vec3};
use rol_cooked::MeshVertex;

/// How a chain is made.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    /// Each level aims at this share of the previous level's triangles.
    pub ratio: f32,
    /// No level goes under this many triangles.
    pub floor: usize,
    /// Levels at most, level 0 included.
    pub max_levels: usize,
    /// A level must keep at most this share of the previous one's triangles, or the chain
    /// stops (the locks leave nothing more to take).
    pub min_reduction: f32,
}

/// The props' chain (the cooker's settings, stamped with its version): half the triangles at
/// each level, down to a few dozen.
pub const PROP_SETTINGS: Settings = Settings {
    ratio: 0.5,
    floor: 48,
    max_levels: 7,
    min_reduction: 0.85,
};

/// One level: its error in meters and each submesh's triangles (indices into the vertices).
#[derive(Debug, Clone, PartialEq)]
pub struct Level {
    pub error: f32,
    pub submeshes: Vec<Vec<u32>>,
}

impl Level {
    pub fn triangle_count(&self) -> usize {
        self.submeshes.iter().map(|indices| indices.len() / 3).sum()
    }
}

/// A collapse may turn a triangle's normal by at most about 70 degrees (its cosine).
const MIN_NORMAL_COSINE: f64 = 0.35;
/// A collapse may not leave a triangle thinner than this (twice its area over its longest
/// edge squared).
const MIN_QUALITY: f64 = 0.02;

/// A plane's quadric, `[a2, ab, ac, ad, b2, bc, bd, c2, cd, d2]`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Quadric([f64; 10]);

impl Quadric {
    /// Of the plane through `point` with unit normal `n`, weighted by `weight`.
    fn plane(n: DVec3, point: DVec3, weight: f64) -> Self {
        let d = -n.dot(point);
        let (a, b, c) = (n.x, n.y, n.z);
        Self(
            [
                a * a,
                a * b,
                a * c,
                a * d,
                b * b,
                b * c,
                b * d,
                c * c,
                c * d,
                d * d,
            ]
            .map(|value| value * weight),
        )
    }

    fn add(&mut self, other: &Self) {
        for (value, more) in self.0.iter_mut().zip(other.0) {
            *value += more;
        }
    }

    /// `pᵀQp` for `p = (x, y, z, 1)`.
    fn error(&self, p: DVec3) -> f64 {
        let [a2, ab, ac, ad, b2, bc, bd, c2, cd, d2] = self.0;
        let (x, y, z) = (p.x, p.y, p.z);
        a2 * x * x
            + 2.0 * ab * x * y
            + 2.0 * ac * x * z
            + 2.0 * ad * x
            + b2 * y * y
            + 2.0 * bc * y * z
            + 2.0 * bd * y
            + c2 * z * z
            + 2.0 * cd * z
            + d2
    }
}

/// A candidate collapse in the queue: the cheapest first, ties by points.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Candidate {
    cost: f64,
    from: u32,
    to: u32,
    from_version: u32,
    to_version: u32,
}

impl Eq for Candidate {}

impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        // a max-heap: the smallest cost is the greatest
        other
            .cost
            .total_cmp(&self.cost)
            .then(other.from.cmp(&self.from))
            .then(other.to.cmp(&self.to))
    }
}

impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, Copy)]
struct Triangle {
    /// Vertex indices (what the output names).
    corners: [u32; 3],
    /// Welded points (what the topology uses).
    points: [u32; 3],
    submesh: u32,
    alive: bool,
}

/// The mesh being simplified.
struct Mesh {
    positions: Vec<DVec3>,
    /// The vertices of each point (welded by position): more than one is a seam.
    point_vertices: Vec<Vec<u32>>,
    triangles: Vec<Triangle>,
    /// The triangles around each point (alive or not; filtered when read).
    point_triangles: Vec<Vec<u32>>,
    quadrics: Vec<Quadric>,
    versions: Vec<u32>,
    alive_points: Vec<bool>,
    /// Never moves: a seam, a material border, a border's corner.
    locked: Vec<bool>,
    alive_triangles: usize,
}

impl Mesh {
    fn new(vertices: &[MeshVertex], submeshes: &[Vec<u32>]) -> Self {
        // weld by exact position
        let mut by_position = BTreeMap::new();
        let mut point_of = Vec::with_capacity(vertices.len());
        let mut positions = Vec::new();
        let mut point_vertices: Vec<Vec<u32>> = Vec::new();
        for (index, vertex) in vertices.iter().enumerate() {
            let key = vertex.position.map(f32::to_bits);
            let point = *by_position.entry(key).or_insert_with(|| {
                positions.push(Vec3::from(vertex.position).as_dvec3());
                point_vertices.push(Vec::new());
                positions.len() as u32 - 1
            });
            point_vertices[point as usize].push(index as u32);
            point_of.push(point);
        }
        let points = positions.len();
        let mut triangles = Vec::new();
        let mut point_triangles = vec![Vec::new(); points];
        let mut point_submeshes = vec![u32::MAX; points];
        let mut locked = vec![false; points];
        for (submesh, indices) in submeshes.iter().enumerate() {
            for corners in indices.as_chunks::<3>().0 {
                let points_of = corners.map(|corner| point_of[corner as usize]);
                // a triangle welded flat (two corners at one position) adds nothing
                if points_of[0] == points_of[1]
                    || points_of[1] == points_of[2]
                    || points_of[0] == points_of[2]
                {
                    continue;
                }
                let id = triangles.len() as u32;
                for &point in &points_of {
                    point_triangles[point as usize].push(id);
                    let seen = &mut point_submeshes[point as usize];
                    if *seen != u32::MAX && *seen != submesh as u32 {
                        locked[point as usize] = true;
                    }
                    *seen = submesh as u32;
                }
                triangles.push(Triangle {
                    corners: *corners,
                    points: points_of,
                    submesh: submesh as u32,
                    alive: true,
                });
            }
        }
        for (point, vertices) in point_vertices.iter().enumerate() {
            if vertices.len() > 1 {
                locked[point] = true;
            }
        }
        let mut quadrics = vec![Quadric::default(); points];
        for triangle in &triangles {
            let [a, b, c] = triangle.points.map(|p| positions[p as usize]);
            let cross = (b - a).cross(c - a);
            let area = cross.length() / 2.0;
            if area > 0.0 {
                let plane = Quadric::plane(cross / (2.0 * area), a, area);
                for &point in &triangle.points {
                    quadrics[point as usize].add(&plane);
                }
            }
        }
        let alive_triangles = triangles.len();
        let mut mesh = Self {
            positions,
            point_vertices,
            triangles,
            point_triangles,
            quadrics,
            versions: vec![0; points],
            alive_points: vec![true; points],
            locked,
            alive_triangles,
        };
        // a border's corners never move; its straight runs may (see `can_move`)
        for point in 0..points as u32 {
            let borders = mesh.border_neighbors(point);
            if !borders.is_empty() && borders.len() != 2 {
                mesh.locked[point as usize] = true;
            }
        }
        mesh
    }

    fn alive_triangles_of(&self, point: u32) -> impl Iterator<Item = &Triangle> + '_ {
        self.point_triangles[point as usize]
            .iter()
            .map(|&t| &self.triangles[t as usize])
            .filter(|t| t.alive)
    }

    /// The points sharing an alive triangle with `point`, sorted.
    fn neighbors(&self, point: u32) -> Vec<u32> {
        let mut neighbors: Vec<u32> = self
            .alive_triangles_of(point)
            .flat_map(|t| t.points)
            .filter(|&p| p != point)
            .collect();
        neighbors.sort_unstable();
        neighbors.dedup();
        neighbors
    }

    /// How many alive triangles have the edge `a`-`b`.
    fn edge_triangles(&self, a: u32, b: u32) -> usize {
        self.alive_triangles_of(a)
            .filter(|t| t.points.contains(&b))
            .count()
    }

    /// The neighbors of `point` across a border edge (an edge of one triangle).
    fn border_neighbors(&self, point: u32) -> Vec<u32> {
        self.neighbors(point)
            .into_iter()
            .filter(|&n| self.edge_triangles(point, n) == 1)
            .collect()
    }

    /// Whether `from` may move onto `to`: not locked, and on a border only along a straight
    /// border, onto its neighbor on it.
    fn can_move(&self, from: u32, to: u32) -> bool {
        if self.locked[from as usize] || self.point_vertices[to as usize].len() > 1 {
            return false;
        }
        let borders = self.border_neighbors(from);
        if borders.is_empty() {
            return true;
        }
        // two border neighbors (corners are locked): `to` is one, and the three in a line
        if !borders.contains(&to) {
            return false;
        }
        let [a, b] = [borders[0], borders[1]].map(|p| self.positions[p as usize]);
        let p = self.positions[from as usize];
        let (ab, ap) = (b - a, p - a);
        ab.cross(ap).length() <= 1e-9 * ab.length_squared().max(1e-12)
    }

    /// Whether collapsing `from` onto `to` keeps the surface sound: the link condition, no
    /// triangle flipped or flattened.
    fn is_legal(&self, from: u32, to: u32) -> bool {
        let shared = self.edge_triangles(from, to);
        if shared == 0 {
            return false;
        }
        let (a, b) = (self.neighbors(from), self.neighbors(to));
        let common = a.iter().filter(|p| b.binary_search(p).is_ok()).count();
        if common != shared {
            return false;
        }
        let target = self.positions[to as usize];
        for triangle in self.alive_triangles_of(from) {
            if triangle.points.contains(&to) {
                continue;
            }
            let [p0, p1, p2] = triangle.points.map(|p| self.positions[p as usize]);
            let before = (p1 - p0).cross(p2 - p0);
            let moved = triangle.points.map(|p| {
                if p == from {
                    target
                } else {
                    self.positions[p as usize]
                }
            });
            let after = (moved[1] - moved[0]).cross(moved[2] - moved[0]);
            // no flip, nor a turn of more than about 70 degrees
            if before.normalize_or_zero().dot(after.normalize_or_zero()) < MIN_NORMAL_COSINE {
                return false;
            }
            // no sliver: twice the area over the longest edge squared (an equilateral
            // triangle's is 0.87)
            let longest = [
                moved[1] - moved[0],
                moved[2] - moved[1],
                moved[0] - moved[2],
            ]
            .iter()
            .map(|edge| edge.length_squared())
            .fold(0.0, f64::max);
            if after.length() < MIN_QUALITY * longest {
                return false;
            }
        }
        true
    }

    fn candidate(&self, from: u32, to: u32) -> Option<Candidate> {
        if !self.can_move(from, to) {
            return None;
        }
        let mut quadric = self.quadrics[from as usize];
        quadric.add(&self.quadrics[to as usize]);
        Some(Candidate {
            cost: quadric.error(self.positions[to as usize]).max(0.0),
            from,
            to,
            from_version: self.versions[from as usize],
            to_version: self.versions[to as usize],
        })
    }

    /// Moves `from` onto `to`: its triangles take `to`'s vertex, the ones on the edge die.
    fn collapse(&mut self, from: u32, to: u32) {
        let to_vertex = self.point_vertices[to as usize][0];
        let triangles = self.point_triangles[from as usize].clone();
        for t in triangles {
            let triangle = &mut self.triangles[t as usize];
            if !triangle.alive {
                continue;
            }
            if triangle.points.contains(&to) {
                triangle.alive = false;
                self.alive_triangles -= 1;
                continue;
            }
            for k in 0..3 {
                if triangle.points[k] == from {
                    triangle.points[k] = to;
                    triangle.corners[k] = to_vertex;
                }
            }
            self.point_triangles[to as usize].push(t);
        }
        let quadric = self.quadrics[from as usize];
        self.quadrics[to as usize].add(&quadric);
        self.alive_points[from as usize] = false;
        self.versions[to as usize] += 1;
        for neighbor in self.neighbors(to) {
            self.versions[neighbor as usize] += 1;
        }
    }

    fn push_around(&self, point: u32, queue: &mut BinaryHeap<Candidate>) {
        for neighbor in self.neighbors(point) {
            queue.extend(self.candidate(point, neighbor));
            queue.extend(self.candidate(neighbor, point));
            for further in self.neighbors(neighbor) {
                queue.extend(self.candidate(neighbor, further));
            }
        }
    }

    /// Collapses the cheapest legal edges until `target` triangles are left, or none is.
    fn simplify_to(&mut self, target: usize) {
        let mut queue = BinaryHeap::new();
        for point in 0..self.positions.len() as u32 {
            if self.alive_points[point as usize] {
                for neighbor in self.neighbors(point) {
                    queue.extend(self.candidate(point, neighbor));
                }
            }
        }
        while self.alive_triangles > target {
            let Some(candidate) = queue.pop() else {
                break;
            };
            let (from, to) = (candidate.from, candidate.to);
            let current = self.alive_points[from as usize]
                && self.alive_points[to as usize]
                && self.versions[from as usize] == candidate.from_version
                && self.versions[to as usize] == candidate.to_version;
            if !current || !self.is_legal(from, to) {
                continue;
            }
            self.collapse(from, to);
            self.push_around(to, &mut queue);
        }
    }

    /// The alive triangles, by submesh, as vertex indices.
    fn submeshes(&self, count: usize) -> Vec<Vec<u32>> {
        let mut submeshes = vec![Vec::new(); count];
        for triangle in self.triangles.iter().filter(|t| t.alive) {
            submeshes[triangle.submesh as usize].extend_from_slice(&triangle.corners);
        }
        submeshes
    }
}

/// A mesh's chain of levels: level 0 its own triangles (error 0), each next level about
/// `ratio` of the previous one's, down to the floor, each with its measured error.
pub fn lod_chain(
    vertices: &[MeshVertex],
    submeshes: &[Vec<u32>],
    settings: &Settings,
) -> Vec<Level> {
    let level_0 = Level {
        error: 0.0,
        submeshes: submeshes.to_vec(),
    };
    let original = triangles_of(vertices, submeshes);
    let mut mesh = Mesh::new(vertices, submeshes);
    let mut levels = vec![level_0];
    while levels.len() < settings.max_levels {
        let previous = levels.last().expect("level 0").triangle_count();
        if previous <= settings.floor {
            break;
        }
        let target = ((previous as f32 * settings.ratio) as usize).max(settings.floor);
        mesh.simplify_to(target);
        let count = mesh.alive_triangles;
        if count as f32 > previous as f32 * settings.min_reduction {
            break;
        }
        let simplified = mesh.submeshes(submeshes.len());
        let measured = hausdorff(&original, &triangles_of(vertices, &simplified));
        // never less than the level before: a coarser level is no closer
        let error = measured.max(levels.last().expect("level 0").error);
        levels.push(Level {
            error,
            submeshes: simplified,
        });
    }
    levels
}

/// A list of triangles' corners.
fn triangles_of(vertices: &[MeshVertex], submeshes: &[Vec<u32>]) -> Vec<[Vec3; 3]> {
    submeshes
        .iter()
        .flat_map(|indices| indices.as_chunks::<3>().0.iter())
        .map(|corners| corners.map(|c| Vec3::from(vertices[c as usize].position)))
        .collect()
}

/// Samples on each triangle: its corners, its edges' midpoints and the points a third of the
/// way in, and its center.
fn samples(triangle: &[Vec3; 3]) -> impl Iterator<Item = Vec3> + '_ {
    const WEIGHTS: [[f32; 3]; 10] = [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.5, 0.5, 0.0],
        [0.0, 0.5, 0.5],
        [0.5, 0.0, 0.5],
        [1.0 / 3.0, 1.0 / 3.0, 1.0 / 3.0],
        [2.0 / 3.0, 1.0 / 6.0, 1.0 / 6.0],
        [1.0 / 6.0, 2.0 / 3.0, 1.0 / 6.0],
        [1.0 / 6.0, 1.0 / 6.0, 2.0 / 3.0],
    ];
    WEIGHTS
        .iter()
        .map(move |w| triangle[0] * w[0] + triangle[1] * w[1] + triangle[2] * w[2])
}

/// The two-way Hausdorff distance between two surfaces, estimated by sampling each
/// triangle of each and finding the nearest point on the other.
pub fn hausdorff(a: &[[Vec3; 3]], b: &[[Vec3; 3]]) -> f32 {
    one_way(a, b).max(one_way(b, a))
}

/// The largest distance from a sample of `from` to the surface `to`.
fn one_way(from: &[[Vec3; 3]], to: &[[Vec3; 3]]) -> f32 {
    if from.is_empty() || to.is_empty() {
        return 0.0;
    }
    let grid = Grid::new(from, to);
    from.iter()
        .flat_map(samples)
        .map(|point| grid.distance(point))
        .fold(0.0, f32::max)
}

/// A uniform grid of a surface's triangles, each listed in the cells its box touches.
struct Grid<'a> {
    triangles: &'a [[Vec3; 3]],
    origin: Vec3,
    size: f32,
    cells: [i32; 3],
    lists: Vec<Vec<u32>>,
}

impl<'a> Grid<'a> {
    /// The grid of `triangles`, covering `others` too (the queries come from them).
    fn new(others: &[[Vec3; 3]], triangles: &'a [[Vec3; 3]]) -> Self {
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for corner in triangles.iter().chain(others).flatten() {
            (low, high) = (low.min(*corner), high.max(*corner));
        }
        let size = ((high - low).max_element() / 16.0).max(1e-3);
        let cells = ((high - low) / size).as_ivec3().max(glam::IVec3::ZERO) + 1;
        let cells = [cells.x, cells.y, cells.z];
        let mut grid = Self {
            triangles,
            origin: low,
            size,
            cells,
            lists: vec![Vec::new(); (cells[0] * cells[1] * cells[2]) as usize],
        };
        for (index, triangle) in triangles.iter().enumerate() {
            let (a, b) = triangle
                .iter()
                .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(a, b), &p| {
                    (a.min(p), b.max(p))
                });
            let (a, b) = (grid.cell(a), grid.cell(b));
            for z in a[2]..=b[2] {
                for y in a[1]..=b[1] {
                    for x in a[0]..=b[0] {
                        let at = grid.index([x, y, z]);
                        grid.lists[at].push(index as u32);
                    }
                }
            }
        }
        grid
    }

    fn cell(&self, point: Vec3) -> [i32; 3] {
        let at = ((point - self.origin) / self.size).floor().as_ivec3();
        [0, 1, 2].map(|axis| at[axis].clamp(0, self.cells[axis] - 1))
    }

    fn index(&self, [x, y, z]: [i32; 3]) -> usize {
        ((z * self.cells[1] + y) * self.cells[0] + x) as usize
    }

    /// The distance from `point` to the nearest triangle: rings of cells around its cell
    /// until no farther ring can hold a nearer one.
    fn distance(&self, point: Vec3) -> f32 {
        let center = self.cell(point);
        let mut best = f32::INFINITY;
        let rings = self.cells.iter().max().copied().unwrap_or(1);
        for ring in 0..=rings {
            for z in center[2] - ring..=center[2] + ring {
                for y in center[1] - ring..=center[1] + ring {
                    for x in center[0] - ring..=center[0] + ring {
                        let on_ring = (x - center[0]).abs() == ring
                            || (y - center[1]).abs() == ring
                            || (z - center[2]).abs() == ring;
                        let inside = x >= 0
                            && y >= 0
                            && z >= 0
                            && x < self.cells[0]
                            && y < self.cells[1]
                            && z < self.cells[2];
                        if !on_ring || !inside {
                            continue;
                        }
                        for &t in &self.lists[self.index([x, y, z])] {
                            best = best
                                .min(point_triangle_distance(point, &self.triangles[t as usize]));
                        }
                    }
                }
            }
            // a cell `ring + 1` rings away is at least `ring` cells away
            if best <= ring as f32 * self.size {
                break;
            }
        }
        best
    }
}

/// The distance from `p` to the triangle `abc` (its nearest point: Ericson, Real-Time
/// Collision Detection, 5.1.5), computed in `f64` so a point on the triangle is at 0.
pub fn point_triangle_distance(p: Vec3, triangle: &[Vec3; 3]) -> f32 {
    let [a, b, c] = triangle.map(Vec3::as_dvec3);
    let p = p.as_dvec3();
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    let nearest = if d1 <= 0.0 && d2 <= 0.0 {
        a
    } else {
        let bp = p - b;
        let (d3, d4) = (ab.dot(bp), ac.dot(bp));
        let vc = d1 * d4 - d3 * d2;
        let cp = p - c;
        let (d5, d6) = (ab.dot(cp), ac.dot(cp));
        let vb = d5 * d2 - d1 * d6;
        let va = d3 * d6 - d5 * d4;
        if d3 >= 0.0 && d4 <= d3 {
            b
        } else if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
            a + ab * (d1 / (d1 - d3))
        } else if d6 >= 0.0 && d5 <= d6 {
            c
        } else if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
            a + ac * (d2 / (d2 - d6))
        } else if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
            b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)))
        } else {
            let denominator = 1.0 / (va + vb + vc);
            a + ab * (vb * denominator) + ac * (vc * denominator)
        }
    };
    p.distance(nearest) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vertex(position: Vec3, normal: Vec3) -> MeshVertex {
        MeshVertex {
            position: position.to_array(),
            normal: normal.to_array(),
            uv: [position.x, position.z],
        }
    }

    /// A flat square grid of `n` x `n` squares in the xz plane, facing up.
    fn plane(n: u32) -> (Vec<MeshVertex>, Vec<u32>) {
        let side = n + 1;
        let vertices = (0..side * side)
            .map(|k| {
                vertex(
                    Vec3::new((k % side) as f32, 0.0, (k / side) as f32),
                    Vec3::Y,
                )
            })
            .collect();
        let mut indices = Vec::new();
        for z in 0..n {
            for x in 0..n {
                let at = z * side + x;
                indices.extend_from_slice(&[
                    at,
                    at + side,
                    at + 1,
                    at + 1,
                    at + side,
                    at + side + 1,
                ]);
            }
        }
        (vertices, indices)
    }

    /// The test props' sphere: an icosahedron subdivided `n` times.
    fn sphere(n: u32) -> (Vec<MeshVertex>, Vec<u32>) {
        let shape = crate::props::tests_sphere(n);
        let vertices = shape.0.iter().map(|&p| vertex(p, p.normalize())).collect();
        (vertices, shape.1)
    }

    fn settings(floor: usize) -> Settings {
        Settings {
            ratio: 0.5,
            floor,
            max_levels: 8,
            min_reduction: 0.85,
        }
    }

    /// Every triangle of every level faces the way its level-0 normals say (winding kept).
    fn keeps_winding(vertices: &[MeshVertex], level: &Level) -> bool {
        level
            .submeshes
            .iter()
            .flat_map(|s| s.as_chunks::<3>().0.iter())
            .all(|corners| {
                let [a, b, c] = corners.map(|k| Vec3::from(vertices[k as usize].position));
                let normal: Vec3 = corners
                    .iter()
                    .map(|&k| Vec3::from(vertices[k as usize].normal))
                    .sum();
                (b - a).cross(c - a).dot(normal) > 0.0
            })
    }

    /// `[check: simplifier tests]`: a flat grid collapses to its two corner triangles with no
    /// error (its border slides along its straight edges; its corners stay).
    #[test]
    fn a_flat_grid_collapses_to_two_triangles_with_error_0() {
        let (vertices, indices) = plane(6);
        let levels = lod_chain(&vertices, &[indices], &settings(2));
        let last = levels.last().expect("a level");
        assert_eq!(last.triangle_count(), 2, "{} levels", levels.len());
        // zero but for the rounding of the distances (computed in f64)
        assert!(levels.iter().all(|level| level.error < 1e-9), "{levels:?}");
        let corners: std::collections::BTreeSet<u32> = last.submeshes[0].iter().copied().collect();
        assert_eq!(corners, [0, 6, 42, 48].into(), "the four corners");
        assert!(levels.iter().all(|level| keeps_winding(&vertices, level)));
    }

    /// A sphere's levels: about half the triangles each, down to the floor, the error growing
    /// level by level, every level's vertices level 0's (one vertex buffer), winding kept.
    #[test]
    fn a_spheres_levels_halve_and_their_error_grows() {
        let (vertices, indices) = sphere(3);
        let levels = lod_chain(&vertices, &[indices], &settings(40));
        assert!(levels.len() >= 4, "{} levels", levels.len());
        for pair in levels.windows(2) {
            let (fine, coarse) = (pair[0].triangle_count(), pair[1].triangle_count());
            assert!(
                coarse <= fine * 6 / 10 && coarse >= fine * 4 / 10,
                "{fine} -> {coarse} triangles"
            );
            assert!(pair[1].error >= pair[0].error);
        }
        assert!(levels.last().expect("levels").triangle_count() >= 40);
        assert!(levels[1].error > 0.0);
        for level in &levels {
            assert!(
                level.submeshes[0]
                    .iter()
                    .all(|&k| (k as usize) < vertices.len())
            );
            assert!(keeps_winding(&vertices, level));
        }
    }

    /// The recorded error is the distance between each level's surface and level 0's: an
    /// independent, denser sampling (a 10 x 10 grid on every triangle) finds no larger one
    /// beyond a tolerance (sampling misses a little of the peaks).
    #[test]
    fn the_recorded_error_bounds_a_denser_sampling() {
        let tree = crate::props::test_props()[1].1.clone();
        let imported = crate::import::import_glb(&tree, "props/tree.glb").expect("imports");
        let submeshes: Vec<Vec<u32>> = imported
            .submeshes
            .iter()
            .map(|(_, indices)| indices.clone())
            .collect();
        let levels = lod_chain(&imported.vertices, &submeshes, &PROP_SETTINGS);
        let original = triangles_of(&imported.vertices, &submeshes);
        let dense = |from: &[[Vec3; 3]], to: &[[Vec3; 3]]| -> f32 {
            let grid = Grid::new(from, to);
            let mut worst: f32 = 0.0;
            for triangle in from {
                for i in 0..=10 {
                    for j in 0..=10 - i {
                        let (u, v) = (i as f32 / 10.0, j as f32 / 10.0);
                        let point = triangle[0] * (1.0 - u - v) + triangle[1] * u + triangle[2] * v;
                        worst = worst.max(grid.distance(point));
                    }
                }
            }
            worst
        };
        for (number, level) in levels.iter().enumerate().skip(1) {
            let triangles = triangles_of(&imported.vertices, &level.submeshes);
            let measured = dense(&original, &triangles).max(dense(&triangles, &original));
            assert!(
                measured <= level.error * 1.2 + 1e-3,
                "level {number}: recorded {} m, a denser sampling finds {measured} m",
                level.error
            );
        }
        // independent of the grid's search too: the two coarsest levels by brute force (every
        // sample against every triangle)
        let brute = |from: &[[Vec3; 3]], to: &[[Vec3; 3]]| -> f32 {
            from.iter()
                .flat_map(samples)
                .map(|point| {
                    to.iter()
                        .map(|triangle| point_triangle_distance(point, triangle))
                        .fold(f32::INFINITY, f32::min)
                })
                .fold(0.0, f32::max)
        };
        for level in levels.iter().rev().take(2) {
            let triangles = triangles_of(&imported.vertices, &level.submeshes);
            let measured = brute(&original, &triangles).max(brute(&triangles, &original));
            assert!(
                (measured - level.error).abs() <= 1e-4 || measured <= level.error,
                "recorded {} m, brute force finds {measured} m",
                level.error
            );
        }
    }

    /// Borders of open surfaces stay where they are (a tube keeps its two rims), seams
    /// (several vertices at one position) and material borders never move.
    #[test]
    fn borders_seams_and_material_borders_stay_in_place() {
        // a grid whose left half is material 0 and right half material 1, with a seam:
        // its middle column's vertices duplicated in the right half
        let (mut vertices, indices) = plane(8);
        let side = 9;
        let mut left = Vec::new();
        let mut right = Vec::new();
        let mut copies = BTreeMap::new();
        for corners in indices.as_chunks::<3>().0 {
            let center: f32 = corners
                .iter()
                .map(|&k| vertices[k as usize].position[0])
                .sum();
            if center < 12.0 {
                left.extend_from_slice(corners);
            } else {
                for &k in corners {
                    let k = if k % side == 4 {
                        *copies.entry(k).or_insert_with(|| {
                            let mut copy = vertices[k as usize];
                            copy.uv = [9.0, 9.0];
                            vertices.push(copy);
                            vertices.len() as u32 - 1
                        })
                    } else {
                        k
                    };
                    right.push(k);
                }
            }
        }
        let levels = lod_chain(&vertices, &[left, right], &settings(2));
        assert!(levels.len() >= 2);
        let last = levels.last().expect("levels");
        // every point of the seam (x = 4) is still used by both sides
        for z in 0..side {
            let at = Vec3::new(4.0, 0.0, z as f32);
            for submesh in &last.submeshes {
                assert!(
                    submesh
                        .iter()
                        .any(|&k| Vec3::from(vertices[k as usize].position) == at),
                    "the seam's point {at} moved"
                );
            }
        }
        // a tube's rims (the test tree's trunk) keep every one of their points
        let tree = crate::props::test_props()[1].1.clone();
        let imported = crate::import::import_glb(&tree, "props/tree.glb").expect("imports");
        let trunk = &imported.submeshes[0].1;
        let levels = lod_chain(
            &imported.vertices,
            std::slice::from_ref(trunk),
            &PROP_SETTINGS,
        );
        let rim = |level: &Level, y: f32| -> usize {
            let mut seen: Vec<u32> = level.submeshes[0]
                .iter()
                .copied()
                .filter(|&k| (imported.vertices[k as usize].position[1] - y).abs() < 1e-6)
                .collect();
            seen.sort_unstable();
            seen.dedup();
            seen.len()
        };
        // changed by design (milestone 10): 17 vertices a rim, its 16 directions and the UV
        // seam's copy of the first (the trunk's texture goes around it)
        for level in &levels {
            assert_eq!(rim(level, -0.4), 17);
            assert_eq!(rim(level, 3.4), 17);
        }
    }

    #[test]
    fn the_same_mesh_gives_the_same_levels() {
        let (vertices, indices) = sphere(3);
        let a = lod_chain(&vertices, std::slice::from_ref(&indices), &PROP_SETTINGS);
        let b = lod_chain(&vertices, &[indices], &PROP_SETTINGS);
        assert_eq!(a, b);
    }

    #[test]
    fn the_distance_to_a_triangle_is_to_its_nearest_point() {
        let triangle = [Vec3::ZERO, Vec3::X, Vec3::Z];
        assert_eq!(
            point_triangle_distance(Vec3::new(0.2, 1.0, 0.2), &triangle),
            1.0
        );
        assert_eq!(
            point_triangle_distance(Vec3::new(-1.0, 0.0, 0.0), &triangle),
            1.0
        );
        assert!(
            (point_triangle_distance(Vec3::new(1.0, 0.0, 1.0), &triangle) - 0.5_f32.sqrt()).abs()
                < 1e-6
        );
        assert_eq!(
            point_triangle_distance(Vec3::new(2.0, 0.0, 0.0), &triangle),
            1.0
        );
    }
}
