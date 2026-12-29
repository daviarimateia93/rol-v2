//! A network conditioner (milestone 14, D9): a model of a bad connection, put between a client
//! and its link so a window, a bot or a test sees what 150 ms of round trip, jitter and loss do,
//! on a machine where the server is next door.
//!
//! **The model is TCP's** (D9 (i)), since that is the transport (D6 (a)): every message is
//! delayed by half the round trip plus a seeded jitter, and never reordered (TCP delivers in
//! order). A **loss** is not a missing message, as it would be over UDP: the lost segment is sent
//! again, and until it arrives it holds every message after it (**head-of-line blocking**). How
//! long depends on how dense the stream is: a dense stream (messages close together) has its
//! loss noticed by the receiver's duplicate acknowledgements and resent after about a round trip
//! and a few ticks ("fast retransmit"); a sparse one (a click now and then) waits for a timeout,
//! the larger of a minimum and about two round trips.
//!
//! **Pure** (D9 (x)): no clock and no socket. The caller says when each message is sent and asks,
//! with its own time, which have arrived; the same seed and the same times give the same
//! schedule, so a test on a manual clock is deterministic. One conditioner is one direction:
//! a link applies one each way (D9's expert adjustment: the client's commands are what cause
//! corrections).

use std::collections::VecDeque;
use std::time::Duration;

/// A connection's conditions, each way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Conditions {
    /// The delay each way: half the round trip.
    pub latency: Duration,
    /// The most each message is delayed on top of it, drawn uniformly by the seed.
    pub jitter: Duration,
    /// The share of messages whose segment is lost and sent again, from 0 to 1.
    pub loss: f64,
    /// The seed of the jitter and the losses.
    pub seed: u64,
    /// A message sent this soon after the one before is in a dense stream: its loss is resent
    /// after a round trip and [`Conditions::fast_retransmit`].
    pub dense_gap: Duration,
    /// What a dense stream's loss costs on top of a round trip: the duplicate acknowledgements
    /// of the messages after it (about three ticks of a game's stream).
    pub fast_retransmit: Duration,
    /// The shortest a sparse stream's loss waits (Linux's `TCP_RTO_MIN`).
    pub min_timeout: Duration,
}

impl Conditions {
    /// `round_trip` split evenly each way, `jitter` and a share of `loss`, with the defaults of
    /// the retransmissions (D6's facts: 150 ms of fast retransmit, 200 ms of minimum timeout).
    pub fn new(round_trip: Duration, jitter: Duration, loss: f64, seed: u64) -> Self {
        Self {
            latency: round_trip / 2,
            jitter,
            loss: loss.clamp(0.0, 1.0),
            seed,
            dense_gap: Duration::from_millis(150),
            fast_retransmit: Duration::from_millis(150),
            min_timeout: Duration::from_millis(200),
        }
    }

    /// The same conditions with another seed: the other direction of a link.
    pub fn with_seed(self, seed: u64) -> Self {
        Self { seed, ..self }
    }

    /// How long a lost segment holds the stream, by how dense it is.
    fn stall(&self, dense: bool) -> Duration {
        let round_trip = self.latency * 2;
        if dense {
            round_trip + self.fast_retransmit
        } else {
            self.min_timeout.max(round_trip * 2)
        }
    }
}

/// A seeded generator (splitmix64): the same seed, the same draws.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Draws(u64);

impl Draws {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number in [0, 1).
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// One direction of a conditioned connection: messages in, each released at its time.
#[derive(Debug, Clone)]
pub struct Conditioner<T> {
    conditions: Conditions,
    draws: Draws,
    /// When the last message was sent, for the stream's density.
    last_sent: Option<Duration>,
    /// When the last message is released: none is released before it (in order).
    last_release: Duration,
    /// Messages on their way, in order, with their release times.
    in_flight: VecDeque<(Duration, T)>,
    /// Messages whose segment was lost so far.
    losses: u64,
}

impl<T> Conditioner<T> {
    pub fn new(conditions: Conditions) -> Self {
        Self {
            conditions,
            draws: Draws(conditions.seed),
            last_sent: None,
            last_release: Duration::ZERO,
            in_flight: VecDeque::new(),
            losses: 0,
        }
    }

    pub fn conditions(&self) -> Conditions {
        self.conditions
    }

    /// `message` is sent at `now`: it arrives half a round trip and its jitter later, later
    /// still if its segment is lost, and never before a message sent before it.
    pub fn send(&mut self, now: Duration, message: T) {
        let conditions = self.conditions;
        let jitter = conditions.jitter.mul_f64(self.draws.unit());
        let mut release = now + conditions.latency + jitter;
        if self.draws.unit() < conditions.loss {
            let dense = self
                .last_sent
                .is_some_and(|last| now.saturating_sub(last) <= conditions.dense_gap);
            release += conditions.stall(dense);
            self.losses += 1;
        }
        let release = release.max(self.last_release);
        self.last_sent = Some(now);
        self.last_release = release;
        self.in_flight.push_back((release, message));
    }

    /// Appends to `out` the messages that have arrived by `now`, in the order they were sent.
    pub fn receive(&mut self, now: Duration, out: &mut Vec<T>) {
        while self
            .in_flight
            .front()
            .is_some_and(|(release, _)| *release <= now)
        {
            let (_, message) = self.in_flight.pop_front().expect("a message is in flight");
            out.push(message);
        }
    }

    /// When the next message arrives, if one is on its way.
    pub fn next_release(&self) -> Option<Duration> {
        self.in_flight.front().map(|(release, _)| *release)
    }

    /// Messages on their way.
    pub fn in_flight(&self) -> usize {
        self.in_flight.len()
    }

    /// Messages whose segment was lost so far.
    pub fn losses(&self) -> u64 {
        self.losses
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    fn receive_all(conditioner: &mut Conditioner<u32>, until: Duration) -> Vec<(Duration, u32)> {
        let mut arrived = Vec::new();
        let mut out = Vec::new();
        let mut now = Duration::ZERO;
        while now <= until {
            conditioner.receive(now, &mut out);
            arrived.extend(out.drain(..).map(|message| (now, message)));
            now += MS;
        }
        arrived
    }

    /// The conditioner delays, jitters and stalls as its model says (D9 (i)): every message at
    /// least half the round trip later and at most its jitter more, in order; a loss holds the
    /// message and every later one, a dense stream's for a round trip and the fast retransmit, a
    /// sparse one's for the timeout; the same seed gives the same schedule, another seed another.
    #[test]
    fn the_conditioner_follows_its_model() {
        let conditions = Conditions::new(MS * 150, MS * 20, 0.0, 7);
        let mut steady = Conditioner::new(conditions);
        for k in 0..100 {
            steady.send(MS * 50 * k, k);
        }
        let arrived = receive_all(&mut steady, MS * 6000);
        assert_eq!(arrived.len(), 100);
        for (k, &(at, message)) in arrived.iter().enumerate() {
            assert_eq!(message, k as u32, "in order");
            let sent = MS * 50 * k as u32;
            assert!(at >= sent + MS * 75 && at <= sent + MS * 96, "{k}: {at:?}");
        }
        // jitter spreads the arrivals over its range
        let delays: Vec<Duration> = arrived
            .iter()
            .enumerate()
            .map(|(k, &(at, _))| at - MS * 50 * k as u32)
            .collect();
        assert!(delays.iter().any(|&delay| delay < MS * 80));
        assert!(delays.iter().any(|&delay| delay > MS * 90));

        // every segment lost: a dense stream stalls a round trip and the fast retransmit
        let lossy = Conditions::new(MS * 150, Duration::ZERO, 1.0, 7);
        let mut dense = Conditioner::new(lossy);
        dense.send(Duration::ZERO, 1);
        dense.send(MS * 50, 2);
        assert_eq!(dense.next_release(), Some(MS * 375));
        let arrived = receive_all(&mut dense, MS * 2000);
        // the first is sparse (nothing before it): the timeout, 2 round trips = 300 ms
        assert_eq!(arrived, [(MS * 375, 1), (MS * 425, 2)]);
        assert_eq!(dense.losses(), 2);

        // a loss holds the messages after it (head-of-line blocking)
        let mut some = Conditioner::new(Conditions {
            loss: 0.3,
            ..Conditions::new(MS * 150, Duration::ZERO, 0.0, 11)
        });
        for k in 0..200 {
            some.send(MS * 50 * k, k);
        }
        let arrived = receive_all(&mut some, MS * 20_000);
        assert!(
            arrived
                .windows(2)
                .all(|pair| pair[0].0 <= pair[1].0 && pair[0].1 < pair[1].1)
        );
        let held = arrived
            .iter()
            .enumerate()
            .filter(|&(k, &(at, _))| at > MS * 50 * k as u32 + MS * 75)
            .count();
        assert!(
            some.losses() > 40 && held > some.losses() as usize,
            "{held}"
        );

        // the same seed, the same schedule; another seed, another
        let schedule = |seed| {
            let mut conditioner = Conditioner::new(Conditions::new(MS * 150, MS * 30, 0.1, seed));
            for k in 0..100 {
                conditioner.send(MS * 37 * k, k);
            }
            receive_all(&mut conditioner, MS * 8000)
        };
        assert_eq!(schedule(3), schedule(3));
        assert_ne!(schedule(3), schedule(4));
    }
}
