//! The feeds' rate limit, per feed token and per process: a token bucket of
//! [`BURST`] requests refilled by one every [`REFILL`] (a feed reader polling
//! every few minutes and a widget every quarter hour fit with room to spare).
//! Bounded: past [`MAX_KEYS`] tokens, the full buckets (idle ones) are dropped.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use uuid::Uuid;

pub const BURST: u32 = 20;
pub const REFILL: Duration = Duration::from_secs(60);
const MAX_KEYS: usize = 10_000;

#[derive(Clone, Copy)]
struct Bucket {
    /// Requests left at `at`.
    left: f64,
    at: Instant,
}

impl Bucket {
    /// The bucket refilled up to `now`.
    fn at(self, now: Instant) -> Self {
        let refilled = now.saturating_duration_since(self.at).as_secs_f64() / REFILL.as_secs_f64();
        Self {
            left: (self.left + refilled).min(f64::from(BURST)),
            at: now,
        }
    }
}

#[derive(Default)]
pub struct Limiter(Mutex<HashMap<Uuid, Bucket>>);

impl Limiter {
    fn inner(&self) -> MutexGuard<'_, HashMap<Uuid, Bucket>> {
        // Every change is a single insert / retain: a panic leaves it consistent.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Takes one request of `key`'s bucket; `Err(wait)` when it is empty:
    /// the time until the next one.
    pub fn take(&self, key: Uuid) -> Result<(), Duration> {
        let mut map = self.inner();
        // Read under the lock: a bucket's `at` never moves backwards (a
        // stale `now` would refill the same span twice).
        Self::take_at(&mut map, key, Instant::now())
    }

    fn take_at(map: &mut HashMap<Uuid, Bucket>, key: Uuid, now: Instant) -> Result<(), Duration> {
        if map.len() >= MAX_KEYS && !map.contains_key(&key) {
            map.retain(|_, b| b.at(now).left < f64::from(BURST));
        }
        let full = Bucket {
            left: f64::from(BURST),
            at: now,
        };
        let b = map.get(&key).map_or(full, |b| b.at(now));
        if b.left >= 1.0 {
            map.insert(
                key,
                Bucket {
                    left: b.left - 1.0,
                    ..b
                },
            );
            Ok(())
        } else {
            map.insert(key, b);
            Err(REFILL.mul_f64(1.0 - b.left))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(l: &Limiter, key: Uuid, now: Instant) -> Result<(), Duration> {
        Limiter::take_at(&mut l.inner(), key, now)
    }

    #[test]
    fn a_burst_then_one_per_refill() {
        let l = Limiter::default();
        let (k, other) = (Uuid::new_v4(), Uuid::new_v4());
        let t0 = Instant::now();
        for _ in 0..BURST {
            assert_eq!(take(&l, k, t0), Ok(()));
        }
        let wait = take(&l, k, t0).expect_err("empty");
        assert!(wait <= REFILL && wait > REFILL / 2, "{wait:?}");
        assert_eq!(take(&l, other, t0), Ok(()), "per key");
        assert!(take(&l, k, t0 + REFILL / 2).is_err());
        assert_eq!(take(&l, k, t0 + REFILL), Ok(()));
        assert!(take(&l, k, t0 + REFILL).is_err());
        // Idle long enough: full again, never more.
        let later = t0 + REFILL * (BURST * 10);
        for _ in 0..BURST {
            assert_eq!(take(&l, k, later), Ok(()));
        }
        assert!(take(&l, k, later).is_err());
    }

    #[test]
    fn idle_buckets_are_dropped_past_the_bound() {
        let l = Limiter::default();
        let t0 = Instant::now();
        let busy = Uuid::new_v4();
        take(&l, busy, t0).expect("first");
        for _ in 1..MAX_KEYS {
            take(&l, Uuid::new_v4(), t0).expect("first");
        }
        assert_eq!(l.inner().len(), MAX_KEYS);
        let later = t0 + REFILL * BURST;
        take(&l, Uuid::new_v4(), later).expect("new key");
        assert_eq!(l.inner().len(), 1, "every idle bucket dropped");
        // A key still draining keeps its bucket.
        let l = Limiter::default();
        for _ in 0..BURST {
            take(&l, busy, t0).expect("burst");
        }
        for _ in 1..MAX_KEYS {
            take(&l, Uuid::new_v4(), t0).expect("first");
        }
        take(&l, Uuid::new_v4(), t0 + REFILL).expect("new key");
        assert!(take(&l, busy, t0 + REFILL).is_ok(), "one refilled");
        assert!(take(&l, busy, t0 + REFILL).is_err(), "kept, still drained");
    }
}
