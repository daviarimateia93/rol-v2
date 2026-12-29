//! When the space ticks (milestone 13, D5 (b)): a **pure function** of the time now, tested
//! without threads or clocks.
//!
//! The space ticks every 50 ms. When the loop falls behind (a slow tick, a stall, a debugger),
//! it catches up by running the ticks due back to back, but **at most [`MAX_CATCH_UP`]** of
//! them; the time beyond is dropped and counted. Without the cap, ticks that keep costing more
//! than 50 ms would make the loop fall further behind for ever (the "spiral of death"). Tick
//! numbers stay contiguous: what is dropped is wall-clock time, never a tick number, so clients
//! following the server's ticks see nothing but a pause.

use std::time::Duration;

use rol_sim::TICK;

/// The most ticks run back to back to catch up, as the client's fixed step
/// (`MAX_TICKS_PER_FRAME`): 250 ms of simulated time.
pub const MAX_CATCH_UP: u32 = 5;

/// What to do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    /// Ticks to run now, back to back.
    pub run: u32,
    /// Ticks that fell due but are skipped: their time is dropped.
    pub dropped: u64,
}

/// When the next ticks fall due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scheduler {
    next_due: Duration,
}

impl Scheduler {
    /// The first tick falls due at `start`.
    pub fn new(start: Duration) -> Self {
        Self { next_due: start }
    }

    /// When the next tick falls due.
    pub fn next_due(&self) -> Duration {
        self.next_due
    }

    /// The ticks due at `now`: none before the next one falls due; otherwise every tick whose
    /// time has come, up to [`MAX_CATCH_UP`], the rest dropped. The next tick then falls due one
    /// tick after the last whose time has come, so dropped time is never run later.
    pub fn plan(&mut self, now: Duration) -> Plan {
        if now < self.next_due {
            return Plan { run: 0, dropped: 0 };
        }
        let behind = now - self.next_due;
        // whole ticks; a Duration's nanoseconds fit a u64 for 584 years
        let due = 1 + (behind.as_nanos() / TICK.as_nanos()) as u64;
        let run = due.min(u64::from(MAX_CATCH_UP));
        self.next_due += TICK * u32::try_from(due).unwrap_or(u32::MAX);
        Plan {
            run: run as u32,
            dropped: due - run,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    #[test]
    fn on_time_it_runs_one_tick_every_50_ms() {
        let mut scheduler = Scheduler::new(Duration::ZERO);
        assert_eq!(scheduler.plan(ms(0)), Plan { run: 1, dropped: 0 });
        assert_eq!(scheduler.next_due(), ms(50));
        assert_eq!(scheduler.plan(ms(30)), Plan { run: 0, dropped: 0 });
        assert_eq!(scheduler.plan(ms(49)), Plan { run: 0, dropped: 0 });
        assert_eq!(scheduler.plan(ms(50)), Plan { run: 1, dropped: 0 });
        // a little late is still one tick, and the next stays on the 50 ms grid
        assert_eq!(scheduler.plan(ms(107)), Plan { run: 1, dropped: 0 });
        assert_eq!(scheduler.next_due(), ms(150));
        let mut ran = 3;
        for step in 3..1000 {
            ran += scheduler.plan(ms(step * 50)).run;
        }
        assert_eq!(ran, 1000);
    }

    #[test]
    fn after_a_short_stall_it_catches_up_every_tick() {
        let mut scheduler = Scheduler::new(Duration::ZERO);
        scheduler.plan(ms(0));
        // 4 ticks due at 200 ms (50, 100, 150, 200)
        assert_eq!(scheduler.plan(ms(210)), Plan { run: 4, dropped: 0 });
        assert_eq!(scheduler.next_due(), ms(250));
    }

    #[test]
    fn after_a_long_stall_it_runs_five_ticks_and_drops_the_rest() {
        let mut scheduler = Scheduler::new(Duration::ZERO);
        scheduler.plan(ms(0));
        // a stall of one second: 20 ticks due, 5 run, 15 dropped
        assert_eq!(
            scheduler.plan(ms(1000)),
            Plan {
                run: 5,
                dropped: 15
            }
        );
        assert_eq!(scheduler.next_due(), ms(1050));
        // then back on time
        assert_eq!(scheduler.plan(ms(1050)), Plan { run: 1, dropped: 0 });
        // a stall of an hour drops its ticks without overflowing anything
        let plan = scheduler.plan(ms(1050) + Duration::from_secs(3600));
        assert_eq!(
            plan,
            Plan {
                run: 5,
                dropped: 72_000 - 5
            }
        );
    }
}
