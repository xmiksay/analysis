//! The search query: one `UNION ALL` of the kinds asked for (a part each),
//! ranked, paged, with snippets for the page of hits only. Raw SQL through
//! [`Sql`]: SeaORM cannot express a `UNION ALL` of full-text parts ranked and
//! highlighted (`ts_rank`, `ts_headline`) over the union.

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use super::{SearchHit, Status};
use crate::domain::analyses::repo::{RELEVANCE_RANK, relevance_rank};
use crate::domain::kinds::{AnalysisRelevance, SearchKind};
use crate::repo_util::{Sql, run_key, subtree};

#[derive(Debug, FromQueryResult)]
struct Row {
    space_id: Uuid,
    kind: SearchKind,
    key: String,
    topic: Option<String>,
    title: String,
    snippet: String,
    rank: f32,
    updated_at: DateTime<Utc>,
    total: i64,
}

impl Row {
    fn hit(self, space: String) -> SearchHit {
        SearchHit {
            space,
            kind: self.kind,
            key: self.key,
            topic: self.topic,
            title: self.title,
            snippet: self.snippet,
            rank: self.rank,
            updated_at: self.updated_at,
        }
    }
}

/// The spaces a search covers: the own one (all kinds), and followed ones
/// (their topics, overview pages, analyses that are not retracted and digests).
#[derive(Debug)]
pub struct Spaces {
    pub own: Option<Uuid>,
    pub shared: Vec<Uuid>,
}

/// A topic's full-text document: title A, description B.
const TOPIC_DOC: &str = "(fts_doc(t.title, 'A') || fts_doc(t.description, 'B'))";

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

/// The shared pieces of one search's parts: the placeholders of the spaces,
/// the query and the filters already bound, and the filters still to bind.
struct Parts<'a> {
    /// The own space (a nil id matches no row when it is not searched).
    s: String,
    /// The own and the followed spaces: `ANY($n::uuid[])`.
    all: String,
    tsq: String,
    /// The topic filter's subtree (`(WITH RECURSIVE …)`).
    sub: Option<String>,
    tag: Option<String>,
    f: &'a Query<'a>,
}

impl Parts<'_> {
    /// ` AND col @> ARRAY[tag]` when a tag is filtered on.
    fn tagged(&self, col: &str) -> String {
        self.tag
            .as_ref()
            .map_or_else(String::new, |t| format!(" AND {col} @> ARRAY[{t}]::text[]"))
    }

    /// The `since` / `until` bounds on `col`.
    fn range(&self, q: &mut Sql, col: &str) -> String {
        let mut c = String::new();
        if let Some(since) = self.f.since {
            c += &format!(" AND {col} >= {}", q.bind(since));
        }
        if let Some(until) = self.f.until {
            c += &format!(" AND {col} <= {}", q.bind(until));
        }
        c
    }

    /// The `SELECT` of `kind`; `None` when no hit of it can match (news and
    /// attachments are not shared, digests have no tags).
    fn part(&self, q: &mut Sql, kind: SearchKind, own_only: bool) -> Option<String> {
        match kind {
            SearchKind::Analysis => Some(self.analysis(q)),
            SearchKind::News if !own_only => None,
            SearchKind::News => Some(self.news(q)),
            SearchKind::Attachment if !own_only => None,
            SearchKind::Attachment => Some(self.attachment(q)),
            SearchKind::Overview => Some(self.overview(q)),
            // No tags: a tag filter rules them out (a topic one in `kinds`).
            SearchKind::Digest if self.tag.is_some() => None,
            SearchKind::Digest => Some(self.digest(q)),
            SearchKind::Topic => Some(self.topic(q)),
        }
    }

    fn analysis(&self, q: &mut Sql) -> String {
        let Self { s, all, tsq, .. } = self;
        let mut c = self.range(q, "a.updated_at");
        if let Some(Status::Analysis(v)) = self.f.status {
            c += &format!(" AND a.status = {}", q.bind(v));
        }
        if let Some(sub) = &self.sub {
            c += &format!(
                " AND EXISTS (SELECT 1 FROM analysis_topics l WHERE l.space_id = {s} \
                 AND l.analysis_id = a.id AND l.topic_id IN {sub})"
            );
        }
        c += &self.tagged("a.tags");
        if let Some(min) = self.f.relevance {
            c += &format!(" AND {RELEVANCE_RANK} >= {}", q.bind(relevance_rank(min)));
        }
        format!(
            "SELECT a.space_id, 'analysis' AS kind, a.slug AS key, NULL::text AS topic, \
             a.title, ts_rank(a.tsv, {tsq}) AS rank, a.updated_at, a.id AS doc_id \
             FROM analyses a WHERE a.space_id = {all} AND a.tsv @@ {tsq} \
             AND (a.space_id = {s} OR a.status <> 'retracted'){c}"
        )
    }

    fn news(&self, q: &mut Sql) -> String {
        let Self { s, tsq, .. } = self;
        let mut c = self.range(q, "coalesce(n.published_at, n.created_at)");
        c += &self.tagged("n.tags");
        if let Some(Status::News(v)) = self.f.status {
            c += &format!(" AND n.status = {}", q.bind(v));
        }
        if let Some(sub) = &self.sub {
            c += &format!(
                " AND EXISTS (SELECT 1 FROM news_topics l WHERE l.space_id = {s} \
                 AND l.news_id = n.id AND l.topic_id IN {sub})"
            );
        }
        format!(
            "SELECT n.space_id, 'news' AS kind, n.id::text AS key, NULL::text AS topic, n.title, \
             ts_rank(n.tsv, {tsq}) AS rank, \
             coalesce(n.published_at, n.created_at) AS updated_at, n.id AS doc_id \
             FROM news n WHERE n.space_id = {s} AND n.tsv @@ {tsq}{c}"
        )
    }

    fn attachment(&self, q: &mut Sql) -> String {
        let Self { s, tsq, .. } = self;
        let mut c = self.range(q, "f.updated_at");
        c += &self.tagged("f.tags");
        format!(
            "SELECT f.space_id, 'attachment' AS kind, f.id::text AS key, NULL::text AS topic, \
             f.title, ts_rank(f.tsv, {tsq}) AS rank, f.updated_at, f.id AS doc_id \
             FROM attachments f WHERE f.space_id = {s} AND f.tsv @@ {tsq}{c}"
        )
    }

    fn overview(&self, q: &mut Sql) -> String {
        let Self { all, tsq, .. } = self;
        let mut c = self.range(q, "p.version_at");
        c += &self.tagged("p.tags");
        if let Some(sub) = &self.sub {
            c += &format!(" AND p.topic_id IN {sub}");
        }
        format!(
            "SELECT p.space_id, 'overview' AS kind, t.slug || '/' || p.slug AS key, \
             t.slug AS topic, p.title, ts_rank(p.tsv, {tsq}) AS rank, \
             p.version_at AS updated_at, p.id AS doc_id \
             FROM pages p JOIN topics t ON t.id = p.topic_id \
             WHERE p.space_id = {all} AND p.kind = 'page' AND p.tsv @@ {tsq}{c}"
        )
    }

    fn digest(&self, q: &mut Sql) -> String {
        let Self { all, tsq, .. } = self;
        let c = self.range(q, "d.run");
        let key = run_key("d.run");
        format!(
            "SELECT d.space_id, 'digest' AS kind, {key} AS key, NULL::text AS topic, \
             d.title, ts_rank(d.tsv, {tsq}) AS rank, d.updated_at, d.id AS doc_id \
             FROM digests d WHERE d.space_id = {all} AND d.tsv @@ {tsq}{c}"
        )
    }

    fn topic(&self, q: &mut Sql) -> String {
        let Self { all, tsq, .. } = self;
        let mut c = self.range(q, "t.updated_at");
        c += &self.tagged("t.tags");
        if let Some(sub) = &self.sub {
            c += &format!(" AND t.id IN {sub}");
        }
        // Topics are few: their document is built on the fly.
        format!(
            "SELECT t.space_id, 'topic' AS kind, t.slug AS key, NULL::text AS topic, \
             t.title, ts_rank({TOPIC_DOC}, {tsq}) AS rank, t.updated_at, t.id AS doc_id \
             FROM topics t WHERE t.space_id = {all} AND {TOPIC_DOC} @@ {tsq}{c}"
        )
    }
}

/// One page of hits, best first, with their space id, and the number of all
/// hits (0 when `offset` is past the end).
pub async fn search(
    db: &impl ConnectionTrait,
    spaces: &Spaces,
    f: Query<'_>,
    limit: u64,
    offset: u64,
) -> anyhow::Result<(Vec<(Uuid, SearchHit)>, u64)> {
    let mut q = Sql::new("");
    let s = q.bind(spaces.own.unwrap_or_default());
    let mut ids: Vec<Uuid> = spaces.own.into_iter().collect();
    ids.extend(&spaces.shared);
    let all = format!("ANY({}::uuid[])", q.bind(ids));
    let own_only = spaces.own.is_some();
    let tsq = format!(
        "websearch_to_tsquery('simple', fts_unaccent({}))",
        q.bind(f.text)
    );
    let sub = f.topic.map(|id| subtree(&s, &q.bind(id)));
    let tag = f.tag.as_deref().map(|t| q.bind(t));
    let p = Parts {
        s,
        all,
        tsq,
        sub,
        tag,
        f: &f,
    };
    let parts: Vec<String> = f
        .kinds
        .iter()
        .filter_map(|&kind| p.part(&mut q, kind, own_only))
        .collect();
    let tsq = p.tsq;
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
        "SELECT h.space_id, h.kind, h.key, h.topic, h.title, h.rank, h.updated_at, h.total, \
         ts_headline('fts_headline', CASE h.kind \
            WHEN 'analysis' THEN (SELECT array_to_string(a.keywords, ', ') || E'\\n\\n' || a.summary \
                || E'\\n\\n' || a.body FROM analyses a WHERE a.id = h.doc_id) \
            WHEN 'news' THEN (SELECT n.summary || E'\\n\\n' || coalesce(left(n.article_markdown, 200000), '') \
                FROM news n WHERE n.id = h.doc_id) \
            WHEN 'attachment' THEN (SELECT f.description || E'\\n\\n' \
                || coalesce(left(f.markdown, 200000), '') FROM attachments f WHERE f.id = h.doc_id) \
            WHEN 'topic' THEN (SELECT t.description FROM topics t WHERE t.id = h.doc_id) \
            WHEN 'digest' THEN (SELECT d.summary || E'\\n\\n' || d.body \
                FROM digests d WHERE d.id = h.doc_id) \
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
    Ok((
        rows.into_iter()
            .map(|r| (r.space_id, r.hit(String::new())))
            .collect(),
        total,
    ))
}
