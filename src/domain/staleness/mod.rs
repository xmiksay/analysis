//! Staleness of overview pages and reviews, and the agent's work queue.
//!
//! A page / review is stale when an `active` analysis linked to its topic or
//! any descendant was updated after the current version was written; a topic
//! without a review is stale as soon as such an analysis exists. One SQL query
//! counts those analyses (`newer_analyses`) for every page and review of a
//! space, or of one topic: a join + `GROUP BY` (hash join on the topic), not a
//! count per page, so the work queue stays linear in pages + analyses.

pub mod repo;
pub mod routes;
pub mod service;

use serde::Serialize;
use utoipa::ToSchema;

use crate::domain::kinds::PageKind;
use crate::domain::series::connector::FailedSeries;

pub fn is_stale(newer_analyses: i64) -> bool {
    newer_analyses > 0
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StaleItem {
    pub topic: String,
    pub kind: PageKind,
    /// The overview page's slug (`null` for the review).
    pub page: Option<String>,
    /// `false` for a review that was never written.
    pub exists: bool,
    pub newer_analyses: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WorkQueue {
    /// Stale overview pages and reviews, by topic slug.
    pub stale: Vec<StaleItem>,
    /// News waiting for triage (status `new`).
    pub new_news: u64,
    /// Series whose last connector sync failed, by slug.
    pub failed_series: Vec<FailedSeries>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_when_a_newer_active_analysis_exists() {
        assert!(!is_stale(0));
        assert!(is_stale(1));
    }
}
