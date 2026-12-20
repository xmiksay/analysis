//! What a publisher shares: topics, overview pages and analyses that are not
//! retracted. Every function takes the publisher's space id, which callers
//! get only from a `ReadScope` / a public space (`sharing::scope`).

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use crate::domain::kinds::LinkTo;
use crate::domain::links::Target;
use crate::repo_util::Sql;

/// Which of `targets` (analyses, topics, overview pages) the space shares now:
/// an analysis that is not retracted, a topic, an overview page.
pub async fn visible(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    targets: &[Target],
) -> anyhow::Result<HashSet<Target>> {
    #[derive(FromQueryResult)]
    struct Found {
        kind: LinkTo,
        key: String,
    }
    if targets.is_empty() {
        return Ok(HashSet::new());
    }
    let keys = |kind: LinkTo| -> Vec<String> {
        targets
            .iter()
            .filter(|t| t.kind == kind)
            .map(|t| t.key.clone())
            .collect()
    };
    let (pt, ps): (Vec<String>, Vec<String>) = keys(LinkTo::OverviewPage)
        .iter()
        .filter_map(|k| k.split_once('/'))
        .map(|(t, p)| (t.to_string(), p.to_string()))
        .unzip();
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    let (analyses, topics) = (q.bind(keys(LinkTo::Analysis)), q.bind(keys(LinkTo::Topic)));
    let (pt, ps) = (q.bind(pt), q.bind(ps));
    q.push(&format!(
        "SELECT 'analysis' AS kind, slug AS key FROM analyses WHERE space_id = {s} \
           AND status <> 'retracted' AND slug = ANY({analyses}::text[]) \
         UNION ALL SELECT 'topic', slug FROM topics WHERE space_id = {s} AND slug = ANY({topics}::text[]) \
         UNION ALL SELECT 'overview_page', t.slug || '/' || p.slug \
           FROM pages p JOIN topics t ON t.space_id = p.space_id AND t.id = p.topic_id \
           WHERE p.space_id = {s} AND p.kind = 'page' \
             AND (t.slug, p.slug) IN (SELECT * FROM unnest({pt}::text[], {ps}::text[]))"
    ));
    let found: Vec<Found> = q.all(db).await?;
    Ok(found
        .into_iter()
        .map(|f| Target::new(f.kind, f.key))
        .collect())
}

/// The shared texts (summary and body of the analyses that are not retracted
/// and of the overview pages) that contain `needle`, at most `limit`.
pub async fn texts_containing(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    needle: &str,
    limit: u64,
) -> anyhow::Result<Vec<String>> {
    #[derive(FromQueryResult)]
    struct Row {
        text: String,
    }
    let mut q = Sql::new("");
    let (s, n) = (q.bind(space_id), q.bind(needle));
    q.push(&format!(
        "SELECT a.summary || E'\\n\\n' || a.body AS text FROM analyses a \
           WHERE a.space_id = {s} AND a.status <> 'retracted' \
             AND (strpos(a.body, {n}) > 0 OR strpos(a.summary, {n}) > 0) \
         UNION ALL SELECT p.summary || E'\\n\\n' || p.body FROM pages p \
           WHERE p.space_id = {s} AND p.kind = 'page' \
             AND (strpos(p.body, {n}) > 0 OR strpos(p.summary, {n}) > 0) \
         UNION ALL SELECT t.description FROM topics t \
           WHERE t.space_id = {s} AND strpos(t.description, {n}) > 0"
    ));
    q.paginate(limit, 0);
    let rows: Vec<Row> = q.all(db).await?;
    Ok(rows.into_iter().map(|r| r.text).collect())
}

/// The original URLs of the space's news items `ids`.
pub async fn news_urls(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    ids: &[Uuid],
) -> anyhow::Result<HashMap<Uuid, String>> {
    #[derive(FromQueryResult)]
    struct Row {
        id: Uuid,
        url: String,
    }
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut q = Sql::new("");
    let (s, ids) = (q.bind(space_id), q.bind(ids.to_vec()));
    q.push(&format!(
        "SELECT id, url FROM news WHERE space_id = {s} AND id = ANY({ids}::uuid[])"
    ));
    let rows: Vec<Row> = q.all(db).await?;
    Ok(rows.into_iter().map(|r| (r.id, r.url)).collect())
}

/// One shared record of the sitemap: its path below `/p/{space}` and when it
/// last changed.
#[derive(Debug, FromQueryResult)]
pub struct MapEntry {
    pub path: String,
    pub updated_at: DateTime<Utc>,
}

/// Every shared record of the space (topics, overview pages, analyses that
/// are not retracted), at most `limit`.
pub async fn sitemap(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    limit: u64,
) -> anyhow::Result<Vec<MapEntry>> {
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    q.push(&format!(
        "SELECT '/topics/' || slug AS path, updated_at FROM topics WHERE space_id = {s} \
         UNION ALL SELECT '/topics/' || t.slug || '/overview/' || p.slug, p.version_at \
           FROM pages p JOIN topics t ON t.space_id = p.space_id AND t.id = p.topic_id \
           WHERE p.space_id = {s} AND p.kind = 'page' \
         UNION ALL SELECT '/analyses/' || slug, updated_at FROM analyses \
           WHERE space_id = {s} AND status <> 'retracted' \
         ORDER BY 2 DESC"
    ));
    q.paginate(limit, 0);
    q.all(db).await
}
