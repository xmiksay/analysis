//! The search query: one `UNION ALL` of the kinds asked for, ranked, paged,
//! with snippets for the page of hits only.

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use super::{SearchHit, Status};
use crate::domain::analyses::repo::{RELEVANCE_RANK, relevance_rank};
use crate::domain::kinds::{AnalysisRelevance, SearchKind};
use crate::repo_util::{Sql, subtree};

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

/// A search, resolved: the text, the kinds that can match, and the filters
/// (the topic's id, an existing tag's slug).
#[derive(Debug)]
pub struct Query<'a> {
    pub text: &'a str,
    pub kinds: Vec<SearchKind>,
    pub status: Option<Status>,
    pub topic: Option<Uuid>,
    pub tag: Option<String>,
    pub relevance: Option<AnalysisRelevance>,
    pub since: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
}

/// One page of hits, best first, and the number of all hits (0 when `offset`
/// is past the end).
pub async fn search(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    f: Query<'_>,
    limit: u64,
    offset: u64,
) -> anyhow::Result<(Vec<SearchHit>, u64)> {
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    let tsq = format!(
        "websearch_to_tsquery('simple', fts_unaccent({}))",
        q.bind(f.text)
    );
    let sub = f.topic.map(|id| subtree(&s, &q.bind(id)));
    let tag = f.tag.map(|t| q.bind(t));
    let st = f.status;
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
    for kind in f.kinds {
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
                    c += &format!(" AND {RELEVANCE_RANK} >= {}", q.bind(relevance_rank(min)));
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
            SearchKind::Attachment => {
                let mut c = range(&mut q, "f.updated_at");
                c += &tagged("f.tags");
                format!(
                    "SELECT 'attachment' AS kind, f.id::text AS key, NULL::text AS topic, \
                     f.title, ts_rank(f.tsv, {tsq}) AS rank, f.updated_at, f.id AS doc_id \
                     FROM attachments f WHERE f.space_id = {s} AND f.tsv @@ {tsq}{c}"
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
        return Ok((Vec::new(), 0));
    }
    let (l, o) = (
        q.bind(i64::try_from(limit).unwrap_or(i64::MAX)),
        q.bind(i64::try_from(offset).unwrap_or(i64::MAX)),
    );
    // Snippets only for the page of hits: ts_headline re-parses the whole text. An analysis's
    // keywords lead its text, so a keyword-only hit still gets a highlighted snippet.
    q.push(&format!(
        "SELECT h.kind, h.key, h.topic, h.title, h.rank, h.updated_at, h.total, \
         ts_headline('fts_headline', CASE h.kind \
            WHEN 'analysis' THEN (SELECT array_to_string(a.keywords, ', ') || E'\\n\\n' || a.summary \
                || E'\\n\\n' || a.body FROM analyses a WHERE a.id = h.doc_id) \
            WHEN 'news' THEN (SELECT n.summary || E'\\n\\n' || coalesce(left(n.article_markdown, 200000), '') \
                FROM news n WHERE n.id = h.doc_id) \
            WHEN 'attachment' THEN (SELECT f.description || E'\\n\\n' \
                || coalesce(left(f.markdown, 200000), '') FROM attachments f WHERE f.id = h.doc_id) \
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
    Ok((rows.into_iter().map(SearchHit::from).collect(), total))
}
