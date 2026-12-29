//! Bounded A* on the terrain's 1 m squares (milestone 15, D7).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use glam::{IVec2, Vec2};
use rol_world::Ground;

use crate::is_walkable;

type Square = (i32, i32);

const SEARCH_MARGIN: i32 = 24;
const MAX_AXIS_DISTANCE: i32 = 64;
const MAX_EXPANDED: usize = 4096;
const ORTHOGONAL: u32 = 1000;
const DIAGONAL: u32 = 1414;

const NEIGHBORS: [(i32, i32); 8] = [
    (-1, -1),
    (-1, 0),
    (-1, 1),
    (0, -1),
    (0, 1),
    (1, -1),
    (1, 0),
    (1, 1),
];

#[derive(Clone, Copy)]
struct Bounds {
    min: Square,
    max: Square,
}

impl Bounds {
    fn contains(self, (x, z): Square) -> bool {
        (self.min.0..=self.max.0).contains(&x) && (self.min.1..=self.max.1).contains(&z)
    }

    fn around(a: Square, b: Square, margin: i32) -> Self {
        Self {
            min: (a.0.min(b.0) - margin, a.1.min(b.1) - margin),
            max: (a.0.max(b.0) + margin, a.1.max(b.1) + margin),
        }
    }

    fn heuristic(self, (x, z): Square) -> u32 {
        let dx = x.abs_diff(x.clamp(self.min.0, self.max.0));
        let dz = z.abs_diff(z.clamp(self.min.1, self.max.1));
        DIAGONAL * dx.min(dz) + ORTHOGONAL * dx.abs_diff(dz)
    }
}

fn square(point: Vec2) -> Square {
    let cell = point.floor().as_ivec2();
    (cell.x, cell.y)
}

fn corner((x, z): Square) -> Vec2 {
    IVec2::new(x, z).as_vec2()
}

fn center(cell: Square) -> Vec2 {
    corner(cell) + Vec2::splat(0.5)
}

struct Grid<'a, G: ?Sized> {
    ground: &'a G,
    triangles: BTreeMap<Square, [bool; 2]>,
}

impl<G: Ground + ?Sized> Grid<'_, G> {
    fn triangles(&mut self, cell: Square) -> [bool; 2] {
        *self.triangles.entry(cell).or_insert_with(|| {
            [Vec2::new(0.75, 0.25), Vec2::new(0.25, 0.75)].map(|offset| {
                let p = corner(cell) + offset;
                self.ground.gradient(p.x, p.y).is_some_and(is_walkable)
            })
        })
    }

    fn open(&mut self, cell: Square) -> bool {
        self.triangles(cell) == [true, true]
    }

    fn leg(&mut self, from: Vec2, to: Vec2) -> bool {
        let start = square(from);
        let end = square(to);
        supercover(from, to, |cell| {
            self.open(cell)
                || ((cell == start || cell == end) && self.stays_in_open_triangle(cell, from, to))
        })
    }

    // A spawn or an exact endpoint can stand on the open half of an otherwise blocked square.
    // Require the entire portion in that square to remain on the same open side of its diagonal.
    fn stays_in_open_triangle(&mut self, cell: Square, from: Vec2, to: Vec2) -> bool {
        let open = self.triangles(cell);
        if !open[0] && !open[1] {
            return false;
        }
        let origin = corner(cell).as_dvec2();
        let a = from.as_dvec2() - origin;
        let d = to.as_dvec2() - from.as_dvec2();
        let (mut first, mut last) = (0.0_f64, 1.0_f64);
        for axis in 0..2 {
            if d[axis] != 0.0 {
                let enter = -a[axis] / d[axis];
                let exit = (1.0 - a[axis]) / d[axis];
                first = first.max(enter.min(exit));
                last = last.min(enter.max(exit));
            }
        }
        [first, last].into_iter().all(|t| {
            let at = a + d * t;
            if open[0] {
                at.x - at.y > 1e-6
            } else {
                at.y - at.x > 1e-6
            }
        })
    }
}

/// Visit every square a segment touches, including both sides of a grid line and the squares
/// touched only at a vertex. Stop at the first refusal.
fn supercover(from: Vec2, to: Vec2, mut visit: impl FnMut(Square) -> bool) -> bool {
    let start = from.as_dvec2();
    let direction = to.as_dvec2() - start;
    let (mut x, mut z) = square(from);
    let sx = (direction.x > 0.0) as i32 - (direction.x < 0.0) as i32;
    let sz = (direction.y > 0.0) as i32 - (direction.y < 0.0) as i32;
    let on_x = start.x == f64::from(x);
    let on_z = start.y == f64::from(z);
    let x_line = on_x && sx == 0;
    let z_line = on_z && sz == 0;

    if (on_x && !visit((x - 1, z)))
        || (on_z && !visit((x, z - 1)))
        || (on_x && on_z && !visit((x - 1, z - 1)))
    {
        return false;
    }
    loop {
        if !visit((x, z)) || (x_line && !visit((x - 1, z))) || (z_line && !visit((x, z - 1))) {
            return false;
        }
        let boundary = |at, sign, start, delta| {
            if sign == 0 {
                f64::INFINITY
            } else {
                (f64::from(at + i32::from(sign > 0)) - start) / delta
            }
        };
        let tx = boundary(x, sx, start.x, direction.x);
        let tz = boundary(z, sz, start.y, direction.y);
        if tx.min(tz) > 1.0 {
            return true;
        }
        if tx == tz && (!visit((x + sx, z)) || !visit((x, z + sz))) {
            return false;
        }
        if tx <= tz {
            x += sx;
        }
        if tz <= tx {
            z += sz;
        }
    }
}

#[derive(Clone, Copy)]
struct Seen {
    cost: u32,
    parent: Square,
}

fn search(
    grid: &mut Grid<'_, impl Ground + ?Sized>,
    start: Vec2,
    goal: Vec2,
    range: f32,
    bounds: Bounds,
    budget: usize,
) -> Option<Vec<Square>> {
    let first = square(start);
    let last = square(goal);
    let exact_on_open_square = range == 0.0 && grid.open(last);
    let margin = if range == 0.0 && !exact_on_open_square {
        1
    } else {
        range.ceil() as i32
    };
    let goals = Bounds::around(last, last, margin);
    let mut seen = BTreeMap::from([(
        first,
        Seen {
            cost: 0,
            parent: first,
        },
    )]);
    let h = goals.heuristic(first);
    let mut queue = BinaryHeap::from([Reverse((h, h, first))]);
    let mut expanded = 0;
    while let Some(Reverse((score, heuristic, at))) = queue.pop() {
        let cost = score - heuristic;
        if seen[&at].cost != cost {
            continue;
        }
        let in_range = if range == 0.0 {
            goals.contains(at) && grid.leg(center(at), goal)
        } else {
            center(at).distance_squared(goal) <= range * range
        };
        if at != first && in_range {
            let mut path = vec![at];
            let mut at = seen[&at].parent;
            while at != first {
                path.push(at);
                at = seen[&at].parent;
            }
            path.reverse();
            return Some(path);
        }
        if expanded == budget {
            break;
        }
        expanded += 1;
        for (dx, dz) in NEIGHBORS {
            let next = (at.0 + dx, at.1 + dz);
            let diagonal = dx != 0 && dz != 0;
            let next_cost = cost + if diagonal { DIAGONAL } else { ORTHOGONAL };
            if !bounds.contains(next)
                || seen.get(&next).is_some_and(|old| old.cost <= next_cost)
                || !grid.open(next)
                || (diagonal && (!grid.open((at.0 + dx, at.1)) || !grid.open((at.0, at.1 + dz))))
                || (at == first && !grid.leg(start, center(next)))
            {
                continue;
            }
            seen.insert(
                next,
                Seen {
                    cost: next_cost,
                    parent: at,
                },
            );
            let h = goals.heuristic(next);
            queue.push(Reverse((next_cost + h, h, next)));
        }
    }
    None
}

/// Straight walk goals from `from` to within `range` of `target`. With zero range the final
/// goal is the exact target. There is no region-sized grid: each search visits only a local box,
/// and expands at most a fixed number of squares within that box.
pub fn monster_path(
    ground: &(impl Ground + ?Sized),
    from: Vec2,
    target: Vec2,
    range: f32,
) -> Option<Vec<Vec2>> {
    let delta = target - from;
    if !from.is_finite()
        || !target.is_finite()
        || from.abs().max_element().max(target.abs().max_element()) > 8_000_000.0
        || delta.abs().max_element() > MAX_AXIS_DISTANCE as f32
        || !(0.0..=MAX_AXIS_DISTANCE as f32).contains(&range)
    {
        return None;
    }
    let distance = delta.length();
    if distance <= range {
        return Some(Vec::new());
    }
    let direct = if range == 0.0 {
        target
    } else {
        from + delta * ((distance - range + (range * 0.05).min(0.05)) / distance)
    };
    let mut grid = Grid {
        ground,
        triangles: BTreeMap::new(),
    };
    if (range == 0.0 || grid.open(square(direct))) && grid.leg(from, direct) {
        return Some(vec![direct]);
    }

    let bounds = Bounds::around(square(from), square(target), SEARCH_MARGIN);
    let squares = search(&mut grid, from, target, range, bounds, MAX_EXPANDED)?;
    let mut points: Vec<_> = squares.into_iter().map(center).collect();
    if range == 0.0 && points.last() != Some(&target) {
        points.push(target);
    }

    // Use the farthest consecutive point visible from the current leg's beginning.
    let mut legs = Vec::new();
    let mut next = 0;
    let mut at = from;
    while next < points.len() {
        let mut end = next;
        while end + 1 < points.len() && grid.leg(at, points[end + 1]) {
            end += 1;
        }
        at = points[end];
        legs.push(at);
        next = end + 1;
    }
    Some(legs)
}

#[cfg(test)]
mod tests;
