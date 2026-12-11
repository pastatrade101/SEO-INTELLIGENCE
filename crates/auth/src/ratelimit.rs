//! Per-key token bucket held in memory. Each API instance limits on its own;
//! with N instances the effective limit is N × the configured rate, which is
//! acceptable for brute-force and abuse protection. A shared limiter can be
//! added if the deployment grows beyond a few instances.

use std::time::Instant;

use dashmap::DashMap;

pub struct RateLimiter {
    per_minute: f64,
    burst: f64,
    buckets: DashMap<String, (f64, Instant)>,
}

impl RateLimiter {
    /// `per_minute` sustained rate; bursts up to the same number.
    pub fn new(per_minute: u32) -> Self {
        let rate = f64::from(per_minute.max(1));
        Self {
            per_minute: rate,
            burst: rate,
            buckets: DashMap::new(),
        }
    }

    /// Returns true if the request is allowed.
    pub fn check(&self, key: &str) -> bool {
        self.check_at(key, Instant::now())
    }

    fn check_at(&self, key: &str, now: Instant) -> bool {
        // Bound memory: drop idle, full buckets when the map gets large.
        if self.buckets.len() > 100_000 {
            let burst = self.burst;
            let per_sec = self.per_minute / 60.0;
            self.buckets.retain(|_, (tokens, at)| {
                *tokens + now.saturating_duration_since(*at).as_secs_f64() * per_sec < burst
            });
        }
        let mut entry = self
            .buckets
            .entry(key.to_string())
            .or_insert((self.burst, now));
        let (tokens, last) = *entry;
        let refill = now.saturating_duration_since(last).as_secs_f64() * self.per_minute / 60.0;
        let available = (tokens + refill).min(self.burst);
        if available >= 1.0 {
            *entry = (available - 1.0, now);
            true
        } else {
            *entry = (available, now);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn limits_and_refills() {
        let rl = RateLimiter::new(3);
        let t0 = Instant::now();
        assert!(rl.check_at("ip", t0));
        assert!(rl.check_at("ip", t0));
        assert!(rl.check_at("ip", t0));
        assert!(!rl.check_at("ip", t0), "burst exhausted");
        assert!(rl.check_at("other", t0), "keys are independent");
        // 3/min = one token per 20s
        assert!(!rl.check_at("ip", t0 + Duration::from_secs(10)));
        assert!(rl.check_at("ip", t0 + Duration::from_secs(31)));
    }
}
