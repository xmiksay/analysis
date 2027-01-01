//! Polling a feed: conditional GET, parse, insert the new items (through the
//! news service: dedup, ignore rule), record success or failure with backoff
//! (in SQL: `repo::record_success` / `record_failure`).

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serde::Serialize;
use url::Url;
use utoipa::ToSchema;
use uuid::Uuid;

use super::fetch::{Conditional, Fetched, Fetcher, Headers, Target};
use super::parse::{self, Parsed};
use super::{FEED_LEASE, Slot, drain, off_runtime, repo};
use crate::domain::feeds::repo::FeedModel;
use crate::domain::sources::{self, Sites};
use crate::domain::{feeds, news, urls};
use crate::error::AppError;

/// The error of a poll whose new items would register more than
/// [`news::BATCH_IMAGES_MAX`] image URLs: nothing is stored and the feed is
/// disabled.
pub const TOO_MANY_IMAGES: &str = "too_many_images";

#[derive(Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct PollResult {
    /// Items inserted as `new` (their articles are fetched next).
    pub new: u32,
    /// Items already known (same feed GUID or canonical URL): skipped.
    pub duplicates: u32,
    /// Items inserted as `ignored` (the space ignores their domain).
    pub ignored: u32,
    /// Entries without a usable http(s) link, or that do not fit the columns.
    pub skipped: u32,
    /// Why the poll failed (also stored as the feed's `last_error`).
    pub error: Option<String>,
}

/// The source domain of a feed URL (`None`: not a domain name).
fn feed_domain(url: &str) -> Option<String> {
    urls::normalize_domain(Url::parse(url).ok()?.host_str()?)
}

/// Fetches and parses under the space's source records (the feed URL's own
/// record also gives the request headers); `Ok(None)`: not
/// modified. `Err`: the stored error text.
async fn fetch(
    fetcher: &Fetcher,
    feed: &FeedModel,
    sites: Sites,
    slot: &Slot,
) -> Result<Option<(Parsed, Option<String>, Option<String>)>, String> {
    let cond = Conditional {
        etag: feed.etag.as_deref(),
        last_modified: feed.last_modified.as_deref(),
    };
    // Some hosts (sec.gov) refuse a feed request without a declared User-Agent.
    let rules = feed_domain(&feed.url).and_then(|d| sites.for_domain(&d).cloned());
    let headers = rules.as_ref().map_or_else(Headers::default, |r| Headers {
        user_agent: r.user_agent.as_deref(),
        accept_language: r.accept_language.as_deref(),
    });
    let body = match fetcher.get(&feed.url, Target::Feed, cond, headers).await {
        Ok(Fetched::NotModified) => return Ok(None),
        Ok(Fetched::Body(b)) => b,
        Err(e) => return Err(e.to_string()),
    };
    let (url, bytes, articles) = (body.url, body.bytes, feed.articles);
    let parsed = off_runtime(fetcher.timeouts.processing, slot, move || {
        parse::parse(&bytes, &url, Utc::now(), articles, &sites)
    })
    .await?
    .map_err(str::to_string)?;
    Ok(Some((parsed, body.etag, body.last_modified)))
}

/// Polls `feed` (leased by the caller, who holds the feed `slot`) once and
/// records the outcome, which clears the lease. A fetch or parse failure is a
/// result (`error`), not an `Err`; `Err` is a database failure (the lease
/// then runs out).
pub async fn poll(
    db: &DatabaseConnection,
    fetcher: &Fetcher,
    feed: &FeedModel,
    slot: &Slot,
) -> Result<PollResult, AppError> {
    let mut result = PollResult::default();
    let sites = sources::service::sites(db, feed.space_id).await?;
    match fetch(fetcher, feed, sites, slot).await {
        Ok(None) => {
            let record = repo::PollRecord {
                validators: None,
                title: None,
            };
            repo::record_success(db, feed.id, record).await?;
        }
        Ok(Some((parsed, etag, last_modified))) => {
            let n = news::service::ingest(db, feed.space_id, feed.id, parsed.items).await?;
            if n.too_many_images {
                repo::record_refusal(db, feed.id, TOO_MANY_IMAGES).await?;
                tracing::warn!(feed = %feed.id, "feed disabled: too many images");
                result.error = Some(TOO_MANY_IMAGES.to_string());
                return Ok(result);
            }
            result = PollResult {
                new: n.new,
                duplicates: n.duplicates,
                ignored: n.ignored,
                skipped: parsed.skipped + n.skipped,
                error: None,
            };
            let record = repo::PollRecord {
                validators: Some((etag, last_modified)),
                title: Some(&parsed.title),
            };
            repo::record_success(db, feed.id, record).await?;
        }
        Err(error) => {
            repo::record_failure(db, feed.id, &error).await?;
            tracing::warn!(feed = %feed.id, %error, "feed poll failed");
            result.error = Some(error);
        }
    }
    if result.new + result.ignored > 0 {
        tracing::info!(feed = %feed.id, new = result.new, ignored = result.ignored, "feed polled");
    }
    Ok(result)
}

/// Polls the feed now (also a disabled or not yet due one), under the same
/// lease and slots as the worker: `409 poll_in_progress` while it is being
/// polled.
pub async fn poll_now(
    db: &DatabaseConnection,
    fetcher: &Fetcher,
    space_id: Uuid,
    id: Uuid,
) -> Result<PollResult, AppError> {
    feeds::service::find(db, space_id, id).await?;
    let feed = repo::claim_feed(db, space_id, id, FEED_LEASE)
        .await?
        .ok_or(AppError::Conflict("poll_in_progress"))?;
    let slot = fetcher.feed_slot().await;
    poll(db, fetcher, &feed, &slot).await
}

/// Claims up to `limit` due feeds (see [`repo::claim_feeds`]), leased for
/// [`FEED_LEASE`].
pub async fn claim(db: &impl ConnectionTrait, limit: u64) -> Result<Vec<FeedModel>, AppError> {
    Ok(repo::claim_feeds(db, FEED_LEASE, limit).await?)
}

/// Polls due feeds, one per free feed slot, claiming the next as soon as a
/// poll ends, until none is due; the number claimed (0: none due).
pub async fn poll_due(db: &DatabaseConnection, fetcher: &Fetcher) -> Result<usize, AppError> {
    drain(
        fetcher.feed_slots(),
        || async { Ok(claim(db, 1).await?.pop()) },
        |feed: FeedModel, slot| {
            let (db, fetcher) = (db.clone(), fetcher.clone());
            async move {
                // The lease runs out and the feed is polled again.
                if let Err(e) = poll(&db, &fetcher, &feed, &slot).await {
                    tracing::warn!(feed = %feed.id, error = %e, "feed poll not recorded");
                }
            }
        },
    )
    .await
}
