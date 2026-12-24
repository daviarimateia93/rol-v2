//! The fixed time step ("fix your timestep"; docs/CONVENTIONS.md, section 7.1, rule 3).
//!
//! The simulation advances in ticks of 50 ms (`rol_sim::TICK`), the server's rate, whatever
//! the screen's. Every frame adds its real time to an **accumulator** and runs as many ticks
//! as fit: at 60 Hz a tick every third frame, at 120 Hz every sixth, at 20 Hz one per
//! frame, after a stall several at once. What is left over (less than a tick) stays for the
//! next frame, and its fraction of a tick (`alpha`) is how far between the last two states
//! the frame draws the world.
//!
//! - **Integer time**: the accumulator is a `Duration` (whole nanoseconds), so adding frame
//!   times for hours never drifts, where an `f32` of seconds would lose resolution as it
//!   grows (7.8 ms near 2^16 s, about 18 hours).
//! - **The cap** ("spiral of death"): after a long stall (a breakpoint, a window dragged on
//!   some platforms) the next frame would try to catch up for seconds, taking long enough
//!   to fall further behind. At most [`MAX_TICKS_PER_FRAME`] run; the whole ticks beyond are
//!   dropped and logged, and the simulation runs a little behind the clock instead. A
//!   technical bound, not a design number.

use std::time::Duration;

use rol_sim::TICK;

/// The most ticks a frame runs.
pub const MAX_TICKS_PER_FRAME: u32 = 5;

/// Real time not yet simulated: always less than a tick between frames.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FixedStep {
    accumulator: Duration,
}

impl FixedStep {
    /// Adds a frame's real time and returns how many ticks to run now: as many as fit, at
    /// most [`MAX_TICKS_PER_FRAME`]. The remainder, less than a tick, is kept.
    pub fn advance(&mut self, frame_time: Duration) -> u32 {
        self.accumulator += frame_time;
        let tick = TICK.as_nanos();
        let accumulated = self.accumulator.as_nanos();
        let due = accumulated / tick;
        // below one tick: fits in u64 nanoseconds
        self.accumulator = Duration::from_nanos((accumulated % tick) as u64);
        let cap = u128::from(MAX_TICKS_PER_FRAME);
        if due > cap {
            log::warn!(
                "{} ticks were due in one frame: ran {MAX_TICKS_PER_FRAME}, dropped {} ms",
                due,
                (due - cap) * TICK.as_millis()
            );
        }
        due.min(cap) as u32
    }

    /// Real time not yet simulated.
    #[cfg(test)]
    pub fn accumulator(&self) -> Duration {
        self.accumulator
    }

    /// How far into the next tick the frame is, from 0 to 1: where between the last two
    /// states it is drawn.
    pub fn alpha(&self) -> f32 {
        (self.accumulator.as_nanos() as f64 / TICK.as_nanos() as f64) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::capture::FRAME_STEP;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn frames_run_the_ticks_that_fit_and_carry_the_remainder() {
        let mut step = FixedStep::default();
        // shorter than a tick: nothing yet
        assert_eq!(step.advance(MS * 20), 0);
        assert_eq!(step.accumulator(), MS * 20);
        assert_eq!(step.alpha(), 0.4);
        // 20 + 35 = 55 ms: one tick, 5 ms carried
        assert_eq!(step.advance(MS * 35), 1);
        assert_eq!(step.accumulator(), MS * 5);
        assert_eq!(step.alpha(), 0.1);
        // several ticks in one frame: 5 + 160 = 165 ms
        assert_eq!(step.advance(MS * 160), 3);
        assert_eq!(step.accumulator(), MS * 15);
        // exactly a tick
        let mut exact = FixedStep::default();
        assert_eq!(exact.advance(TICK), 1);
        assert_eq!(exact.alpha(), 0.0);
    }

    /// A stall longer than the cap runs only the cap's ticks and keeps the fraction, so
    /// the next frame does not try to catch up.
    #[test]
    fn a_long_stall_runs_at_most_the_cap() {
        let mut step = FixedStep::default();
        assert_eq!(
            step.advance(Duration::from_secs(3) + MS * 10),
            MAX_TICKS_PER_FRAME
        );
        assert_eq!(step.accumulator(), MS * 10);
        assert_eq!(step.advance(MS * 16), 0);
    }

    /// Captures step 16 666 667 ns per frame (1/60 s rounded up): three frames are one tick
    /// and 1 ns, so over 600 frames a tick falls exactly on frames 3, 6, 9... A truncated
    /// 16 666 666 ns would leave three frames 2 ns short of a tick and move every tick
    /// to frames 4, 7, 10.
    #[test]
    fn a_capture_ticks_exactly_every_third_frame() {
        assert_eq!(FRAME_STEP.as_nanos(), 16_666_667);
        assert!(FRAME_STEP * 3 >= TICK);
        let mut step = FixedStep::default();
        // frame 0 has no time of its own (the capture starts there)
        assert_eq!(step.advance(Duration::ZERO), 0);
        for frame in 1..=600 {
            let ticks = step.advance(FRAME_STEP);
            let expected = u32::from(frame % 3 == 0);
            assert_eq!(ticks, expected, "frame {frame}");
        }
        // and the alpha a third of the way through a tick on the frame after one
        let mut step = FixedStep::default();
        step.advance(FRAME_STEP * 3);
        step.advance(FRAME_STEP);
        assert!((step.alpha() - 1.0 / 3.0).abs() < 1e-6);
    }
}
