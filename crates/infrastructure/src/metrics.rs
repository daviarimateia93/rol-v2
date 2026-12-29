//! The server's measures (milestone 13, D5, D10 (i)): every tick's duration, summed up over a
//! **window** of 10 s (200 ticks) as its average and its worst, with the overruns (ticks over
//! their 50 ms budget) and the ticks dropped; and the bytes in and out. Logged as one line per
//! window; a tick over budget is a warning, at most once per window (PLAN 3: "an alert when the
//! tick goes over budget").

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rol_sim::{TICK, TICKS_PER_SECOND};

/// Ticks per window: 10 seconds.
pub const WINDOW_TICKS: u32 = 10 * TICKS_PER_SECOND;

/// One window's summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowReport {
    pub ticks: u32,
    pub average: Duration,
    pub worst: Duration,
    /// Ticks that took longer than their budget, a tick.
    pub overruns: u32,
    /// Ticks dropped by the catch-up's cap.
    pub dropped: u64,
}

/// The ticks' durations in the window under way.
#[derive(Debug, Clone, Default)]
pub struct TickMetrics {
    ticks: u32,
    total: Duration,
    worst: Duration,
    overruns: u32,
    dropped: u64,
}

impl TickMetrics {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a tick that took `took`. Returns whether it is the window's **first** overrun,
    /// the one to warn about.
    pub fn record_tick(&mut self, took: Duration) -> bool {
        self.ticks += 1;
        self.total += took;
        self.worst = self.worst.max(took);
        let overrun = took > TICK;
        self.overruns += u32::from(overrun);
        overrun && self.overruns == 1
    }

    /// Records ticks dropped by the catch-up's cap.
    pub fn record_dropped(&mut self, dropped: u64) {
        self.dropped += dropped;
    }

    /// Whether the window holds its [`WINDOW_TICKS`].
    pub fn window_is_full(&self) -> bool {
        self.ticks >= WINDOW_TICKS
    }

    /// The window's summary so far, the window going on.
    pub fn current(&self) -> WindowReport {
        WindowReport {
            ticks: self.ticks,
            average: self.total.checked_div(self.ticks).unwrap_or_default(),
            worst: self.worst,
            overruns: self.overruns,
            dropped: self.dropped,
        }
    }

    /// The window's summary, starting a new window.
    pub fn take_window(&mut self) -> WindowReport {
        let report = self.current();
        *self = Self::default();
        report
    }
}

/// Bytes read from and written to every connection, counted by the network tasks and taken by
/// the tick loop once per window.
#[derive(Debug, Default)]
pub struct Traffic {
    bytes_in: AtomicU64,
    bytes_out: AtomicU64,
}

impl Traffic {
    pub fn add_in(&self, bytes: usize) {
        self.bytes_in.fetch_add(bytes as u64, Ordering::Relaxed);
    }

    pub fn add_out(&self, bytes: usize) {
        self.bytes_out.fetch_add(bytes as u64, Ordering::Relaxed);
    }

    /// (bytes in, bytes out) since the last time they were taken, leaving them.
    pub fn peek(&self) -> (u64, u64) {
        (
            self.bytes_in.load(Ordering::Relaxed),
            self.bytes_out.load(Ordering::Relaxed),
        )
    }

    /// (bytes in, bytes out) since the last time they were taken.
    pub fn take(&self) -> (u64, u64) {
        (
            self.bytes_in.swap(0, Ordering::Relaxed),
            self.bytes_out.swap(0, Ordering::Relaxed),
        )
    }
}

/// The last tick run, published by the tick loop for whoever waits on it (the tests, which
/// advance a manual clock and wait for the tick to have run).
#[derive(Debug, Default)]
pub struct TickSignal {
    tick: std::sync::Mutex<u64>,
    ran: std::sync::Condvar,
}

impl TickSignal {
    pub fn publish(&self, tick: u64) {
        *self.tick.lock().expect("never poisoned") = tick;
        self.ran.notify_all();
    }

    /// The last tick run.
    pub fn tick(&self) -> u64 {
        *self.tick.lock().expect("never poisoned")
    }

    /// Waits until tick `tick` has run, for at most `timeout`: whether it has.
    pub fn wait_for(&self, tick: u64, timeout: Duration) -> bool {
        let guard = self.tick.lock().expect("never poisoned");
        let (guard, _) = self
            .ran
            .wait_timeout_while(guard, timeout, |last| *last < tick)
            .expect("never poisoned");
        *guard >= tick
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    #[test]
    fn a_window_reports_the_average_the_worst_and_the_counts() {
        let mut metrics = TickMetrics::new();
        assert!(!metrics.record_tick(ms(10)));
        assert!(!metrics.record_tick(ms(20)));
        assert!(
            metrics.record_tick(ms(60)),
            "the first overrun is warned about"
        );
        assert!(!metrics.record_tick(ms(51)), "only once per window");
        assert!(
            !metrics.record_tick(ms(50)),
            "exactly the budget is no overrun"
        );
        metrics.record_dropped(15);
        assert!(!metrics.window_is_full());
        assert_eq!(
            metrics.take_window(),
            WindowReport {
                ticks: 5,
                average: Duration::from_micros(38_200),
                worst: ms(60),
                overruns: 2,
                dropped: 15,
            }
        );
        // a new window: empty, and its first overrun is warned about again
        assert_eq!(metrics.take_window().ticks, 0);
        assert!(metrics.record_tick(ms(70)));
    }

    #[test]
    fn a_window_is_full_after_ten_seconds_of_ticks() {
        let mut metrics = TickMetrics::new();
        for _ in 0..WINDOW_TICKS {
            metrics.record_tick(ms(1));
        }
        assert!(metrics.window_is_full());
        assert_eq!(WINDOW_TICKS, 200);
    }

    #[test]
    fn traffic_is_taken_and_reset() {
        let traffic = Traffic::default();
        traffic.add_in(10);
        traffic.add_out(300);
        traffic.add_out(5);
        assert_eq!(traffic.take(), (10, 305));
        assert_eq!(traffic.take(), (0, 0));
    }
}
