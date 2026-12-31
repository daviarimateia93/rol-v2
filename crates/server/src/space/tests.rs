use glam::{Vec2, Vec3};
use rol_sim::{Movement, PLAYER_SPEED, Tick, Walk};
use rol_world::Heightmap;

use super::*;
use crate::combat::{CombatProfile, MeleeStats, PrimaryAttributes};

mod degree;
mod inventory;

fn combat(health: u32) -> CombatProfile {
    CombatProfile {
        health,
        melee: MeleeStats {
            attack: 10,
            defence: 0,
            hit: 100,
            dodge: 0,
            critical_chance: 0,
            variance: [-2, 2],
        },
        interval_ticks: 20,
        range: 2.0,
        radius: 0.35,
    }
}

fn player_profile(health: u32) -> PlayerProfile {
    PlayerProfile {
        attributes: PrimaryAttributes {
            dexterity: 10,
            ..PrimaryAttributes::default()
        },
        combat: combat(health),
    }
}

fn test_weapon(family: crate::WeaponFamily) -> crate::Equipment {
    let (id, base_attack, attack_bonus, period_ms, reach, projectile_speed) = match family {
        crate::WeaponFamily::Waystaff => (1, 13, 1, 1200, 2.4, None),
        crate::WeaponFamily::LightBlade => (2, 9, 2, 800, 1.6, None),
        crate::WeaponFamily::Bow => (3, 10, 1, 900, 10.0, Some(24.0)),
        crate::WeaponFamily::Crossbow => (4, 10, 3, 1300, 12.0, Some(32.0)),
        crate::WeaponFamily::Launcher => (5, 10, 6, 1600, 8.0, Some(16.0)),
    };
    crate::Equipment {
        definition: id,
        visual: id,
        requirements: crate::EquipmentRequirements::default(),
        degree: crate::EquipmentDegree::default(),
        weapon: crate::Weapon {
            family,
            base_attack,
            attack_bonus,
            base_period: std::time::Duration::from_millis(period_ms),
            speed_index: 100,
            edge_reach: reach,
            projectile_speed,
        },
    }
}

fn test_monster() -> MonsterFactory {
    MonsterFactory {
        kind: 2,
        magical_resistance: 3,
        combat: combat(60),
        walking_speed: 2.0,
        chasing_speed: 4.5,
        notice_distance: None,
        leash: 30.0,
        respawn_ticks: Some(300),
        coins: [1, 5],
        supplies: [None; 2],
        equipment_drop: Default::default(),
        experience: 0,
        equipment: None,
        center: Vec2::new(24.0, 20.0),
        radius: 8.0,
    }
}

#[test]
fn monsters_spawn_in_their_area() {
    let mut space = space(4);
    let factory = test_monster();
    space.populate_monsters([(factory, 2)], 11).unwrap();
    for number in 1..=2 {
        let id = MonsterId::new(number);
        let monster = space.monster(id).unwrap();
        let position = monster.position();
        assert!(horizontal(position).distance(factory.center) <= factory.radius);
        assert_eq!(monster.health(), 60);
        assert_eq!(
            space.monsters_within(horizontal(position), 0.0),
            vec![(id, 0.0)]
        );
    }
    assert_eq!(space.enter("player").unwrap().number(), 3);
    let events = space.take_events();
    let monster = space.monster(MonsterId::new(1)).unwrap();
    assert_eq!(
        events[0],
        DomainEvent::MonsterSpawned {
            monster: monster.id(),
            kind: 2,
            position: monster.position(),
        }
    );
}

#[test]
fn monsters_wander_within_their_area() {
    let mut space = space(4);
    let factory = test_monster();
    space.populate_monsters([(factory, 1)], 11).unwrap();
    let id = MonsterId::new(1);
    let mut moved = false;
    for _ in 0..300 {
        space.step();
        let monster = space.monster(id).unwrap();
        assert!(horizontal(monster.position()).distance(factory.center) <= factory.radius + 1e-4);
        moved |= space.take_events().iter().any(|event| {
            matches!(event, DomainEvent::MonsterWalkChanged { monster, .. } if *monster == id)
        });
    }
    assert!(moved);
}

#[test]
fn an_attacker_closes_to_range_then_strikes() {
    let mut space = space(4);
    let monster = MonsterFactory {
        center: SPAWN + Vec2::X * 5.0,
        radius: 0.1,
        ..test_monster()
    };
    space.populate_monsters([(monster, 1)], 11).unwrap();
    let attacker = space.enter("fighter").unwrap();
    assert_eq!(
        space.attack(attacker, ActorId::new(attacker.number())),
        Err(AttackDenial::NotHostile)
    );
    assert_eq!(
        space.attack(attacker, ActorId::new(999)),
        Err(AttackDenial::UnknownTarget)
    );
    let target = ActorId::new(1);
    space.attack(attacker, target).unwrap();
    space.step();
    let events = space.take_events();
    assert!(events.iter().any(|event| matches!(event, DomainEvent::WalkChanged { player, walk } if *player == attacker && walk.move_goal.is_some())));
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, DomainEvent::Strike { .. }))
    );

    let mut strikes = Vec::new();
    for _ in 0..70 {
        space.attack(attacker, target).unwrap();
        space.step();
        for event in space.take_events() {
            if let DomainEvent::Strike {
                attacker: id,
                defender,
                outcome,
                tick,
                ..
            } = event
                && id.number() == attacker.number()
            {
                assert_eq!(defender, target);
                if let MeleeOutcome::Hit { damage, .. } = outcome {
                    assert!((8..=12).contains(&damage));
                }
                strikes.push(tick.number());
            }
        }
    }
    assert!(strikes.len() >= 2);
    assert!(strikes.windows(2).all(|window| window[1] - window[0] >= 20));
    space.walk_to(attacker, SPAWN).unwrap();
    space.step();
    assert_eq!(space.player(attacker).unwrap().attack_target(), None);
}

#[test]
fn stationary_melee_faces_the_target_before_the_strike() {
    let mut space = space(4);
    let monster = space
        .spawn_monster(test_monster(), SPAWN + Vec2::X * 1.5)
        .unwrap();
    let id = space.enter("fighter").unwrap();
    let (attacker, defender) = (ActorId::new(id.number()), ActorId::new(monster.number()));
    space.attack(id, defender).unwrap();
    space.step();
    let events = space.take_events();
    let strike = events.iter().position(|event| matches!(event,
        DomainEvent::Strike { attacker: who, defender: target, .. } if *who == attacker && *target == defender
    )).unwrap();
    assert_eq!(
        events[strike - 1],
        DomainEvent::ActorTurned {
            actor: attacker,
            facing: Vec2::X,
            tick: space.tick(),
        }
    );
    assert_eq!(space.player(id).unwrap().facing(), Vec2::X);
}

mod active_skills;
mod fight;
mod progression;
mod skills_items;

/// `side` x `side` samples 1 m apart from the origin, heights `f(x, z)`.
fn ground(side: u32, f: impl Fn(f32, f32) -> f32) -> Heightmap {
    let heights = (0..side * side)
        .map(|index| f((index % side) as f32, (index / side) as f32))
        .collect();
    Heightmap::new(side, side, 1.0, Vec2::ZERO, heights).expect("a valid heightmap")
}

/// 65 x 65 m: flat at height 2 for x < 40, a 56° ramp from x = 40 to 50, a plateau beyond.
fn test_ground() -> Heightmap {
    ground(65, |x, _| 2.0 + 1.5 * (x.clamp(40.0, 50.0) - 40.0))
}

/// The region is larger than the ground: (70, 70) is inside the region but has no ground.
const REGION: Area = Area {
    min: Vec2::ZERO,
    max: Vec2::new(80.0, 80.0),
};

const SPAWN: Vec2 = Vec2::new(9.0, 13.0);

fn space(capacity: usize) -> Space<Heightmap> {
    Space::new(
        test_ground(),
        REGION,
        capacity,
        PlayerFactory::new(SPAWN, player_profile(100)),
    )
    .expect("a valid space")
}

fn entered(space: &mut Space<Heightmap>, name: &str) -> PlayerId {
    let id = space.enter(name).expect("enters");
    space.take_events();
    id
}

#[test]
fn a_space_needs_ground_at_its_spawn_point_inside_its_region() {
    let outside = PlayerFactory::new(Vec2::new(90.0, 1.0), player_profile(100));
    assert_eq!(
        Space::new(test_ground(), REGION, 4, outside).err(),
        Some(SpaceError::SpawnOutsideRegion {
            spawn: Vec2::new(90.0, 1.0)
        })
    );
    let no_ground = PlayerFactory::new(Vec2::new(70.0, 1.0), player_profile(100));
    assert_eq!(
        Space::new(test_ground(), REGION, 4, no_ground).err(),
        Some(SpaceError::NoGroundAtSpawn {
            spawn: Vec2::new(70.0, 1.0)
        })
    );
    let space = space(4);
    assert_eq!(space.tick(), Tick::ZERO);
    assert_eq!(space.players().len(), 0);
}

#[test]
fn entering_puts_the_player_at_the_spawn_point_and_records_it() {
    let mut space = space(4);
    let id = space.enter("Owner").expect("enters");
    assert_eq!(id, PlayerId::new(1));
    let player = space.player(id).expect("present");
    assert_eq!(player.name().as_str(), "Owner");
    assert_eq!(player.position(), Vec3::new(9.0, 2.0, 13.0));
    assert_eq!(player.move_goal(), None);
    assert_eq!(
        space.take_events(),
        vec![DomainEvent::PlayerEntered {
            player: id,
            name: PlayerName::new("Owner").expect("valid"),
            position: Vec3::new(9.0, 2.0, 13.0),
        }]
    );
    assert_eq!(space.take_events(), Vec::new());
}

#[test]
fn entering_is_denied_when_the_space_is_full() {
    let mut space = space(2);
    entered(&mut space, "a");
    entered(&mut space, "b");
    assert_eq!(space.enter("c"), Err(EnterDenial::SpaceFull));
    assert_eq!(space.take_events(), Vec::new());
    assert_eq!(space.players().len(), 2);
}

#[test]
fn entering_is_denied_to_a_name_taken_in_any_case() {
    let mut space = space(4);
    entered(&mut space, "Owner");
    assert_eq!(space.enter("Owner"), Err(EnterDenial::NameTaken));
    assert_eq!(space.enter("oWNER"), Err(EnterDenial::NameTaken));
    assert_eq!(space.take_events(), Vec::new());
    assert!(space.enter("Owner2").is_ok());
}

#[test]
fn entering_is_denied_to_an_invalid_name() {
    let mut space = space(4);
    for name in ["", "two words", "x\u{202E}y", &"x".repeat(25)] {
        assert_eq!(space.enter(name), Err(EnterDenial::InvalidName), "{name:?}");
    }
    assert_eq!(space.take_events(), Vec::new());
}

#[test]
fn ids_only_go_up_and_are_never_reused() {
    let mut space = space(4);
    let a = entered(&mut space, "a");
    space.leave(a).expect("leaves");
    let b = entered(&mut space, "a");
    let c = entered(&mut space, "c");
    assert_eq!(
        (a, b, c),
        (PlayerId::new(1), PlayerId::new(2), PlayerId::new(3))
    );
}

/// A walk is recorded by the step after it was asked, once a player a tick, from the state after
/// the tick's operations: two goals in one tick are one walk, to the last (D12 (a)). It starts at
/// that step's tick, from where the player stood before it.
#[test]
fn walking_sets_the_move_goal_and_records_it() {
    let mut space = space(4);
    let id = entered(&mut space, "a");
    space.walk_to(id, Vec2::new(20.0, 13.0)).expect("walks");
    space.walk_to(id, Vec2::new(9.0, 30.0)).expect("walks");
    assert_eq!(
        space.player(id).and_then(Player::move_goal),
        Some(Vec2::new(9.0, 30.0))
    );
    assert_eq!(space.take_events(), Vec::new(), "recorded by the step");
    space.step();
    assert_eq!(
        space.take_events(),
        vec![DomainEvent::WalkChanged {
            player: id,
            walk: Walk {
                start: Tick::new(1),
                from: Vec3::new(9.0, 2.0, 13.0),
                move_goal: Some(Vec2::new(9.0, 30.0)),
                speed: PLAYER_SPEED,
            },
        }]
    );
    // walking on records nothing: the walk is known; arriving is implied
    for _ in 0..100 {
        space.step();
    }
    assert_eq!(space.take_events(), Vec::new());
    assert_eq!(
        space.player(id).map(Player::position),
        Some(Vec3::new(9.0, 2.0, 30.0))
    );
    // a goal where it stands is no movement: a walk without a goal
    space.walk_to(id, Vec2::new(9.0, 30.0)).expect("walks");
    space.step();
    assert_eq!(
        space.take_events(),
        vec![DomainEvent::WalkChanged {
            player: id,
            walk: Walk::standing(Tick::new(102), Vec3::new(9.0, 2.0, 30.0), PLAYER_SPEED),
        }]
    );
}

#[test]
fn walking_is_denied_to_an_unknown_player_or_outside_the_region() {
    let mut space = space(4);
    let id = entered(&mut space, "a");
    assert_eq!(
        space.walk_to(PlayerId::new(99), Vec2::new(20.0, 13.0)),
        Err(WalkToDenial::UnknownPlayer)
    );
    for goal in [
        Vec2::new(-0.5, 10.0),
        Vec2::new(10.0, 80.5),
        Vec2::new(f32::NAN, 10.0),
        Vec2::new(10.0, f32::INFINITY),
    ] {
        assert_eq!(
            space.walk_to(id, goal),
            Err(WalkToDenial::GoalOutsideRegion),
            "{goal}"
        );
    }
    space.step();
    assert_eq!(space.take_events(), Vec::new());
    assert_eq!(space.player(id).and_then(Player::move_goal), None);
}

/// A goal in the region without ground under it is refused by the rule both sides check (D7),
/// and the walk under way goes on.
#[test]
fn walking_to_a_goal_without_ground_is_denied() {
    let mut space = space(4);
    let id = entered(&mut space, "a");
    space.walk_to(id, Vec2::new(30.0, 13.0)).expect("walks");
    space.step();
    space.take_events();
    assert_eq!(
        space.walk_to(id, Vec2::new(70.0, 70.0)),
        Err(WalkToDenial::GoalWithoutGround)
    );
    space.step();
    assert_eq!(space.take_events(), Vec::new());
    assert_eq!(
        space.player(id).and_then(Player::move_goal),
        Some(Vec2::new(30.0, 13.0))
    );
}

/// A goal farther than `rol_sim::MAX_GOAL_DISTANCE` is refused (D7 (i)), whatever is there.
#[test]
fn walking_beyond_the_maximum_distance_is_denied() {
    let wide = Area {
        min: Vec2::ZERO,
        max: Vec2::splat(4000.0),
    };
    let mut space = Space::new(
        test_ground(),
        wide,
        4,
        PlayerFactory::new(SPAWN, player_profile(100)),
    )
    .expect("a valid space");
    let id = entered(&mut space, "a");
    let beyond = SPAWN + Vec2::new(rol_sim::MAX_GOAL_DISTANCE + 1.0, 0.0);
    assert_eq!(space.walk_to(id, beyond), Err(WalkToDenial::GoalTooFar));
    // just within the limit, the ground decides: none there
    let within = SPAWN + Vec2::new(rol_sim::MAX_GOAL_DISTANCE, 0.0);
    assert_eq!(
        space.walk_to(id, within),
        Err(WalkToDenial::GoalWithoutGround)
    );
    space.step();
    assert_eq!(space.take_events(), Vec::new());
}

/// A goal on ground too steep is accepted (D7 (b)): the player walks to the foot of the ramp and
/// stops there, and the stop is recorded as a walk without a goal, from where it stopped, at the
/// tick of the step that could not move it.
#[test]
fn walking_toward_steep_ground_stops_at_its_foot() {
    let mut space = space(4);
    let id = entered(&mut space, "a");
    // on the ramp (x 40 to 50): steep, yet a goal like any other
    assert_eq!(space.walk_to(id, Vec2::new(45.0, 13.0)), Ok(()));
    space.step();
    space.take_events();
    let mut stopped = None;
    for _ in 0..400 {
        space.step();
        if let [DomainEvent::WalkChanged { walk, .. }] = space.take_events().as_slice() {
            stopped = Some((*walk, space.tick()));
            break;
        }
    }
    let (walk, tick) = stopped.expect("the walk stops at the ramp");
    // the last stride before x = 40, as `rol-sim`'s rule stops it
    assert_eq!(
        walk,
        Walk::standing(tick, Vec3::new(40.0 - 0.25, 2.0, 13.0), PLAYER_SPEED)
    );
    assert_eq!(space.player(id).map(Player::position), Some(walk.from));
    assert_eq!(space.player(id).and_then(Player::move_goal), None);
}

#[test]
fn leaving_removes_the_player_and_records_it() {
    let mut space = space(4);
    let id = entered(&mut space, "a");
    space.leave(id).expect("leaves");
    assert!(space.player(id).is_none());
    assert_eq!(
        space.take_events(),
        vec![DomainEvent::PlayerLeft { player: id }]
    );
    assert_eq!(space.leave(id), Err(LeaveDenial::UnknownPlayer));
    assert_eq!(space.take_events(), Vec::new());
}

#[test]
fn teleporting_onto_walkable_ground_moves_the_player_at_once() {
    let mut space = space(4);
    let id = entered(&mut space, "a");
    space.walk_to(id, Vec2::new(30.0, 13.0)).expect("walks");
    space.step();
    space.step();
    space.take_events();
    space
        .teleport(id, Vec2::new(55.0, 20.0))
        .expect("teleports");
    let player = space.player(id).expect("present");
    // on the plateau: 2 + 1.5 * 10
    assert_eq!(player.position(), Vec3::new(55.0, 17.0, 20.0));
    assert_eq!(player.move_goal(), None, "a teleport stops the walk");
    assert_eq!(
        space.take_events(),
        vec![DomainEvent::PlayerTeleported {
            player: id,
            position: Vec3::new(55.0, 17.0, 20.0),
            tick: Tick::new(3),
        }]
    );
}

#[test]
fn teleporting_is_denied_without_walkable_ground_or_outside_the_region() {
    let mut space = space(4);
    let id = entered(&mut space, "a");
    let cases = [
        (
            PlayerId::new(99),
            Vec2::new(20.0, 20.0),
            TeleportDenial::UnknownPlayer,
        ),
        (id, Vec2::new(90.0, 20.0), TeleportDenial::OutsideRegion),
        (id, Vec2::new(f32::NAN, 20.0), TeleportDenial::OutsideRegion),
        (id, Vec2::new(70.0, 20.0), TeleportDenial::NoGround),
        (id, Vec2::new(45.0, 20.0), TeleportDenial::NotWalkable),
    ];
    for (player, to, denial) in cases {
        assert_eq!(space.teleport(player, to), Err(denial), "{to}");
    }
    assert_eq!(space.take_events(), Vec::new());
    assert_eq!(
        space.player(id).map(Player::position),
        Some(Vec3::new(9.0, 2.0, 13.0))
    );
}

/// The operations between two ticks apply in arrival order: the last goal given is the one
/// walked, and a teleport after a goal stops it.
#[test]
fn operations_apply_in_arrival_order() {
    let mut space = space(4);
    let a = entered(&mut space, "a");
    let b = entered(&mut space, "b");
    space.walk_to(a, Vec2::new(20.0, 13.0)).expect("walks");
    space.walk_to(a, Vec2::new(9.0, 30.0)).expect("walks");
    space.walk_to(b, Vec2::new(20.0, 13.0)).expect("walks");
    space.teleport(b, Vec2::new(5.0, 5.0)).expect("teleports");
    space.step();
    assert_eq!(
        space.player(a).map(Player::position),
        Some(Vec3::new(9.0, 2.0, 13.25))
    );
    assert_eq!(
        space.player(b).map(Player::position),
        Some(Vec3::new(5.0, 2.0, 5.0))
    );
    assert_eq!(space.tick(), Tick::new(1));
}

/// A player in the space walks exactly as `rol-sim`'s `Movement` alone does on the same ground,
/// tick after tick, bit for bit, up the flat ground and against the ramp.
#[test]
fn a_player_walks_as_the_walking_rule_does() {
    let ground = test_ground();
    let mut space = space(4);
    let id = entered(&mut space, "a");
    let goal = Vec2::new(60.0, 30.0);
    space.walk_to(id, goal).expect("walks");
    let mut alone = Movement::standing(&ground, SPAWN, PLAYER_SPEED)
        .expect("on the ground")
        .walk_to(goal);
    for tick in 1..=300 {
        space.step();
        alone = alone.step(&ground);
        let player = space.player(id).expect("present");
        assert_eq!(player.position(), alone.position(), "tick {tick}");
        assert_eq!(player.move_goal(), alone.move_goal(), "tick {tick}");
    }
    // it stopped before the ramp, as the walking rule does
    assert_eq!(space.player(id).and_then(Player::move_goal), None);
    assert!(space.player(id).map(Player::position).expect("present").x < 40.0);
}

/// A seeded hash, the same sequence for the same seed.
struct Hash(u32);

impl Hash {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9);
        let mut x = self.0;
        x ^= x >> 16;
        x = x.wrapping_mul(0x7FEB_352D);
        x ^= x >> 15;
        x = x.wrapping_mul(0x846C_A68B);
        x ^ (x >> 16)
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 8) as f32 / (1u32 << 24) as f32
    }
}

/// A player's id, position and goal, as bits, so a comparison is exact.
type PlayerBits = (u64, [u32; 3], Option<[u32; 2]>);

/// Seeded hills over 97 x 97 m and a seeded script of entries, goals, teleports and departures
/// over 400 ticks, run on a fresh space; returns every player's final state, as bits, and every
/// event.
fn run_seeded(seed: u32) -> (Vec<PlayerBits>, Vec<DomainEvent>) {
    let mut hills = Hash(seed);
    let lattice: Vec<f32> = (0..14 * 14).map(|_| hills.unit() * 12.0).collect();
    let ground = ground(97, |x, z| {
        let (i, j) = ((x / 8.0) as usize, (z / 8.0) as usize);
        let (fx, fz) = ((x % 8.0) / 8.0, (z % 8.0) / 8.0);
        let at = |a: usize, b: usize| lattice[b * 14 + a];
        let near = at(i, j) + (at(i + 1, j) - at(i, j)) * fx;
        let far = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * fx;
        near + (far - near) * fz
    });
    let region = Area {
        min: Vec2::ZERO,
        max: Vec2::splat(96.0),
    };
    let mut space = Space::new(
        ground,
        region,
        8,
        PlayerFactory::new(Vec2::new(48.0, 48.0), player_profile(100)),
    )
    .expect("valid");
    let mut script = Hash(seed ^ 0xA5A5);
    let mut events = Vec::new();
    for _ in 0..400 {
        for _ in 0..script.next() % 3 {
            let ids: Vec<PlayerId> = space.players().map(Player::id).collect();
            let pick =
                |script: &mut Hash| ids.get(script.next() as usize % ids.len().max(1)).copied();
            let point = |script: &mut Hash| Vec2::new(script.unit() * 96.0, script.unit() * 96.0);
            match script.next() % 20 {
                0..=3 => {
                    let name = format!("p{}", script.next() % 12);
                    let _ = space.enter(&name);
                }
                4 => {
                    if let Some(id) = pick(&mut script) {
                        let _ = space.leave(id);
                    }
                }
                5..=6 => {
                    if let Some(id) = pick(&mut script) {
                        let _ = space.teleport(id, point(&mut script));
                    }
                }
                _ => {
                    if let Some(id) = pick(&mut script) {
                        let _ = space.walk_to(id, point(&mut script));
                    }
                }
            }
        }
        space.step();
        events.extend(space.take_events());
    }
    let players = space
        .players()
        .map(|player| {
            let p = player.position();
            (
                player.id().number(),
                [p.x.to_bits(), p.y.to_bits(), p.z.to_bits()],
                player.move_goal().map(|g| [g.x.to_bits(), g.y.to_bits()]),
            )
        })
        .collect();
    (players, events)
}

/// The determinism test (docs/CONVENTIONS.md, section 6): the same commands at the same ticks
/// give the same players and the same events, bit for bit; another seed gives another run.
#[test]
fn the_same_commands_give_the_same_space_bit_for_bit() {
    let (players, events) = run_seeded(7);
    assert!(
        !players.is_empty(),
        "the script leaves players in the space"
    );
    assert!(
        events.len() > 100,
        "the script does things: {} events",
        events.len()
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, DomainEvent::PlayerTeleported { .. })),
        "the script teleports"
    );
    assert_eq!(run_seeded(7), (players.clone(), events));
    assert_ne!(run_seeded(8).0, players);
}

#[test]
fn the_ground_answers_through_the_space() {
    let space = space(1);
    assert_eq!(space.ground().height(9.0, 13.0), Some(2.0));
    assert_eq!(space.region(), REGION);
    assert_eq!(space.capacity(), 1);
}

/// The spatial index finds exactly the players a full scan finds (D2 (x)), tick after tick, as
/// players walk, enter, leave and teleport by a seeded script, at seeded points and distances.
#[test]
fn the_spatial_index_finds_what_a_full_scan_finds() {
    let region = Area {
        min: Vec2::ZERO,
        max: Vec2::splat(300.0),
    };
    let ground = ground(301, |x, z| 0.01 * x + 0.02 * z);
    let mut space = Space::new(
        ground,
        region,
        40,
        PlayerFactory::new(Vec2::new(150.0, 150.0), player_profile(100)),
    )
    .expect("valid");
    let mut script = Hash(77);
    let point = |script: &mut Hash| Vec2::new(script.unit() * 300.0, script.unit() * 300.0);
    let mut compared = 0;
    for tick in 0..600 {
        for _ in 0..script.next() % 4 {
            let ids: Vec<PlayerId> = space.players().map(Player::id).collect();
            let pick =
                |script: &mut Hash| ids.get(script.next() as usize % ids.len().max(1)).copied();
            match script.next() % 10 {
                0..=2 => {
                    let _ = space.enter(&format!("p{}", script.next() % 60));
                }
                3 => {
                    if let Some(id) = pick(&mut script) {
                        let _ = space.leave(id);
                    }
                }
                4 => {
                    if let Some(id) = pick(&mut script) {
                        let _ = space.teleport(id, point(&mut script));
                    }
                }
                _ => {
                    if let Some(id) = pick(&mut script) {
                        let _ = space.walk_to(id, point(&mut script));
                    }
                }
            }
        }
        space.step();
        space.take_events();
        for _ in 0..5 {
            let center = point(&mut script);
            let distance = script.unit() * 120.0;
            let scanned: Vec<PlayerId> = space
                .players()
                .filter(|player| {
                    let at = player.position();
                    Vec2::new(at.x, at.z).distance(center) <= distance
                })
                .map(Player::id)
                .collect();
            let found: Vec<PlayerId> = space
                .players_within(center, distance)
                .into_iter()
                .map(|(player, _)| player)
                .collect();
            assert_eq!(found, scanned, "tick {tick}, within {distance} of {center}");
            compared += scanned.len();
        }
    }
    assert!(compared > 2000, "only {compared} players compared");
}

mod projectiles;

fn test_melee_hit() -> super::fight::HitKind {
    super::fight::HitKind::Melee {
        critical: false,
        presentation: crate::MeleePresentation {
            visual: None,
            interval_ticks: 20,
        },
    }
}
