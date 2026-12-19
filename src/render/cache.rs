//! The rendered SVGs in memory, per process: bounded by entries and bytes,
//! the oldest insert evicted first, each entry with its own lifetime
//! (diagrams long, charts briefly: their data change).

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const MAX_ENTRIES: usize = 1024;
const MAX_BYTES: usize = 32 * 1024 * 1024;

pub type Key = [u8; 32];

struct Entry {
    svg: Arc<str>,
    error: Option<Arc<str>>,
    until: Instant,
}

#[derive(Default)]
struct Inner {
    map: HashMap<Key, Entry>,
    order: VecDeque<Key>,
    bytes: usize,
}

#[derive(Default)]
pub struct Cache(Mutex<Inner>);

impl Cache {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        // A panic while holding the lock leaves a consistent map (every
        // change is a single insert / remove): keep using it.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The fresh entry of `key`: the SVG and, for an error box, its message.
    pub fn get(&self, key: &Key, now: Instant) -> Option<(Arc<str>, Option<Arc<str>>)> {
        let inner = self.inner();
        let e = inner.map.get(key)?;
        (e.until > now).then(|| (e.svg.clone(), e.error.clone()))
    }

    pub fn put(
        &self,
        key: Key,
        svg: Arc<str>,
        error: Option<Arc<str>>,
        ttl: Duration,
        now: Instant,
    ) {
        if svg.len() > MAX_BYTES / 8 {
            return;
        }
        let mut inner = self.inner();
        if let Some(old) = inner.map.remove(&key) {
            inner.bytes -= old.svg.len();
            inner.order.retain(|k| k != &key);
        }
        while inner.map.len() >= MAX_ENTRIES || inner.bytes + svg.len() > MAX_BYTES {
            let Some(oldest) = inner.order.pop_front() else {
                break;
            };
            if let Some(e) = inner.map.remove(&oldest) {
                inner.bytes -= e.svg.len();
            }
        }
        inner.bytes += svg.len();
        inner.order.push_back(key);
        inner.map.insert(
            key,
            Entry {
                svg,
                error,
                until: now + ttl,
            },
        );
    }

    #[cfg(test)]
    fn len(&self) -> (usize, usize) {
        let i = self.inner();
        (i.map.len(), i.bytes)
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
    fn entries_expire_and_the_oldest_go_first() {
        let c = Cache::default();
        let now = Instant::now();
        c.put(key(1), "<svg/>".into(), None, Duration::from_secs(60), now);
        assert_eq!(c.get(&key(1), now).map(|e| e.1), Some(None));
        assert!(c.get(&key(1), now + Duration::from_secs(60)).is_none());
        for n in 0..(MAX_ENTRIES as u32 + 10) {
            c.put(
                key(n),
                "<svg/>".into(),
                Some("e".into()),
                Duration::from_secs(60),
                now,
            );
        }
        assert_eq!(c.len().0, MAX_ENTRIES);
        assert!(c.get(&key(0), now).is_none());
        assert!(c.get(&key(MAX_ENTRIES as u32 + 9), now).is_some());
        // Replacing an entry keeps the byte count exact.
        c.put(
            key(5000),
            "x".repeat(100).into(),
            None,
            Duration::from_secs(1),
            now,
        );
        c.put(
            key(5000),
            "x".repeat(10).into(),
            None,
            Duration::from_secs(1),
            now,
        );
        assert_eq!(c.len().1, (MAX_ENTRIES - 1) * 6 + 10);
    }

    #[test]
    fn bytes_are_bounded() {
        let c = Cache::default();
        let now = Instant::now();
        let big: Arc<str> = "x".repeat(MAX_BYTES / 8).into();
        for n in 0..20 {
            c.put(key(n), big.clone(), None, Duration::from_secs(60), now);
        }
        assert!(c.len().1 <= MAX_BYTES);
        assert_eq!(c.len().0, 8);
        // Larger than an eighth: not kept at all.
        c.put(
            key(99),
            "x".repeat(MAX_BYTES / 8 + 1).into(),
            None,
            Duration::from_secs(60),
            now,
        );
        assert!(c.get(&key(99), now).is_none());
    }
}
