//! One click in flight, and the click rate limit.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::error::Refusal;

/// Hard floor of the gap between two clicks.
pub const MIN_INTERVAL_FLOOR: Duration = Duration::from_millis(200);
/// Hard ceiling of clicks per minute.
pub const MAX_PER_MINUTE_CEILING: usize = 120;

/// Minimum gap and a per-minute cap. Construction clamps to the hard
/// floor and ceiling, so no setting can remove the limit.
#[derive(Debug)]
pub struct RateLimiter {
    min_interval: Duration,
    max_per_minute: usize,
    recent: Mutex<VecDeque<Instant>>,
}

impl RateLimiter {
    pub fn new(min_interval: Duration, max_per_minute: usize) -> Self {
        RateLimiter {
            min_interval: min_interval.max(MIN_INTERVAL_FLOOR),
            max_per_minute: max_per_minute.clamp(1, MAX_PER_MINUTE_CEILING),
            recent: Mutex::new(VecDeque::new()),
        }
    }

    #[cfg(test)]
    pub(crate) fn for_test(min_interval: Duration, max_per_minute: usize) -> Self {
        RateLimiter {
            min_interval,
            max_per_minute,
            recent: Mutex::new(VecDeque::new()),
        }
    }

    /// Whether a click at `now` is allowed (does not record it).
    pub fn check(&self, now: Instant) -> Result<(), Refusal> {
        let mut r = self.recent.lock().unwrap_or_else(|p| p.into_inner());
        while r
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) > Duration::from_secs(60))
        {
            r.pop_front();
        }
        if r.back()
            .is_some_and(|t| now.saturating_duration_since(*t) < self.min_interval)
            || r.len() >= self.max_per_minute
        {
            return Err(Refusal::RateLimited);
        }
        Ok(())
    }

    /// Records a click that was sent.
    pub fn record(&self, now: Instant) {
        self.recent
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push_back(now);
    }
}

/// At most one click at a time; the guard releases on every exit.
#[derive(Debug, Default)]
pub struct InFlight(AtomicBool);

/// Held while a click is in progress.
#[derive(Debug)]
pub struct FlightGuard<'a>(&'a AtomicBool);

impl InFlight {
    /// `None` when another click is in flight.
    pub fn acquire(&self) -> Option<FlightGuard<'_>> {
        self.0
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .ok()
            .map(|_| FlightGuard(&self.0))
    }
}

impl Drop for FlightGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn construction_clamps_to_the_hard_limits() {
        let r = RateLimiter::new(Duration::ZERO, usize::MAX);
        assert_eq!(r.min_interval, MIN_INTERVAL_FLOOR);
        assert_eq!(r.max_per_minute, MAX_PER_MINUTE_CEILING);
        assert_eq!(
            RateLimiter::new(Duration::from_secs(1), 0).max_per_minute,
            1
        );
    }

    #[test]
    fn gap_and_per_minute_cap() {
        let r = RateLimiter::new(Duration::from_millis(500), 3);
        let t0 = Instant::now();
        assert!(r.check(t0).is_ok());
        r.record(t0);
        assert_eq!(
            r.check(t0 + Duration::from_millis(499)),
            Err(Refusal::RateLimited)
        );
        assert!(r.check(t0 + Duration::from_millis(500)).is_ok());
        r.record(t0 + Duration::from_millis(500));
        r.record(t0 + Duration::from_millis(1000));
        assert_eq!(
            r.check(t0 + Duration::from_secs(30)),
            Err(Refusal::RateLimited)
        );
        assert!(r.check(t0 + Duration::from_secs(61)).is_ok());
    }

    #[test]
    fn only_one_in_flight_and_released_on_drop() {
        let f = InFlight::default();
        let g = f.acquire().expect("first");
        assert!(f.acquire().is_none());
        drop(g);
        assert!(f.acquire().is_some());
    }
}
