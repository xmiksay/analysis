//! Registering the images of a stored article, and serving one: lookup in
//! the space, the stored blob if any, else the on-demand fetch in its slots
//! within the time budget, the signature check.

use std::collections::HashMap;
use std::time::Duration;

use chrono::Utc;
use sea_orm::ConnectionTrait;
use tokio::time::Instant;
use url::Url;
use uuid::Uuid;

use super::repo::{self, MediaModel};
use super::slots::{self, Slots};
use super::{Image, MediaRef, sniff};
use crate::domain::kinds::StoreStatus;
use crate::domain::sources;
use crate::error::AppError;
use crate::ingest::Fetcher;
use crate::ingest::fetch::{Conditional, Fetched, Headers, Target};
use crate::storage::{self, Storage};

/// The code of every upstream failure (`502`): the cause is only logged.
pub const UNAVAILABLE: &str = "media_unavailable";
/// No key is longer (16 hex digits + `.jpeg`).
pub const KEY_MAX: usize = 21;
/// A stored image slower than this is fetched through the proxy instead.
pub const STORED_TIMEOUT: Duration = Duration::from_secs(3);

/// An article about to be stored for a news item of `domain`: its images as
/// the domain's source says (`images`, see [`super::rewrite`]) and the URLs
/// to [`register`] with it.
pub async fn prepare(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    domain: &str,
    markdown: &str,
) -> Result<(String, Vec<MediaRef>), AppError> {
    let mode = sources::service::settings(db, space_id, domain)
        .await?
        .images;
    Ok(super::rewrite(markdown, mode))
}

/// Registers `refs` in the space (a URL it has keeps its row; one listed
/// twice is stored if either says so) and queues those of a `store` source
/// that are neither stored nor queued; call it in the transaction that
/// stores the article.
pub async fn register(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    refs: &[MediaRef],
) -> Result<(), AppError> {
    if refs.is_empty() {
        return Ok(());
    }
    let mut distinct: Vec<MediaRef> = Vec::with_capacity(refs.len());
    let mut at: HashMap<&str, usize> = HashMap::new();
    for r in refs {
        match at.get(r.url.as_str()).and_then(|&i| distinct.get_mut(i)) {
            Some(d) => d.store |= r.store,
            None => {
                at.insert(&r.url, distinct.len());
                distinct.push(r.clone());
            }
        }
    }
    let now = Utc::now();
    let rows = distinct
        .iter()
        .map(|r| MediaModel {
            id: Uuid::new_v4(),
            space_id,
            key: r.key.clone(),
            url: r.url.clone(),
            created_at: now,
            store_status: r.store.then_some(StoreStatus::Pending),
            store_lease_until: None,
            store_error: None,
            blob_sha256: None,
            stored_at: None,
        })
        .collect();
    repo::insert_new(db, rows).await?;
    let queued = distinct.iter().filter(|r| r.store).map(|r| r.url.clone());
    repo::queue_store(db, space_id, queued.collect()).await?;
    let urls = distinct.iter().map(|r| r.url.clone()).collect();
    let stored = repo::keys_of(db, space_id, urls).await?;
    for r in &distinct {
        if stored.get(&r.url) != Some(&r.key) {
            // 64 bits of SHA-256 collided: the image shows the other URL's.
            tracing::warn!(key = %r.key, "media key taken by another URL");
        }
    }
    Ok(())
}

/// What `GET /api/media/{key}` answers.
#[derive(Debug)]
pub enum Served {
    Image(Image),
    /// The stored blob is the one the client has (`If-None-Match`).
    NotModified {
        sha256: String,
    },
}

/// The image registered as `key` in the space (unknown: 404): its stored
/// blob when it has one (its SHA-256 among `if_none_match`: not modified), else fetched now in one of the space's [`slots`]; any upstream
/// failure — no slot free within [`slots::WAIT`], refused by the egress
/// rule, timeout, status, too large, a redirect refused, not a raster image
/// — 502 [`UNAVAILABLE`]. A blob the storage cannot give falls back to the
/// fetch (a missing one is queued to be stored again).
pub async fn image(
    db: &impl ConnectionTrait,
    fetcher: &Fetcher,
    slots: &Slots,
    storage: Option<&Storage>,
    space_id: Uuid,
    key: &str,
    if_none_match: &[&str],
) -> Result<Served, AppError> {
    if key.len() > KEY_MAX {
        return Err(AppError::NotFound);
    }
    let row = repo::find(db, space_id, key)
        .await?
        .ok_or(AppError::NotFound)?;
    if let (Some(storage), Some(sha)) = (storage, row.blob_sha256.as_deref()) {
        if super::etag_matches(if_none_match, sha) {
            return Ok(Served::NotModified {
                sha256: sha.to_string(),
            });
        }
        if let Some(image) = stored(db, storage, &row, sha).await? {
            return Ok(Served::Image(image));
        }
    }
    let start = Instant::now();
    let budget = fetcher.timeouts.media;
    let _held = slots
        .acquire(space_id, slots::WAIT.min(budget))
        .await
        .ok_or_else(|| unavailable("no free slot"))?;
    let left = budget.saturating_sub(start.elapsed());
    download(fetcher, &row.url, left)
        .await
        .map(Served::Image)
        .map_err(|why| unavailable(&why))
}

/// The blob `sha` of `row`, its type by its bytes; `None` (logged) when the
/// storage fails or takes over [`STORED_TIMEOUT`], or the object is missing
/// — then the row is queued again.
async fn stored(
    db: &impl ConnectionTrait,
    storage: &Storage,
    row: &MediaModel,
    sha: &str,
) -> Result<Option<Image>, AppError> {
    let key = storage::blob_key(row.space_id, sha);
    let Ok(got) = tokio::time::timeout(STORED_TIMEOUT, storage.get(&key)).await else {
        tracing::warn!(media = %row.id, "stored image timed out");
        return Ok(None);
    };
    match got {
        Ok(bytes) => Ok(sniff(&bytes).map(|content_type| Image {
            content_type,
            bytes,
            sha256: Some(sha.to_string()),
        })),
        Err(storage::Error::NotFound) => {
            tracing::warn!(media = %row.id, "stored image missing, queued again");
            repo::requeue(db, row.space_id, row.id, sha).await?;
            Ok(None)
        }
        Err(e) => {
            tracing::warn!(media = %row.id, error = %e, "stored image unreadable");
            Ok(None)
        }
    }
}

/// Fetches the image at `raw` within `budget` through the egress rule and
/// checks its signature (the caller holds a slot); `Err`: why not, a short
/// fixed text without the URL.
pub async fn download(fetcher: &Fetcher, raw: &str, budget: Duration) -> Result<Image, String> {
    let url = Url::parse(raw).map_err(|_| "invalid URL".to_string())?;
    match tokio::time::timeout(budget, get(fetcher, &url)).await {
        Ok(res) => res,
        Err(_) => Err("timed out".into()),
    }
}

async fn get(fetcher: &Fetcher, url: &Url) -> Result<Image, String> {
    let fetched = fetcher
        .get(
            url.as_str(),
            Target::Media,
            Conditional::default(),
            Headers::default(),
        )
        .await;
    let body = match fetched {
        Ok(Fetched::Body(body)) => body,
        // Without validators a `304` is an unexpected answer.
        Ok(Fetched::NotModified) => return Err("HTTP 304".into()),
        Err(e) => return Err(e.to_string()),
    };
    match sniff(&body.bytes) {
        Some(content_type) => Ok(Image {
            content_type,
            bytes: body.bytes.into(),
            sha256: None,
        }),
        None => Err("not a raster image".into()),
    }
}

/// Logged without the URL (it may carry a signed token).
fn unavailable(why: &str) -> AppError {
    tracing::info!(reason = why, "media proxy: upstream refused");
    AppError::BadGateway(UNAVAILABLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_egress_rule_applies_to_registered_urls() {
        let fetcher = Fetcher::new(false).expect("fetcher");
        for bad in [
            "http://127.0.0.1:8080/a.png",
            "https://u:p@example.com/a.png",
            "http://169.254.169.254/latest",
            "https://example.com:22/a.png",
            "file:///etc/passwd",
            "not a url",
        ] {
            match download(&fetcher, bad, Duration::from_secs(5)).await {
                Err(why) => assert!(!why.contains("127.0.0.1"), "{bad}: {why}"),
                other => panic!("{bad}: {other:?}"),
            }
        }
    }
}
