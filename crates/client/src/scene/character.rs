//! The character on the ground (milestone 6) and, since milestone 13, the client's **offline**
//! stand-in for the server. The rules are `rol-sim`'s; [`OfflineCharacter`] runs them as the
//! authority of a single player, keeps the last two states of the simulation and draws the
//! character **between them**.
//!
//! **A deliberate exception** (milestone 13, D6 (i)): the client does not decide rules
//! (docs/PLAN.md, section 2; docs/CONVENTIONS.md, section 7), but without `--connect` it runs
//! offline so the captures, the acceptance tests and the stress scene keep working without a
//! server. Online, every character, the own one included, is a mirror of the server's state
//! (`super::mirror`). The exception ends when the captures are fed through `net`'s seam.
//!
//! **Interpolation**: the simulation advances in ticks of 50 ms whatever the screen's rate,
//! so a frame usually falls between two ticks. Drawing the latest state would make the
//! capsule jump 0.25 m every third frame at 60 Hz and stand still in between; instead the
//! frame draws it at the fraction of a tick already elapsed (`alpha`, from the fixed step of
//! `app`), x and z blended linearly between the previous and the current state, and its
//! height the ground's at that point, so it never floats above or sinks into a fold of the
//! ground between ticks. The price: what is drawn is up to one tick behind the simulation.
//! The interpolation is presentation: it changes nothing in the simulated state.

use glam::{Mat4, Vec2, Vec3};
use rol_sim::{Command, Movement, Order, PLAYER_SPEED, Simulation, is_walkable};
use rol_world::{Ground, Heightmap};

use super::terrain::draw_ground_marker;
use super::{CAPSULE_MESH, CHARACTER_MATERIAL, material_id};
use crate::debug::DebugLines;
use crate::render::MeshInstance;

/// The capsule's size (docs/DESIGN.md, section 3; provisional, revisited with the real
/// character in milestone 16): a person.
pub const CHARACTER_HEIGHT: f32 = 1.8;
pub const CHARACTER_RADIUS: f32 = 0.35;
/// The height above its feet the chase camera aims at: the head.
pub const AIM_HEIGHT: f32 = 1.6;
/// Where the character starts: on the flat area at height 0, behind the main view's eye
/// (outside what it sees), so the acceptance tests of milestones 3 to 5 see nothing new.
pub const SPAWN: Vec2 = Vec2::new(9.0, 13.0);
/// The `move_goal`'s marker on the ground, linear RGB.
pub const MOVE_GOAL_COLOR: Vec3 = Vec3::new(0.35, 1.0, 0.3);
/// Lines over the ground too steep to walk on (`G`), linear RGB.
pub const UNWALKABLE_COLOR: Vec3 = Vec3::new(1.0, 0.12, 0.05);
/// How far from the character the unwalkable triangles are shown, in meters.
pub const UNWALKABLE_RADIUS: f32 = 20.0;
/// How far above the ground those lines are lifted, so the ground does not hide them.
const UNWALKABLE_LIFT: f32 = 0.05;

/// The offline character: the last two states of its simulation, the orders waiting for the
/// next tick and where the last frame drew it.
#[derive(Debug, Clone, PartialEq)]
pub struct OfflineCharacter {
    previous: Simulation,
    current: Simulation,
    /// Orders from the input, applied at the start of the next tick.
    orders: Vec<Order>,
    /// The orders of a tick tagged with its number, reused between ticks.
    commands: Vec<Command>,
    /// Where it is drawn this frame, on the ground.
    drawn: Vec3,
}

impl OfflineCharacter {
    /// The character standing at [`SPAWN`], tick 0, or `None` if there is no ground there
    /// (its cell is not loaded: a missing spawn cell fails the startup, milestone 7, D14).
    pub fn spawn(ground: &(impl Ground + ?Sized)) -> Option<Self> {
        Self::spawn_at(ground, SPAWN)
    }

    /// The character standing at `start` (x, z), tick 0, or `None` if there is no ground
    /// there: the stress scene's views start it where they look from (milestone 10).
    pub fn spawn_at(ground: &(impl Ground + ?Sized), start: Vec2) -> Option<Self> {
        let movement = Movement::standing(ground, start, PLAYER_SPEED).ok()?;
        let simulation = Simulation::new(movement);
        Some(Self {
            previous: simulation,
            current: simulation,
            orders: Vec::new(),
            commands: Vec::new(),
            drawn: movement.position(),
        })
    }

    /// Tells the character to walk to a point on the ground, from the next tick.
    pub fn walk_to(&mut self, goal: Vec2) {
        self.orders.push(Order::WalkTo(goal));
    }

    /// Runs one tick: the queued orders become commands tagged with this tick's number,
    /// and the state before it becomes the previous one.
    pub fn tick(&mut self, ground: &(impl Ground + ?Sized)) {
        let tick = self.current.tick();
        self.commands.clear();
        self.commands
            .extend(self.orders.drain(..).map(|order| Command { tick, order }));
        self.previous = self.current;
        self.current = self.current.step(&self.commands, ground);
    }

    /// The latest simulated state.
    pub fn simulation(&self) -> &Simulation {
        &self.current
    }

    /// The state before the latest tick.
    #[cfg(test)]
    pub fn previous(&self) -> &Simulation {
        &self.previous
    }

    /// The commands of the latest tick, tagged with its number.
    #[cfg(test)]
    pub fn last_commands(&self) -> &[Command] {
        &self.commands
    }

    /// Places the character for this frame, `alpha` (0 to 1) of the way from the previous
    /// state to the current one: x and z blended, the height the ground's there.
    pub fn place(&mut self, alpha: f32, ground: &(impl Ground + ?Sized)) {
        let from = self.previous.character().position();
        let to = self.current.character().position();
        // `from + (to - from) * alpha`, not glam's `lerp` (`from * (1 - alpha) + to *
        // alpha`): when the two states are the same (standing still) it gives exactly them
        let blended = from + (to - from) * alpha.clamp(0.0, 1.0);
        let height = ground.height(blended.x, blended.z).unwrap_or(blended.y);
        self.drawn = Vec3::new(blended.x, height, blended.z);
    }

    /// Where the last [`Self::place`] drew it: the point on the ground under its feet.
    #[cfg(test)]
    pub fn drawn(&self) -> Vec3 {
        self.drawn
    }

    /// The point the chase camera aims at: its head.
    pub fn aim_point(&self) -> Vec3 {
        self.drawn + Vec3::Y * AIM_HEIGHT
    }

    /// What the renderer draws: the capsule standing where it was placed (the mesh's
    /// origin is at its feet).
    pub fn instance(&self) -> MeshInstance {
        MeshInstance {
            mesh: CAPSULE_MESH,
            model: Mat4::from_translation(self.drawn),
            material: material_id(CHARACTER_MATERIAL),
        }
    }

    /// Its debug shapes: the `move_goal`'s marker while it walks, and with `unwalkable`
    /// (the `G` key) the triangles near it too steep to walk on.
    pub fn draw_debug(
        &self,
        lines: &mut DebugLines,
        ground: &(impl Ground + ?Sized),
        eye: Vec3,
        unwalkable: bool,
    ) {
        let goal = self.current.character().move_goal();
        draw_walk_debug(lines, ground, eye, goal, self.drawn, unwalkable);
    }
}

/// A character's debug shapes, offline or online (milestone 13: the own mirror's goal comes
/// from the local click): the `move_goal`'s marker, and with `unwalkable` (the `G` key) the
/// triangles near `drawn` too steep to walk on.
pub fn draw_walk_debug(
    lines: &mut DebugLines,
    ground: &(impl Ground + ?Sized),
    eye: Vec3,
    goal: Option<Vec2>,
    drawn: Vec3,
    unwalkable: bool,
) {
    if let Some(goal) = goal
        && let Some(height) = ground.height(goal.x, goal.y)
    {
        draw_ground_marker(
            lines,
            ground,
            Vec3::new(goal.x, height, goal.y),
            eye,
            MOVE_GOAL_COLOR,
        );
    }
    if unwalkable {
        // each cell near the character draws its own triangles (no triangle is shared)
        let center = Vec2::new(drawn.x, drawn.z);
        ground.heightmaps_near(center, UNWALKABLE_RADIUS, &mut |map| {
            draw_unwalkable(lines, map, drawn, UNWALKABLE_RADIUS);
        });
    }
}

/// Outlines, lifted a little above the ground, every drawn triangle whose center is within
/// `radius` of `center` (horizontally) and whose slope `rol-sim` does not walk on: the rule
/// at work, which milestone 15's A* grid will draw too.
pub fn draw_unwalkable(lines: &mut DebugLines, ground: &Heightmap, center: Vec3, radius: f32) {
    let spacing = ground.spacing();
    let corner = ground.corner();
    let last_square = ground.side() - 2;
    // the squares whose span reaches within `radius` of the center
    let square = |coordinate: f32, origin: f32| ((coordinate - origin) / spacing).floor();
    let range = |coordinate: f32, origin: f32| {
        let low = square(coordinate - radius, origin).max(0.0) as u32;
        let high = square(coordinate + radius, origin).min(last_square as f32);
        (high >= 0.0).then_some(low..=high as u32)
    };
    let (Some(columns), Some(rows)) = (range(center.x, corner.x), range(center.z, corner.y)) else {
        return;
    };
    let lift = Vec3::Y * UNWALKABLE_LIFT;
    for j in rows {
        for i in columns.clone() {
            // each triangle's corners and its center, in samples from the square's (i, j)
            let triangles = [
                ([(0, 0), (1, 0), (1, 1)], Vec2::new(2.0, 1.0) / 3.0),
                ([(0, 0), (0, 1), (1, 1)], Vec2::new(1.0, 2.0) / 3.0),
            ];
            for (corners, inside) in triangles {
                let at = corner + (Vec2::new(i as f32, j as f32) + inside) * spacing;
                if Vec2::new(center.x, center.z).distance(at) > radius {
                    continue;
                }
                let steep = ground
                    .gradient(at.x, at.y)
                    .is_some_and(|gradient| !is_walkable(gradient));
                if steep {
                    let points =
                        corners.map(|(di, dj)| ground.sample_position(i + di, j + dj) + lift);
                    for k in 0..3 {
                        lines.line(points[k], points[(k + 1) % 3], UNWALKABLE_COLOR);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use rol_world::{CellCoord, CellRect, LoadedCells, RegionGrid};

    use super::*;

    fn flat() -> Heightmap {
        Heightmap::flat(257, 1.0, Vec2::new(-128.0, -128.0), 0.0).expect("valid")
    }

    #[test]
    fn it_spawns_standing_at_the_spawn_point() {
        let ground = flat();
        let character = OfflineCharacter::spawn(&ground).expect("on the ground");
        assert_eq!(character.drawn(), Vec3::new(SPAWN.x, 0.0, SPAWN.y));
        assert!(!character.simulation().character().is_walking());
        // that it is on the flat area of the real test cell is checked against the
        // committed heightmap in `app` (`the_spawn_point_is_on_the_flat_area_of_the_test_cell`)
    }

    /// An order is applied at the start of the next tick, tagged with that tick's number.
    #[test]
    fn an_order_becomes_a_command_of_the_next_tick() {
        let ground = flat();
        let mut character = OfflineCharacter::spawn(&ground).expect("on the ground");
        character.tick(&ground);
        character.walk_to(SPAWN + Vec2::new(5.0, 0.0));
        character.tick(&ground);
        assert_eq!(character.last_commands().len(), 1);
        assert_eq!(character.last_commands()[0].tick.number(), 1);
        assert_eq!(character.simulation().tick().number(), 2);
        assert_eq!(
            character.simulation().character().position(),
            Vec3::new(SPAWN.x + 0.25, 0.0, SPAWN.y)
        );
        // the next tick has no command of its own
        character.tick(&ground);
        assert!(character.last_commands().is_empty());
    }

    /// Drawn between the last two states, at the fraction of a tick elapsed, and on the
    /// ground there, even over a fold where the straight line between the states is not.
    #[test]
    fn it_is_drawn_between_the_last_two_states_on_the_ground() {
        // a crease along x = 10: the ground rises 0.5 m per meter after it
        let ground = Heightmap::new(
            33,
            33,
            1.0,
            Vec2::ZERO,
            (0..33 * 33)
                .map(|index| ((index % 33) as f32 - 10.0).max(0.0) * 0.5)
                .collect(),
        )
        .expect("valid");
        let movement =
            Movement::standing(&ground, Vec2::new(9.9, 5.0), PLAYER_SPEED).expect("inside");
        let mut character = OfflineCharacter {
            previous: Simulation::new(movement),
            current: Simulation::new(movement),
            orders: Vec::new(),
            commands: Vec::new(),
            drawn: movement.position(),
        };
        character.walk_to(Vec2::new(20.0, 5.0));
        character.tick(&ground);
        let (from, to) = (
            character.previous().character().position(),
            character.simulation().character().position(),
        );
        assert_eq!(to.x, 9.9 + 0.25);
        for alpha in [0.0, 0.25, 0.5, 0.8, 1.0] {
            character.place(alpha, &ground);
            let drawn = character.drawn();
            assert!(
                (drawn.x - (from.x + (to.x - from.x) * alpha)).abs() < 1e-6,
                "alpha {alpha}"
            );
            assert_eq!(drawn.z, 5.0);
            assert_eq!(
                Some(drawn.y),
                ground.height(drawn.x, drawn.z),
                "alpha {alpha}"
            );
        }
        // the state itself is not touched by drawing
        assert_eq!(character.simulation().character().position(), to);
        assert_eq!(
            character.instance().model,
            Mat4::from_translation(character.drawn())
        );
        assert_eq!(
            character.aim_point(),
            character.drawn() + Vec3::Y * AIM_HEIGHT
        );
    }

    /// The debug lines cover exactly the steep triangles within the radius: one raised
    /// sample makes the triangles around it steep.
    #[test]
    fn unwalkable_lines_cover_exactly_the_steep_triangles_within_the_radius() {
        let side = 9;
        let mut heights = vec![0.0; side * side];
        // sample (4, 4) is 3 m up: the six triangles touching it are steep (3 per meter),
        // the others flat
        heights[4 * side + 4] = 3.0;
        let ground =
            Heightmap::new(side as u32, side as u32, 1.0, Vec2::ZERO, heights).expect("valid");
        // the triangles drawn, each as its three corner samples (x, z), sorted
        let triangles = |center: Vec3, radius: f32| {
            let mut lines = DebugLines::default();
            draw_unwalkable(&mut lines, &ground, center, radius);
            let vertices = lines.vertices();
            assert_eq!(vertices.len() % 6, 0, "three lines per triangle");
            for vertex in vertices {
                assert_eq!(Vec3::from(vertex.color), UNWALKABLE_COLOR);
                let [x, y, z] = vertex.position;
                // lifted a little above its sample
                let height = ground.height(x, z).expect("on the ground");
                assert!((y - height - UNWALKABLE_LIFT).abs() < 1e-6);
            }
            // line k runs from corner k to corner k + 1: corners are vertices 0, 2 and 4
            vertices
                .chunks(6)
                .map(|lines| {
                    let mut corners = [0, 2, 4].map(|k| {
                        let [x, _, z] = lines[k].position;
                        (x.round() as i32, z.round() as i32)
                    });
                    corners.sort_unstable();
                    corners
                })
                .collect::<std::collections::BTreeSet<_>>()
        };
        let set = |list: &[[(i32, i32); 3]]| {
            list.iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>()
        };
        // around the hill: exactly the six triangles touching sample (4, 4)
        let around = set(&[
            [(3, 3), (4, 3), (4, 4)],
            [(3, 3), (3, 4), (4, 4)],
            [(3, 4), (4, 4), (4, 5)],
            [(4, 3), (4, 4), (5, 4)],
            [(4, 4), (5, 4), (5, 5)],
            [(4, 4), (4, 5), (5, 5)],
        ]);
        assert_eq!(triangles(Vec3::new(4.0, 0.0, 4.0), 20.0), around);
        // far away from it: none
        assert!(triangles(Vec3::new(0.0, 0.0, 0.0), 2.0).is_empty());
        // a small radius reaches only the triangles whose centers are close: from (3, 4),
        // the +z triangle of square (3, 3) and the +x triangle of square (3, 4)
        assert_eq!(
            triangles(Vec3::new(3.0, 0.0, 4.0), 0.9),
            set(&[[(3, 3), (3, 4), (4, 4)], [(3, 4), (4, 4), (4, 5)]])
        );
        // off the ground
        assert!(triangles(Vec3::new(-50.0, 0.0, 4.0), 10.0).is_empty());

        // the key off draws nothing; on, the same triangles
        let mut character = OfflineCharacter::spawn(&ground_with_spawn()).expect("on the ground");
        character.drawn = Vec3::new(SPAWN.x, 0.0, SPAWN.y);
        let mut lines = DebugLines::default();
        character.draw_debug(&mut lines, &ground_with_spawn(), Vec3::Y * 10.0, false);
        assert!(lines.vertices().is_empty());
        character.draw_debug(&mut lines, &ground_with_spawn(), Vec3::Y * 10.0, true);
        assert_eq!(lines.vertices().len(), 6 * 6);

        // milestone 7: over a region, each cell near the character draws its own triangles;
        // the steep sample sits on the border between two cells
        let grid = RegionGrid {
            extent: CellRect::new(CellCoord::new(0, 0), 2, 1),
            cell_size: 20.0,
        };
        let mut cells = LoadedCells::new(grid);
        for (index, corner) in [(0, 0.0_f32), (1, 20.0)] {
            let heights = (0..21 * 21)
                .map(|k| {
                    let (x, z) = (corner + (k % 21) as f32, (k / 21) as f32);
                    if (x, z) == (20.0, 13.0) { 3.0 } else { 0.0 }
                })
                .collect();
            let map = Heightmap::new(21, 21, 1.0, Vec2::new(corner, 0.0), heights).expect("valid");
            cells
                .insert(CellCoord::new(index, 0), map)
                .expect("its cell");
        }
        let mut character = OfflineCharacter::spawn(&cells).expect("on the ground");
        character.drawn = Vec3::new(18.0, 0.0, 13.0);
        let mut lines = DebugLines::default();
        character.draw_debug(&mut lines, &cells, Vec3::Y * 10.0, true);
        assert_eq!(lines.vertices().len(), 6 * 6);
    }

    /// Flat ground around the spawn point with one steep sample next to it.
    fn ground_with_spawn() -> Heightmap {
        let side = 41;
        let mut heights = vec![0.0; side * side];
        heights[13 * side + 11] = 3.0;
        Heightmap::new(side as u32, side as u32, 1.0, Vec2::ZERO, heights).expect("valid")
    }

    /// Standing still, the two states are the same and it is drawn exactly there, at any
    /// fraction of a tick (a blend written `a * (1 - t) + b * t` would round off it).
    #[test]
    fn standing_still_it_is_drawn_exactly_where_it_stands() {
        let ground = flat();
        let mut character = OfflineCharacter::spawn(&ground).expect("on the ground");
        character.walk_to(Vec2::new(-13.7, 0.3));
        for _ in 0..200 {
            character.tick(&ground);
        }
        let position = character.simulation().character().position();
        assert_eq!(Vec2::new(position.x, position.z), Vec2::new(-13.7, 0.3));
        for alpha in [0.0, 0.13, 0.37, 0.71, 0.99] {
            character.place(alpha, &ground);
            assert_eq!(character.drawn(), position, "alpha {alpha}");
        }
    }

    #[test]
    fn the_move_goal_is_marked_while_walking() {
        let ground = flat();
        let mut character = OfflineCharacter::spawn(&ground).expect("on the ground");
        let mut lines = DebugLines::default();
        character.draw_debug(&mut lines, &ground, Vec3::Y * 10.0, false);
        assert!(lines.vertices().is_empty());
        character.walk_to(SPAWN + Vec2::new(5.0, 0.0));
        character.tick(&ground);
        character.draw_debug(&mut lines, &ground, Vec3::Y * 10.0, false);
        assert!(!lines.vertices().is_empty());
        assert!(
            lines
                .vertices()
                .iter()
                .all(|vertex| Vec3::from(vertex.color) == MOVE_GOAL_COLOR)
        );
    }
}
