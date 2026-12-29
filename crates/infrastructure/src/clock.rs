//! The tick loop's clock, **injected** (milestone 13, D5): the loop asks it what time it is and
//! waits on it for the next tick, so the server runs on the system's monotonic clock and the
//! tests on a clock they advance by hand, tick by tick, never sleeping (docs/CONVENTIONS.md,
//! section 11).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// A monotonic clock: time since the clock started, never going back. Shared by the tick loop and
/// the connections' tasks, which answer pings with how far into its tick the server is
/// (milestone 14, D3), so it is cheap to clone and safe to read from any thread.
pub trait Clock: Clone + Send + Sync + 'static {
    /// The time now.
    fn now(&self) -> Duration;

    /// Blocks until `deadline`, or until `stop` is set (checked at least every few tens of
    /// milliseconds), whichever comes first.
    fn wait_until(&self, deadline: Duration, stop: &AtomicBool);
}

/// The longest a wait goes without looking at the stop flag.
const STOP_POLL: Duration = Duration::from_millis(20);

/// The system's monotonic clock (`Instant`), from when it was made.
#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    start: Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.start.elapsed()
    }

    fn wait_until(&self, deadline: Duration, stop: &AtomicBool) {
        while !stop.load(Ordering::Relaxed) {
            let now = self.now();
            if now >= deadline {
                return;
            }
            std::thread::sleep((deadline - now).min(STOP_POLL));
        }
    }
}

/// A clock that moves only when told to: the tests' clock. Clones share one time.
#[derive(Debug, Clone, Default)]
pub struct ManualClock {
    shared: Arc<(Mutex<Duration>, Condvar)>,
}

impl ManualClock {
    pub fn new() -> Self {
        Self::default()
    }

    /// Moves the time forward by `step`, waking whoever waits on it.
    pub fn advance(&self, step: Duration) {
        let (time, changed) = &*self.shared;
        *time.lock().expect("the clock's lock is never poisoned") += step;
        changed.notify_all();
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Duration {
        *self
            .shared
            .0
            .lock()
            .expect("the clock's lock is never poisoned")
    }

    fn wait_until(&self, deadline: Duration, stop: &AtomicBool) {
        let (time, changed) = &*self.shared;
        let mut now = time.lock().expect("the clock's lock is never poisoned");
        while *now < deadline && !stop.load(Ordering::Relaxed) {
            now = changed
                .wait_timeout(now, STOP_POLL)
                .expect("the clock's lock is never poisoned")
                .0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manual_clock_moves_only_when_advanced_and_wakes_its_waiter() {
        let clock = ManualClock::new();
        assert_eq!(clock.now(), Duration::ZERO);
        let waiter = {
            let clock = clock.clone();
            std::thread::spawn(move || {
                clock.wait_until(Duration::from_millis(100), &AtomicBool::new(false));
                clock.now()
            })
        };
        clock.advance(Duration::from_millis(60));
        clock.advance(Duration::from_millis(60));
        assert_eq!(
            waiter.join().expect("the waiter ends"),
            Duration::from_millis(120)
        );
    }

    #[test]
    fn a_wait_ends_when_told_to_stop() {
        let stop = AtomicBool::new(true);
        ManualClock::new().wait_until(Duration::from_secs(3600), &stop);
        SystemClock::new().wait_until(Duration::from_secs(3600), &stop);
    }
}
