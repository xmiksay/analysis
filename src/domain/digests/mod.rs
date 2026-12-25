//! Run digests (phase 14 A): what one routine run changed, keyed by `run` (the
//! run's start, whole seconds) per space. A merge upsert; no versions; kept
//! until an editor deletes it. Structured links to the overview pages /
//! reviews it refreshed (each with the page version written), the analyses and
//! the series, stored with the body's own record links in `links` (so they
//! count as backlinks of their targets). Every write freezes the snapshot of
//! the space's pinned series (`markets`) as it is then.

pub mod input;
pub mod repo;
pub mod routes;
pub mod service;

use chrono::{DateTime, Datelike, Timelike, Utc};
use sea_orm::FromQueryResult;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::domain::kinds::{AnalysisStatus, PageKind};
use crate::domain::links::LinkInfo;
use crate::domain::series::snapshot::SeriesSnapshot;

pub use input::{DigestInput, DigestPageInput};

/// Characters of a summary.
pub const SUMMARY_MAX: usize = 300;
/// Structured links of one digest.
pub const PAGES_MAX: usize = 100;
pub const ANALYSES_MAX: usize = 200;
pub const SERIES_MAX: usize = 200;

/// A run as written in a path or a link: RFC 3339 with any offset, in UTC, a
/// fraction of a second cut off; years 1970–9999 (`None`: not a run).
pub fn parse_run(raw: &str) -> Option<DateTime<Utc>> {
    let t = DateTime::parse_from_rfc3339(raw.trim())
        .ok()?
        .with_timezone(&Utc)
        .with_nanosecond(0)?;
    (1970..=9999).contains(&t.year()).then_some(t)
}

/// The key of a run (its path segment, link key and search key):
/// `YYYY-MM-DDTHH:MM:SSZ`, as `repo_util::run_key` writes it in SQL.
pub fn run_key(run: DateTime<Utc>) -> String {
    run.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// A page reference as stored (`digests.pages`): the topic, the overview
/// page's slug (`None`: the topic's review) and the version written.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredPage {
    pub topic: String,
    pub page: Option<String>,
    pub version_id: Uuid,
}

impl StoredPage {
    pub fn kind(&self) -> PageKind {
        match self.page {
            Some(_) => PageKind::Page,
            None => PageKind::Review,
        }
    }
}

/// An overview page or review the digest links, with the version it names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct DigestPage {
    /// The topic's slug.
    pub topic: String,
    pub kind: PageKind,
    /// The overview page's slug (`null`: the topic's review).
    pub page: Option<String>,
    /// The page's title (a review: its topic's); `null` when the page is gone.
    pub title: Option<String>,
    /// The version written in the run.
    pub version_id: Uuid,
    /// When that version was written; `null` when it is gone (with its page).
    pub version_at: Option<DateTime<Utc>>,
    /// It is still the page's current version.
    pub current: bool,
}

/// An analysis the digest links.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct DigestAnalysis {
    pub slug: String,
    /// `null` when the analysis is gone.
    pub title: Option<String>,
    pub status: Option<AnalysisStatus>,
}

/// A series the digest links.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct DigestSeries {
    pub slug: String,
    /// `null` when the series is gone.
    pub name: Option<String>,
}

/// A digest with its links resolved now and its frozen markets table.
#[derive(Debug, Serialize, ToSchema)]
pub struct DigestView {
    /// The run's start (whole seconds, UTC): the key.
    pub run: DateTime<Utc>,
    pub title: String,
    pub summary: String,
    /// Markdown (record links, ```` ```chart ```` blocks).
    pub body: String,
    /// In the order written.
    pub pages: Vec<DigestPage>,
    pub analyses: Vec<DigestAnalysis>,
    pub series: Vec<DigestSeries>,
    /// The pinned series as they stood at the last write (the snapshot's
    /// shape then); never recomputed, passed through as stored.
    #[schema(value_type = SeriesSnapshot)]
    pub markets: serde_json::Value,
    #[serde(flatten)]
    pub links: LinkInfo,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A list item: no body, links or markets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema, FromQueryResult)]
pub struct DigestSummary {
    pub run: DateTime<Utc>,
    pub title: String,
    pub summary: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// `GET /api/digests` (and a followed space's).
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DigestsQuery {
    /// `run` ≥ from (RFC 3339).
    pub from: Option<DateTime<Utc>>,
    /// `run` ≤ to (RFC 3339).
    pub to: Option<DateTime<Utc>>,
    /// 1–200, default 50.
    pub limit: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_parse_to_whole_utc_seconds() {
        let r = parse_run("2026-12-25T07:30:15.987+01:00").expect("run");
        assert_eq!(run_key(r), "2026-12-25T06:30:15Z");
        assert_eq!(parse_run(" 2026-12-25T06:30:15Z "), Some(r));
        assert_eq!(parse_run("2026-12-25t06:30:15z"), Some(r));
        assert_eq!(parse_run("2026-12-25 07:30:15+01:00"), Some(r));
        for bad in ["", "2026-12-25", "now", "1969-12-31T23:59:59Z", "x/y"] {
            assert_eq!(parse_run(bad), None, "{bad}");
        }
        // The key is what chrono's serde writes for a whole second.
        let json = serde_json::to_value(r).expect("json");
        assert_eq!(json, serde_json::json!(run_key(r)));
    }

    #[test]
    fn stored_pages_know_their_kind() {
        let p = StoredPage {
            topic: "t".into(),
            page: None,
            version_id: Uuid::nil(),
        };
        assert_eq!(p.kind(), PageKind::Review);
        let json = serde_json::to_value(&p).expect("json");
        assert_eq!(json["page"], serde_json::Value::Null);
        let back: StoredPage = serde_json::from_value(json).expect("back");
        assert_eq!(back, p);
    }
}
