//! Mermaid sources that hit a limit, by SHA-256, for a while: sent again,
//! they get the same failure without a child process. Bounded: when full,
//! the expired entries go first, then the one expiring soonest.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::render::Failure;

const MAX_ENTRIES: usize = 4096;

type Key = [u8; 32];

#[derive(Default)]
pub struct Negative(Mutex<HashMap<Key, (Failure, Instant)>>);

impl Negative {
    fn map(&self) -> MutexGuard<'_, HashMap<Key, (Failure, Instant)>> {
        // Every change is a single insert / remove: the map stays consistent.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn get(&self, key: &Key, now: Instant) -> Option<Failure> {
        let map = self.map();
        let (f, until) = map.get(key)?;
        (*until > now).then(|| f.clone())
    }

    pub fn put(&self, key: Key, failure: Failure, ttl: Duration, now: Instant) {
        let mut map = self.map();
        if map.len() >= MAX_ENTRIES && !map.contains_key(&key) {
            map.retain(|_, (_, until)| *until > now);
        }
        if map.len() >= MAX_ENTRIES && !map.contains_key(&key) {
            let soonest = map
                .iter()
                .min_by_key(|(_, (_, until))| *until)
                .map(|(k, _)| *k);
            if let Some(k) = soonest {
                map.remove(&k);
            }
        }
        map.insert(key, (failure, now + ttl));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u32) -> Key {
        let mut k = [0u8; 32];
        k[..4].copy_from_slice(&n.to_le_bytes());
        k
    }

    #[test]
    fn remembered_for_a_while_and_bounded() {
        let n = Negative::default();
        let now = Instant::now();
        let ttl = Duration::from_secs(600);
        n.put(key(0), Failure::permanent("x"), ttl, now);
        assert_eq!(n.get(&key(0), now).map(|f| f.message), Some("x".into()));
        assert!(n.get(&key(0), now + ttl).is_none());
        // Later entries expire later; none has expired yet.
        for i in 1..=(MAX_ENTRIES as u32 + 5) {
            let ttl = ttl + Duration::from_secs(u64::from(i));
            n.put(key(i), Failure::temporary("t"), ttl, now);
        }
        assert_eq!(n.map().len(), MAX_ENTRIES);
        // The soonest to expire went first.
        assert!(n.get(&key(0), now).is_none());
        assert!(n.get(&key(MAX_ENTRIES as u32 + 5), now).is_some());
    }
}
