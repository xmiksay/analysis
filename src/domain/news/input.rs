//! The writes of a news item: the manual upsert ([`NewsInput`], merged over
//! the stored item) and the triage ([`TriageInput`]: topics, tags, status).

use chrono::{DateTime, Utc};
use serde::Deserialize;
use utoipa::ToSchema;

use super::repo::NewsModel;
use super::{ARTICLE_MAX_BYTES, TITLE_MAX};
use crate::domain::kinds::NewsStatus;
use crate::domain::validate;
use crate::error::AppError;
use crate::patch::Patch;

/// A partial write keyed by `url`: an omitted field is kept (see [`Patch`]).
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewsInput {
    /// The key: the item of this URL's canonical form.
    pub url: String,
    /// ≤ 500 characters; required for a new item (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub title: Patch<String>,
    /// Markdown (`null`: empty).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub summary: Patch<String>,
    /// `null`: cleared.
    #[serde(default)]
    #[schema(value_type = Option<DateTime<Utc>>)]
    pub published_at: Patch<DateTime<Utc>>,
    /// ≤ 1024 bytes; `null`: cleared.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub guid: Patch<String>,
    /// The full article as markdown (`article_status` `ok`); `null`: no
    /// article (`none`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub article_markdown: Patch<String>,
    /// Tag slugs (≤ 100 sent, ≤ 20 kept; unknown ones dropped with a warning;
    /// `null` / `[]`: none).
    #[serde(default)]
    #[schema(value_type = Option<Vec<String>>)]
    pub tags: Patch<Vec<String>>,
}

/// An item's fields after an upsert (but the tags): the stored ones merged
/// with the input, validated.
#[derive(Debug, PartialEq, Eq)]
pub struct NewsFields {
    pub title: String,
    pub summary: String,
    pub published_at: Option<DateTime<Utc>>,
    pub guid: Option<String>,
    /// Omitted: the article is kept (none for a new item); `null`: removed.
    pub article: Patch<String>,
}

impl NewsInput {
    /// The input merged over `current` (`None`: a new item), validated.
    pub fn merge(&self, current: Option<&NewsModel>) -> Result<NewsFields, AppError> {
        let title = self
            .title
            .clone()
            .required("title", current.map(|n| n.title.clone()))?;
        let title = crate::extract::text("title", &title, TITLE_MAX)?;
        let summary = self
            .summary
            .clone()
            .or_empty(current.map(|n| n.summary.clone()));
        let summary = validate::optional("summary", Some(&summary), validate::SUMMARY_MAX)?;
        let guid = self
            .guid
            .clone()
            .or_keep(current.and_then(|n| n.guid.clone()));
        if guid
            .as_ref()
            .is_some_and(|g| g.len() > validate::GUID_MAX_BYTES)
        {
            return Err(AppError::field("guid", "too_long"));
        }
        if let Patch::Value(a) = &self.article_markdown
            && a.len() > ARTICLE_MAX_BYTES
        {
            return Err(AppError::field("article_markdown", "too_long"));
        }
        Ok(NewsFields {
            title,
            summary,
            published_at: self
                .published_at
                .or_keep(current.and_then(|n| n.published_at)),
            guid,
            article: self.article_markdown.clone(),
        })
    }
}

/// Triage of one item: an omitted field is kept (see [`Patch`]).
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TriageInput {
    /// Topic slugs (≤ 100), replacing the links (`null` / `[]`: none). A
    /// `new` item linked to a topic becomes `triaged`.
    #[serde(default)]
    #[schema(value_type = Option<Vec<String>>)]
    pub topics: Patch<Vec<String>>,
    /// Tag slugs, replacing the item's tags (unknown ones dropped with a
    /// warning; `null` / `[]`: none).
    #[serde(default)]
    #[schema(value_type = Option<Vec<String>>)]
    pub tags: Patch<Vec<String>>,
    /// `ignored`, or `new` to restore an ignored item (to `triaged` when it
    /// has topics after this write); omitted / `null`: no explicit change.
    #[serde(default)]
    pub status: Option<NewsStatus>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::kinds::ArticleStatus;

    fn stored() -> NewsModel {
        let now = Utc::now();
        NewsModel {
            id: uuid::Uuid::nil(),
            space_id: uuid::Uuid::nil(),
            feed_id: None,
            guid: Some("g".into()),
            url: "https://x.cz/a".into(),
            canonical_url: "https://x.cz/a".into(),
            domain: "x.cz".into(),
            title: "Title".into(),
            summary: "Sum".into(),
            published_at: Some(now),
            status: NewsStatus::New,
            article_markdown: None,
            article_status: ArticleStatus::None,
            article_error: None,
            article_lease_until: None,
            article_attempts: 0,
            article_attachment: None,
            article_source: None,
            tags: Vec::new(),
            created_at: now,
            updated_at: now,
        }
    }

    fn parse(json: &str) -> NewsInput {
        serde_json::from_str(json).expect(json)
    }

    #[test]
    fn merge_keeps_omitted_and_clears_null() {
        let n = stored();
        let kept = parse(r#"{"url": "https://x.cz/a"}"#)
            .merge(Some(&n))
            .expect("kept");
        assert_eq!(
            (kept.title.as_str(), kept.summary.as_str()),
            ("Title", "Sum")
        );
        assert_eq!(
            (kept.published_at, kept.guid.as_deref()),
            (n.published_at, Some("g"))
        );
        assert_eq!(kept.article, Patch::Missing);
        let json = r#"{"url": "u", "summary": null, "published_at": null, "guid": null,
                       "article_markdown": null}"#;
        let cleared = parse(json).merge(Some(&n)).expect("cleared");
        assert_eq!((cleared.summary.as_str(), cleared.published_at), ("", None));
        assert_eq!((cleared.guid, cleared.article), (None, Patch::Null));
        let new = parse(r#"{"url": "u"}"#)
            .merge(None)
            .expect_err("title required");
        assert!(matches!(new, AppError::Validation(_)));
        let null = parse(r#"{"url": "u", "title": null}"#).merge(Some(&n));
        assert!(null.is_err(), "a title cannot be cleared");
    }

    #[test]
    fn triage_input_is_all_optional() {
        let t: TriageInput = serde_json::from_str("{}").expect("empty");
        assert!(t.topics.is_missing() && t.tags.is_missing() && t.status.is_none());
        let t: TriageInput =
            serde_json::from_str(r#"{"topics": null, "status": "ignored"}"#).expect("status");
        assert_eq!(
            (t.topics, t.status),
            (Patch::Null, Some(NewsStatus::Ignored))
        );
    }
}
