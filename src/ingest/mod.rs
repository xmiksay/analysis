//! Feed ingest: two background workers started by `serve`.
//!
//! - **Feeds** ([`poll`]): every [`POLL_TICK`] claim due feeds of every space
//!   (`enabled AND next_poll_at <= now`, `FOR UPDATE SKIP LOCKED`, the claim
//!   moves `next_poll_at` ahead by [`FEED_LEASE`] so another replica never
//!   polls the same feed), poll up to [`CONCURRENCY`] at once, repeat until
//!   none is due.
//! - **Articles** ([`articles`]): every [`ARTICLE_TICK`] claim `pending`
//!   articles the same way (lease column `article_lease_until`, so a crashed
//!   worker's rows are claimed again after [`ARTICLE_LEASE`]), fetch up to
//!   [`CONCURRENCY`] at once.
//!
//! Both fetch through [`fetch::Fetcher`] (egress rule, timeouts, size caps).
//! Tests drive them through the service functions, never by waiting.

pub mod articles;
pub mod fetch;
pub mod html;
pub mod parse;
pub mod poll;
mod repo;

use std::time::Duration;

use sea_orm::DatabaseConnection;
use tokio::time::MissedTickBehavior;

pub use fetch::Fetcher;
pub use repo::ArticleClaim;

pub const POLL_TICK: Duration = Duration::from_secs(30);
pub const ARTICLE_TICK: Duration = Duration::from_secs(10);
/// Feeds polled / articles fetched at once, per worker.
pub const CONCURRENCY: u64 = 4;
/// How long a claimed feed is not claimed again (a poll takes ≤ 20 s + DB).
pub const FEED_LEASE: chrono::Duration = chrono::Duration::minutes(10);
pub const ARTICLE_LEASE: chrono::Duration = chrono::Duration::minutes(10);

/// Starts the feed and the article worker.
pub fn spawn(db: DatabaseConnection, fetcher: Fetcher) {
    let (db2, fetcher2) = (db.clone(), fetcher.clone());
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(POLL_TICK);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            loop {
                match poll::poll_due(&db, &fetcher).await {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(e) => {
                        tracing::warn!(error = %e, "feed worker round failed");
                        break;
                    }
                }
            }
        }
    });
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(ARTICLE_TICK);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            loop {
                match articles::fetch_due(&db2, &fetcher2).await {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(e) => {
                        tracing::warn!(error = %e, "article worker round failed");
                        break;
                    }
                }
            }
        }
    });
}
