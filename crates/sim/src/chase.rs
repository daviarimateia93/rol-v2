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
    pub fn approach(
        &mut self,
        tick: Tick,
        from: Vec2,
        target: Vec2,
        range: f32,
        route_active: bool,
    ) -> ChaseWalk {
        self.approach_with_retention(tick, from, target, range, route_active, 0.0)
    }

    /// Pickup retains the small engagement band of the original approach rule.
    pub fn approach_pickup(
        &mut self,
        tick: Tick,
        from: Vec2,
        target: Vec2,
        range: f32,
        route_active: bool,
    ) -> ChaseWalk {
        self.approach_with_retention(tick, from, target, range, route_active, HYSTERESIS)
    }

    fn approach_with_retention(
        &mut self,
        tick: Tick,
        from: Vec2,
        target: Vec2,
        range: f32,
        route_active: bool,
        retention: f32,
    ) -> ChaseWalk {
        let offset = target - from;
        let squared = offset.length_squared();
        if squared <= range * range {
            self.reached_range = true;
            self.aim = None;
            return ChaseWalk::Stop;
        }

        if self.reached_range {
            let retained_reach = range + retention;
            if squared <= retained_reach * retained_reach {
                return ChaseWalk::Hold;
            }
            self.reached_range = false;
        }
        if tick < self.next_repath
            || (route_active
                && self
                    .aim
                    .is_some_and(|aim| aim.distance_squared(target) < HYSTERESIS * HYSTERESIS))
        {
            return ChaseWalk::Hold;
        }

        self.aim = Some(target);
        self.next_repath = Tick::new(tick.number() + REPATH_INTERVAL);
        // Aim a little inside the limit so floating-point rounding at the endpoint
        // cannot leave a stopped actor just beyond reach.
        let distance = squared.sqrt();
        let distance_to_move = distance - range + (range * 0.05).min(0.05);
        ChaseWalk::MoveTo(from + offset * (distance_to_move / distance))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pickup_approach_has_range_hysteresis() {
        let mut chase = Chase::default();
        let target = Vec2::new(2.2, 0.0);
        assert_eq!(
            chase.approach_pickup(Tick::ZERO, Vec2::ZERO, Vec2::X, 2.0, true),
            ChaseWalk::Stop
        );
        assert_eq!(
            chase.approach_pickup(Tick::new(1), Vec2::ZERO, target, 2.0, true),
            ChaseWalk::Hold
        );
        assert!(matches!(
            chase.approach_pickup(Tick::new(2), Vec2::ZERO, Vec2::new(2.6, 0.0), 2.0, true),
            ChaseWalk::MoveTo(_)
        ));
    }

    #[test]
    fn a_melee_chase_resumes_as_soon_as_the_target_leaves_reach() {
        let range = 2.6;
        for target in [Vec2::new(0.0026, 2.5999987), Vec2::X * 2.8] {
            let mut chase = Chase::default();
            assert_eq!(
                chase.approach(Tick::ZERO, Vec2::ZERO, Vec2::X * range, range, false),
                ChaseWalk::Stop
            );
            assert!(target.length_squared() > range * range);
            assert!(matches!(
                chase.approach(Tick::new(1), Vec2::ZERO, target, range, false),
                ChaseWalk::MoveTo(_)
            ));
        }
    }

    #[test]
    fn a_chase_repaths_at_most_at_its_rate() {
        let mut chase = Chase::default();
        assert!(matches!(
            chase.approach(Tick::ZERO, Vec2::ZERO, Vec2::X * 10.0, 2.0, true),
            ChaseWalk::MoveTo(_)
        ));
        assert_eq!(
            chase.approach(Tick::new(4), Vec2::ZERO, Vec2::X * 11.0, 2.0, true),
            ChaseWalk::Hold
        );
        assert_eq!(
            chase.approach(Tick::new(5), Vec2::ZERO, Vec2::X * 10.25, 2.0, true),
            ChaseWalk::Hold
        );
        assert!(matches!(
            chase.approach(Tick::new(5), Vec2::ZERO, Vec2::X * 11.0, 2.0, true),
            ChaseWalk::MoveTo(_)
        ));
    }
    #[test]
    fn a_finished_route_can_reaim_before_the_target_moves_half_a_meter() {
        let mut chase = Chase::default();
        let ChaseWalk::MoveTo(goal) =
            chase.approach(Tick::ZERO, Vec2::ZERO, Vec2::X * 5.0, 2.0, false)
        else {
            panic!("the chase starts");
        };
        let target = Vec2::X * 5.25;
        assert_eq!(
            chase.approach(Tick::new(4), goal, target, 2.0, false),
            ChaseWalk::Hold
        );
        assert!(matches!(
            chase.approach(Tick::new(5), goal, target, 2.0, false),
            ChaseWalk::MoveTo(_)
        ));
    }
}
