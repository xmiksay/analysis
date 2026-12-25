//! The rendered SVGs in memory, per process: bounded by entries and bytes,
//! the oldest insert evicted first, each entry with its own lifetime
//! (diagrams long, charts briefly: their data change). A chart entry carries
//! its space: a series write drops them all ([`Cache::forget_space`]) and
//! moves the space's generation, so a chart drawn from data read before the
//! write is not stored after it.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use uuid::Uuid;

const MAX_ENTRIES: usize = 1024;
const MAX_BYTES: usize = 32 * 1024 * 1024;

pub type Key = [u8; 32];

struct Entry {
    svg: Arc<str>,
    error: Option<Arc<str>>,
    until: Instant,
    /// The space whose data it shows (a chart).
    space: Option<Uuid>,
}

#[derive(Default)]
struct Inner {
    map: HashMap<Key, Entry>,
    order: VecDeque<Key>,
    bytes: usize,
    /// Per space, bumped by every [`Cache::forget_space`].
    generations: HashMap<Uuid, u64>,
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

    /// The space's generation, read before a chart's data are.
    pub fn generation(&self, space: Uuid) -> u64 {
        self.inner().generations.get(&space).copied().unwrap_or(0)
    }

    /// Stores a drawing; a chart with its space and the [`Cache::generation`]
    /// read before its data: a write of the space since then (another
    /// generation) leaves it out, it may show the data the write replaced.
    pub fn put(
        &self,
        key: Key,
        space: Option<(Uuid, u64)>,
        svg: Arc<str>,
        error: Option<Arc<str>>,
        ttl: Duration,
        now: Instant,
    ) {
        if svg.len() > MAX_BYTES / 8 {
            return;
        }
        let mut inner = self.inner();
        if let Some((space, generation)) = space
            && inner.generations.get(&space).copied().unwrap_or(0) != generation
        {
            return;
        }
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
                space: space.map(|(s, _)| s),
            },
        );
    }

    /// Drops every entry of `space` (its charts: their series changed).
    pub fn forget_space(&self, space: Uuid) {
        let mut inner = self.inner();
        let Inner {
            map,
            order,
            bytes,
            generations,
        } = &mut *inner;
        *generations.entry(space).or_default() += 1;
        map.retain(|_, e| {
            let keep = e.space != Some(space);
            if !keep {
                *bytes -= e.svg.len();
            }
            keep
        });
        order.retain(|k| map.contains_key(k));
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
        c.put(
            key(1),
            None,
            "<svg/>".into(),
            None,
            Duration::from_secs(60),
            now,
        );
        assert_eq!(c.get(&key(1), now).map(|e| e.1), Some(None));
        assert!(c.get(&key(1), now + Duration::from_secs(60)).is_none());
        for n in 0..(MAX_ENTRIES as u32 + 10) {
            c.put(
                key(n),
                None,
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
            None,
            "x".repeat(100).into(),
            None,
            Duration::from_secs(1),
            now,
        );
        c.put(
            key(5000),
            None,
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
            c.put(
                key(n),
                None,
                big.clone(),
                None,
                Duration::from_secs(60),
                now,
            );
        }
        assert!(c.len().1 <= MAX_BYTES);
        assert_eq!(c.len().0, 8);
        // Larger than an eighth: not kept at all.
        c.put(
            key(99),
            None,
            "x".repeat(MAX_BYTES / 8 + 1).into(),
            None,
            Duration::from_secs(60),
            now,
        );
        assert!(c.get(&key(99), now).is_none());
    }

    #[test]
    fn a_space_forgets_its_charts_only() {
        let c = Cache::default();
        let now = Instant::now();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let ttl = Duration::from_secs(60);
        c.put(key(1), Some((a, 0)), "<svg>a</svg>".into(), None, ttl, now);
        c.put(key(2), Some((b, 0)), "<svg>b</svg>".into(), None, ttl, now);
        c.put(key(3), None, "<svg/>".into(), None, ttl, now);
        c.forget_space(a);
        assert!(c.get(&key(1), now).is_none());
        assert!(c.get(&key(2), now).is_some());
        assert!(c.get(&key(3), now).is_some());
        assert_eq!(c.len(), (2, 12 + 6));
        // The order queue follows: later inserts still evict correctly.
        assert_eq!(c.inner().order.len(), 2);
    }

    #[test]
    fn a_chart_drawn_before_a_write_is_not_stored() {
        let c = Cache::default();
        let now = Instant::now();
        let a = Uuid::new_v4();
        let ttl = Duration::from_secs(60);
        let before = c.generation(a);
        c.forget_space(a);
        c.put(key(1), Some((a, before)), "<svg/>".into(), None, ttl, now);
        assert!(c.get(&key(1), now).is_none());
        c.put(
            key(1),
            Some((a, c.generation(a))),
            "<svg/>".into(),
            None,
            ttl,
            now,
        );
        assert!(c.get(&key(1), now).is_some());
    }
}
