//! The snapshots read lately, in memory per process: keyed by space and the
//! normalized query, each for [`TTL`] (its changes count back from now), at
//! most [`MAX_ENTRIES`] (the oldest insert evicted first; a snapshot is
//! bounded: ≤ 200 rows of ≤ 53 spark values). A series write of a space drops
//! all of its entries ([`SnapshotCache::forget_space`]) and moves the space's
//! generation: a read that started before the write ([`SnapshotCache::generation`])
//! is not stored after it. A failed read is never stored.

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
    /// Moved by every `forget_space` of the space (absent: 0).
    generations: HashMap<Uuid, u64>,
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

    /// The space's generation, read before a snapshot is computed.
    pub fn generation(&self, space: Uuid) -> u64 {
        self.inner().generations.get(&space).copied().unwrap_or(0)
    }

    /// Stores a snapshot computed at `generation`; a write of its space
    /// since then (another generation) leaves it out: it may predate the write.
    pub fn put(&self, key: Key, snap: Arc<SeriesSnapshot>, generation: u64, now: Instant) {
        let mut inner = self.inner();
        if inner.generations.get(&key.0).copied().unwrap_or(0) != generation {
            return;
        }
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
        let Inner {
            map,
            order,
            generations,
        } = &mut *inner;
        *generations.entry(space).or_default() += 1;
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
            total: 0,
            truncated: false,
        })
    }

    #[test]
    fn entries_expire_are_bounded_and_forgotten_per_space() {
        let c = SnapshotCache::default();
        let now = Instant::now();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let key = |s: Uuid, q: &str| (s, q.to_string());
        c.put(key(a, "x"), snap(), 0, now);
        c.put(key(b, "x"), snap(), 0, now);
        assert!(c.get(&key(a, "x"), now).is_some());
        assert!(c.get(&key(a, "y"), now).is_none());
        assert!(c.get(&key(a, "x"), now + TTL).is_none());
        c.forget_space(a);
        assert!(c.get(&key(a, "x"), now).is_none());
        assert!(c.get(&key(b, "x"), now).is_some());
        let g = c.generation(a);
        for n in 0..MAX_ENTRIES + 5 {
            c.put(key(a, &n.to_string()), snap(), g, now);
        }
        assert_eq!(c.inner().map.len(), MAX_ENTRIES);
        assert_eq!(c.inner().order.len(), MAX_ENTRIES);
        assert!(c.get(&key(b, "x"), now).is_none());
        assert!(
            c.get(&key(a, &(MAX_ENTRIES + 4).to_string()), now)
                .is_some()
        );
    }

    #[test]
    fn a_read_that_started_before_a_write_is_not_stored() {
        let c = SnapshotCache::default();
        let now = Instant::now();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let key = (a, "q".to_string());
        // A read starts, a write of its space clears the cache, the read ends.
        let started = c.generation(a);
        let other = c.generation(b);
        c.forget_space(a);
        c.put(key.clone(), snap(), started, now);
        assert!(c.get(&key, now).is_none());
        // Another space's read is unaffected; a read after the write is stored.
        c.put((b, "q".to_string()), snap(), other, now);
        assert!(c.get(&(b, "q".to_string()), now).is_some());
        c.put(key.clone(), snap(), c.generation(a), now);
        assert!(c.get(&key, now).is_some());
    }
}
