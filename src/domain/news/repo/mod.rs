//! Data access of `news` and `news_topics`; a feed's batch in [`ingest`].

mod ingest;
mod pdf;

pub use ingest::{insert_many, known_canonical_urls, known_guids, lock_of_feed};
pub use pdf::attachment_deleted;

use chrono::{DateTime, Utc};
use sea_orm::sea_query::{LockType, OnConflict};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, FromQueryResult,
    QueryFilter, QueryOrder, QuerySelect, Set,
};
use uuid::Uuid;

use super::{NewsFields, NewsSummary};
use crate::domain::kinds::{ArticleStatus, NewsStatus};
use crate::domain::tags::repo::live_slugs;
use crate::entity::{news, news_topic};
use crate::patch::Patch;
use crate::repo_util::{Sql, subtree};

/// A `news` row.
pub type NewsModel = news::Model;

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<Option<NewsModel>, DbErr> {
    news::Entity::find_by_id(id)
        .filter(news::Column::SpaceId.eq(space_id))
        .one(db)
        .await
}

/// The item, its row locked (`FOR NO KEY UPDATE`) until the transaction ends.
pub async fn find_for_update(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<Option<NewsModel>, DbErr> {
    news::Entity::find_by_id(id)
        .filter(news::Column::SpaceId.eq(space_id))
        .lock(LockType::NoKeyUpdate)
        .one(db)
        .await
}

/// The item of the canonical URL, its row locked (`FOR NO KEY UPDATE`).
pub async fn by_canonical_url_for_update(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    canonical_url: &str,
) -> Result<Option<NewsModel>, DbErr> {
    news::Entity::find()
        .filter(news::Column::SpaceId.eq(space_id))
        .filter(news::Column::CanonicalUrl.eq(canonical_url))
        .lock(LockType::NoKeyUpdate)
        .one(db)
        .await
}

/// Locks the items `ids` of the space (`FOR NO KEY UPDATE`, in id order, as
/// every multi-row news lock); the ids still there.
pub async fn lock_ids(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    ids: Vec<Uuid>,
) -> Result<Vec<Uuid>, DbErr> {
    news::Entity::find()
        .select_only()
        .column(news::Column::Id)
        .filter(news::Column::SpaceId.eq(space_id))
        .filter(news::Column::Id.is_in(ids))
        .order_by_asc(news::Column::Id)
        .lock(LockType::NoKeyUpdate)
        .into_tuple()
        .all(db)
        .await
}

/// Inserts `n` unless its canonical URL exists in the space (`ON CONFLICT
/// DO NOTHING`, waiting for a concurrent insert of it to end): `None` then.
pub async fn insert_new(
    db: &impl ConnectionTrait,
    n: NewsModel,
) -> Result<Option<NewsModel>, DbErr> {
    let mut rows = news::Entity::insert(active(n))
        .on_conflict(
            OnConflict::columns([news::Column::SpaceId, news::Column::CanonicalUrl])
                .do_nothing()
                .to_owned(),
        )
        .exec_with_returning_many(db)
        .await?;
    Ok(rows.pop())
}

fn active(n: NewsModel) -> news::ActiveModel {
    news::ActiveModel {
        id: Set(n.id),
        space_id: Set(n.space_id),
        feed_id: Set(n.feed_id),
        guid: Set(n.guid),
        url: Set(n.url),
        canonical_url: Set(n.canonical_url),
        domain: Set(n.domain),
        title: Set(n.title),
        summary: Set(n.summary),
        published_at: Set(n.published_at),
        status: Set(n.status),
        article_markdown: Set(n.article_markdown),
        article_status: Set(n.article_status),
        article_error: Set(n.article_error),
        article_lease_until: Set(n.article_lease_until),
        article_attempts: Set(n.article_attempts),
        article_attachment: Set(n.article_attachment),
        article_source: Set(n.article_source),
        tags: Set(n.tags),
        created_at: Set(n.created_at),
        updated_at: Set(n.updated_at),
    }
}

/// What a repeated upsert changes (`None`: kept). Never the status.
pub struct NewsUpdate {
    pub url: String,
    pub fields: NewsFields,
    pub tags: Vec<String>,
    pub now: DateTime<Utc>,
}

/// Stores the merged fields of `n`; an article sent sets `article_status`
/// `ok` (no error, no source: written via the API), a removed one `none`.
pub async fn update(
    db: &impl ConnectionTrait,
    n: NewsModel,
    u: NewsUpdate,
) -> Result<NewsModel, DbErr> {
    let f = u.fields;
    let mut am: news::ActiveModel = n.into();
    am.url = Set(u.url);
    am.title = Set(f.title);
    am.summary = Set(f.summary);
    am.published_at = Set(f.published_at);
    am.guid = Set(f.guid);
    let article = match f.article {
        Patch::Missing => None,
        Patch::Null => Some((None, ArticleStatus::None)),
        Patch::Value(a) => Some((Some(a), ArticleStatus::Ok)),
    };
    if let Some((markdown, status)) = article {
        am.article_markdown = Set(markdown);
        am.article_status = Set(status);
        am.article_error = Set(None);
        am.article_lease_until = Set(None);
        am.article_attempts = Set(0);
        am.article_source = Set(None);
        am.article_attachment = Set(None);
    }
    am.tags = Set(u.tags);
    am.updated_at = Set(u.now);
    am.update(db).await
}

/// Sets the status and the tags of `n`, and its article status when given
/// (no lease: a `pending` one is claimable at once; the attempts stay, so an
/// ignore / restore cycle never resets the cap of a page that kills the worker).
pub async fn set_status_and_tags(
    db: &impl ConnectionTrait,
    n: NewsModel,
    status: NewsStatus,
    article: Option<ArticleStatus>,
    tags: Vec<String>,
    now: DateTime<Utc>,
) -> Result<NewsModel, DbErr> {
    let mut am: news::ActiveModel = n.into();
    am.status = Set(status);
    if let Some(a) = article {
        am.article_status = Set(a);
        am.article_lease_until = Set(None);
    }
    am.tags = Set(tags);
    am.updated_at = Set(now);
    am.update(db).await
}

/// Makes the article `pending` again (no error, no lease, no attachment:
/// claimable at once).
pub async fn set_article_pending(
    db: &impl ConnectionTrait,
    n: NewsModel,
    now: DateTime<Utc>,
) -> Result<NewsModel, DbErr> {
    let mut am: news::ActiveModel = n.into();
    am.article_status = Set(ArticleStatus::Pending);
    am.article_error = Set(None);
    am.article_lease_until = Set(None);
    am.article_attempts = Set(0);
    am.article_attachment = Set(None);
    am.updated_at = Set(now);
    am.update(db).await
}

/// Sets `analyzed` on the items `ids` of the space not analyzed yet (a
/// `skipped` article of an ignored one: `pending` again, as on a restore:
/// `news::article_after`; a skipped article holds no lease),
/// their rows locked in id order first (as `sources::repo::queue_refetch`):
/// two multi-row news updates never deadlock.
pub async fn mark_analyzed(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    ids: Vec<Uuid>,
    now: DateTime<Utc>,
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let (space, ids, now) = (q.bind(space_id), q.bind(ids), q.bind(now));
    q.push(&format!(
        "WITH locked AS (SELECT id FROM news \
           WHERE space_id = {space} AND id = ANY({ids}) AND status <> 'analyzed' \
           ORDER BY id FOR NO KEY UPDATE) \
         UPDATE news SET status = 'analyzed', updated_at = {now}, \
           article_status = CASE article_status WHEN 'skipped' THEN 'pending' \
             ELSE article_status END \
         WHERE id IN (SELECT id FROM locked)"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}

/// Replaces the item's topic links.
pub async fn replace_topics(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    news_id: Uuid,
    topic_ids: &[Uuid],
) -> Result<(), DbErr> {
    news_topic::Entity::delete_many()
        .filter(news_topic::Column::SpaceId.eq(space_id))
        .filter(news_topic::Column::NewsId.eq(news_id))
        .exec(db)
        .await?;
    if !topic_ids.is_empty() {
        news_topic::Entity::insert_many(topic_ids.iter().map(|&t| news_topic::ActiveModel {
            space_id: Set(space_id),
            news_id: Set(news_id),
            topic_id: Set(t),
        }))
        .exec(db)
        .await?;
    }
    Ok(())
}

pub async fn has_topics(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    news_id: Uuid,
) -> Result<bool, DbErr> {
    Ok(news_topic::Entity::find()
        .filter(news_topic::Column::SpaceId.eq(space_id))
        .filter(news_topic::Column::NewsId.eq(news_id))
        .one(db)
        .await?
        .is_some())
}

/// Deletes the item (its links cascade); the number of rows deleted.
pub async fn delete(db: &impl ConnectionTrait, space_id: Uuid, id: Uuid) -> Result<u64, DbErr> {
    Ok(news::Entity::delete_many()
        .filter(news::Column::Id.eq(id))
        .filter(news::Column::SpaceId.eq(space_id))
        .exec(db)
        .await?
        .rows_affected)
}

#[derive(Debug, FromQueryResult)]
struct Links {
    topics: Vec<String>,
    analyses: Vec<String>,
}

/// Slugs of the item's topics and of the analyses linking it, alphabetical.
pub async fn links(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> anyhow::Result<(Vec<String>, Vec<String>)> {
    let mut q = Sql::new("");
    let (s, id) = (q.bind(space_id), q.bind(id));
    q.push(&format!(
        "SELECT ARRAY(SELECT t.slug FROM news_topics l JOIN topics t ON t.id = l.topic_id \
         WHERE l.space_id = {s} AND l.news_id = {id} ORDER BY t.slug) AS topics, \
         ARRAY(SELECT a.slug FROM analysis_news l JOIN analyses a ON a.id = l.analysis_id \
         WHERE l.space_id = {s} AND l.news_id = {id} ORDER BY a.slug) AS analyses"
    ));
    let links = q
        .all::<Links>(db)
        .await?
        .pop()
        .ok_or_else(|| anyhow::anyhow!("news links row"))?;
    Ok((links.topics, links.analyses))
}

/// The list filters, resolved (the topic's id, an existing tag's slug).
#[derive(Debug, Default)]
pub struct Filter<'a> {
    pub status: Option<NewsStatus>,
    pub topic: Option<Uuid>,
    pub tag: Option<String>,
    pub feed: Option<Uuid>,
    pub domain: Option<String>,
    pub since: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
    pub text: Option<&'a str>,
    /// Oldest first (else newest first).
    pub ascending: bool,
}

/// One page of the matching items, newest (or oldest) first, and their number.
pub async fn list(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    f: Filter<'_>,
    limit: u64,
    offset: u64,
) -> anyhow::Result<(Vec<NewsSummary>, u64)> {
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    let mut cond = format!("n.space_id = {s}");
    if let Some(st) = f.status {
        cond += &format!(" AND n.status = {}", q.bind(st));
    }
    if let Some(topic) = f.topic {
        let id = q.bind(topic);
        cond += &format!(
            " AND EXISTS (SELECT 1 FROM news_topics l WHERE l.space_id = {s} AND l.news_id = n.id \
             AND l.topic_id IN {})",
            subtree(&s, &id)
        );
    }
    if let Some(t) = f.tag {
        cond += &format!(" AND n.tags @> ARRAY[{}]::text[]", q.bind(t));
    }
    if let Some(feed) = f.feed {
        cond += &format!(" AND n.feed_id = {}", q.bind(feed));
    }
    if let Some(domain) = f.domain {
        cond += &format!(" AND n.domain = {}", q.bind(domain));
    }
    if let Some(since) = f.since {
        cond += &format!(
            " AND coalesce(n.published_at, n.created_at) >= {}",
            q.bind(since)
        );
    }
    if let Some(until) = f.until {
        cond += &format!(
            " AND coalesce(n.published_at, n.created_at) <= {}",
            q.bind(until)
        );
    }
    if let Some(text) = f.text {
        cond += &format!(
            " AND n.tsv @@ websearch_to_tsquery('simple', fts_unaccent({}))",
            q.bind(text)
        );
    }
    let mut count = q.clone();
    count.push(&format!("SELECT count(*) FROM news n WHERE {cond}"));
    q.push(&format!(
        "SELECT n.id, n.url, n.domain, n.title, n.summary, n.published_at, n.status, \
         n.article_status, {} AS tags, n.created_at, n.updated_at, \
         ARRAY(SELECT t.slug FROM news_topics l JOIN topics t ON t.id = l.topic_id \
         WHERE l.space_id = {s} AND l.news_id = n.id ORDER BY t.slug) AS topics \
         FROM news n WHERE {cond} \
         ORDER BY coalesce(n.published_at, n.created_at) {}, n.id",
        live_slugs("n.tags", &s),
        if f.ascending { "ASC" } else { "DESC" }
    ));
    q.paginate(limit, offset);
    let total = count.count(db).await?;
    Ok((q.all(db).await?, total))
}
