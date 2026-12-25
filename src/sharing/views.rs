//! The shared views: what a followed space (`/api/shared/{space}/…`, MCP
//! with `space`) and the public pages show of a publisher. Only results —
//! topics, overview pages, analyses that are not retracted, digests —, never
//! source material, reviews, tags, series (but a digest's frozen markets
//! table) or backlinks; texts made readable outside the publisher
//! (`read::text`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::SpaceRef;
use crate::domain::digests::{DigestAnalysis, DigestPage};
use crate::domain::kinds::{AnalysisRelevance, AnalysisStatus, Confidence, Impact};
use crate::domain::links::CrossLink;
use crate::domain::series::snapshot::SeriesSnapshot;

/// A topic of a shared tree.
#[derive(Clone, Debug, Serialize, ToSchema)]
pub struct SharedTopic {
    pub slug: String,
    /// The parent's slug.
    pub parent: Option<String>,
    pub title: String,
    pub position: i32,
}

/// A publisher's topic tree, flat (by position, then title).
#[derive(Debug, Serialize, ToSchema)]
pub struct SharedTopics {
    pub space: SpaceRef,
    pub items: Vec<SharedTopic>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SharedPageSummary {
    pub slug: String,
    pub title: String,
    /// Markdown, its links made readable here.
    pub summary: String,
    pub position: i32,
    pub updated_at: DateTime<Utc>,
    /// The summary's links to other spaces' records.
    pub cross_links: Vec<CrossLink>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SharedTopicDetail {
    pub space: SpaceRef,
    pub topic: SharedTopic,
    /// Markdown, its links made readable here.
    pub description: String,
    /// Slugs of the direct subtopics.
    pub children: Vec<String>,
    /// Overview pages by position.
    pub pages: Vec<SharedPageSummary>,
    /// Its links to other spaces' records and whether the reader may open them.
    pub cross_links: Vec<CrossLink>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SharedPage {
    pub space: SpaceRef,
    /// The topic's slug and title.
    pub topic: String,
    pub topic_title: String,
    pub slug: String,
    pub title: String,
    pub position: i32,
    pub summary: String,
    pub body: String,
    /// When the current version was written.
    pub updated_at: DateTime<Utc>,
    pub cross_links: Vec<CrossLink>,
}

/// A source an analysis cites (its external URL).
#[derive(Debug, Serialize, ToSchema)]
pub struct SharedSource {
    pub url: String,
    pub domain: String,
    pub title: String,
    pub published_at: Option<DateTime<Utc>>,
}

/// A news item an analysis links, by its original URL.
#[derive(Debug, Serialize, ToSchema)]
pub struct SharedNews {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SharedAnalysis {
    pub space: SpaceRef,
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub body: String,
    /// `active` or `superseded` (a retracted analysis is not shared).
    pub status: AnalysisStatus,
    pub supersedes: Option<String>,
    /// The shared analyses that supersede this one.
    pub superseded_by: Vec<String>,
    pub relevance: AnalysisRelevance,
    pub impact: Impact,
    pub confidence: Confidence,
    pub keywords: Vec<String>,
    /// Topic slugs, alphabetical.
    pub topics: Vec<String>,
    pub sources: Vec<SharedSource>,
    pub news: Vec<SharedNews>,
    pub cross_links: Vec<CrossLink>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A list item: no body, sources or news.
#[derive(Debug, Serialize, ToSchema)]
pub struct SharedAnalysisItem {
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub status: AnalysisStatus,
    pub relevance: AnalysisRelevance,
    pub impact: Impact,
    pub confidence: Confidence,
    pub keywords: Vec<String>,
    pub topics: Vec<String>,
    /// The summary's links to other spaces' records.
    pub cross_links: Vec<CrossLink>,
    pub updated_at: DateTime<Utc>,
}

/// A digest of a publisher (phase 14): its texts made readable, the links to
/// shared records only, the frozen markets table.
#[derive(Debug, Serialize, ToSchema)]
pub struct SharedDigest {
    pub space: SpaceRef,
    pub run: DateTime<Utc>,
    pub title: String,
    pub summary: String,
    pub body: String,
    /// The overview pages it links that exist (no reviews: not shared).
    pub pages: Vec<DigestPage>,
    /// The analyses it links that exist and are not retracted.
    pub analyses: Vec<DigestAnalysis>,
    /// As stored (the snapshot's shape at the write).
    #[schema(value_type = SeriesSnapshot)]
    pub markets: serde_json::Value,
    pub cross_links: Vec<CrossLink>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A list item: no body, links or markets.
#[derive(Debug, Serialize, ToSchema)]
pub struct SharedDigestItem {
    pub run: DateTime<Utc>,
    pub title: String,
    /// Its links made readable here.
    pub summary: String,
    pub cross_links: Vec<CrossLink>,
    pub updated_at: DateTime<Utc>,
}

/// Only these: the own space's filters (`status`, `tag`, …) are rejected
/// (MCP `list_analyses` with `space` fails visibly instead of ignoring them).
#[derive(Debug, Default, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct SharedAnalysesQuery {
    /// Topic slug of the publisher: analyses linked to it or its descendants.
    pub topic: Option<String>,
    /// Full-text query (web search syntax, diacritics-insensitive).
    pub q: Option<String>,
    /// 1–200, default 50.
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}
