//! Scattering the props over the test region (milestone 9, D8 (a) with (i)): provisional rules
//! of a test region, the seed of milestone 20's rule-based vegetation, not the game's biomes.
//!
//! **One jittered grid for every kind** (expert review on D8): the world is cut in squares of
//! [`SQUARE`] meters, aligned with the cells; each square has one candidate, somewhere inside
//! it, and the candidate becomes at most one prop, its kind drawn by the rules from the
//! ground under it (its splat layers and its slope). So two props never share a square (a
//! rock never lands inside a trunk), and the spacing holds across cell borders.
//!
//! **A function of world positions only**: a square's candidate, its kind, its rotation and
//! its scale come from hashing the square's world index, and the ground it reads is the
//! cell's own, so a cell is cooked alone and its neighbors never disagree.
//!
//! **Only correctly rounded operations** (`+`, `-`, `*`, `/`) and integer hashing, as in the
//! terrain generator: the same props on every platform, so a server cooking its own cells
//! would find them where the client does (milestone 15: props become obstacles).
//!
//! The rules, as densities per hectare of each layer of ground (the splat weights blend
//! them): trees on grass, sparser on moss; bushes on grass and moss; rocks on rock and dirt.
//! Nothing but rocks on ground steeper than the walkable 45 degrees, and nothing in the
//! test area around the origin, where milestones 3 to 8's test objects and the character's
//! spawn are.

use std::f32::consts::TAU;

use glam::Vec2;
use rol_world::format::SPLAT_CHANNELS;
use rol_world::{CellCoord, Heightmap, Prop, PropKind};

use super::noise::{hash, unit};
use super::region::{CELL_SIZE, DIRT_LAYER, GRASS_LAYER, MOSS_LAYER, ROCK_LAYER, SAMPLES_PER_SIDE};

/// The grid's square, in meters: one candidate prop each. A cell's side is a multiple of it.
pub const SQUARE: f32 = 8.0;
/// Squares per cell side.
const SQUARES_PER_CELL: i64 = (CELL_SIZE / SQUARE) as i64;
/// The scatter's seed, apart from the terrain's.
const SEED: u32 = 900;
/// The steepest ground a prop other than a rock stands on, as rise over run: tan 45°, the
/// walking rule's (`rol_sim::WALKABLE_SLOPE`, which a client test compares).
pub const WALKABLE_SLOPE: f32 = 1.0;
/// Nothing is placed within this distance of the origin (meters): the flat test area (18 m)
/// with the test objects, and the character's spawn at (9, 13), 15.8 m away.
pub const EXCLUDED_RADIUS: f32 = 32.0;
/// A prop's scale is drawn between these.
const SCALES: (f32, f32) = (0.8, 1.2);

/// A prop kind's rules: its name (its source is `assets/props/<name>.glb`), its draw
/// distance (D11 (2)), its density per hectare on each terrain layer (splat channel order)
/// and whether it stands on steep ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KindRule {
    pub name: &'static str,
    pub draw_distance: f32,
    /// How far its far representation reaches (milestone 10, D10): `None` ends it at its draw
    /// distance.
    pub far_distance: Option<f32>,
    /// From how far its props are drawn as its impostor (milestone 11, D7 (a)): `None` for a
    /// kind without one. Data of the manifest, not of the cells: changing it cooks no cell.
    pub impostor_distance: Option<f32>,
    pub densities: [f32; SPLAT_CHANNELS],
    pub on_steep_ground: bool,
}

/// The test region's kinds, in prop table order (a cell's props name them by index). Trees
/// and rocks are drawn from their cells within 600 m (the ring), bushes within 150 m; since
/// milestone 10 trees reach 3 km and rocks 1.5 km from the region's far props (a 5 m tree is
/// about 1.5 pixels tall at 3 km on 720 lines, a 1.6 m rock about 1 at 1.5 km); since milestone
/// 11 trees are drawn as their impostor from 200 m (about 22 pixels tall on 720 lines).
pub const KINDS: [KindRule; 3] = [
    KindRule {
        name: "rock",
        draw_distance: 600.0,
        far_distance: Some(1500.0),
        impostor_distance: None,
        densities: layers(0.0, 20.0, 20.0, 0.0),
        on_steep_ground: true,
    },
    KindRule {
        name: "tree",
        draw_distance: 600.0,
        far_distance: Some(3000.0),
        impostor_distance: Some(200.0),
        densities: layers(15.0, 0.0, 0.0, 5.0),
        on_steep_ground: false,
    },
    KindRule {
        name: "bush",
        draw_distance: 150.0,
        far_distance: None,
        impostor_distance: None,
        densities: layers(30.0, 0.0, 0.0, 30.0),
        on_steep_ground: false,
    },
];

/// Densities per layer, in splat channel order.
const fn layers(grass: f32, dirt: f32, rock: f32, moss: f32) -> [f32; SPLAT_CHANNELS] {
    let mut densities = [0.0; SPLAT_CHANNELS];
    densities[GRASS_LAYER] = grass;
    densities[DIRT_LAYER] = dirt;
    densities[ROCK_LAYER] = rock;
    densities[MOSS_LAYER] = moss;
    densities
}

/// The region's prop table: the kinds' names and draw distances.
pub fn prop_table() -> Vec<PropKind> {
    KINDS
        .iter()
        .map(|kind| PropKind {
            name: kind.name.to_owned(),
            draw_distance: kind.draw_distance,
            far_distance: kind.far_distance,
            impostor_distance: kind.impostor_distance,
        })
        .collect()
}

/// A position inside a square, 0 to 1, from 18 bits of a hash: in steps of 2^-18, so
/// `square + jitter` is exact in an `f32` for every square of a cell (up to 32), and never
/// rounds onto the next square's edge (24 bits could: `31 + (1 - 2^-24)` rounds to 32).
fn jitter(h: u32) -> f32 {
    (h >> 14) as f32 / (1 << 18) as f32
}

/// The chance that a square's candidate is each kind, from the splat weights under it: its
/// density there times the square's area (in hectares).
fn chances(weights: [f32; SPLAT_CHANNELS]) -> [f32; KINDS.len()] {
    let hectares = SQUARE * SQUARE / 10_000.0;
    KINDS.map(|kind| {
        let density: f32 = weights
            .iter()
            .zip(kind.densities)
            .map(|(weight, density)| weight * density)
            .sum();
        density * hectares
    })
}

/// The props of cell `cell`, from its ground (`ground`, the cell's heightmap) and its splat
/// map (`side^2` RGBA texels): positions relative to the cell's corner.
pub fn scatter_cell(cell: CellCoord, ground: &Heightmap, splat: &[u8]) -> Vec<Prop> {
    let corner = Vec2::new(cell.x as f32 * CELL_SIZE, cell.z as f32 * CELL_SIZE);
    let mut props = Vec::new();
    for j in 0..SQUARES_PER_CELL {
        for i in 0..SQUARES_PER_CELL {
            // the square's world index: the same in any cell's cooking
            let (gx, gz) = (
                i64::from(cell.x) * SQUARES_PER_CELL + i,
                i64::from(cell.z) * SQUARES_PER_CELL + j,
            );
            let random = |k: u32| unit(hash(gx as u32, gz as u32, SEED + k));
            let local = Vec2::new(
                (i as f32 + jitter(hash(gx as u32, gz as u32, SEED))) * SQUARE,
                (j as f32 + jitter(hash(gx as u32, gz as u32, SEED + 1))) * SQUARE,
            );
            let world = corner + local;
            if world.length_squared() < EXCLUDED_RADIUS * EXCLUDED_RADIUS {
                continue;
            }
            // the splat texel of the nearest sample
            let side = SAMPLES_PER_SIDE as usize;
            let (si, sj) = ((local.x + 0.5) as usize, (local.y + 0.5) as usize);
            let texel = (sj.min(side - 1) * side + si.min(side - 1)) * SPLAT_CHANNELS;
            let weights: [f32; SPLAT_CHANNELS] =
                std::array::from_fn(|layer| f32::from(splat[texel + layer]) / 255.0);
            let draw = random(2);
            let mut sum = 0.0;
            let Some(kind) = chances(weights).iter().position(|&chance| {
                sum += chance;
                draw < sum
            }) else {
                continue;
            };
            let (Some(height), Some(gradient)) = (
                ground.height(world.x, world.y),
                ground.gradient(world.x, world.y),
            ) else {
                continue;
            };
            let steep = gradient.length_squared() > WALKABLE_SLOPE * WALKABLE_SLOPE;
            if steep && !KINDS[kind].on_steep_ground {
                continue;
            }
            props.push(Prop {
                kind: kind as u16,
                position: [local.x, height, local.y],
                yaw: random(3) * TAU,
                scale: SCALES.0 + (SCALES.1 - SCALES.0) * random(4),
            });
        }
    }
    props
}

#[cfg(test)]
mod tests {
    use rol_world::CellRect;

    use super::*;
    use crate::region::TEST_REGION;
    use crate::terrain::{generate_cell, splat_weights};

    fn ground(cell: &rol_world::Cell) -> Heightmap {
        cell.heightmap(1.0, TEST_REGION.corner(cell.header().coord))
            .expect("valid")
    }

    /// `[check: prop placement tests]`: deterministic, and each cell's props are the same
    /// whether it is cooked alone or with its neighbors (a function of world positions), one
    /// per square at most, inside their cell, on its ground.
    #[test]
    fn props_depend_only_on_world_positions_and_stand_on_the_ground() {
        let cells: Vec<CellCoord> = CellRect::new(CellCoord::new(-1, -1), 3, 3)
            .cells()
            .collect();
        let mut squares = std::collections::BTreeSet::new();
        for &coord in &cells {
            let cell = generate_cell(coord);
            let props = cell.props().expect("props").to_vec();
            assert_eq!(generate_cell(coord).props(), Some(props.as_slice()));
            let map = ground(&cell);
            let corner = TEST_REGION.corner(coord);
            for prop in &props {
                let [x, y, z] = prop.position;
                assert!((0.0..CELL_SIZE).contains(&x) && (0.0..CELL_SIZE).contains(&z));
                let (wx, wz) = (corner.x + x, corner.y + z);
                assert_eq!(map.height(wx, wz), Some(y), "{coord} ({x}, {z})");
                // its cell by the half-open rule
                assert_eq!(TEST_REGION.cell_of(wx, wz), Some(coord));
                let square = ((wx / SQUARE).floor() as i64, (wz / SQUARE).floor() as i64);
                assert!(squares.insert(square), "two props in square {square:?}");
                assert!((SCALES.0..=SCALES.1).contains(&prop.scale));
                assert!((0.0..TAU).contains(&prop.yaw));
            }
        }
    }

    /// The largest jitter keeps a candidate inside its square in every square of a cell.
    #[test]
    fn the_jitter_never_reaches_the_next_square() {
        let largest = jitter(u32::MAX);
        assert!(largest < 1.0);
        for i in 0..SQUARES_PER_CELL {
            let x = (i as f32 + largest) * SQUARE;
            assert!(x < (i + 1) as f32 * SQUARE, "square {i}: {x}");
        }
    }

    /// Each kind only where its rule allows it: on its layers, not on steep ground unless a
    /// rock, never near the origin.
    #[test]
    fn the_rules_hold_and_the_test_area_is_empty() {
        let mut counts = [0; KINDS.len()];
        // around the origin, and around cell (-8, 3), which has the region's steepest ground
        let (around_origin, steepest) = (
            CellRect::new(CellCoord::new(-2, -2), 4, 4),
            CellRect::new(CellCoord::new(-9, 2), 3, 3),
        );
        for coord in around_origin.cells().chain(steepest.cells()) {
            let cell = generate_cell(coord);
            let map = ground(&cell);
            let splat = cell.splat().expect("a splat map");
            let corner = TEST_REGION.corner(coord);
            for prop in cell.props().expect("props") {
                let kind = KINDS[usize::from(prop.kind)];
                counts[usize::from(prop.kind)] += 1;
                let [x, _, z] = prop.position;
                let (wx, wz) = (corner.x + x, corner.y + z);
                assert!(wx * wx + wz * wz >= EXCLUDED_RADIUS * EXCLUDED_RADIUS);
                let weights = splat_weights(splat, (x + 0.5) as u32, (z + 0.5) as u32);
                let density: f32 = weights.iter().zip(kind.densities).map(|(w, d)| w * d).sum();
                assert!(density > 0.0, "a {} on {weights:?}", kind.name);
                let steep = map.gradient(wx, wz).expect("inside").length_squared() > 1.0;
                assert!(
                    !steep || kind.on_steep_ground,
                    "a {} on steep ground",
                    kind.name
                );
            }
        }
        assert!(counts.iter().all(|&count| count > 0), "{counts:?}");
    }

    /// On ground steeper than 45° only rocks stand: a ramp rising 2 m per meter, half grass
    /// and half rock (the test region has hardly any ground that steep).
    #[test]
    fn only_rocks_stand_on_steep_ground() {
        let coord = CellCoord::new(5, 5);
        let corner = TEST_REGION.corner(coord);
        let outer = SAMPLES_PER_SIDE + 2;
        let heights = (0..outer * outer)
            .map(|index| 2.0 * (index % outer) as f32)
            .collect();
        let ramp = Heightmap::with_border(SAMPLES_PER_SIDE, 1.0, corner, heights).expect("valid");
        let mut texel = [0_u8; SPLAT_CHANNELS];
        (texel[GRASS_LAYER], texel[ROCK_LAYER]) = (128, 127);
        let splat = texel.repeat((SAMPLES_PER_SIDE * SAMPLES_PER_SIDE) as usize);
        let props = scatter_cell(coord, &ramp, &splat);
        assert!(props.len() > 50, "{}", props.len());
        assert!(
            props
                .iter()
                .all(|prop| KINDS[usize::from(prop.kind)].name == "rock")
        );
    }

    /// The density over a large area is within a tolerance of the rules': the expected count
    /// is the sum of every square's chances.
    #[test]
    fn the_density_follows_the_rules() {
        let (mut expected, mut placed) = ([0.0_f64; KINDS.len()], [0_usize; KINDS.len()]);
        for coord in CellRect::new(CellCoord::new(2, -6), 4, 4).cells() {
            let cell = generate_cell(coord);
            let splat = cell.splat().expect("a splat map");
            let map = ground(&cell);
            let corner = TEST_REGION.corner(coord);
            for j in 0..SQUARES_PER_CELL {
                for i in 0..SQUARES_PER_CELL {
                    // the expectation at the square's center, flat ground counted only
                    let center = Vec2::new((i as f32 + 0.5) * SQUARE, (j as f32 + 0.5) * SQUARE);
                    let weights = splat_weights(splat, center.x as u32, center.y as u32);
                    let steep = map
                        .gradient(corner.x + center.x, corner.y + center.y)
                        .expect("inside")
                        .length_squared()
                        > 1.0;
                    for (kind, chance) in chances(weights).iter().enumerate() {
                        if !steep || KINDS[kind].on_steep_ground {
                            expected[kind] += f64::from(*chance);
                        }
                    }
                }
            }
            for prop in cell.props().expect("props") {
                placed[usize::from(prop.kind)] += 1;
            }
        }
        for kind in 0..KINDS.len() {
            let ratio = placed[kind] as f64 / expected[kind];
            assert!(
                (0.85..1.15).contains(&ratio),
                "{}: {} placed, {:.0} expected",
                KINDS[kind].name,
                placed[kind],
                expected[kind]
            );
        }
    }
}
