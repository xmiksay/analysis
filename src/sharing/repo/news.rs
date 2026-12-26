//! The news a publisher shares (phase 15): only while its `share_news` is on,
//! only items `triaged` or `analyzed`, only their metadata (never the
//! article, its attachment, the feed or the tags). Every function takes the
//! publisher's space id, which callers get only from `sharing::scope`.

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use crate::domain::kinds::NewsStatus;
use crate::repo_util::{Sql, subtree};

/// A shared item: its topics (slug order) and the analyses that link it and
/// are not retracted (slug order), as parallel slug / title arrays.
#[derive(Debug, FromQueryResult)]
pub struct SharedNewsRow {
    pub id: Uuid,
    pub url: String,
    pub domain: String,
    pub title: String,
    pub summary: String,
    pub published_at: Option<DateTime<Utc>>,
    pub status: NewsStatus,
    pub created_at: DateTime<Utc>,
    pub topic_slugs: Vec<String>,
    pub topic_titles: Vec<String>,
    pub analysis_slugs: Vec<String>,
    pub analysis_titles: Vec<String>,
}

/// The list filters, resolved (the topic's id).
#[derive(Debug, Default)]
pub struct Filter<'a> {
    pub topic: Option<Uuid>,
    pub text: Option<&'a str>,
    pub since: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
}

/// The shared items of space `{s}` (a bound parameter): the switch and the
/// statuses.
fn shared(s: &str) -> String {
    format!(
        "n.space_id = {s} AND n.status IN ('triaged', 'analyzed') \
         AND EXISTS (SELECT 1 FROM spaces sp WHERE sp.id = {s} AND sp.share_news)"
    )
}

fn select(s: &str, cond: &str) -> String {
    let topics = |col: &str| {
        format!(
            "ARRAY(SELECT t.{col} FROM news_topics l JOIN topics t ON t.id = l.topic_id \
             WHERE l.space_id = {s} AND l.news_id = n.id ORDER BY t.slug)"
        )
    };
    let analyses = |col: &str| {
        format!(
            "ARRAY(SELECT a.{col} FROM analysis_news l JOIN analyses a ON a.id = l.analysis_id \
             WHERE l.space_id = {s} AND l.news_id = n.id AND a.status <> 'retracted' \
             ORDER BY a.slug)"
        )
    };
    format!(
        "SELECT n.id, n.url, n.domain, n.title, n.summary, n.published_at, n.status, \
         n.created_at, {} AS topic_slugs, {} AS topic_titles, {} AS analysis_slugs, \
         {} AS analysis_titles FROM news n WHERE {cond}",
        topics("slug"),
        topics("title"),
        analyses("slug"),
        analyses("title"),
    )
}

/// One page of the shared items, newest published (else created) first,
/// and their number.
pub async fn list(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    f: Filter<'_>,
    limit: u64,
    offset: u64,
) -> anyhow::Result<(Vec<SharedNewsRow>, u64)> {
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    let mut cond = shared(&s);
    if let Some(topic) = f.topic {
        let id = q.bind(topic);
        cond += &format!(
            " AND EXISTS (SELECT 1 FROM news_topics l WHERE l.space_id = {s} AND l.news_id = n.id \
             AND l.topic_id IN {})",
            subtree(&s, &id)
        );
    }
    if let Some(since) = f.since {
        let v = q.bind(since);
        cond += &format!(" AND coalesce(n.published_at, n.created_at) >= {v}");
    }
    if let Some(until) = f.until {
        let v = q.bind(until);
        cond += &format!(" AND coalesce(n.published_at, n.created_at) <= {v}");
    }
    if let Some(text) = f.text {
        let v = q.bind(text);
        cond += &format!(" AND n.tsv @@ websearch_to_tsquery('simple', fts_unaccent({v}))");
    }
    let mut count = q.clone();
    count.push(&format!("SELECT count(*) FROM news n WHERE {cond}"));
    q.push(&format!(
        "{} ORDER BY coalesce(n.published_at, n.created_at) DESC, n.id",
        select(&s, &cond)
    ));
    q.paginate(limit, offset);
    let total = count.count(db).await?;
    Ok((q.all(db).await?, total))
}

/// The shared item `id`, if the space shares it.
pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> anyhow::Result<Option<SharedNewsRow>> {
    let mut q = Sql::new("");
    let (s, id) = (q.bind(space_id), q.bind(id));
    let cond = format!("{} AND n.id = {id}", shared(&s));
    q.push(&select(&s, &cond));
    Ok(q.all(db).await?.pop())
}
