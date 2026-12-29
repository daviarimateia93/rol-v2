//! A client's estimate of the server's clock (milestone 14, D3 (a) with (iii)): where the server
//! is now, in ticks, from the answers to the client's pings. Shared by the game client and the
//! bots, which predict with the same rules and so need the same clock. Pure: the caller passes
//! its own monotonic time (the client's frame time, a bot's clock, a test's), so nothing here
//! reads a system clock.
//!
//! **Clock synchronization.** A `Pong` says "tick k ran `into` ago when I left". It arrived a
//! round trip after its `Ping` left, so it travelled about half of it: when it arrives the server
//! is at about `k + (into + round trip / 2) / tick`. The round trip varies (jitter, a stalled
//! segment, D6), and a sample delayed by a stall would put the server too far ahead, so the
//! estimate takes the sample with the **lowest round trip** of a window: the one that waited
//! least on the way.
//!
//! **Drift** (D3 (iii)): the clock the client runs on never jumps for a small error: it runs a
//! few percent fast or slow ([`MAX_DRIFT`]) until it meets the estimate. Beyond a window
//! ([`SNAP_WINDOW`]: a stall, a long frame, a new estimate far away) it snaps to it.
//!
//! **The client runs ahead.** A client's own commands must reach the server before the tick they
//! are tagged with, so it predicts its own character at [`ServerClock::lead`] ticks ahead of the
//! estimate: the one-way latency plus a margin. Remote mirrors are drawn
//! [`ServerClock::mirror_delay`] ticks behind it, where the server's walks have already arrived:
//! "you see yourself in the future and the others in the past".

use std::collections::VecDeque;
use std::time::Duration;

use crate::tick::TICK;

/// How many pongs the estimate looks back on: about 8 s at two pings a second.
pub const WINDOW: usize = 16;
/// The most the clock runs fast or slow to meet the estimate, as a share of real time.
pub const MAX_DRIFT: f64 = 0.05;
/// How far, in ticks, the clock may be from the estimate before it snaps to it.
pub const SNAP_WINDOW: f64 = 2.0;
/// How far, in ticks, the estimate may be outside where a new pong says the server can be before
/// the older samples are forgotten (their microseconds round; a tick never does).
const TOLERANCE: f64 = 0.25;
/// The ticks a drift corrects an error in, so a small error is met in about a second.
const DRIFT_TICKS: f64 = 20.0;
/// The margin, in ticks, a command keeps on top of the one-way latency to arrive before its tick.
pub const LEAD_MARGIN: f64 = 1.0;
/// The margin, in ticks, a mirror keeps on top of the one-way latency and the tick a walk takes
/// to be sent, so the walk has arrived before the mirror draws it.
pub const MIRROR_MARGIN: f64 = 0.5;

/// One pong, kept for the window.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sample {
    /// When it arrived, on the client's clock.
    received: Duration,
    round_trip: Duration,
    /// Where the server was when it arrived, in ticks.
    server: f64,
}

/// The client's estimate of the server's clock, and the clock it runs on.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerClock {
    samples: VecDeque<Sample>,
    /// The clock the client runs on: at `anchor` on the client's clock it read `anchor_ticks`,
    /// and it runs at `rate` ticks per tick of real time since.
    anchor: Duration,
    anchor_ticks: f64,
    rate: f64,
}

/// A duration in ticks, from whole nanoseconds (so 150 ms is exactly 3 ticks).
fn ticks(duration: Duration) -> f64 {
    duration.as_nanos() as f64 / TICK.as_nanos() as f64
}

impl ServerClock {
    /// A clock started from the welcome: the server was at tick `tick` when it arrived at
    /// `local` (a guess until the first pong, which corrects it).
    pub fn new(local: Duration, tick: u64) -> Self {
        Self {
            samples: VecDeque::new(),
            anchor: local,
            anchor_ticks: tick as f64,
            rate: 1.0,
        }
    }

    /// A pong arrived at `received`, answering a ping sent at `sent`: tick `tick` had run `into`
    /// before it left the server.
    pub fn pong(&mut self, sent: Duration, received: Duration, tick: u64, into: Duration) {
        let round_trip = received.saturating_sub(sent);
        // where the server can be when the pong arrives: it left at `tick + into` and travelled
        // between nothing and the whole round trip
        let earliest = tick as f64 + ticks(into);
        let latest = earliest + ticks(round_trip);
        // an estimate this pong cannot be true of means the server's clock moved under the old
        // samples (it dropped ticks after a stall, or its rate differs): they are forgotten
        if let Some(estimate) = self.estimate(received)
            && !(earliest - TOLERANCE..=latest + TOLERANCE).contains(&estimate)
        {
            self.samples.clear();
        }
        if self.samples.len() == WINDOW {
            self.samples.pop_front();
        }
        self.samples.push_back(Sample {
            received,
            round_trip,
            server: tick as f64 + ticks(into + round_trip / 2),
        });
    }

    /// The sample of the window with the lowest round trip, the newest among equals.
    fn best(&self) -> Option<&Sample> {
        self.samples
            .iter()
            .rev()
            .min_by_key(|sample| sample.round_trip)
    }

    /// Where the server is at `local`, in ticks, by the best sample alone (what the clock aims
    /// for); `None` before the first pong.
    pub fn estimate(&self, local: Duration) -> Option<f64> {
        self.best()
            .map(|best| best.server + ticks(local.saturating_sub(best.received)))
    }

    /// The clock the client runs on, at `local`, in ticks: the server's tick, a fraction into it.
    pub fn now(&self, local: Duration) -> f64 {
        self.anchor_ticks + ticks(local.saturating_sub(self.anchor)) * self.rate
    }

    /// Brings the clock towards the estimate at `local` (once a frame): within the window it runs
    /// up to [`MAX_DRIFT`] fast or slow; beyond it, it snaps. Returns whether it snapped.
    pub fn update(&mut self, local: Duration) -> bool {
        let Some(target) = self.estimate(local) else {
            return false;
        };
        let now = self.now(local);
        let error = target - now;
        if error.abs() > SNAP_WINDOW {
            self.anchor = local;
            self.anchor_ticks = target;
            self.rate = 1.0;
            return true;
        }
        let rate = 1.0 + (error / DRIFT_TICKS).clamp(-MAX_DRIFT, MAX_DRIFT);
        // re-anchored only when the rate changes, so a steady clock adds no rounding
        if rate != self.rate {
            self.anchor = local;
            self.anchor_ticks = now;
            self.rate = rate;
        }
        false
    }

    /// The lowest round trip of the window: the network's own delay, without its stalls.
    pub fn round_trip(&self) -> Option<Duration> {
        self.best().map(|best| best.round_trip)
    }

    /// How much the round trip varies over the window, in ticks: the median minus the lowest.
    /// Not the highest: a round trip held by a lost segment (D6) is a stall no lead can cover,
    /// and taking it would push the client's commands too far ahead for a while.
    fn jitter(&self) -> f64 {
        let mut round_trips: Vec<Duration> = self
            .samples
            .iter()
            .map(|sample| sample.round_trip)
            .collect();
        if round_trips.is_empty() {
            return 0.0;
        }
        round_trips.sort_unstable();
        ticks(round_trips[round_trips.len() / 2] - round_trips[0])
    }

    /// The one-way latency, in ticks: half the lowest round trip.
    fn one_way(&self) -> f64 {
        self.round_trip()
            .map_or(0.0, |round_trip| ticks(round_trip) / 2.0)
    }

    /// How far ahead of the server's clock the client predicts its own character, in ticks: the
    /// one-way latency, the jitter and [`LEAD_MARGIN`], so a command it tags with its predicted
    /// tick arrives before the server runs that tick.
    pub fn lead(&self) -> f64 {
        self.one_way() + self.jitter() + LEAD_MARGIN
    }

    /// How far behind the server's clock remote mirrors are drawn, in ticks: a walk starting at
    /// tick T is sent once the server has run T and arrives the one-way latency later, so a
    /// mirror drawing tick T - 1 must be that much and a tick behind, plus the jitter and
    /// [`MIRROR_MARGIN`].
    pub fn mirror_delay(&self) -> f64 {
        1.0 + self.one_way() + self.jitter() + MIRROR_MARGIN
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// A simulated server whose tick 0 ran at `offset` on the client's clock (in ticks), and a
    /// network of `one_way` each way: the pong a ping sent at `sent` would bring back.
    fn ping(clock: &mut ServerClock, sent: Duration, offset: f64, one_way: Duration) {
        let at_server = ticks(sent + one_way) - offset;
        let tick = at_server.floor();
        let into = TICK.mul_f64(at_server - tick);
        clock.pong(sent, sent + one_way * 2, tick as u64, into);
    }

    /// With a steady network the estimate is the server's tick, a round trip and how far into
    /// its tick the server was included; the lowest round trip wins over a stalled sample.
    #[test]
    fn the_estimate_takes_the_lowest_round_trip() {
        let mut clock = ServerClock::new(Duration::ZERO, 0);
        assert_eq!(clock.estimate(MS * 10), None);
        // the server's tick 0 ran at 1 000 ms on the client's clock, 75 ms each way
        let offset = 20.0;
        ping(&mut clock, MS * 2000, offset, MS * 75);
        let truth = |local: Duration| ticks(local) - offset;
        let estimate = clock.estimate(MS * 2500).expect("a pong");
        assert!((estimate - truth(MS * 2500)).abs() < 1e-6, "{estimate}");
        assert_eq!(clock.round_trip(), Some(MS * 150));
        // a pong held 300 ms by a stall does not move the estimate
        ping(&mut clock, MS * 2600, offset, MS * 225);
        let estimate = clock.estimate(MS * 3000).expect("pongs");
        assert!((estimate - truth(MS * 3000)).abs() < 1e-6, "{estimate}");
        assert_eq!(clock.round_trip(), Some(MS * 150));
    }

    /// Lead and delay follow the network: on a perfect one only the margins; at 150 ms of round
    /// trip and no jitter, 1.5 ticks more each; the jitter is the median round trip's excess, so
    /// one stalled pong does not move it.
    #[test]
    fn the_lead_and_the_delay_follow_the_latency() {
        let mut clock = ServerClock::new(Duration::ZERO, 0);
        assert_eq!(clock.lead(), LEAD_MARGIN);
        assert_eq!(clock.mirror_delay(), 1.0 + MIRROR_MARGIN);
        ping(&mut clock, MS * 1000, 0.0, MS * 75);
        ping(&mut clock, MS * 1500, 0.0, MS * 75);
        assert!((clock.lead() - (1.5 + LEAD_MARGIN)).abs() < 1e-9);
        assert!((clock.mirror_delay() - (2.5 + MIRROR_MARGIN)).abs() < 1e-9);
        // a pong held 300 ms by a stall: no jitter
        ping(&mut clock, MS * 2000, 0.0, MS * 225);
        assert!((clock.lead() - (1.5 + LEAD_MARGIN)).abs() < 1e-9);
        // most round trips 50 ms longer than the lowest: one tick of jitter on both
        for k in 0..3 {
            ping(&mut clock, MS * (2500 + 500 * k), 0.0, MS * 100);
        }
        assert!((clock.lead() - (2.5 + LEAD_MARGIN)).abs() < 1e-9);
        assert!((clock.mirror_delay() - (3.5 + MIRROR_MARGIN)).abs() < 1e-9);
    }

    /// A small error is met by running a little fast, never by a jump; a large one snaps.
    #[test]
    fn the_clock_drifts_to_a_small_error_and_snaps_to_a_large_one() {
        let mut clock = ServerClock::new(Duration::ZERO, 100);
        // the server is in fact one tick ahead of the welcome's guess
        ping(&mut clock, Duration::ZERO, -101.0, Duration::ZERO);
        let mut local = Duration::ZERO;
        let mut previous = clock.now(local);
        for _ in 0..200 {
            local += MS * 16;
            assert!(!clock.update(local), "never snaps");
            let now = clock.now(local);
            let step = now - previous;
            assert!(
                step > 0.0 && step <= ticks(MS * 16) * (1.0 + MAX_DRIFT) + 1e-9,
                "a drift, not a jump: {step}"
            );
            previous = now;
        }
        let error = clock.estimate(local).expect("a pong") - clock.now(local);
        assert!(error.abs() < 0.05, "met: {error}");
        // ten ticks off: a snap
        ping(&mut clock, local, -111.0, Duration::ZERO);
        assert!(clock.update(local));
        assert!((clock.now(local) - clock.estimate(local).expect("pongs")).abs() < 1e-9);
    }

    /// A server that drops ticks after a stall (its scheduler's cap) puts its tick numbers behind
    /// real time for good: the first pong that cannot agree with the old samples drops them, so
    /// the estimate follows at once instead of for the window's eight seconds (the review of
    /// milestone 14: the client's commands would be too far ahead meanwhile).
    #[test]
    fn a_server_that_drops_ticks_is_followed_at_once() {
        let mut clock = ServerClock::new(Duration::ZERO, 0);
        // a good round trip first, then a jittery network
        ping(&mut clock, MS * 1000, 0.0, MS * 40);
        for k in 1..=5 {
            ping(&mut clock, MS * (1000 + 500 * k), 0.0, MS * 70);
        }
        let local = MS * 4000;
        assert!((clock.estimate(local).expect("pongs") - ticks(local)).abs() < 0.1);
        // the server stalls and drops 20 ticks: its tick 0 now ran a second later
        ping(&mut clock, MS * 4000, 20.0, MS * 70);
        let local = MS * 4200;
        let estimate = clock.estimate(local).expect("pongs");
        assert!(
            (estimate - (ticks(local) - 20.0)).abs() < 1.0,
            "followed at once: {estimate}"
        );
        assert_eq!(
            clock.round_trip(),
            Some(MS * 140),
            "the old samples forgotten"
        );
    }

    /// The window keeps the latest pongs only: a better round trip long gone stops counting.
    #[test]
    fn the_window_forgets_old_pongs() {
        let mut clock = ServerClock::new(Duration::ZERO, 0);
        ping(&mut clock, Duration::ZERO, 0.0, MS * 10);
        for k in 1..=WINDOW as u32 {
            ping(&mut clock, MS * 500 * k, 0.0, MS * 40);
        }
        assert_eq!(clock.round_trip(), Some(MS * 80));
    }
}
