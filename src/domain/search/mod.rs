//! Full-text search over analyses, news, overview pages, attachments, digests
//! (stored `tsv` columns, `simple` config over unaccented text) and topics
//! (title and description, indexed on the fly), ranked by `ts_rank`, with
//! `ts_headline` snippets that keep the original diacritics. `spaces` adds the
//! topics, overview pages, analyses (not retracted) and digests of followed
//! spaces.

pub mod repo;
pub mod routes;
pub mod service;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::domain::kinds::{AnalysisRelevance, AnalysisStatus, NewsStatus, SearchKind};

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchQuery {
    /// Web search syntax (`"phrase"`, `or`, `-word`), diacritics-insensitive.
    pub q: Option<String>,
    pub kind: Option<SearchKind>,
    /// Topic slug of the own space, descendants included (attachments have
    /// none: they drop out; so do followed spaces).
    pub topic: Option<String>,
    /// An analysis status (then only analyses), a news status (then only news),
    /// or `any` (default: no filter).
    #[param(inline)]
    pub status: Option<SearchStatus>,
    /// Tag slug (it must exist in the space): every kind of the own space
    /// (followed spaces drop out).
    pub tag: Option<String>,
    /// Minimum analysis relevance (analyses only).
    pub relevance: Option<AnalysisRelevance>,
    /// Analyses, attachments: `updated_at`; news: `published_at` (else `created_at`); pages: current version.
    pub since: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
    /// The spaces searched, comma-separated slugs: the own one and / or
    /// followed ones (their topics, overview pages and analyses that are not
    /// retracted); `*` = the own and every followed space. Default: the own
    /// space only. A slug that is neither: 422 `unknown`.
    pub spaces: Option<String>,
    /// 1–50, default 20.
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

pub const SEARCH_LIMIT_DEFAULT: u64 = 20;
pub const SEARCH_LIMIT_MAX: u64 = 50;

/// The `status` filter of a search: the union of analysis and news statuses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SearchStatus {
    Any,
    Active,
    Superseded,
    Retracted,
    New,
    Triaged,
    Ignored,
    Analyzed,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SearchHit {
    /// The space of the hit (the own one, or a followed one: open it under
    /// `/@{space}/…`).
    pub space: String,
    pub kind: SearchKind,
    /// Analysis / topic slug, news / attachment id, `{topic}/{page}` of an
    /// overview page, or a digest's run (`YYYY-MM-DDTHH:MM:SSZ`).
    pub key: String,
    /// The overview page's topic slug.
    pub topic: Option<String>,
    pub title: String,
    /// Matching fragments, matches in `<b>…</b>` (the text is markdown, not HTML-escaped).
    pub snippet: String,
    pub rank: f32,
    pub updated_at: DateTime<Utc>,
}

/// A status filter, of analyses or of news.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Analysis(AnalysisStatus),
    News(NewsStatus),
}

/// `None` for `any`.
pub fn status(s: SearchStatus) -> Option<Status> {
    use SearchStatus as S;
    Some(match s {
        S::Any => return None,
        S::Active => Status::Analysis(AnalysisStatus::Active),
        S::Superseded => Status::Analysis(AnalysisStatus::Superseded),
        S::Retracted => Status::Analysis(AnalysisStatus::Retracted),
        S::New => Status::News(NewsStatus::New),
        S::Triaged => Status::News(NewsStatus::Triaged),
        S::Ignored => Status::News(NewsStatus::Ignored),
        S::Analyzed => Status::News(NewsStatus::Analyzed),
    })
}

/// The kinds a query can match: a filter that exists for one kind only
/// (relevance, a status) rules out the others; attachments and digests have
/// no topic.
/// Topics match their title and description.
pub fn kinds(
    kind: Option<SearchKind>,
    status: Option<Status>,
    analysis_only: bool,
    topic: bool,
) -> Vec<SearchKind> {
    let all = [
        SearchKind::Analysis,
        SearchKind::News,
        SearchKind::Overview,
        SearchKind::Attachment,
        SearchKind::Topic,
        SearchKind::Digest,
    ];
    all.into_iter()
        .filter(|k| kind.is_none_or(|want| want == *k))
        .filter(|k| !analysis_only || *k == SearchKind::Analysis)
        .filter(|k| !topic || !matches!(k, SearchKind::Attachment | SearchKind::Digest))
        .filter(|k| match status {
            None => true,
            Some(Status::Analysis(_)) => *k == SearchKind::Analysis,
            Some(Status::News(_)) => *k == SearchKind::News,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use SearchKind as K;

    #[test]
    fn filters_narrow_the_kinds() {
        let all = [
            K::Analysis,
            K::News,
            K::Overview,
            K::Attachment,
            K::Topic,
            K::Digest,
        ];
        assert_eq!(kinds(None, None, false, false), all);
        assert_eq!(kinds(Some(K::News), None, false, false), [K::News]);
        assert_eq!(kinds(Some(K::Digest), None, false, true), []);
        assert_eq!(kinds(None, None, true, false), [K::Analysis]);
        assert_eq!(kinds(Some(K::News), None, true, false), []);
        let ignored = status(SearchStatus::Ignored);
        assert_eq!(kinds(None, ignored, false, false), [K::News]);
        let retracted = status(SearchStatus::Retracted);
        assert_eq!(kinds(None, retracted, false, false), [K::Analysis]);
        let any = status(SearchStatus::Any);
        assert_eq!(kinds(None, any, false, false), all);
        assert_eq!(
            kinds(None, None, false, true),
            [K::Analysis, K::News, K::Overview, K::Topic]
        );
        assert_eq!(kinds(Some(K::Attachment), None, false, true), []);
    }
}
