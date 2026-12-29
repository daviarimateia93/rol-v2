use super::*;
use crate::Movement;
use rol_world::Heightmap;

fn cliff() -> Heightmap {
    let heights = (0..33 * 33)
        .map(|sample| {
            let (x, z) = (sample % 33, sample / 33);
            if x == 16 && (9..=23).contains(&z) {
                4.0
            } else {
                0.0
            }
        })
        .collect();
    Heightmap::new(33, 33, 1.0, Vec2::ZERO, heights).unwrap()
}

#[test]
fn a_path_avoids_steep_ground() {
    let terrain = cliff();
    let from = Vec2::new(11.5, 16.5);
    let target = Vec2::new(21.5, 16.5);
    let legs = monster_path(&terrain, from, target, 2.0).unwrap();
    assert!(legs.iter().any(|p| p.y < 8.0 || p.y >= 24.0), "{legs:?}");
    assert!(legs.last().unwrap().distance(target) <= 2.0);
    let mut grid = Grid {
        ground: &terrain,
        triangles: BTreeMap::new(),
    };
    assert!(!grid.leg(from, target));
    for (&start, &end) in std::iter::once(&from).chain(legs.iter()).zip(&legs) {
        assert!(grid.leg(start, end), "{start:?} to {end:?}");
    }
}

#[test]
fn a_path_is_shortest_on_the_grid() {
    let terrain = Heightmap::flat(33, 1.0, Vec2::ZERO, 0.0).unwrap();
    let mut grid = Grid {
        ground: &terrain,
        triangles: BTreeMap::new(),
    };
    let start = (5, 5);
    let goal = (16, 9);
    let path = search(
        &mut grid,
        center(start),
        center(goal),
        0.0,
        Bounds::around(start, goal, 2),
        500,
    )
    .unwrap();
    let diagonal = std::iter::once(&start)
        .chain(path.iter())
        .zip(&path)
        .filter(|(a, b)| a.0 != b.0 && a.1 != b.1)
        .count();
    assert_eq!((path.len(), diagonal, path.last()), (11, 4, Some(&goal)));
}

#[test]
fn every_leg_walks_without_stopping() {
    let terrain = cliff();
    let mut grid = Grid {
        ground: &terrain,
        triangles: BTreeMap::new(),
    };
    assert!(!grid.leg(Vec2::new(15.0, 7.5), Vec2::new(15.0, 24.5)));
    assert!(!grid.leg(Vec2::new(14.5, 7.5), Vec2::new(17.5, 10.5)));
    for start in [
        Vec2::new(10.0, 10.0),
        Vec2::new(11.5, 16.5),
        Vec2::new(11.5, 15.8),
    ] {
        for dest in [
            Vec2::new(21.0, 12.0),
            Vec2::new(22.5, 16.5),
            Vec2::new(14.4, 18.0),
        ] {
            let mut walking = Movement::standing(&terrain, start, 4.5).unwrap();
            for point in monster_path(&terrain, start, dest, 0.0).unwrap() {
                walking = walking.walk_to(point);
                for _ in 0..300 {
                    if !walking.is_walking() {
                        break;
                    }
                    walking = walking.step(&terrain);
                }
                assert_eq!(
                    (walking.position().x, walking.position().z),
                    (point.x, point.y)
                );
            }
        }
    }
    let mut seen = Vec::new();
    assert!(supercover(
        Vec2::new(1.5, 1.5),
        Vec2::new(2.5, 2.5),
        |cell| {
            seen.push(cell);
            true
        }
    ));
    assert_eq!(seen, [(1, 1), (2, 1), (1, 2), (2, 2)]);
}

#[test]
fn the_search_stays_within_its_bound() {
    let terrain = cliff();
    let mut grid = Grid {
        ground: &terrain,
        triangles: BTreeMap::new(),
    };
    let start = (11, 16);
    let goal = (21, 16);
    assert!(
        search(
            &mut grid,
            center(start),
            center(goal),
            0.0,
            Bounds::around(start, goal, 24),
            1
        )
        .is_none()
    );
    assert!(grid.triangles.len() <= 12);
    assert!(
        search(
            &mut grid,
            center(start),
            center(goal),
            0.0,
            Bounds::around(start, goal, 1),
            4096
        )
        .is_none()
    );
}

#[test]
fn a_goal_without_a_path_is_handled() {
    let terrain = cliff();
    assert!(monster_path(&terrain, Vec2::new(11.0, 16.0), Vec2::new(16.0, 16.0), 0.0).is_none());
    assert!(monster_path(&terrain, Vec2::new(11.0, 16.0), Vec2::new(33.0, 16.0), 0.5).is_none());
}

#[test]
fn paths_are_deterministic() {
    let terrain = cliff();
    let start = Vec2::new(11.5, 16.0);
    let target = Vec2::new(21.5, 16.0);
    let expected = monster_path(&terrain, start, target, 2.0).unwrap();
    for _ in 0..8 {
        assert_eq!(
            monster_path(&terrain, start, target, 2.0).unwrap(),
            expected
        );
    }
}
