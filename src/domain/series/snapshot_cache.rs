//! The snapshots read lately, in memory per process: keyed by space and the
//! normalized query, each for [`TTL`] (its changes count back from now), at
//! most [`MAX_ENTRIES`] (the oldest insert evicted first; a snapshot is
//! bounded: ≤ 50 rows of ≤ 53 spark values). A series write of a space drops
//! all of its entries ([`SnapshotCache::forget_space`]); a failed read is
//! never stored.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use uuid::Uuid;

use super::snapshot::SeriesSnapshot;

pub const TTL: Duration = Duration::from_secs(600);
pub const MAX_ENTRIES: usize = 256;

/// A space and its normalized query.
pub type Key = (Uuid, String);

#[derive(Default)]
struct Inner {
    map: HashMap<Key, (Arc<SeriesSnapshot>, Instant)>,
    order: VecDeque<Key>,
}

#[derive(Default)]
pub struct SnapshotCache(Mutex<Inner>);

impl SnapshotCache {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        // Every change is a single insert / remove: a poisoned map is consistent.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn get(&self, key: &Key, now: Instant) -> Option<Arc<SeriesSnapshot>> {
        let inner = self.inner();
        let (snap, until) = inner.map.get(key)?;
        (*until > now).then(|| snap.clone())
    }

    pub fn put(&self, key: Key, snap: Arc<SeriesSnapshot>, now: Instant) {
        let mut inner = self.inner();
        if inner.map.remove(&key).is_some() {
            inner.order.retain(|k| k != &key);
        }
        while inner.map.len() >= MAX_ENTRIES {
            let Some(oldest) = inner.order.pop_front() else {
                break;
            };
            inner.map.remove(&oldest);
        }
        inner.order.push_back(key.clone());
        inner.map.insert(key, (snap, now + TTL));
    }

    /// Drops every snapshot of `space` (its series or topics changed).
    pub fn forget_space(&self, space: Uuid) {
        let mut inner = self.inner();
        let Inner { map, order } = &mut *inner;
        map.retain(|(s, _), _| *s != space);
        order.retain(|k| map.contains_key(k));
    }
}

#[cfg(test)]
mod tests {
    use chrono::Utc;

    use super::*;

    fn snap() -> Arc<SeriesSnapshot> {
        Arc::new(SeriesSnapshot {
            as_of: Utc::now(),
            rows: Vec::new(),
            truncated: false,
        })
    }

    #[test]
    fn entries_expire_are_bounded_and_forgotten_per_space() {
        let c = SnapshotCache::default();
        let now = Instant::now();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let key = |s: Uuid, q: &str| (s, q.to_string());
        c.put(key(a, "x"), snap(), now);
        c.put(key(b, "x"), snap(), now);
        assert!(c.get(&key(a, "x"), now).is_some());
        assert!(c.get(&key(a, "y"), now).is_none());
        assert!(c.get(&key(a, "x"), now + TTL).is_none());
        c.forget_space(a);
        assert!(c.get(&key(a, "x"), now).is_none());
        assert!(c.get(&key(b, "x"), now).is_some());
        for n in 0..MAX_ENTRIES + 5 {
            c.put(key(a, &n.to_string()), snap(), now);
        }
        assert_eq!(c.inner().map.len(), MAX_ENTRIES);
        assert_eq!(c.inner().order.len(), MAX_ENTRIES);
        assert!(c.get(&key(b, "x"), now).is_none());
        assert!(
            c.get(&key(a, &(MAX_ENTRIES + 4).to_string()), now)
                .is_some()
        );
    }
}
