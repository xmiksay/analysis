//! Polling a feed: conditional GET, parse, insert the new items (through the
//! news service: dedup, ignore rule), record success or failure with backoff.

use chrono::{DateTime, Duration, Utc};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serde::Serialize;
use tokio::task::JoinSet;
use utoipa::ToSchema;

use super::fetch::{self, Conditional, Fetched, Fetcher};
use super::parse::{self, Parsed};
use super::{CONCURRENCY, FEED_LEASE, repo};
use crate::domain::feeds::repo::FeedModel;
use crate::domain::news;
use crate::error::AppError;

/// The longest backoff of a failing feed.
pub const BACKOFF_MAX: Duration = Duration::hours(24);

#[derive(Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct PollResult {
    /// Items inserted as `new` (their articles are fetched next).
    pub new: u32,
    /// Items already known (same feed GUID or canonical URL): skipped.
    pub duplicates: u32,
    /// Items inserted as `ignored` (the space ignores their domain).
    pub ignored: u32,
    /// Entries without a usable http(s) link.
    pub skipped: u32,
    /// Why the poll failed (also stored as the feed's `last_error`).
    pub error: Option<String>,
}

/// The delay after the `failures`-th failure in a row: the interval doubled
/// per failure, at most [`BACKOFF_MAX`].
pub fn backoff(interval_minutes: i32, failures: i32) -> Duration {
    let base = i64::from(interval_minutes.max(1)) * 60;
    // 2^11 × 5 min already exceeds a day; the clamp keeps the shift in range.
    let factor = 1i64 << failures.clamp(0, 16);
    Duration::seconds(base.saturating_mul(factor)).min(BACKOFF_MAX)
}

fn interval(f: &FeedModel) -> Duration {
    Duration::minutes(i64::from(f.poll_interval_minutes))
}

/// Fetches and parses; `Ok(None)`: not modified. `Err`: the stored error text.
async fn fetch(
    fetcher: &Fetcher,
    feed: &FeedModel,
    now: DateTime<Utc>,
) -> Result<Option<(Parsed, Option<String>, Option<String>)>, String> {
    let cond = Conditional {
        etag: feed.etag.as_deref(),
        last_modified: feed.last_modified.as_deref(),
    };
    let body = match fetcher.get(&feed.url, fetch::FEED, cond).await {
        Ok(Fetched::NotModified) => return Ok(None),
        Ok(Fetched::Body(b)) => b,
        Err(e) => return Err(e.to_string()),
    };
    // Parsing (and sanitizing up to 500 summaries) is CPU work: off the runtime.
    let url = body.url;
    let bytes = body.bytes;
    let parsed = tokio::task::spawn_blocking(move || parse::parse(&bytes, &url, now))
        .await
        .map_err(|_| parse::INVALID_FEED.to_string())?
        .map_err(str::to_string)?;
    Ok(Some((parsed, body.etag, body.last_modified)))
}

/// Polls `feed` once and records the outcome. A fetch or parse failure is a
/// result (`error`), not an `Err`; `Err` is a database failure.
pub async fn poll(
    db: &DatabaseConnection,
    fetcher: &Fetcher,
    feed: &FeedModel,
) -> Result<PollResult, AppError> {
    let fetched = fetch(fetcher, feed, Utc::now()).await;
    let now = Utc::now();
    let mut result = PollResult::default();
    match fetched {
        Ok(None) => {
            let record = repo::PollRecord {
                validators: None,
                title: None,
                now,
                next_poll_at: now + interval(feed),
            };
            repo::record_success(db, feed.id, record).await?;
        }
        Ok(Some((parsed, etag, last_modified))) => {
            let n = news::service::ingest(db, feed.space_id, feed.id, parsed.items).await?;
            result = PollResult {
                new: n.new,
                duplicates: n.duplicates,
                ignored: n.ignored,
                skipped: parsed.skipped,
                error: None,
            };
            let record = repo::PollRecord {
                validators: Some((etag, last_modified)),
                title: Some(&parsed.title),
                now,
                next_poll_at: now + interval(feed),
            };
            repo::record_success(db, feed.id, record).await?;
        }
        Err(error) => {
            let failures = feed.consecutive_failures.saturating_add(1);
            let next = now + backoff(feed.poll_interval_minutes, failures);
            repo::record_failure(db, feed.id, &error, failures, now, next).await?;
            tracing::warn!(feed = %feed.id, %error, failures, "feed poll failed");
            result.error = Some(error);
        }
    }
    if result.new + result.ignored > 0 {
        tracing::info!(feed = %feed.id, new = result.new, ignored = result.ignored, "feed polled");
    }
    Ok(result)
}

/// Claims up to `limit` feeds due at `now` (see [`repo::claim_feeds`]),
/// leased for [`FEED_LEASE`].
pub async fn claim(
    db: &impl ConnectionTrait,
    now: DateTime<Utc>,
    limit: u64,
) -> Result<Vec<FeedModel>, AppError> {
    Ok(repo::claim_feeds(db, now, now + FEED_LEASE, limit).await?)
}

/// Claims due feeds and polls them concurrently; the number claimed (0: none due).
pub async fn poll_due(db: &DatabaseConnection, fetcher: &Fetcher) -> Result<usize, AppError> {
    let feeds = claim(db, Utc::now(), CONCURRENCY).await?;
    let claimed = feeds.len();
    let mut tasks = JoinSet::new();
    for feed in feeds {
        let (db, fetcher) = (db.clone(), fetcher.clone());
        tasks.spawn(async move { (feed.id, poll(&db, &fetcher, &feed).await) });
    }
    while let Some(done) = tasks.join_next().await {
        match done {
            Ok((_, Ok(_))) => {}
            // The lease runs out and the feed is polled again.
            Ok((feed, Err(e))) => tracing::warn!(%feed, error = %e, "feed poll not recorded"),
            Err(e) => tracing::warn!(error = %e, "feed poll task failed"),
        }
    }
    Ok(claimed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_up_to_a_day() {
        assert_eq!(backoff(60, 1), Duration::hours(2));
        assert_eq!(backoff(60, 2), Duration::hours(4));
        assert_eq!(backoff(5, 3), Duration::minutes(40));
        assert_eq!(backoff(60, 5), Duration::hours(24));
        assert_eq!(backoff(1440, 1), Duration::hours(24));
        assert_eq!(backoff(5, i32::MAX), Duration::hours(24));
        assert_eq!(backoff(5, 0), Duration::minutes(5));
    }
}
