//! The geometry and cadence of a straight approach to melee range (milestone 15, D19).

use glam::Vec2;

use crate::Tick;

const HYSTERESIS: f32 = 0.5;
const REPATH_INTERVAL: u64 = 5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ChaseWalk {
    Hold,
    Stop,
    MoveTo(Vec2),
}

/// Per-approach state. The caller supplies both actors' current positions from the simulation.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Chase {
    reached_range: bool,
    aim: Option<Vec2>,
    next_repath: Tick,
}

impl Chase {
    pub fn approach(&mut self, tick: Tick, from: Vec2, target: Vec2, range: f32) -> ChaseWalk {
        let offset = target - from;
        let distance = offset.length();
        if distance <= range {
            self.reached_range = true;
            self.aim = None;
            return ChaseWalk::Stop;
        }

        if self.reached_range {
            if distance <= range + HYSTERESIS {
                return ChaseWalk::Hold;
            }
            self.reached_range = false;
        }
        if tick < self.next_repath
            || self
                .aim
                .is_some_and(|aim| aim.distance_squared(target) < HYSTERESIS * HYSTERESIS)
        {
            return ChaseWalk::Hold;
        }

        self.aim = Some(target);
        self.next_repath = Tick::new(tick.number() + REPATH_INTERVAL);
        // Aim a little inside the limit so floating-point rounding at the endpoint
        // cannot leave a stopped actor just beyond reach.
        let distance_to_move = distance - range + (range * 0.05).min(0.05);
        ChaseWalk::MoveTo(from + offset * (distance_to_move / distance))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chase_has_range_hysteresis() {
        let mut chase = Chase::default();
        let target = Vec2::new(2.2, 0.0);
        assert_eq!(
            chase.approach(Tick::ZERO, Vec2::ZERO, Vec2::X, 2.0),
            ChaseWalk::Stop
        );
        assert_eq!(
            chase.approach(Tick::new(1), Vec2::ZERO, target, 2.0),
            ChaseWalk::Hold
        );
        assert!(matches!(
            chase.approach(Tick::new(2), Vec2::ZERO, Vec2::new(2.6, 0.0), 2.0),
            ChaseWalk::MoveTo(_)
        ));
    }

    #[test]
    fn a_chase_repaths_at_most_at_its_rate() {
        let mut chase = Chase::default();
        assert!(matches!(
            chase.approach(Tick::ZERO, Vec2::ZERO, Vec2::X * 10.0, 2.0),
            ChaseWalk::MoveTo(_)
        ));
        assert_eq!(
            chase.approach(Tick::new(4), Vec2::ZERO, Vec2::X * 11.0, 2.0),
            ChaseWalk::Hold
        );
        assert_eq!(
            chase.approach(Tick::new(5), Vec2::ZERO, Vec2::X * 10.25, 2.0),
            ChaseWalk::Hold
        );
        assert!(matches!(
            chase.approach(Tick::new(5), Vec2::ZERO, Vec2::X * 11.0, 2.0),
            ChaseWalk::MoveTo(_)
        ));
    }
}
