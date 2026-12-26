//! The fetch slots of the image proxy: at most [`SLOTS`] image fetches at
//! once in this process, at most [`SPACE_SLOTS`] of them for one space — a
//! slow (tarpit) URL ties up its own space's slots, never every space's —
//! and a request waits at most [`WAIT`] for its slots. [`Slots::new`] makes
//! such a pool of other sizes (the attachment uploads).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use uuid::Uuid;

/// Image fetches at once in this process: each buffers up to 5 MiB.
pub const SLOTS: usize = 8;
/// Image fetches at once for one space.
pub const SPACE_SLOTS: usize = 4;
/// The longest wait for a slot (part of the request's time budget).
pub const WAIT: Duration = Duration::from_secs(2);

/// The process's slots and those of each space with a fetch in flight.
#[derive(Debug)]
pub struct Slots {
    all: Arc<Semaphore>,
    per_space: usize,
    spaces: Mutex<HashMap<Uuid, Arc<Semaphore>>>,
}

/// Held for one fetch (or upload).
#[derive(Debug)]
pub struct Held {
    _space: OwnedSemaphorePermit,
    _all: OwnedSemaphorePermit,
}

impl Default for Slots {
    fn default() -> Self {
        Self::new(SLOTS, SPACE_SLOTS)
    }
}

impl Slots {
    /// `all` slots in the process, at most `per_space` of them for one space.
    pub fn new(all: usize, per_space: usize) -> Self {
        Self {
            all: Arc::new(Semaphore::new(all)),
            per_space,
            spaces: Mutex::new(HashMap::new()),
        }
    }

    /// A slot of `space` and one of the process, waiting at most `wait` for
    /// both; `None`: busy.
    pub async fn acquire(&self, space: Uuid, wait: Duration) -> Option<Held> {
        let mine = self.space(space);
        let acquire = async {
            // The space's own first: a space's queue never holds process slots.
            let space = mine.acquire_owned().await.ok()?;
            let all = self.all.clone().acquire_owned().await.ok()?;
            Some(Held {
                _space: space,
                _all: all,
            })
        };
        tokio::time::timeout(wait, acquire).await.ok().flatten()
    }

    /// The semaphore of `space`; those no request holds any more are dropped.
    fn space(&self, space: Uuid) -> Arc<Semaphore> {
        // A poisoned map only lost an insert or a removal: still consistent.
        let mut map = self.spaces.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, s| Arc::strong_count(s) > 1);
        map.entry(space)
            .or_insert_with(|| Arc::new(Semaphore::new(self.per_space)))
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHORT: Duration = Duration::from_millis(20);

    #[tokio::test]
    async fn one_space_cannot_take_every_slot() {
        let slots = Slots::default();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let mut held = Vec::new();
        for _ in 0..SPACE_SLOTS {
            held.push(slots.acquire(a, SHORT).await.expect("a slot of a"));
        }
        assert!(slots.acquire(a, SHORT).await.is_none(), "a is at its cap");
        held.push(slots.acquire(b, SHORT).await.expect("b still gets one"));
        drop(held);
        assert!(slots.acquire(a, SHORT).await.is_some());
    }

    #[tokio::test]
    async fn the_process_cap_holds_across_spaces() {
        let slots = Slots::default();
        let mut held = Vec::new();
        for _ in 0..SLOTS {
            held.push(slots.acquire(Uuid::new_v4(), SHORT).await.expect("slot"));
        }
        assert!(slots.acquire(Uuid::new_v4(), SHORT).await.is_none());
        held.pop();
        assert!(slots.acquire(Uuid::new_v4(), SHORT).await.is_some());
    }

    #[tokio::test]
    async fn idle_spaces_are_forgotten() {
        let slots = Slots::default();
        let held = slots.acquire(Uuid::new_v4(), SHORT).await;
        drop(held);
        slots.space(Uuid::new_v4());
        let map = slots.spaces.lock().expect("lock");
        assert_eq!(map.len(), 1);
    }
}
