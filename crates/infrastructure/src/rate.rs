//! A limit on how many messages a client sends (milestone 13, D8; docs/CONVENTIONS.md,
//! section 10): a **token bucket**. The bucket holds up to `burst` tokens and refills at `rate`
//! tokens a second; each message takes one, and a message finding the bucket empty is over the
//! limit. So a client may send a short burst, but never more than `rate` a second on average.
//! Pure: the time is passed in.

use std::time::Duration;

#[derive(Debug, Clone)]
pub struct RateLimit {
    rate: f64,
    burst: f64,
    tokens: f64,
    last: Duration,
}

impl RateLimit {
    /// A full bucket at `now`: `rate` messages a second on average, bursts of `burst`.
    pub fn new(rate: u32, burst: u32, now: Duration) -> Self {
        Self {
            rate: f64::from(rate),
            burst: f64::from(burst),
            tokens: f64::from(burst),
            last: now,
        }
    }

    /// Whether a message arriving at `now` is within the limit (and takes its token).
    pub fn allow(&mut self, now: Duration) -> bool {
        let elapsed = now.saturating_sub(self.last).as_secs_f64();
        self.last = self.last.max(now);
        self.tokens = (self.tokens + elapsed * self.rate).min(self.burst);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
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
    fn a_burst_passes_then_the_rate_holds() {
        let mut limit = RateLimit::new(30, 30, Duration::ZERO);
        assert!(
            (0..30).all(|_| limit.allow(Duration::ZERO)),
            "a burst of 30"
        );
        assert!(!limit.allow(Duration::ZERO), "the 31st at once is over");
        // one token back every 1/30 s
        assert!(!limit.allow(ms(20)));
        assert!(limit.allow(ms(40)));
        assert!(!limit.allow(ms(41)));
    }

    #[test]
    fn a_steady_client_under_the_rate_is_never_limited() {
        let mut limit = RateLimit::new(30, 30, Duration::ZERO);
        // 20 messages a second (a keep-alive and clicks are far fewer) for a minute
        assert!((0..1200).all(|k| limit.allow(ms(k * 50))));
        // 40 a second is over within a few seconds
        let mut limit = RateLimit::new(30, 30, Duration::ZERO);
        assert!(!(0..400).all(|k| limit.allow(ms(k * 25))));
    }
}
