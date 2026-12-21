//! The tick: one fixed step of the simulation (glossary). The server simulates at 20 ticks
//! per second (docs/PLAN.md, sections 1 and 3), and the client predicts with the server's
//! step, so it uses that rate too, whatever the screen's.

use std::fmt;
use std::time::Duration;

/// Ticks per second.
pub const TICKS_PER_SECOND: u32 = 20;

/// The length of one tick: 50 ms. A whole number of nanoseconds, so a client that
/// accumulates real time as a [`Duration`] never drifts.
pub const TICK: Duration = Duration::from_millis(50);

/// The number of a tick, counted from 0 when the simulation starts. Commands carry the tick
/// they apply to, which is what a replay (and milestone 13's prediction) runs again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Tick(u64);

impl Tick {
    /// The first tick.
    pub const ZERO: Self = Self(0);

    pub fn new(number: u64) -> Self {
        Self(number)
    }

    pub fn number(self) -> u64 {
        self.0
    }

    /// The tick after this one.
    pub fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

impl fmt::Display for Tick {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twenty_ticks_make_one_second_exactly() {
        assert_eq!(TICK * TICKS_PER_SECOND, Duration::from_secs(1));
        assert_eq!(TICK.as_nanos(), 50_000_000);
    }

    #[test]
    fn ticks_count_up_from_zero() {
        assert_eq!(Tick::default(), Tick::ZERO);
        assert_eq!(Tick::ZERO.next().next(), Tick::new(2));
        assert_eq!(Tick::new(41).number(), 41);
        assert!(Tick::new(3) < Tick::new(4));
        assert_eq!(Tick::new(7).to_string(), "7");
    }
}
