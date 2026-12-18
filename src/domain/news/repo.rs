//! Data access of `news` and `news_topics`.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use sea_orm::sea_query::{LockType, OnConflict};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, FromQueryResult,
    QueryFilter, QueryOrder, QuerySelect, Set,
};
use uuid::Uuid;

use super::NewsSummary;
use crate::domain::kinds::{ArticleStatus, NewsStatus};
use crate::domain::tags::repo::live_slugs;
use crate::entity::{news, news_topic};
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

/// Which of `guids` feed `feed_id` already has (`guid = ANY(…)`).
pub async fn known_guids(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    feed_id: Uuid,
    guids: Vec<String>,
) -> Result<HashSet<String>, DbErr> {
    let rows: Vec<Option<String>> = news::Entity::find()
        .select_only()
        .column(news::Column::Guid)
        .filter(news::Column::SpaceId.eq(space_id))
        .filter(news::Column::FeedId.eq(feed_id))
        .filter(news::Column::Guid.is_in(guids))
        .into_tuple()
        .all(db)
        .await?;
    Ok(rows.into_iter().flatten().collect())
}

/// Which of `urls` the space already has as a canonical URL.
pub async fn known_canonical_urls(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    urls: Vec<String>,
) -> Result<HashSet<String>, DbErr> {
    let rows: Vec<String> = news::Entity::find()
        .select_only()
        .column(news::Column::CanonicalUrl)
        .filter(news::Column::SpaceId.eq(space_id))
        .filter(news::Column::CanonicalUrl.is_in(urls))
        .into_tuple()
        .all(db)
        .await?;
    Ok(rows.into_iter().collect())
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

/// Inserts `items` in one statement (≤ 500 feed items: far below the bind
/// limit), skipping any that a unique key already holds (`ON CONFLICT DO
/// NOTHING`: the canonical URL, the feed's guid — a concurrent writer may
/// have stored one since the caller looked); the ids inserted.
pub async fn insert_many(
    db: &impl ConnectionTrait,
    items: Vec<NewsModel>,
) -> Result<Vec<Uuid>, DbErr> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    news::Entity::insert_many(items.into_iter().map(active))
        .on_conflict(OnConflict::new().do_nothing().to_owned())
        .exec_with_returning_keys(db)
        .await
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
        article_source: Set(n.article_source),
        tags: Set(n.tags),
        created_at: Set(n.created_at),
        updated_at: Set(n.updated_at),
    }
}

/// What a repeated upsert changes (`None`: kept). Never the status.
pub struct NewsUpdate {
    pub url: String,
    pub title: String,
    pub summary: String,
    pub published_at: Option<DateTime<Utc>>,
    pub guid: Option<String>,
    /// The article (then `article_status` `ok`, no error).
    pub article_markdown: Option<String>,
    pub tags: Option<Vec<String>>,
    pub now: DateTime<Utc>,
}

pub async fn update(
    db: &impl ConnectionTrait,
    n: NewsModel,
    u: NewsUpdate,
) -> Result<NewsModel, DbErr> {
    let mut am: news::ActiveModel = n.into();
    am.url = Set(u.url);
    am.title = Set(u.title);
    am.summary = Set(u.summary);
    if u.published_at.is_some() {
        am.published_at = Set(u.published_at);
    }
    if u.guid.is_some() {
        am.guid = Set(u.guid);
    }
    if let Some(a) = u.article_markdown {
        am.article_markdown = Set(Some(a));
        am.article_status = Set(ArticleStatus::Ok);
        am.article_error = Set(None);
        am.article_lease_until = Set(None);
        am.article_source = Set(None);
    }
    if let Some(t) = u.tags {
        am.tags = Set(t);
    }
    am.updated_at = Set(u.now);
    am.update(db).await
}

/// Sets the status (when given) and the tags (when given) of `n`.
pub async fn set_status_and_tags(
    db: &impl ConnectionTrait,
    n: NewsModel,
    status: Option<NewsStatus>,
    tags: Option<Vec<String>>,
    now: DateTime<Utc>,
) -> Result<NewsModel, DbErr> {
    let mut am: news::ActiveModel = n.into();
    if let Some(s) = status {
        am.status = Set(s);
    }
    if let Some(t) = tags {
        am.tags = Set(t);
    }
    am.updated_at = Set(now);
    am.update(db).await
}

/// Makes the article `pending` again (no error, no lease: claimable at once).
pub async fn set_article_pending(
    db: &impl ConnectionTrait,
    n: NewsModel,
    now: DateTime<Utc>,
) -> Result<NewsModel, DbErr> {
    let mut am: news::ActiveModel = n.into();
    am.article_status = Set(ArticleStatus::Pending);
    am.article_error = Set(None);
    am.article_lease_until = Set(None);
    am.updated_at = Set(now);
    am.update(db).await
}

/// Sets `analyzed` on the items `ids` of the space not analyzed yet, their
/// rows locked in id order first (as `sources::repo::queue_refetch`): two
/// multi-row news updates never deadlock.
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
         UPDATE news SET status = 'analyzed', updated_at = {now} \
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
