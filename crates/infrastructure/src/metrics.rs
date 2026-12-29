//! The server's measures (milestone 13, D5, D10 (i)): every tick's duration, summed up over a
//! **window** of 10 s (200 ticks) as its average and its worst, with the overruns (ticks over
//! their 50 ms budget) and the ticks dropped; the bytes in and out; and what each client
//! received (milestone 14, D10 (a): the payload, its messages with their length prefixes, the
//! number the ~10 KB/s target counts). Logged as one line per window; a tick over budget is a
//! warning, at most once per window (PLAN 3: "an alert when the tick goes over budget").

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

/// What the clients received over a window, per client (milestone 14, D10 (a)).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClientBytes {
    pub clients: u32,
    pub total: u64,
    /// The most one client received.
    pub most: u64,
}

impl ClientBytes {
    /// One client received `bytes`.
    pub fn add(&mut self, bytes: u64) {
        self.clients += 1;
        self.total += bytes;
        self.most = self.most.max(bytes);
    }
}

/// The metrics' line: the tick's measures over `report`'s window, the players and connections,
/// the bytes per second in and out, and per client (on average and the most any received).
pub fn metrics_line(
    tick: u64,
    report: &WindowReport,
    (bytes_in, bytes_out): (u64, u64),
    (players, connections): (usize, usize),
    clients: ClientBytes,
) -> String {
    let seconds = (f64::from(report.ticks) / f64::from(TICKS_PER_SECOND)).max(f64::EPSILON);
    let per_client = clients.total as f64 / f64::from(clients.clients.max(1)) / seconds;
    format!(
        "tick {tick}: {:.2} ms average, {:.2} ms worst, {} over budget, {} dropped; {players} \
         players, {connections} connections; {:.0} B/s in, {:.0} B/s out; each client receives \
         {per_client:.0} B/s on average, {:.0} B/s at most",
        report.average.as_secs_f64() * 1000.0,
        report.worst.as_secs_f64() * 1000.0,
        report.overruns,
        report.dropped,
        bytes_in as f64 / seconds,
        bytes_out as f64 / seconds,
        clients.most as f64 / seconds,
    )
}

/// Bytes read from and written to every connection, counted by the network tasks and taken by
/// the tick loop once per window.
#[derive(Debug, Default)]
pub struct Traffic {
    bytes_in: AtomicU64,
    bytes_out: AtomicU64,
    /// Since the server started, never taken: bytes read and passed on (their messages handed
    /// to the tick loop or answered), and bytes queued to be written. When every client has
    /// sent exactly what the server handled and received exactly what it queued, nothing is
    /// in flight: what a deterministic test waits for before it moves its clock.
    handled_total: AtomicU64,
    queued_total: AtomicU64,
}

impl Traffic {
    /// Bytes read whose messages were passed on.
    pub fn add_handled(&self, bytes: u64) {
        self.handled_total.fetch_add(bytes, Ordering::Relaxed);
    }

    /// Bytes queued to be written.
    pub fn add_queued(&self, bytes: usize) {
        self.queued_total.fetch_add(bytes as u64, Ordering::Relaxed);
    }

    /// (bytes handled, bytes queued) since the server started.
    pub fn totals(&self) -> (u64, u64) {
        (
            self.handled_total.load(Ordering::Relaxed),
            self.queued_total.load(Ordering::Relaxed),
        )
    }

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

/// The last tick run and when it started on the server's clock, published by the tick loop for
/// whoever needs it: the connections' tasks, which answer pings with it (milestone 14, D3), and
/// the tests, which advance a manual clock and wait for the tick to have run.
#[derive(Debug, Default)]
pub struct TickSignal {
    /// (the last tick run, the clock's time when it started).
    last: std::sync::Mutex<(u64, Duration)>,
    ran: std::sync::Condvar,
}

impl TickSignal {
    /// Tick `tick` ran, started at `started` on the server's clock.
    pub fn publish(&self, tick: u64, started: Duration) {
        *self.last.lock().expect("never poisoned") = (tick, started);
        self.ran.notify_all();
    }

    /// The last tick run.
    pub fn tick(&self) -> u64 {
        self.last.lock().expect("never poisoned").0
    }

    /// The last tick run and when it started on the server's clock.
    pub fn last(&self) -> (u64, Duration) {
        *self.last.lock().expect("never poisoned")
    }

    /// Waits until tick `tick` has run, for at most `timeout`: whether it has.
    pub fn wait_for(&self, tick: u64, timeout: Duration) -> bool {
        let guard = self.last.lock().expect("never poisoned");
        let (guard, _) = self
            .ran
            .wait_timeout_while(guard, timeout, |(last, _)| *last < tick)
            .expect("never poisoned");
        guard.0 >= tick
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

    /// The line names the bytes each client received per second, on average and at most
    /// (milestone 14, D10): over a 10 s window, two clients of 30 000 and 50 000 bytes.
    #[test]
    fn the_metrics_line_shows_the_bytes_per_client() {
        let report = WindowReport {
            ticks: WINDOW_TICKS,
            average: Duration::from_micros(160),
            worst: ms(3),
            overruns: 0,
            dropped: 0,
        };
        let mut clients = ClientBytes::default();
        clients.add(30_000);
        clients.add(50_000);
        let line = metrics_line(400, &report, (2_000, 80_000), (2, 3), clients);
        assert_eq!(
            line,
            "tick 400: 0.16 ms average, 3.00 ms worst, 0 over budget, 0 dropped; 2 players, 3 \
             connections; 200 B/s in, 8000 B/s out; each client receives 4000 B/s on average, \
             5000 B/s at most"
        );
        // no client: nothing divided by zero
        let empty = metrics_line(1, &report, (0, 0), (0, 0), ClientBytes::default());
        assert!(
            empty.ends_with("0 B/s on average, 0 B/s at most"),
            "{empty}"
        );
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
