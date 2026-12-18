//! Feeds: RSS / Atom URLs of a space (unique per space), polled by the feed
//! worker (`ingest`). Upserted by URL; deleting a feed keeps its news
//! (`news.feed_id` becomes `NULL`).

pub mod repo;
pub mod routes;
pub mod service;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use url::Url;
use utoipa::ToSchema;
use uuid::Uuid;

use self::repo::FeedModel;
use crate::domain::kinds::FeedArticles;
use crate::domain::validate::URL_MAX_BYTES;
use crate::egress;
use crate::error::AppError;
use crate::patch::Patch;

pub const TITLE_MAX: usize = 500;
pub const INTERVAL_MIN: i32 = 5;
pub const INTERVAL_MAX: i32 = 1440;
pub const INTERVAL_DEFAULT: i32 = 60;
/// Feeds per space: the workers' share of a space stays bounded.
pub const MAX_FEEDS: u64 = 200;

/// A partial write keyed by `url`: an omitted field is kept (see [`Patch`]).
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FeedInput {
    /// http(s) feed URL, the key of the upsert (≤ 2048 bytes).
    pub url: String,
    /// ≤ 500 characters; empty (a new feed's default, `null`): filled from the
    /// feed at the next successful poll.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub title: Patch<String>,
    /// 5–1440 (60 for a new feed; `null` resets to 60).
    #[serde(default)]
    #[schema(value_type = Option<i32>)]
    pub poll_interval_minutes: Patch<i32>,
    /// `true` for a new feed (`null` resets to `true`).
    #[serde(default)]
    #[schema(value_type = Option<bool>)]
    pub enabled: Patch<bool>,
    /// Where the articles come from (`auto` for a new feed; `null` resets to it).
    #[serde(default)]
    #[schema(value_type = Option<FeedArticles>)]
    pub articles: Patch<FeedArticles>,
}

/// A feed's settings after an upsert: the stored ones merged with the input, validated.
#[derive(Debug, PartialEq, Eq)]
pub struct FeedFields {
    pub title: String,
    pub poll_interval_minutes: i32,
    pub enabled: bool,
    pub articles: FeedArticles,
}

impl FeedInput {
    /// The input merged over `current` (`None`: a new feed), validated.
    pub fn merge(&self, current: Option<&FeedModel>) -> Result<FeedFields, AppError> {
        let title = self
            .title
            .clone()
            .or_empty(current.map(|f| f.title.clone()));
        let interval = self
            .poll_interval_minutes
            .or_default(current.map(|f| f.poll_interval_minutes), || {
                INTERVAL_DEFAULT
            });
        Ok(FeedFields {
            title: crate::domain::validate::optional("title", Some(&title), TITLE_MAX)?,
            poll_interval_minutes: self::interval(interval)?,
            enabled: self.enabled.or_default(current.map(|f| f.enabled), || true),
            articles: self
                .articles
                .or_default(current.map(|f| f.articles), || FeedArticles::Auto),
        })
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FeedView {
    pub id: Uuid,
    pub url: String,
    pub title: String,
    pub poll_interval_minutes: i32,
    pub enabled: bool,
    /// `auto`: the entry's content as the article when it has ≥ 1500
    /// characters of text, else fetched; `feed`: the content only (none
    /// without it), never fetched; `fetch`: always fetched.
    pub articles: FeedArticles,
    pub last_polled_at: Option<DateTime<Utc>>,
    /// When the worker polls it next (a failing feed backs off).
    pub next_poll_at: DateTime<Utc>,
    /// Why the last poll failed (`null` after a success).
    pub last_error: Option<String>,
    pub last_error_at: Option<DateTime<Utc>>,
    pub consecutive_failures: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<FeedModel> for FeedView {
    fn from(f: FeedModel) -> Self {
        Self {
            id: f.id,
            url: f.url,
            title: f.title,
            poll_interval_minutes: f.poll_interval_minutes,
            enabled: f.enabled,
            articles: f.articles,
            last_polled_at: f.last_polled_at,
            next_poll_at: f.next_poll_at,
            last_error: f.last_error,
            last_error_at: f.last_error_at,
            consecutive_failures: f.consecutive_failures,
            created_at: f.created_at,
            updated_at: f.updated_at,
        }
    }
}

/// A feed URL as stored (the parser's normal form): http(s), ≤ 2048 bytes,
/// and allowed by the egress rule (no credentials; an IP literal must be
/// public unless `allow_private`). Names are checked when they resolve.
pub fn feed_url(raw: &str, allow_private: bool) -> Result<String, AppError> {
    let url = parsed(raw)?;
    if !egress::fetch_url_allowed(&url, allow_private) {
        return Err(AppError::field("url", "not_allowed"));
    }
    normal(url)
}

/// `raw` in the stored normal form, to look a feed up by: the shape of
/// [`feed_url`] without the egress rule, so a feed stored while private
/// endpoints were allowed can still be found (and removed).
pub fn lookup_url(raw: &str) -> Result<String, AppError> {
    normal(parsed(raw)?)
}

fn parsed(raw: &str) -> Result<Url, AppError> {
    let raw = raw.trim();
    if raw.len() > URL_MAX_BYTES {
        return Err(AppError::field("url", "too_long"));
    }
    let url = Url::parse(raw).map_err(|_| AppError::field("url", "invalid"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(AppError::field("url", "invalid"));
    }
    Ok(url)
}

fn normal(url: Url) -> Result<String, AppError> {
    let url = String::from(url);
    if url.len() > URL_MAX_BYTES {
        return Err(AppError::field("url", "too_long"));
    }
    Ok(url)
}

/// `poll_interval_minutes` in 5..=1440.
pub fn interval(m: i32) -> Result<i32, AppError> {
    if (INTERVAL_MIN..=INTERVAL_MAX).contains(&m) {
        Ok(m)
    } else {
        Err(AppError::field("poll_interval_minutes", "out_of_range"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(r: Result<String, AppError>) -> String {
        match r {
            Err(AppError::Validation(f)) => f.get("url").cloned().unwrap_or_default(),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn feed_urls() {
        assert_eq!(
            feed_url(" HTTPS://News.Example/rss ", false)
                .ok()
                .as_deref(),
            Some("https://news.example/rss")
        );
        assert!(feed_url("http://news.example/rss", false).is_ok());
        assert_eq!(reason(feed_url("ftp://news.example/", false)), "invalid");
        assert_eq!(reason(feed_url("news.example/rss", false)), "invalid");
        assert_eq!(reason(feed_url("file:///etc/passwd", true)), "invalid");
        assert_eq!(
            reason(feed_url("http://127.0.0.1:8080/rss", false)),
            "not_allowed"
        );
        assert_eq!(
            reason(feed_url("https://u:p@news.example/", false)),
            "not_allowed"
        );
        assert!(feed_url("http://127.0.0.1:8080/rss", true).is_ok());
        let long = format!("https://news.example/{}", "a".repeat(URL_MAX_BYTES));
        assert_eq!(reason(feed_url(&long, false)), "too_long");
    }

    #[test]
    fn lookup_urls_skip_the_egress_rule() {
        let private = "http://127.0.0.1:8080/rss";
        assert_eq!(reason(feed_url(private, false)), "not_allowed");
        assert_eq!(lookup_url(private).ok(), feed_url(private, true).ok());
        assert_eq!(
            lookup_url(" HTTPS://News.Example/rss ").ok().as_deref(),
            Some("https://news.example/rss")
        );
        assert_eq!(reason(lookup_url("ftp://news.example/")), "invalid");
    }

    #[test]
    fn intervals() {
        assert_eq!(interval(5).ok(), Some(5));
        assert_eq!(interval(1440).ok(), Some(1440));
        assert!(interval(4).is_err());
        assert!(interval(1441).is_err());
    }
}
