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
//!   worker's rows are claimed again after [`ARTICLE_LEASE`]),
//!   [`CONCURRENCY`] at once.
//!
//! Both fetch through [`fetch::Fetcher`] (egress rule, timeouts, size caps)
//! and run their CPU work through [`off_runtime`]. Tests drive them through
//! the service functions, never by waiting.

pub mod articles;
pub mod depth;
pub mod fetch;
pub mod html;
pub mod parse;
pub mod poll;
mod repo;

use std::sync::Arc;
use std::time::Duration;

use sea_orm::DatabaseConnection;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio::time::MissedTickBehavior;

use crate::error::AppError;
pub use fetch::Fetcher;
pub use repo::ArticleClaim;

pub const POLL_TICK: Duration = Duration::from_secs(30);
pub const ARTICLE_TICK: Duration = Duration::from_secs(10);
/// Articles fetched at once.
pub const CONCURRENCY: usize = 4;
/// How long a claimed feed is not claimed again (a poll takes ≤ 20 s fetch
/// + 10 s processing + DB).
pub const FEED_LEASE: chrono::Duration = chrono::Duration::minutes(10);
pub const ARTICLE_LEASE: chrono::Duration = chrono::Duration::minutes(10);
/// The stored error when parsing / converting ran out of time.
pub const PROCESSING_TIMED_OUT: &str = "processing timed out";

/// Runs CPU work on a blocking thread, at most `timeout` long. A timed-out
/// job is abandoned (its thread finishes it; the result is dropped): the
/// input caps bound how long that is.
pub async fn off_runtime<T: Send + 'static>(
    timeout: Duration,
    job: impl FnOnce() -> T + Send + 'static,
) -> Result<T, &'static str> {
    match tokio::time::timeout(timeout, tokio::task::spawn_blocking(job)).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(_)) => Err("processing failed"),
        Err(_) => Err(PROCESSING_TIMED_OUT),
    }
}

/// Claims one item whenever one of `slots` is free and works it in a task
/// holding that slot, until nothing is claimable; waits for the tasks and
/// returns the number claimed.
async fn drain<T, Claim, Fut>(
    slots: &Arc<Semaphore>,
    claim: impl Fn() -> Claim,
    work: impl Fn(T) -> Fut,
) -> Result<usize, AppError>
where
    Claim: Future<Output = Result<Option<T>, AppError>>,
    Fut: Future<Output = ()> + Send + 'static,
{
    let mut tasks = JoinSet::new();
    let mut claimed = 0;
    let result = loop {
        let slot = slots
            .clone()
            .acquire_owned()
            .await
            .expect("the worker's semaphore is never closed");
        match claim().await {
            Ok(Some(item)) => {
                claimed += 1;
                let job = work(item);
                tasks.spawn(async move {
                    job.await;
                    drop(slot);
                });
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

/// Starts the feed and the article worker.
pub fn spawn(db: DatabaseConnection, fetcher: Fetcher) {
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
            if let Err(e) = articles::fetch_due(&db2, &fetcher2).await {
                tracing::warn!(error = %e, "article worker round failed");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn blocking_jobs_time_out() {
        let slow = off_runtime(Duration::from_millis(20), || {
            std::thread::sleep(Duration::from_millis(300));
        });
        assert_eq!(slow.await, Err(PROCESSING_TIMED_OUT));
        assert_eq!(off_runtime(Duration::from_secs(5), || 7).await, Ok(7));
    }
}
