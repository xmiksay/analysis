//! Analyses: ADR-like markdown records, unique slug per space, upserted as a
//! merge (the fields and link sets sent; created_at kept). Supersede: writing a non-retracted A with
//! `supersedes = X` makes an active X `superseded`; when A is deleted, stops
//! superseding X or is retracted, X becomes `active` again if it is still
//! `superseded` and no other non-retracted analysis supersedes it.

pub mod repo;
pub mod routes;
pub mod service;

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sea_orm::FromQueryResult;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::domain::kinds::{
    AnalysisRelevance, AnalysisStatus, Confidence, Impact, SourceRelevance,
};
use crate::domain::links::LinkInfo;
use crate::domain::tags::TagRef;
use crate::domain::validate;
use crate::error::AppError;
use crate::patch::Patch;
use repo::AnalysisModel;

pub const SOURCES_MAX: usize = 200;
pub const NEWS_MAX: usize = 200;
pub const SOURCE_TITLE_MAX: usize = 500;

/// A source an analysis cites. (Named apart from the `sources` records:
/// OpenAPI schemas are keyed by the type name alone.)
#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CitedSourceInput {
    pub url: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub published_at: Option<DateTime<Utc>>,
}

/// A partial write: an omitted field or link set is kept (see [`Patch`]).
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AnalysisInput {
    /// ≤ 200 characters; required for a new analysis (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub title: Patch<String>,
    /// `null`: empty.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub summary: Patch<String>,
    /// Markdown, ≤ 200 KiB, not blank; required for a new analysis (`null`:
    /// 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub body: Patch<String>,
    /// `active` (default; `null` resets to it) or `retracted`; `superseded` is
    /// set by the system only.
    #[serde(default)]
    #[schema(value_type = Option<AnalysisStatus>)]
    pub status: Patch<AnalysisStatus>,
    /// Slug of the analysis this one supersedes (same space, not itself, no
    /// cycle); `null`: none.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub supersedes: Patch<String>,
    /// Required for a new analysis (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<AnalysisRelevance>)]
    pub relevance: Patch<AnalysisRelevance>,
    /// Required for a new analysis (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<Impact>)]
    pub impact: Patch<Impact>,
    /// Required for a new analysis (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<Confidence>)]
    pub confidence: Patch<Confidence>,
    /// Tag slugs of the space (≤ 100 entries as sent, ≤ 20 kept): lowercased,
    /// deduplicated; unknown ones are dropped with a warning (`null` / `[]`: none).
    #[serde(default)]
    #[schema(value_type = Option<Vec<String>>)]
    pub tags: Patch<Vec<String>>,
    /// Free-form descriptors, searchable: lowercased, deduplicated; ≤ 30 of
    /// ≤ 60 characters (≤ 100 entries as sent; `null` / `[]`: none).
    #[serde(default)]
    #[schema(value_type = Option<Vec<String>>)]
    pub keywords: Patch<Vec<String>>,
    /// Topic slugs, 1–100, replacing the links; required for a new analysis,
    /// and an analysis keeps at least one (`null` / `[]`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<Vec<String>>)]
    pub topics: Patch<Vec<String>>,
    /// Ordered; ≤ 200, each `url` ≤ 2048 bytes; replaces the list (`null` /
    /// `[]`: none).
    #[serde(default)]
    #[schema(value_type = Option<Vec<CitedSourceInput>>)]
    pub sources: Patch<Vec<CitedSourceInput>>,
    /// Ids of the news that triggered it (they become `analyzed`); ≤ 200;
    /// replaces the links (`null` / `[]`: none; unlinking keeps `analyzed`).
    #[serde(default)]
    #[schema(value_type = Option<Vec<Uuid>>)]
    pub news: Patch<Vec<Uuid>>,
}

/// An analysis' own fields after a write (the links aside): the stored ones
/// merged with the input, validated.
#[derive(Debug, PartialEq, Eq)]
pub struct AnalysisFields {
    pub title: String,
    pub summary: String,
    pub body: String,
    /// The status asked for (`active` or `retracted`), before the supersede rules.
    pub requested: AnalysisStatus,
    pub relevance: AnalysisRelevance,
    pub impact: Impact,
    pub confidence: Confidence,
    pub keywords: Vec<String>,
}

impl AnalysisInput {
    /// The fields merged over `current` (`None`: a new analysis), validated.
    /// A stored `superseded` counts as asking for `active` (the system keeps it
    /// superseded while held).
    pub fn merge(&self, current: Option<&AnalysisModel>) -> Result<AnalysisFields, AppError> {
        let c = current;
        let title = self
            .title
            .clone()
            .required("title", c.map(|a| a.title.clone()))?;
        let summary = self.summary.clone().or_empty(c.map(|a| a.summary.clone()));
        let body = self
            .body
            .clone()
            .required("body", c.map(|a| a.body.clone()))?;
        let stored = c.map(|a| match a.status {
            AnalysisStatus::Retracted => AnalysisStatus::Retracted,
            _ => AnalysisStatus::Active,
        });
        let keywords = match &self.keywords {
            Patch::Value(k) => validate::keywords(k)?,
            Patch::Null => Vec::new(),
            Patch::Missing => c.map(|a| a.keywords.clone()).unwrap_or_default(),
        };
        Ok(AnalysisFields {
            title: crate::extract::text("title", &title, validate::TITLE_MAX)?,
            summary: validate::optional("summary", Some(&summary), validate::SUMMARY_MAX)?,
            body: validate::body("body", &body)?,
            requested: self.status.or_default(stored, || AnalysisStatus::Active),
            relevance: self
                .relevance
                .required("relevance", c.map(|a| a.relevance))?,
            impact: self.impact.required("impact", c.map(|a| a.impact))?,
            confidence: self
                .confidence
                .required("confidence", c.map(|a| a.confidence))?,
            keywords,
        })
    }
}

/// A source an analysis cites, with its domain's relevance.
#[derive(Debug, Serialize, ToSchema)]
pub struct CitedSource {
    pub url: String,
    pub domain: String,
    pub title: String,
    pub published_at: Option<DateTime<Utc>>,
    /// The relevance of the source's domain in the space (exact domain;
    /// `normal` without a source record).
    pub relevance: SourceRelevance,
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
    pub sources: Vec<CitedSource>,
    pub news: Vec<NewsRef>,
    #[serde(flatten)]
    pub links: LinkInfo,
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

/// The status stored for a write that asks for `requested`: clients never
/// set `superseded`; an active analysis that another non-retracted one
/// supersedes stays `superseded`; `retracted` always wins.
pub fn stored_status(
    requested: AnalysisStatus,
    superseded_by_other: bool,
) -> Result<AnalysisStatus, AppError> {
    match requested {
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

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AnalysesQuery {
    /// Topic slug: analyses linked to it or any of its descendants.
    pub topic: Option<String>,
    /// Default `active`.
    #[param(inline)]
    pub status: Option<StatusFilter>,
    /// Tag slug (it must exist in the space).
    pub tag: Option<String>,
    /// Minimum relevance.
    pub relevance: Option<AnalysisRelevance>,
    pub impact: Option<Impact>,
    /// `updated_at` ≥ since.
    pub since: Option<DateTime<Utc>>,
    /// `updated_at` ≤ until.
    pub until: Option<DateTime<Utc>>,
    /// Full-text query (web search syntax, diacritics-insensitive).
    pub q: Option<String>,
    /// 1–200, default 50.
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

/// The `status` filter of the list: one status or `any`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatusFilter {
    #[default]
    Active,
    Superseded,
    Retracted,
    Any,
}

impl StatusFilter {
    /// `None` = any status.
    pub fn status(self) -> Option<AnalysisStatus> {
        match self {
            Self::Active => Some(AnalysisStatus::Active),
            Self::Superseded => Some(AnalysisStatus::Superseded),
            Self::Retracted => Some(AnalysisStatus::Retracted),
            Self::Any => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AnalysisStatus as S;

    #[test]
    fn status_rules() {
        assert_eq!(stored_status(S::Active, false).ok(), Some(S::Active));
        assert_eq!(stored_status(S::Active, true).ok(), Some(S::Superseded));
        assert_eq!(stored_status(S::Retracted, true).ok(), Some(S::Retracted));
        assert!(stored_status(S::Superseded, false).is_err());
    }

    #[test]
    fn merge_keeps_omitted_and_requires_on_create() {
        let now = Utc::now();
        let stored = AnalysisModel {
            id: Uuid::nil(),
            space_id: Uuid::nil(),
            slug: "a".into(),
            title: "T".into(),
            summary: "S".into(),
            body: "B".into(),
            status: S::Retracted,
            supersedes_id: None,
            relevance: AnalysisRelevance::High,
            impact: Impact::Mixed,
            confidence: Confidence::Low,
            tags: Vec::new(),
            keywords: vec!["k".into()],
            created_at: now,
            updated_at: now,
        };
        let parse = |j: &str| serde_json::from_str::<AnalysisInput>(j).expect(j);
        let kept = parse("{}").merge(Some(&stored)).expect("kept");
        assert_eq!((kept.title.as_str(), kept.body.as_str()), ("T", "B"));
        assert_eq!(
            (kept.requested, kept.relevance),
            (S::Retracted, AnalysisRelevance::High)
        );
        assert_eq!(kept.keywords, ["k"]);
        let reset = parse(r#"{"status": null, "summary": null, "keywords": []}"#)
            .merge(Some(&stored))
            .expect("reset");
        assert_eq!((reset.requested, reset.summary.as_str()), (S::Active, ""));
        assert!(reset.keywords.is_empty());
        let superseded = AnalysisModel {
            status: S::Superseded,
            ..stored.clone()
        };
        let again = parse("{}").merge(Some(&superseded)).expect("superseded");
        assert_eq!(again.requested, S::Active, "superseded is the system's");
        assert!(parse(r#"{"impact": null}"#).merge(Some(&stored)).is_err());
        assert!(parse(r#"{"title": "T", "body": "B"}"#).merge(None).is_err());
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

    #[test]
    fn status_filter_defaults_to_active() {
        assert_eq!(
            StatusFilter::default().status(),
            Some(AnalysisStatus::Active)
        );
        assert_eq!(StatusFilter::Any.status(), None);
        let parse = |v: &str| serde_json::from_value::<StatusFilter>(serde_json::json!(v));
        assert_eq!(parse("retracted").ok(), Some(StatusFilter::Retracted));
        assert!(parse("nope").is_err());
    }
}
