//! News items: deduplicated per space by canonical URL (and feed items by
//! `(feed, guid)`), linked to topics by triage. Manual upserts
//! ([`service::upsert`]: `article_status` `none` unless an article is given)
//! and feed items ([`service::ingest`]: `pending`, fetched by the article
//! worker, or `ok` with the entry's own content, per the feed's `articles`). A new item whose domain is `ignore` by the space default is stored
//! as `ignored` (a feed item then never fetches its article).

pub mod repo;
pub mod routes;
pub mod service;

use chrono::{DateTime, Utc};
use sea_orm::FromQueryResult;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::domain::kinds::{ArticleSource, ArticleStatus, NewsStatus};
use crate::domain::tags::TagRef;
use crate::error::AppError;

pub const TITLE_MAX: usize = 500;
/// Manual articles (bytes); the request body limit (2 MB) applies first.
pub const ARTICLE_MAX_BYTES: usize = 1024 * 1024;

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewsInput {
    pub url: String,
    pub title: String,
    /// Markdown.
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub published_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub guid: Option<String>,
    /// The full article as markdown (`article_status` becomes `ok`); omitted: kept.
    #[serde(default)]
    pub article_markdown: Option<String>,
    /// Tag slugs (≤ 100 sent, ≤ 20 kept; unknown ones dropped with a warning);
    /// omitted: kept (none for a new item).
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

/// A feed entry ready for insert (validated by the feed parser).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedItem {
    pub url: String,
    pub canonical_url: String,
    pub domain: String,
    /// The entry id (≤ 1024 bytes, longer ones hashed).
    pub guid: Option<String>,
    /// 1–500 characters.
    pub title: String,
    /// Markdown, ≤ 2000 characters.
    pub summary: String,
    pub published_at: DateTime<Utc>,
    pub article: FeedArticle,
}

/// The article of a feed entry, decided by the feed's `articles` setting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedArticle {
    /// The entry's own content (sanitized markdown): stored `ok`, never fetched.
    Content(String),
    /// Fetched by the article worker (`pending`).
    Fetch,
    /// No article (`none`).
    None,
}

/// What [`service::ingest`] did with a batch of feed items.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ingested {
    /// Inserted as `new` (article `pending`, `ok` from the feed or `none`).
    pub new: u32,
    /// Already known by `(feed, guid)` or canonical URL: skipped.
    pub duplicates: u32,
    /// Inserted as `ignored` (the space ignores the domain).
    pub ignored: u32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct NewsView {
    pub id: Uuid,
    pub feed_id: Option<Uuid>,
    pub guid: Option<String>,
    pub url: String,
    pub canonical_url: String,
    pub domain: String,
    pub title: String,
    pub summary: String,
    pub published_at: Option<DateTime<Utc>>,
    pub status: NewsStatus,
    pub article_markdown: Option<String>,
    pub article_status: ArticleStatus,
    pub article_error: Option<String>,
    /// Where the article came from: `html` / `markdown` (fetched), `feed` (the
    /// entry's content); `null`: none, or written via the API.
    pub article_source: Option<ArticleSource>,
    /// The existing tags, in stored order.
    pub tags: Vec<TagRef>,
    /// Slugs of the linked topics.
    pub topics: Vec<String>,
    /// Slugs of the analyses that link it.
    pub analyses: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// The status after an explicit change to `requested` (`ignored`, or `new` =
/// restore): ignoring an analyzed item is refused, restoring needs an ignored
/// one and lands on `triaged` when it has topics.
pub fn next_status(
    current: NewsStatus,
    requested: NewsStatus,
    linked: bool,
) -> Result<NewsStatus, AppError> {
    use NewsStatus as S;
    match (requested, current) {
        (S::Ignored, S::Analyzed) => Err(AppError::Conflict("news_analyzed")),
        (S::Ignored, _) => Ok(S::Ignored),
        (S::New, S::Ignored) if linked => Ok(S::Triaged),
        (S::New, S::Ignored) => Ok(S::New),
        (S::New, _) => Err(AppError::Conflict("news_not_ignored")),
        (S::Triaged | S::Analyzed, _) => Err(AppError::field("status", "invalid")),
    }
}

/// List order by `published_at` (else `created_at`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NewsSort {
    PublishedAsc,
    #[default]
    PublishedDesc,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct NewsQuery {
    pub status: Option<NewsStatus>,
    /// Topic slug: items linked to it or any of its descendants.
    pub topic: Option<String>,
    /// Tag slug (it must exist in the space).
    pub tag: Option<String>,
    /// `published_at` (else `created_at`) ≥ since.
    pub since: Option<DateTime<Utc>>,
    /// `published_at` (else `created_at`) ≤ until.
    pub until: Option<DateTime<Utc>>,
    /// Full-text query (web search syntax, diacritics-insensitive).
    pub q: Option<String>,
    /// `published_desc` (default, newest first) or `published_asc` (oldest
    /// first: triage in arrival order).
    #[param(inline)]
    pub sort: Option<NewsSort>,
    /// 1–200, default 50.
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

/// A list item: no article text.
#[derive(Debug, Serialize, ToSchema, FromQueryResult)]
pub struct NewsSummary {
    pub id: Uuid,
    pub url: String,
    pub domain: String,
    pub title: String,
    pub summary: String,
    pub published_at: Option<DateTime<Utc>>,
    pub status: NewsStatus,
    pub article_status: ArticleStatus,
    /// Slugs of the existing tags (details: `GET /api/tags`).
    pub tags: Vec<String>,
    pub topics: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use NewsStatus as S;

    #[test]
    fn ignore_and_restore() {
        assert_eq!(
            next_status(S::New, S::Ignored, false).ok(),
            Some(S::Ignored)
        );
        assert_eq!(
            next_status(S::Triaged, S::Ignored, true).ok(),
            Some(S::Ignored)
        );
        assert!(matches!(
            next_status(S::Analyzed, S::Ignored, true),
            Err(AppError::Conflict("news_analyzed"))
        ));
        assert_eq!(next_status(S::Ignored, S::New, false).ok(), Some(S::New));
        assert_eq!(next_status(S::Ignored, S::New, true).ok(), Some(S::Triaged));
        assert!(matches!(
            next_status(S::Triaged, S::New, true),
            Err(AppError::Conflict("news_not_ignored"))
        ));
        assert!(matches!(
            next_status(S::New, S::Analyzed, false),
            Err(AppError::Validation(_))
        ));
    }
}
