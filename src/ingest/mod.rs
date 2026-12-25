//! Feed ingest: two background workers started by `serve`.
//!
//! - **Feeds** ([`poll`]): every [`POLL_TICK`] poll due feeds of every space
//!   (`enabled AND next_poll_at <= now()`, no live lease), claiming one feed
//!   (`FOR UPDATE SKIP LOCKED`, fair across spaces, leased for
//!   [`FEED_LEASE`] in `poll_lease_until`) whenever one of the process-wide
//!   [`fetch::FEED_SLOTS`] is free, until none is due. Poll-now takes the
//!   same lease and slots.
//! - **Articles** ([`articles`]): every [`ARTICLE_TICK`] the same with
//!   `pending` articles (lease column `article_lease_until`, so a crashed
//!   worker's rows are claimed again after [`ARTICLE_LEASE`], at most
//!   [`ARTICLE_ATTEMPTS`] times), one per free [`fetch::ARTICLE_SLOTS`].
//!
//! Both fetch through [`fetch::Fetcher`] (egress rule, timeouts, size caps)
//! and run their CPU work through [`off_runtime`]. Tests drive them through
//! the service functions, never by waiting.

pub mod articles;
pub mod convert;
pub mod fetch;
pub mod markdown;
pub mod parse;
pub mod poll;
mod repo;

use std::sync::Arc;
use std::time::Duration;

use sea_orm::DatabaseConnection;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;
use tokio::time::MissedTickBehavior;

use crate::error::AppError;
use crate::storage::Storage;
pub use fetch::Fetcher;
pub use repo::ArticleClaim;

pub const POLL_TICK: Duration = Duration::from_secs(30);
pub const ARTICLE_TICK: Duration = Duration::from_secs(10);
/// How long a claimed feed is not claimed again (a poll takes ≤ 20 s fetch
/// + 10 s processing + DB).
pub const FEED_LEASE: chrono::Duration = chrono::Duration::minutes(10);
pub const ARTICLE_LEASE: chrono::Duration = chrono::Duration::minutes(10);
/// Claims of one article without a recorded result before it fails with
/// [`INTERRUPTED`]: a fetched PDF that kills the process (OOM) is not
/// claimed forever. Low, because a claim that found no extraction slot
/// (`503 busy` after the slot wait, retried after the lease) also counts.
pub const ARTICLE_ATTEMPTS: i16 = 3;
/// The stored error of an article claimed [`ARTICLE_ATTEMPTS`] times
/// without a result.
pub const INTERRUPTED: &str = "processing interrupted";
/// The stored error when parsing / converting ran out of time.
pub const PROCESSING_TIMED_OUT: &str = "processing timed out";

/// A feed or article slot (a permit of [`fetch::FEED_SLOTS`] /
/// [`fetch::ARTICLE_SLOTS`]), shared by the task working an item and its
/// blocking job: free once both have ended.
pub type Slot = Arc<OwnedSemaphorePermit>;

async fn acquire(slots: &Arc<Semaphore>) -> Slot {
    let permit = slots
        .clone()
        .acquire_owned()
        .await
        .expect("the ingest semaphores are never closed");
    Arc::new(permit)
}

/// Runs CPU work on a blocking thread, waiting at most `timeout` for it.
/// Blocking work cannot be cancelled: a timed-out job runs on and its result
/// is dropped, but it holds `slot` until it really ends, so stuck jobs use up
/// slots instead of piling up beyond them. The input caps bound how long it
/// runs.
pub async fn off_runtime<T: Send + 'static>(
    timeout: Duration,
    slot: &Slot,
    job: impl FnOnce() -> T + Send + 'static,
) -> Result<T, &'static str> {
    let slot = Arc::clone(slot);
    let job = move || {
        let _slot = slot;
        job()
    };
    match tokio::time::timeout(timeout, tokio::task::spawn_blocking(job)).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(_)) => Err("processing failed"),
        Err(_) => Err(PROCESSING_TIMED_OUT),
    }
}

/// Claims one item whenever one of `slots` is free and works it in a task
/// holding that slot, until nothing is claimable; waits for the tasks and
/// returns the number claimed (also the image store worker's loop).
pub(crate) async fn drain<T, Claim, Fut>(
    slots: &Arc<Semaphore>,
    claim: impl Fn() -> Claim,
    work: impl Fn(T, Slot) -> Fut,
) -> Result<usize, AppError>
where
    Claim: Future<Output = Result<Option<T>, AppError>>,
    Fut: Future<Output = ()> + Send + 'static,
{
    let mut tasks = JoinSet::new();
    let mut claimed = 0;
    let result = loop {
        let slot = acquire(slots).await;
        match claim().await {
            Ok(Some(item)) => {
                claimed += 1;
                // The task owns the slot (and lends it to its blocking job).
                tasks.spawn(work(item, slot));
            }
            Ok(None) => break Ok(claimed),
            Err(e) => break Err(e),
        }
        while let Some(done) = tasks.try_join_next() {
            report(done);
        }
    };
    while let Some(done) = tasks.join_next().await {
        report(done);
    }
    result
}

fn report(done: Result<(), tokio::task::JoinError>) {
    if let Err(e) = done {
        tracing::warn!(error = %e, "ingest task failed");
    }
}

/// Starts the feed and the article worker (`storage` and `temp_dir`: for
/// PDF articles).
pub fn spawn(
    db: DatabaseConnection,
    fetcher: Fetcher,
    storage: Option<Storage>,
    temp_dir: std::path::PathBuf,
) {
    let (db2, fetcher2) = (db.clone(), fetcher.clone());
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(POLL_TICK);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            if let Err(e) = poll::poll_due(&db, &fetcher).await {
                tracing::warn!(error = %e, "feed worker round failed");
            }
        }
    });
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(ARTICLE_TICK);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let stored = storage.as_ref().map(|s| (s, temp_dir.as_path()));
            if let Err(e) = articles::fetch_due(&db2, &fetcher2, stored).await {
                tracing::warn!(error = %e, "article worker round failed");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn blocking_jobs_time_out_but_keep_their_slot() {
        let slots = Arc::new(Semaphore::new(1));
        let slot = acquire(&slots).await;
        let slow = off_runtime(Duration::from_millis(20), &slot, || {
            std::thread::sleep(Duration::from_millis(300));
        });
        assert_eq!(slow.await, Err(PROCESSING_TIMED_OUT));
        drop(slot);
        // The job still runs: its slot is not free yet.
        assert_eq!(slots.available_permits(), 0);
        let freed = tokio::time::timeout(Duration::from_secs(5), acquire(&slots)).await;
        let slot = freed.expect("the slot is freed when the job ends");
        assert_eq!(
            off_runtime(Duration::from_secs(5), &slot, || 7).await,
            Ok(7)
        );
    }
}
