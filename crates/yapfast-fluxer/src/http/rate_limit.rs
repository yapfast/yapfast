//! How long one account has to wait before its next request, and why.
//!
//! Fluxer limits per route bucket and major resource, and separately for the
//! whole account. The state here is per account — two accounts on the same
//! instance never wait for each other — and it is a clock, not a queue: a
//! caller asks how long to wait, waits cancellably, and asks again.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::error::Error;

/// What a bucket has left, as one answer's headers said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limit {
    /// Requests left in this bucket.
    pub remaining: u32,
    /// When the bucket refills, from the answer.
    pub reset_in_ms: u64,
    /// How many the bucket holds, when the instance says.
    pub limit: Option<u32>,
}

/// Which bucket a route belongs to.
///
/// The major resource is the id the route hangs off, so `/channels/10/messages`
/// and `/channels/20/messages` are limited apart, as Fluxer limits them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Bucket {
    /// The route template, such as `channels/{channel_id}/messages`.
    pub route: String,
    /// The major resource's id, when the route has one.
    pub major: Option<String>,
}

impl Bucket {
    /// The bucket for a route and the id it hangs off.
    #[must_use]
    pub fn new(route: impl Into<String>, major: Option<impl Into<String>>) -> Self {
        Self {
            route: route.into(),
            major: major.map(Into::into),
        }
    }
}

/// One bucket's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Clock {
    /// When the bucket may be used again.
    until: Instant,
    /// Requests left once it may be.
    remaining: u32,
}

/// One account's rate limiting.
#[derive(Debug, Default)]
pub struct Limiter {
    buckets: HashMap<Bucket, Clock>,
    /// When the whole account may send again, after a global limit.
    global: Option<Instant>,
    /// The longest the instance may ask to be left alone, which a hostile
    /// answer cannot use to stall the account for a day.
    retry_cap: Duration,
}

impl Limiter {
    /// A limiter that waits at most `retry_cap` when an instance asks for it.
    #[must_use]
    pub fn new(retry_cap: Duration) -> Self {
        Self {
            buckets: HashMap::new(),
            global: None,
            retry_cap,
        }
    }

    /// Records what an answer said about its bucket, or that the whole account
    /// is over its limit.
    ///
    /// `global` comes from the answer's `X-RateLimit-Global`, or from any 429
    /// the instance marked as one.
    pub fn observe(&mut self, bucket: &Bucket, limit: Limit, global: bool, now: Instant) {
        let reset = self.capped(Duration::from_millis(limit.reset_in_ms));
        if global {
            let until = now + reset;
            self.global = Some(
                self.global
                    .map_or(until, |current: Instant| current.max(until)),
            );
        }
        self.buckets.insert(
            bucket.clone(),
            Clock {
                until: now + reset,
                remaining: limit.remaining,
            },
        );
    }

    /// Records a 429 whose bucket the caller does not know.
    pub fn observe_rate_limited(&mut self, retry_after: Duration, global: bool, now: Instant) {
        let wait = self.capped(retry_after);
        if global {
            let until = now + wait;
            self.global = Some(
                self.global
                    .map_or(until, |current: Instant| current.max(until)),
            );
        }
    }

    /// How long a request in `bucket` has to wait, if at all.
    #[must_use]
    pub fn wait_for(&self, bucket: &Bucket, now: Instant) -> Option<Duration> {
        let mut wait = self
            .global
            .map(|until| until.saturating_duration_since(now));
        if let Some(clock) = self.buckets.get(bucket)
            && clock.remaining == 0
        {
            let bucket_wait = clock.until.saturating_duration_since(now);
            wait = Some(wait.map_or(bucket_wait, |current| current.max(bucket_wait)));
        }
        wait.filter(|wait| !wait.is_zero())
    }

    /// Refuses the request now, or says how long to wait first.
    pub fn check(&self, bucket: &Bucket, now: Instant) -> Result<(), Error> {
        match self.wait_for(bucket, now) {
            None => Ok(()),
            Some(wait) => Err(Error::RateLimited {
                retry_after_ms: u64::try_from(wait.as_millis()).unwrap_or(u64::MAX),
                global: self.global.is_some_and(|until| until > now),
            }),
        }
    }

    /// Forgets a bucket, for an account that signed out.
    pub fn clear(&mut self) {
        self.buckets.clear();
        self.global = None;
    }

    fn capped(&self, wait: Duration) -> Duration {
        wait.min(self.retry_cap)
    }
}

/// Waits `how_long`, returning early when the token is cancelled.
///
/// Every wait in this crate goes through here, so a sign-out or a window
/// closing never leaves a request asleep behind it.
pub async fn wait(
    how_long: Duration,
    cancelled: Option<&tokio::sync::watch::Receiver<bool>>,
) -> bool {
    let Some(cancelled) = cancelled else {
        tokio::time::sleep(how_long).await;
        return false;
    };
    let mut cancelled = cancelled.clone();
    tokio::select! {
        () = tokio::time::sleep(how_long) => false,
        result = cancelled.changed() => result.is_err() || *cancelled.borrow(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bucket(route: &str, major: &str) -> Bucket {
        Bucket::new(route, Some(major))
    }

    #[test]
    fn a_fresh_bucket_waits_for_nothing() {
        let limiter = Limiter::new(Duration::from_secs(60));
        let now = Instant::now();
        assert_eq!(
            limiter.wait_for(&bucket("channels/{id}/messages", "10"), now),
            None
        );
        assert!(
            limiter
                .check(&bucket("channels/{id}/messages", "10"), now)
                .is_ok()
        );
    }

    #[test]
    fn an_exhausted_bucket_waits_and_a_neighbour_does_not() {
        let mut limiter = Limiter::new(Duration::from_secs(60));
        let now = Instant::now();
        let ten = bucket("channels/{id}/messages", "10");
        let twenty = bucket("channels/{id}/messages", "20");
        limiter.observe(
            &ten,
            Limit {
                remaining: 0,
                reset_in_ms: 1_500,
                limit: Some(5),
            },
            false,
            now,
        );
        assert_eq!(
            limiter.wait_for(&ten, now),
            Some(Duration::from_millis(1_500))
        );
        // The other channel's bucket is a bucket of its own.
        assert_eq!(limiter.wait_for(&twenty, now), None);
        assert_eq!(
            limiter.check(&ten, now),
            Err(Error::RateLimited {
                retry_after_ms: 1_500,
                global: false
            })
        );
        // Once the clock is past, there is nothing to wait for.
        assert_eq!(
            limiter.wait_for(&ten, now + Duration::from_millis(1_500)),
            None
        );
    }

    #[test]
    fn a_global_limit_stops_every_bucket() {
        let mut limiter = Limiter::new(Duration::from_secs(60));
        let now = Instant::now();
        limiter.observe(
            &bucket("guilds/{id}", "1"),
            Limit {
                remaining: 0,
                reset_in_ms: 2_000,
                limit: None,
            },
            true,
            now,
        );
        assert_eq!(
            limiter.wait_for(&bucket("users/@me", "1"), now),
            Some(Duration::from_millis(2_000))
        );
        assert!(matches!(
            limiter.check(&bucket("users/@me", "1"), now),
            Err(Error::RateLimited { global: true, .. })
        ));
        // A bucket that still has requests waits for the account's limit, and
        // a global whose time has already come is no wait at all.
        let mut limiter = Limiter::new(Duration::from_secs(60));
        limiter.observe(
            &bucket("a", "1"),
            Limit {
                remaining: 3,
                reset_in_ms: 2_000,
                limit: None,
            },
            true,
            now,
        );
        assert_eq!(
            limiter.check(&bucket("b", "2"), now),
            Err(Error::RateLimited {
                retry_after_ms: 2_000,
                global: true
            })
        );
        let mut limiter = Limiter::new(Duration::from_secs(60));
        limiter.observe(
            &bucket("a", "1"),
            Limit {
                remaining: 3,
                reset_in_ms: 0,
                limit: None,
            },
            true,
            now,
        );
        assert!(limiter.check(&bucket("b", "2"), now).is_ok());
    }

    #[test]
    fn the_longest_ask_of_several_is_the_one_that_counts() {
        let mut limiter = Limiter::new(Duration::from_secs(60));
        let now = Instant::now();
        limiter.observe(
            &bucket("a", "1"),
            Limit {
                remaining: 0,
                reset_in_ms: 300,
                limit: None,
            },
            false,
            now,
        );
        limiter.observe_rate_limited(Duration::from_millis(900), false, now);
        // A global 429 is recorded, and a shorter one after it does not lift it.
        limiter.observe_rate_limited(Duration::from_millis(5_000), true, now);
        limiter.observe_rate_limited(Duration::from_millis(10), true, now);
        let wait = limiter
            .wait_for(&bucket("a", "1"), now)
            .expect("something to wait for");
        assert_eq!(wait, Duration::from_millis(5_000));
    }

    #[test]
    fn a_hostile_wait_is_capped() {
        let mut limiter = Limiter::new(Duration::from_secs(2));
        let now = Instant::now();
        limiter.observe_rate_limited(Duration::from_secs(86_400), true, now);
        assert_eq!(
            limiter.check(&Bucket::new("users/@me", None::<String>), now),
            Err(Error::RateLimited {
                retry_after_ms: 2_000,
                global: true
            })
        );
        // A zero retry is not a wait at all.
        let mut limiter = Limiter::new(Duration::from_secs(2));
        limiter.observe_rate_limited(Duration::ZERO, false, now);
        assert!(
            limiter
                .check(&Bucket::new("users/@me", None::<String>), now)
                .is_ok()
        );
    }

    #[test]
    fn signing_out_forgets_every_bucket() {
        let mut limiter = Limiter::new(Duration::from_secs(60));
        let now = Instant::now();
        limiter.observe_rate_limited(Duration::from_secs(30), true, now);
        assert!(limiter.wait_for(&bucket("a", "1"), now).is_some());
        limiter.clear();
        assert_eq!(limiter.wait_for(&bucket("a", "1"), now), None);
    }

    #[tokio::test]
    async fn a_wait_can_be_cancelled() {
        let started = Instant::now();
        let cancelled = wait(Duration::from_millis(5), None).await;
        assert!(!cancelled);
        assert!(started.elapsed() >= Duration::from_millis(4));

        let (sender, receiver) = tokio::sync::watch::channel(false);
        let started = Instant::now();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let _ = sender.send(true);
        });
        let cancelled = wait(Duration::from_secs(30), Some(&receiver)).await;
        assert!(cancelled);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
