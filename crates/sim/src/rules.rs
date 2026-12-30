//! The rules' version (milestone 14, D8 (b')): a client predicts with these rules and the server
//! decides with them, so both must run the same ones. A client and a server built from commits
//! with different rules (another `WALKABLE_SLOPE`, another speed, another stride) would disagree
//! on every walk, and the protocol's version, which covers only the messages, would not see it.
//!
//! [`RULES_VERSION`] **is** the digest of a **golden walk**: a fixed set of walks over a fixed
//! synthetic ground (steep places and edges included), the mirrors' arithmetic and the goal's
//! check, their results hashed bit by bit. Its test (`the_golden_walk_matches_the_rules_version`)
//! recomputes the digest and fails when a rule changed, showing the new one: recording it **is**
//! the version's bump, so it cannot be forgotten. The client sends it in `Hello`, and the server
//! refuses another one by name.
//!
//! `rol-sim` uses only correctly rounded operations (see the crate's floating-point practice), so
//! the digest is the same on every platform in practice; the manual CI runs the test on the three.

/// The digest of the golden walk: the rules' version both sides compare in the handshake.
pub const RULES_VERSION: u64 = 0xc6f9_399d_38e0_96cd;

#[cfg(test)]
mod tests {
    use glam::Vec2;
    use rol_world::Heightmap;

    use super::*;
    use crate::goal::{GoalRefusal, MAX_GOAL_DISTANCE, check_goal};
    use crate::movement::{Movement, PLAYER_SPEED, WALKABLE_SLOPE, is_walkable};
    use crate::test_ground::{Hash, from_function, random_ground, steep_corner};
    use crate::tick::{TICKS_PER_SECOND, Tick};
    use crate::walk::Walk;

    /// FNV-1a over 64 bits: a small, stable hash of our own (the standard library's hasher is
    /// not promised to stay the same between Rust versions).
    struct Digest(u64);

    impl Digest {
        fn new() -> Self {
            Self(0xCBF2_9CE4_8422_2325)
        }

        fn word(&mut self, word: u32) {
            for byte in word.to_le_bytes() {
                self.0 ^= u64::from(byte);
                self.0 = self.0.wrapping_mul(0x0100_0000_01B3);
            }
        }

        fn float(&mut self, value: f32) {
            self.word(value.to_bits());
        }

        fn point(&mut self, point: Vec2) {
            self.float(point.x);
            self.float(point.y);
        }
    }

    /// Seeded hills with a cliff across them: a ramp of 3 m per meter between x = 60 and 64, so
    /// walks stop at its foot and on its top, besides the hills' own steep places.
    fn golden_ground() -> Heightmap {
        let hills = random_ground(97, 1414);
        from_function(97, Vec2::ZERO, |x, z| {
            let cliff = 3.0 * (x.clamp(60.0, 64.0) - 60.0);
            hills.height(x, z).expect("inside the hills") + cliff
        })
    }

    /// How much of the rules the golden walk exercised.
    #[derive(Debug, Default)]
    struct Coverage {
        arrived: u32,
        stopped_short: u32,
        refused: u32,
    }

    /// Every result of the rules the golden walk exercises, hashed bit by bit.
    fn golden_walk() -> (u64, Coverage) {
        let mut coverage = Coverage::default();
        let ground = golden_ground();
        let mut digest = Digest::new();
        // the constants themselves
        digest.float(PLAYER_SPEED);
        digest.float(WALKABLE_SLOPE);
        digest.float(MAX_GOAL_DISTANCE);
        digest.word(TICKS_PER_SECOND);
        let mut hash = Hash::new(8);
        let mut movement =
            Movement::standing(&ground, Vec2::new(30.0, 40.0), PLAYER_SPEED).expect("ground");
        for walk in 0..240 {
            // goals a little beyond the ground too, so some walks end at its edge
            let goal = Vec2::new(hash.next_f32() * 110.0 - 6.0, hash.next_f32() * 110.0 - 6.0);
            let here = Vec2::new(movement.position().x, movement.position().z);
            let checked = check_goal(&ground, here, goal);
            digest.word(match checked {
                Ok(()) => 0,
                Err(GoalRefusal::NotAPoint) => 1,
                Err(GoalRefusal::NoGround) => 2,
                Err(GoalRefusal::TooFar) => 3,
            });
            if checked.is_err() {
                coverage.refused += 1;
                continue;
            }
            movement = movement.walk_to(goal);
            // the mirrors' arithmetic over the same walk, where the ground does not stop it
            let mut cursor = Walk {
                start: Tick::new(1),
                from: movement.position(),
                move_goal: movement.move_goal(),
                speed: PLAYER_SPEED,
            }
            .follow();
            let mut tick = 0;
            while movement.is_walking() && tick < 2000 {
                movement = movement.step(&ground);
                tick += 1;
                cursor.advance_to(tick);
            }
            let p = movement.position();
            if Vec2::new(p.x, p.z) == goal {
                coverage.arrived += 1;
            } else {
                coverage.stopped_short += 1;
            }
            digest.word(tick as u32);
            digest.float(p.x);
            digest.float(p.y);
            digest.float(p.z);
            digest.point(cursor.here());
            digest.word(u32::from(is_walkable(
                ground.gradient(p.x, p.z).expect("it stands on the ground"),
            )));
            digest.word(walk);
        }
        let corner = steep_corner();
        let midpoint = Vec2::splat(1.95);
        let direction = Vec2::new(1.0, -1.0).normalize();
        for speed in [4.8, 5.2] {
            digest.float(speed);
            for direction in [direction, -direction] {
                let offset = direction * (speed / 40.0);
                let movement = Movement::standing(&corner, midpoint - offset, speed)
                    .expect("ground")
                    .walk_to(midpoint + offset)
                    .step(&corner);
                let feet = movement.position();
                digest.point(Vec2::new(feet.x, feet.z));
                digest.float(feet.y);
                digest.word(u32::from(movement.is_walking()));
            }
        }
        // An escape step may finish at a shared edge without climbing the next triangle.
        let valley = from_function(3, Vec2::ZERO, |x, _| 2.0 * (x - 1.0).abs());
        let escape = Movement::standing(&valley, Vec2::new(0.8, 0.5), 4.8)
            .expect("steep ground")
            .walk_to(Vec2::new(1.0, 0.5))
            .step(&valley);
        digest.float(escape.position().x);
        digest.float(escape.position().y);
        // the distance limit and the refusals at their edges
        let from = Vec2::new(48.0, 48.0);
        for goal in [
            from + Vec2::new(MAX_GOAL_DISTANCE, 0.0),
            from + Vec2::new(MAX_GOAL_DISTANCE, 0.001),
            Vec2::new(f32::INFINITY, 0.0),
            Vec2::new(-0.001, 50.0),
        ] {
            digest.word(match check_goal(&ground, from, goal) {
                Ok(()) => 0,
                Err(GoalRefusal::NotAPoint) => 1,
                Err(GoalRefusal::NoGround) => 2,
                Err(GoalRefusal::TooFar) => 3,
            });
        }
        (digest.0, coverage)
    }

    /// The golden walk's digest is [`RULES_VERSION`]. When a rule changes, this fails showing the
    /// new digest: record it as `RULES_VERSION` (that is the bump), and the server refuses
    /// clients of the old rules by name.
    #[test]
    fn the_golden_walk_matches_the_rules_version() {
        let (digest, coverage) = golden_walk();
        // every branch of the rules: walks that arrive, walks stopped by steep ground or the
        // edge, goals refused
        assert!(
            coverage.arrived >= 10 && coverage.stopped_short >= 10 && coverage.refused >= 3,
            "{coverage:?}"
        );
        assert_eq!(
            digest, RULES_VERSION,
            "the rules changed: their golden walk's digest is now {digest:#018x}; record it as \
             RULES_VERSION in crates/sim/src/rules.rs (the rules' version bump)"
        );
        assert_eq!(golden_walk().0, digest, "the golden walk is deterministic");
    }
}
