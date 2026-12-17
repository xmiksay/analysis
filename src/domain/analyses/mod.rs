//! Analyses: ADR-like markdown records, unique slug per space, upserted as a
//! whole (created_at kept). Supersede: writing a non-retracted A with
//! `supersedes = X` makes an active X `superseded`; when A is deleted, stops
//! superseding X or is retracted, X becomes `active` again if it is still
//! `superseded` and no other non-retracted analysis supersedes it.

pub mod read;
pub mod routes;
pub mod write;

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, FromQueryResult, QueryFilter};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::kinds::{
    AnalysisRelevance, AnalysisStatus, Confidence, Impact, SourceRelevance,
};
use crate::domain::tags::TagRef;
use crate::domain::validate;
use crate::entity::analysis;
use crate::error::AppError;

pub const SOURCES_MAX: usize = 200;
pub const NEWS_MAX: usize = 200;
pub const SOURCE_TITLE_MAX: usize = 500;

#[derive(Debug, Deserialize, ToSchema)]
pub struct SourceInput {
    pub url: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub published_at: Option<DateTime<Utc>>,
}

/// The whole record: a write replaces every field and link.
#[derive(Debug, Deserialize, ToSchema)]
pub struct AnalysisInput {
    pub title: String,
    #[serde(default)]
    pub summary: Option<String>,
    /// Markdown, ≤ 200 KiB.
    pub body: String,
    /// `active` (default) or `retracted`; `superseded` is set by the system only.
    #[serde(default)]
    pub status: Option<AnalysisStatus>,
    /// Slug of the analysis this one supersedes (same space, not itself, no cycle).
    #[serde(default)]
    pub supersedes: Option<String>,
    pub relevance: AnalysisRelevance,
    pub impact: Impact,
    pub confidence: Confidence,
    /// Tag slugs of the space (≤ 100 entries as sent, ≤ 20 kept): lowercased,
    /// deduplicated; unknown ones are dropped with a warning.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Free-form descriptors, searchable: lowercased, deduplicated; ≤ 30 of
    /// ≤ 60 characters (≤ 100 entries as sent).
    #[serde(default)]
    pub keywords: Vec<String>,
    /// Topic slugs, 1–100.
    pub topics: Vec<String>,
    /// Ordered; ≤ 200, each `url` ≤ 2048 bytes.
    #[serde(default)]
    pub sources: Vec<SourceInput>,
    /// Ids of the news that triggered it (they become `analyzed`); ≤ 200.
    #[serde(default)]
    pub news: Vec<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TopicRelevance {
    pub topic: String,
    pub relevance: SourceRelevance,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SourceView {
    pub url: String,
    pub domain: String,
    pub title: String,
    pub published_at: Option<DateTime<Utc>>,
    /// The source's effective relevance in each of the analysis' topics (in `topics` order).
    pub relevance: Vec<TopicRelevance>,
}

#[derive(Debug, Serialize, ToSchema, FromQueryResult)]
pub struct NewsRef {
    pub id: Uuid,
    pub title: String,
    pub url: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AnalysisView {
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub body: String,
    pub status: AnalysisStatus,
    pub supersedes: Option<String>,
    /// Slugs of the analyses that supersede this one.
    pub superseded_by: Vec<String>,
    pub relevance: AnalysisRelevance,
    pub impact: Impact,
    pub confidence: Confidence,
    /// The existing tags, in stored order.
    pub tags: Vec<TagRef>,
    pub keywords: Vec<String>,
    /// Topic slugs, alphabetical.
    pub topics: Vec<String>,
    pub sources: Vec<SourceView>,
    pub news: Vec<NewsRef>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A list item: no body, sources or news.
#[derive(Debug, Serialize, ToSchema, FromQueryResult)]
pub struct AnalysisSummary {
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub status: AnalysisStatus,
    pub relevance: AnalysisRelevance,
    pub impact: Impact,
    pub confidence: Confidence,
    /// Slugs of the existing tags (details: `GET /api/tags`).
    pub tags: Vec<String>,
    pub keywords: Vec<String>,
    pub topics: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// The status stored for a write that asks for `requested` (default
/// `active`): clients never set `superseded`; an active analysis that another
/// non-retracted one supersedes stays `superseded`; `retracted` always wins.
pub fn stored_status(
    requested: Option<AnalysisStatus>,
    superseded_by_other: bool,
) -> Result<AnalysisStatus, AppError> {
    match requested.unwrap_or(AnalysisStatus::Active) {
        AnalysisStatus::Superseded => Err(AppError::field("status", "invalid")),
        AnalysisStatus::Retracted => Ok(AnalysisStatus::Retracted),
        AnalysisStatus::Active if superseded_by_other => Ok(AnalysisStatus::Superseded),
        AnalysisStatus::Active => Ok(AnalysisStatus::Active),
    }
}

/// `me` superseding `target` would close a loop: following the existing
/// `supersedes` edges from `target` reaches `me`.
pub fn creates_cycle(edges: &HashMap<Uuid, Uuid>, me: Uuid, target: Uuid) -> bool {
    let mut cur = target;
    for _ in 0..=edges.len() {
        if cur == me {
            return true;
        }
        match edges.get(&cur) {
            Some(&next) => cur = next,
            None => return false,
        }
    }
    false
}

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
) -> Result<Option<analysis::Model>, AppError> {
    Ok(analysis::Entity::find()
        .filter(analysis::Column::SpaceId.eq(space_id))
        .filter(analysis::Column::Slug.eq(validate::path_slug(slug)?))
        .one(db)
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use AnalysisStatus as S;

    #[test]
    fn status_rules() {
        assert_eq!(stored_status(None, false).ok(), Some(S::Active));
        assert_eq!(
            stored_status(Some(S::Active), true).ok(),
            Some(S::Superseded)
        );
        assert_eq!(
            stored_status(Some(S::Retracted), true).ok(),
            Some(S::Retracted)
        );
        assert!(stored_status(Some(S::Superseded), false).is_err());
    }

    #[test]
    fn supersede_cycles() {
        let (a, b, c, d) = (
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
        );
        // b supersedes c, c supersedes a.
        let edges = HashMap::from([(b, c), (c, a)]);
        assert!(creates_cycle(&edges, a, b), "a → b → c → a");
        assert!(creates_cycle(&edges, a, a), "itself");
        assert!(!creates_cycle(&edges, d, b));
        assert!(!creates_cycle(&edges, b, d));
        // A broken loop in the data must not hang.
        let looped = HashMap::from([(b, c), (c, b)]);
        assert!(!creates_cycle(&looped, a, b));
    }
}
