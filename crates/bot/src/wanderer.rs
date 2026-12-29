//! Where a wandering bot walks: goals drawn by a seeded generator of its own (the same seed, the
//! same goals; `rand` would be a dependency for a few lines) within a radius of a center. The
//! bot never checks the ground: the server's walking rule decides where it can go.

/// A seeded source of goals around a center.
#[derive(Debug, Clone)]
pub struct Wanderer {
    state: u32,
    center: (f32, f32),
    radius: f32,
    /// A restless wanderer's pace: a new goal every so many ticks, drawn between the two, whether
    /// it arrived or not (milestone 14, D10: a crowd clicking at a player's pace). Without, a new
    /// goal once it stands still.
    pace: Option<(u32, u32)>,
}

impl Wanderer {
    pub fn new(seed: u32, center: (f32, f32), radius: f32) -> Self {
        Self {
            state: seed,
            center,
            radius,
            pace: None,
        }
    }

    /// A wanderer choosing a new goal every `low` to `high` ticks.
    pub fn restless(seed: u32, center: (f32, f32), radius: f32, (low, high): (u32, u32)) -> Self {
        Self {
            pace: Some((low, high.max(low))),
            ..Self::new(seed, center, radius)
        }
    }

    /// The ticks to wait before the next goal, if restless.
    pub fn next_wait(&mut self) -> Option<u32> {
        let (low, high) = self.pace?;
        Some(low + self.next() % (high - low + 1))
    }

    /// The center it wanders around.
    pub fn center(&self) -> (f32, f32) {
        self.center
    }

    fn next(&mut self) -> u32 {
        self.state = self.state.wrapping_add(0x9E37_79B9);
        let mut x = self.state;
        x ^= x >> 16;
        x = x.wrapping_mul(0x7FEB_352D);
        x ^= x >> 15;
        x = x.wrapping_mul(0x846C_A68B);
        x ^ (x >> 16)
    }

    /// A number in [-1, 1).
    fn signed_unit(&mut self) -> f32 {
        (self.next() >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }

    /// The next goal (x, z), uniformly within the radius of the center.
    pub fn next_goal(&mut self) -> (f32, f32) {
        loop {
            let (dx, dz) = (self.signed_unit(), self.signed_unit());
            if dx * dx + dz * dz <= 1.0 {
                return (
                    self.center.0 + dx * self.radius,
                    self.center.1 + dz * self.radius,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goals_from_a_seed_stay_within_the_radius_and_repeat() {
        let mut wanderer = Wanderer::new(3, (9.0, 13.0), 20.0);
        let goals: Vec<(f32, f32)> = (0..1000).map(|_| wanderer.next_goal()).collect();
        for &(x, z) in &goals {
            let (dx, dz) = (x - 9.0, z - 13.0);
            assert!((dx * dx + dz * dz).sqrt() <= 20.0 + 1e-4, "({x}, {z})");
        }
        // spread over the disk, not stuck in a corner
        assert!(goals.iter().any(|&(x, _)| x < 0.0) && goals.iter().any(|&(x, _)| x > 18.0));
        let mut again = Wanderer::new(3, (9.0, 13.0), 20.0);
        assert!(goals.iter().all(|&goal| again.next_goal() == goal));
        let mut other = Wanderer::new(4, (9.0, 13.0), 20.0);
        assert_ne!(other.next_goal(), goals[0]);
    }
}
