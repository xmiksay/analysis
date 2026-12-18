//! Registering the images of a stored article, and serving one: lookup in
//! the space, its fetch slots, the time budget, the signature check.

use std::time::Duration;

use chrono::Utc;
use sea_orm::ConnectionTrait;
use tokio::time::Instant;
use url::Url;
use uuid::Uuid;

use super::repo::{self, MediaModel};
use super::slots::{self, Slots};
use super::{Image, MediaRef, sniff};
use crate::domain::sources;
use crate::error::AppError;
use crate::ingest::Fetcher;
use crate::ingest::fetch::{Conditional, Fetched, Headers, Target};

/// The code of every upstream failure (`502`): the cause is only logged.
pub const UNAVAILABLE: &str = "media_unavailable";
/// No key is longer (16 hex digits + `.jpeg`).
const KEY_MAX: usize = 21;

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

/// Registers `refs` in the space (a URL it has keeps its row); call it in
/// the transaction that stores the article.
pub async fn register(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    refs: &[MediaRef],
) -> Result<(), AppError> {
    if refs.is_empty() {
        return Ok(());
    }
    let now = Utc::now();
    let rows = refs
        .iter()
        .map(|r| MediaModel {
            id: Uuid::new_v4(),
            space_id,
            key: r.key.clone(),
            url: r.url.clone(),
            created_at: now,
        })
        .collect();
    repo::insert_new(db, rows).await?;
    let urls = refs.iter().map(|r| r.url.clone()).collect();
    let stored = repo::keys_of(db, space_id, urls).await?;
    for r in refs {
        if stored.get(&r.url) != Some(&r.key) {
            // 64 bits of SHA-256 collided: the image shows the other URL's.
            tracing::warn!(key = %r.key, "media key taken by another URL");
        }
    }
    Ok(())
}

/// The image registered as `key` in the space (unknown: 404), fetched now
/// in one of the space's [`slots`]; any upstream failure — no slot free
/// within [`slots::WAIT`], refused by the egress rule, timeout, status, too
/// large, a redirect refused, not a raster image — 502 [`UNAVAILABLE`].
pub async fn image(
    db: &impl ConnectionTrait,
    fetcher: &Fetcher,
    slots: &Slots,
    space_id: Uuid,
    key: &str,
) -> Result<Image, AppError> {
    if key.len() > KEY_MAX {
        return Err(AppError::NotFound);
    }
    let row = repo::find(db, space_id, key)
        .await?
        .ok_or(AppError::NotFound)?;
    let start = Instant::now();
    let budget = fetcher.timeouts.media;
    let _held = slots
        .acquire(space_id, slots::WAIT.min(budget))
        .await
        .ok_or_else(|| unavailable("no free slot"))?;
    fetch(fetcher, &row.url, budget.saturating_sub(start.elapsed())).await
}

/// Fetches `raw` within `budget` (the caller holds a slot).
async fn fetch(fetcher: &Fetcher, raw: &str, budget: Duration) -> Result<Image, AppError> {
    let url = Url::parse(raw).map_err(|_| unavailable("invalid URL"))?;
    match tokio::time::timeout(budget, get(fetcher, &url)).await {
        Ok(res) => res,
        Err(_) => Err(unavailable("timed out")),
    }
}

async fn get(fetcher: &Fetcher, url: &Url) -> Result<Image, AppError> {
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
        Ok(Fetched::NotModified) => return Err(unavailable("HTTP 304")),
        Err(e) => return Err(unavailable(&e.to_string())),
    };
    match sniff(&body.bytes) {
        Some(content_type) => Ok(Image {
            content_type,
            bytes: body.bytes,
        }),
        None => Err(unavailable("not a raster image")),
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
            match fetch(&fetcher, bad, Duration::from_secs(5)).await {
                Err(AppError::BadGateway(code)) => assert_eq!(code, UNAVAILABLE, "{bad}"),
                other => panic!("{bad}: {other:?}"),
            }
        }
    }
}
