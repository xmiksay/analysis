//! Full-text search over analyses, news and overview pages (stored `tsv`
//! columns, `simple` config over unaccented text), ranked by `ts_rank`, with
//! `ts_headline` snippets that keep the original diacritics.

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, FromQueryResult};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::app::AppState;
use crate::domain::analyses::read::RELEVANCE_RANK;
use crate::domain::kinds::{AnalysisRelevance, AnalysisStatus, NewsStatus, SearchKind};
use crate::domain::sql::{self, Page, Paged, Sql};
use crate::domain::{tags, topics};
use crate::error::{AppError, ErrorBody};
use crate::extract::Params;
use crate::space::scope::Viewer;

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchQuery {
    /// Web search syntax (`"phrase"`, `or`, `-word`), diacritics-insensitive.
    pub q: Option<String>,
    pub kind: Option<SearchKind>,
    /// Topic slug, descendants included.
    pub topic: Option<String>,
    /// An analysis status (then only analyses), a news status (then only news),
    /// or `any` (default: no filter).
    #[param(inline)]
    pub status: Option<SearchStatus>,
    /// Tag slug (it must exist in the space): every kind.
    pub tag: Option<String>,
    /// Minimum analysis relevance (analyses only).
    pub relevance: Option<AnalysisRelevance>,
    /// Analyses: `updated_at`; news: `published_at` (else `created_at`); pages: current version.
    pub since: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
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
    pub kind: SearchKind,
    /// Analysis slug, news id, or `{topic}/{page}` of an overview page.
    pub key: String,
    /// The overview page's topic slug.
    pub topic: Option<String>,
    pub title: String,
    /// Matching fragments, matches in `<b>…</b>` (the text is markdown, not HTML-escaped).
    pub snippet: String,
    pub rank: f32,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, FromQueryResult)]
struct Row {
    kind: SearchKind,
    key: String,
    topic: Option<String>,
    title: String,
    snippet: String,
    rank: f32,
    updated_at: DateTime<Utc>,
    total: i64,
}

impl From<Row> for SearchHit {
    fn from(r: Row) -> Self {
        Self {
            kind: r.kind,
            key: r.key,
            topic: r.topic,
            title: r.title,
            snippet: r.snippet,
            rank: r.rank,
            updated_at: r.updated_at,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Analysis(AnalysisStatus),
    News(NewsStatus),
}

/// `None` for `any`.
fn status(s: SearchStatus) -> Option<Status> {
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
/// (relevance, a status) rules out the others.
fn kinds(kind: Option<SearchKind>, status: Option<Status>, analysis_only: bool) -> Vec<SearchKind> {
    let all = [SearchKind::Analysis, SearchKind::News, SearchKind::Overview];
    all.into_iter()
        .filter(|k| kind.is_none_or(|want| want == *k))
        .filter(|k| !analysis_only || *k == SearchKind::Analysis)
        .filter(|k| match status {
            None => true,
            Some(Status::Analysis(_)) => *k == SearchKind::Analysis,
            Some(Status::News(_)) => *k == SearchKind::News,
        })
        .collect()
}

pub async fn search(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    f: &SearchQuery,
) -> Result<Paged<SearchHit>, AppError> {
    let page = Page::bounded(f.limit, f.offset, SEARCH_LIMIT_DEFAULT, SEARCH_LIMIT_MAX)?;
    let text =
        f.q.as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| AppError::field("q", "required"))?;
    let st = f.status.and_then(status);
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    let tsq = format!(
        "websearch_to_tsquery('simple', fts_unaccent({}))",
        q.bind(text)
    );
    let sub = match &f.topic {
        Some(slug) => {
            let t = topics::by_slugs(db, space_id, "topic", std::slice::from_ref(slug)).await?;
            Some(sql::subtree(&s, &q.bind(t.first().map(|t| t.id))))
        }
        None => None,
    };
    let tag = match &f.tag {
        Some(raw) => Some(q.bind(tags::filter(db, space_id, raw).await?)),
        None => None,
    };
    let tagged = |col: &str| {
        tag.as_ref()
            .map_or_else(String::new, |t| format!(" AND {col} @> ARRAY[{t}]::text[]"))
    };
    let range = |q: &mut Sql, col: &str| {
        let mut c = String::new();
        if let Some(since) = f.since {
            c += &format!(" AND {col} >= {}", q.bind(since));
        }
        if let Some(until) = f.until {
            c += &format!(" AND {col} <= {}", q.bind(until));
        }
        c
    };
    let mut parts = Vec::new();
    for kind in kinds(f.kind, st, f.relevance.is_some()) {
        let part = match kind {
            SearchKind::Analysis => {
                let mut c = range(&mut q, "a.updated_at");
                if let Some(Status::Analysis(v)) = st {
                    c += &format!(" AND a.status = {}", q.bind(v));
                }
                if let Some(sub) = &sub {
                    c += &format!(
                        " AND EXISTS (SELECT 1 FROM analysis_topics l WHERE l.space_id = {s} \
                         AND l.analysis_id = a.id AND l.topic_id IN {sub})"
                    );
                }
                c += &tagged("a.tags");
                if let Some(min) = f.relevance {
                    c += &format!(" AND {RELEVANCE_RANK} >= {}", q.bind(min as i32 + 1));
                }
                format!(
                    "SELECT 'analysis' AS kind, a.slug AS key, NULL::text AS topic, a.title, \
                     ts_rank(a.tsv, {tsq}) AS rank, a.updated_at, a.id AS doc_id \
                     FROM analyses a WHERE a.space_id = {s} AND a.tsv @@ {tsq}{c}"
                )
            }
            SearchKind::News => {
                let mut c = range(&mut q, "coalesce(n.published_at, n.created_at)");
                c += &tagged("n.tags");
                if let Some(Status::News(v)) = st {
                    c += &format!(" AND n.status = {}", q.bind(v));
                }
                if let Some(sub) = &sub {
                    c += &format!(
                        " AND EXISTS (SELECT 1 FROM news_topics l WHERE l.space_id = {s} \
                         AND l.news_id = n.id AND l.topic_id IN {sub})"
                    );
                }
                format!(
                    "SELECT 'news' AS kind, n.id::text AS key, NULL::text AS topic, n.title, \
                     ts_rank(n.tsv, {tsq}) AS rank, \
                     coalesce(n.published_at, n.created_at) AS updated_at, n.id AS doc_id \
                     FROM news n WHERE n.space_id = {s} AND n.tsv @@ {tsq}{c}"
                )
            }
            SearchKind::Overview => {
                let mut c = range(&mut q, "p.version_at");
                c += &tagged("p.tags");
                if let Some(sub) = &sub {
                    c += &format!(" AND p.topic_id IN {sub}");
                }
                format!(
                    "SELECT 'overview' AS kind, t.slug || '/' || p.slug AS key, t.slug AS topic, \
                     p.title, ts_rank(p.tsv, {tsq}) AS rank, p.version_at AS updated_at, \
                     p.id AS doc_id \
                     FROM pages p JOIN topics t ON t.id = p.topic_id \
                     WHERE p.space_id = {s} AND p.kind = 'page' AND p.tsv @@ {tsq}{c}"
                )
            }
        };
        parts.push(part);
    }
    if parts.is_empty() {
        return Ok(Paged {
            items: Vec::new(),
            total: 0,
        });
    }
    let (l, o) = (
        q.bind(i64::try_from(page.limit).unwrap_or(i64::MAX)),
        q.bind(i64::try_from(page.offset).unwrap_or(i64::MAX)),
    );
    // Snippets only for the page of hits: ts_headline re-parses the whole text.
    q.push(&format!(
        "SELECT h.kind, h.key, h.topic, h.title, h.rank, h.updated_at, h.total, \
         ts_headline('fts_headline', CASE h.kind \
            WHEN 'analysis' THEN (SELECT a.summary || E'\\n\\n' || a.body FROM analyses a WHERE a.id = h.doc_id) \
            WHEN 'news' THEN (SELECT n.summary || E'\\n\\n' || coalesce(left(n.article_markdown, 200000), '') \
                FROM news n WHERE n.id = h.doc_id) \
            ELSE (SELECT p.summary || E'\\n\\n' || p.body FROM pages p WHERE p.id = h.doc_id) END, \
            {tsq}, 'MaxFragments=2, MaxWords=30, MinWords=10') AS snippet \
         FROM (SELECT u.*, count(*) OVER () AS total FROM ({}) u \
            ORDER BY u.rank DESC, u.updated_at DESC LIMIT {l} OFFSET {o}) h \
         ORDER BY h.rank DESC, h.updated_at DESC",
        parts.join(" UNION ALL ")
    ));
    let rows: Vec<Row> = q.all(db).await?;
    let total = rows
        .first()
        .map_or(0, |r| u64::try_from(r.total).unwrap_or(0));
    Ok(Paged {
        items: rows.into_iter().map(SearchHit::from).collect(),
        total,
    })
}

#[utoipa::path(
    operation_id = "search",
    get, path = "/api/search", tag = "search", params(SearchQuery),
    responses(
        (status = 200, description = "Ranked hits of every kind (viewer+); `total` counts all \
            hits (0 when `offset` is past the end)", body = Paged<SearchHit>),
        (status = 422, description = "`validation` (`q` = `required`, `limit` (1–50), \
            `topic` / `tag` = `unknown`)", body = ErrorBody),
    )
)]
pub async fn get_search(
    State(state): State<AppState>,
    scope: Viewer,
    Params(f): Params<SearchQuery>,
) -> Result<Json<Paged<SearchHit>>, AppError> {
    Ok(Json(search(&state.db, scope.space_id, &f).await?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use SearchKind as K;

    #[test]
    fn filters_narrow_the_kinds() {
        assert_eq!(
            kinds(None, None, false),
            [K::Analysis, K::News, K::Overview]
        );
        assert_eq!(kinds(Some(K::News), None, false), [K::News]);
        assert_eq!(kinds(None, None, true), [K::Analysis]);
        assert_eq!(kinds(Some(K::News), None, true), []);
        let ignored = status(SearchStatus::Ignored);
        assert_eq!(kinds(None, ignored, false), [K::News]);
        let retracted = status(SearchStatus::Retracted);
        assert_eq!(kinds(None, retracted, false), [K::Analysis]);
        let any = status(SearchStatus::Any);
        assert_eq!(kinds(None, any, false), [K::Analysis, K::News, K::Overview]);
    }
}
