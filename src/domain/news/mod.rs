//! News items: deduplicated per space by canonical URL (and feed items by
//! `(feed, guid)`), linked to topics by triage. Manual upserts
//! ([`service::upsert`]: `article_status` `none` unless an article is given)
//! and feed items ([`service::ingest`]: `pending`, fetched by the article
//! worker, or `ok` with the entry's own content, per the feed's `articles`). A new item whose domain is `ignore` by the space default is stored
//! as `ignored` (a feed item then never fetches its article).

mod input;
pub mod repo;
pub mod routes;
pub mod service;

pub use input::{NewsFields, NewsInput, TriageInput};

use chrono::{DateTime, Utc};
use sea_orm::FromQueryResult;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::domain::kinds::{ArticleSource, ArticleStatus, NewsStatus};
use crate::domain::links::LinkInfo;
use crate::domain::tags::TagRef;
use crate::domain::validate;
use crate::error::AppError;

pub const TITLE_MAX: usize = 500;
/// Manual articles (bytes); the request body limit (2 MB) applies first.
pub const ARTICLE_MAX_BYTES: usize = 1024 * 1024;
/// Distinct image URLs a feed poll's new items may register: a feed carrying
/// more is refused and disabled (`too_many_images`, `ingest::poll`). Also
/// keeps their `media` insert one statement within the bind limit.
pub const BATCH_IMAGES_MAX: usize = 1000;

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
    /// Stored as `article_error` with [`FeedArticle::Content`] (an include
    /// selector matched nothing in the content).
    pub article_note: Option<&'static str>,
}

impl FeedItem {
    /// Every text as stored ([`validate::stored_text`] / [`validate::stored_line`]).
    pub fn stored(self) -> Self {
        use validate::{stored_line, stored_text};
        Self {
            url: stored_line(self.url),
            canonical_url: stored_line(self.canonical_url),
            domain: stored_line(self.domain),
            guid: self.guid.map(stored_line),
            title: stored_line(self.title),
            summary: stored_text(self.summary),
            published_at: self.published_at,
            article_note: self.article_note,
            article: match self.article {
                FeedArticle::Content(md) => FeedArticle::Content(stored_text(md)),
                other => other,
            },
        }
    }

    /// Whether the item fits the `news` columns: a feed batch is inserted at
    /// once, so one unfit item would fail every other one.
    pub fn storable(&self) -> bool {
        let no_nul = |s: &str| !s.contains('\0');
        let title = self.title.chars().count();
        let article = match &self.article {
            FeedArticle::Content(md) => md.len() <= ARTICLE_MAX_BYTES && no_nul(md),
            FeedArticle::Fetch | FeedArticle::None => true,
        };
        (1..=TITLE_MAX).contains(&title)
            && self.url.len() <= validate::URL_MAX_BYTES
            && self.canonical_url.len() <= validate::URL_MAX_BYTES
            && self
                .guid
                .as_ref()
                .is_none_or(|g| g.len() <= validate::GUID_MAX_BYTES && no_nul(g))
            && article
            && [
                &self.url,
                &self.canonical_url,
                &self.domain,
                &self.title,
                &self.summary,
            ]
            .into_iter()
            .all(|s| no_nul(s))
    }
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
    /// Not inserted: the item does not fit the columns ([`FeedItem::storable`]).
    pub skipped: u32,
    /// Nothing inserted: the new items would register more than
    /// [`BATCH_IMAGES_MAX`] image URLs.
    pub too_many_images: bool,
}

impl Ingested {
    /// Counts a batch insert: `attempted` items, of which those of `stored` (their
    /// statuses) were inserted; a concurrent writer stored the rest first
    /// (duplicates).
    pub fn settle(&mut self, attempted: usize, stored: impl IntoIterator<Item = NewsStatus>) {
        let mut kept = 0;
        for status in stored {
            kept += 1;
            match status {
                NewsStatus::Ignored => self.ignored += 1,
                _ => self.new += 1,
            }
        }
        let lost = attempted.saturating_sub(kept);
        self.duplicates += u32::try_from(lost).unwrap_or(u32::MAX);
    }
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
    /// entry's content), `pdf` (a fetched PDF, extracted); `null`: none, or
    /// written via the API.
    pub article_source: Option<ArticleSource>,
    /// The attachment a fetched PDF was extracted into (`article_source: pdf`).
    pub article_attachment: Option<Uuid>,
    /// The existing tags, in stored order.
    pub tags: Vec<TagRef>,
    /// Slugs of the linked topics.
    pub topics: Vec<String>,
    /// Slugs of the analyses that link it.
    pub analyses: Vec<String>,
    #[serde(flatten)]
    pub links: LinkInfo,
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

/// The article status after the item's status became `status`: an ignored
/// item's `pending` article is `skipped` (never fetched), a restored item's
/// `skipped` one `pending` again; `None` when it stays.
pub fn article_after(status: NewsStatus, article: ArticleStatus) -> Option<ArticleStatus> {
    match (status == NewsStatus::Ignored, article) {
        (true, ArticleStatus::Pending) => Some(ArticleStatus::Skipped),
        (false, ArticleStatus::Skipped) => Some(ArticleStatus::Pending),
        _ => None,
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
    /// Feed id: the items of that feed (it must exist in the space).
    pub feed: Option<Uuid>,
    /// Source domain, an exact match (normalized like a source's: lowercase,
    /// no leading `www.`); subdomains are other sources.
    pub domain: Option<String>,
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
    fn settle_counts_what_was_stored() {
        let mut done = Ingested {
            duplicates: 2,
            ..Ingested::default()
        };
        done.settle(5, [S::New, S::Ignored, S::New]);
        let expected = Ingested {
            new: 2,
            duplicates: 4,
            ignored: 1,
            skipped: 0,
            too_many_images: false,
        };
        assert_eq!(done, expected);
    }

    fn item(title: &str) -> FeedItem {
        FeedItem {
            url: "https://x.cz/a".into(),
            canonical_url: "https://x.cz/a".into(),
            domain: "x.cz".into(),
            guid: Some("g".into()),
            title: title.into(),
            summary: String::new(),
            published_at: chrono::Utc::now(),
            article: FeedArticle::None,
            article_note: None,
        }
    }

    #[test]
    fn feed_items_are_stored_clean_or_skipped() {
        let mut raw = item("T\0\x01i\r\ntle");
        raw.summary = "a\0\r\nb".into();
        raw.article = FeedArticle::Content("x\0y".into());
        let stored = raw.clone().stored();
        assert_eq!(stored.title, "Ti tle");
        assert_eq!(stored.summary, "a\nb");
        assert_eq!(stored.article, FeedArticle::Content("xy".into()));
        assert!(!raw.storable() && stored.storable());

        assert!(item(&"ž".repeat(TITLE_MAX)).storable());
        assert!(!item(&"ž".repeat(TITLE_MAX + 1)).storable());
        assert!(!item("").storable());
        let mut long = item("T");
        long.guid = Some("g".repeat(validate::GUID_MAX_BYTES + 1));
        assert!(!long.storable());
        long.guid = None;
        assert!(long.storable());
        long.article = FeedArticle::Content("x".repeat(ARTICLE_MAX_BYTES + 1));
        assert!(!long.storable());
    }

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

    #[test]
    fn an_ignored_items_article_is_skipped() {
        use ArticleStatus as A;
        assert_eq!(article_after(S::Ignored, A::Pending), Some(A::Skipped));
        assert_eq!(article_after(S::Ignored, A::Skipped), None);
        for kept in [A::Ok, A::Failed, A::None] {
            assert_eq!(article_after(S::Ignored, kept), None);
            assert_eq!(article_after(S::New, kept), None);
        }
        for restored in [S::New, S::Triaged, S::Analyzed] {
            assert_eq!(article_after(restored, A::Skipped), Some(A::Pending));
            assert_eq!(article_after(restored, A::Pending), None);
        }
    }
}
