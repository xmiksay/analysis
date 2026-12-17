//! News items: deduplicated per space by canonical URL, linked to topics by
//! triage. Phase 3 has only manual upserts (no feed, `article_status` `none`
//! unless an article is given); the feed poller of phase 4 reuses [`upsert`].
//! A new item whose domain is `ignore` by the space default is stored as
//! `ignored`.

pub mod routes;

use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait,
    FromQueryResult, QueryFilter, QuerySelect, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::kinds::{ArticleStatus, NewsStatus, SourceRelevance};
use crate::domain::sql::{self, Sql};
use crate::domain::tags::{self, TagRef, Warning};
use crate::domain::{relevance, topics, validate};
use crate::entity::{news, news_topic};
use crate::error::AppError;

pub const TITLE_MAX: usize = 500;
/// Manual articles (bytes); the request body limit (2 MB) applies first.
pub const ARTICLE_MAX_BYTES: usize = 1024 * 1024;

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewsInput {
    pub url: String,
    pub title: String,
    /// Markdown.
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub published_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub guid: Option<String>,
    /// The full article as markdown (`article_status` becomes `ok`); omitted: kept.
    #[serde(default)]
    pub article_markdown: Option<String>,
    /// Tag slugs (≤ 100 sent, ≤ 20 kept; unknown ones dropped with a warning);
    /// omitted: kept (none for a new item).
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct NewsView {
    pub id: Uuid,
    pub feed_id: Option<Uuid>,
    pub guid: Option<String>,
    pub url: String,
    pub canonical_url: String,
    pub domain: String,
    pub title: String,
    pub summary: String,
    pub published_at: Option<DateTime<Utc>>,
    pub status: NewsStatus,
    pub article_markdown: Option<String>,
    pub article_status: ArticleStatus,
    pub article_error: Option<String>,
    /// The existing tags, in stored order.
    pub tags: Vec<TagRef>,
    /// Slugs of the linked topics.
    pub topics: Vec<String>,
    /// Slugs of the analyses that link it.
    pub analyses: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// The status after an explicit change to `requested` (`ignored`, or `new` =
/// restore): ignoring an analyzed item is refused, restoring needs an ignored
/// one and lands on `triaged` when it has topics.
pub fn next_status(
    current: NewsStatus,
    requested: NewsStatus,
    linked: bool,
) -> Result<NewsStatus, AppError> {
    use NewsStatus as S;
    match (requested, current) {
        (S::Ignored, S::Analyzed) => Err(AppError::Conflict("news_analyzed")),
        (S::Ignored, _) => Ok(S::Ignored),
        (S::New, S::Ignored) if linked => Ok(S::Triaged),
        (S::New, S::Ignored) => Ok(S::New),
        (S::New, _) => Err(AppError::Conflict("news_not_ignored")),
        (S::Triaged | S::Analyzed, _) => Err(AppError::field("status", "invalid")),
    }
}

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<news::Model, AppError> {
    news::Entity::find_by_id(id)
        .filter(news::Column::SpaceId.eq(space_id))
        .one(db)
        .await?
        .ok_or(AppError::NotFound)
}

/// Creates or updates the item of the URL's canonical form; `true` when
/// created, and the warnings for the dropped tags.
pub async fn upsert(
    db: &DatabaseConnection,
    space_id: Uuid,
    input: NewsInput,
) -> Result<(news::Model, bool, Vec<Warning>), AppError> {
    let (url, canonical, domain) = validate::url("url", &input.url)?;
    if input
        .guid
        .as_ref()
        .is_some_and(|g| g.len() > validate::GUID_MAX_BYTES)
    {
        return Err(AppError::field("guid", "too_long"));
    }
    let title = crate::extract::text("title", &input.title, TITLE_MAX)?;
    let summary = validate::optional("summary", input.summary.as_deref(), validate::SUMMARY_MAX)?;
    if input
        .article_markdown
        .as_ref()
        .is_some_and(|a| a.len() > ARTICLE_MAX_BYTES)
    {
        return Err(AppError::field("article_markdown", "too_long"));
    }
    let txn = db.begin().await?;
    sql::lock(&txn, space_id, "news").await?;
    let (tags, warnings) = tags::keep_some(&txn, space_id, input.tags.as_deref()).await?;
    let existing = news::Entity::find()
        .filter(news::Column::SpaceId.eq(space_id))
        .filter(news::Column::CanonicalUrl.eq(&canonical))
        .one(&txn)
        .await?;
    let now = Utc::now();
    let created = existing.is_none();
    let saved = match existing {
        Some(n) => {
            let mut am: news::ActiveModel = n.into();
            am.url = Set(url);
            am.title = Set(title);
            am.summary = Set(summary);
            if input.published_at.is_some() {
                am.published_at = Set(input.published_at);
            }
            if input.guid.is_some() {
                am.guid = Set(input.guid);
            }
            if let Some(a) = input.article_markdown {
                am.article_markdown = Set(Some(a));
                am.article_status = Set(ArticleStatus::Ok);
                am.article_error = Set(None);
            }
            if let Some(t) = tags {
                am.tags = Set(t);
            }
            am.updated_at = Set(now);
            am.update(&txn).await?
        }
        None => {
            let status = match relevance::space_default(&txn, space_id, &domain).await? {
                SourceRelevance::Ignore => NewsStatus::Ignored,
                _ => NewsStatus::New,
            };
            let article_status = if input.article_markdown.is_some() {
                ArticleStatus::Ok
            } else {
                ArticleStatus::None
            };
            news::ActiveModel {
                id: Set(Uuid::new_v4()),
                space_id: Set(space_id),
                feed_id: Set(None),
                guid: Set(input.guid),
                url: Set(url),
                canonical_url: Set(canonical),
                domain: Set(domain),
                title: Set(title),
                summary: Set(summary),
                published_at: Set(input.published_at),
                status: Set(status),
                article_markdown: Set(input.article_markdown),
                article_status: Set(article_status),
                article_error: Set(None),
                tags: Set(tags.unwrap_or_default()),
                created_at: Set(now),
                updated_at: Set(now),
            }
            .insert(&txn)
            .await?
        }
    };
    txn.commit().await?;
    Ok((saved, created, warnings))
}

/// The item, its row locked until the transaction ends: status changes are
/// read-modify-writes, and an analysis linking it may set `analyzed` meanwhile.
async fn find_for_update(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<news::Model, AppError> {
    news::Entity::find_by_id(id)
        .filter(news::Column::SpaceId.eq(space_id))
        .lock_exclusive()
        .one(txn)
        .await?
        .ok_or(AppError::NotFound)
}

/// Replaces the item's topic links (and its tags when `tags` is given); a
/// non-empty set of topics makes a `new` item `triaged`.
pub async fn set_topics(
    db: &DatabaseConnection,
    space_id: Uuid,
    id: Uuid,
    slugs: &[String],
    tags: Option<&[String]>,
) -> Result<(news::Model, Vec<Warning>), AppError> {
    validate::at_most("topics", slugs, validate::TOPICS_MAX)?;
    let txn = db.begin().await?;
    sql::lock_shared(&txn, space_id, "topics").await?;
    let n = find_for_update(&txn, space_id, id).await?;
    let linked = topics::by_slugs(&txn, space_id, "topics", slugs).await?;
    let (tags, warnings) = tags::keep_some(&txn, space_id, tags).await?;
    news_topic::Entity::delete_many()
        .filter(news_topic::Column::SpaceId.eq(space_id))
        .filter(news_topic::Column::NewsId.eq(n.id))
        .exec(&txn)
        .await?;
    if !linked.is_empty() {
        news_topic::Entity::insert_many(linked.iter().map(|t| news_topic::ActiveModel {
            space_id: Set(space_id),
            news_id: Set(n.id),
            topic_id: Set(t.id),
        }))
        .exec(&txn)
        .await?;
    }
    let triage = n.status == NewsStatus::New && !linked.is_empty();
    let mut am: news::ActiveModel = n.into();
    if triage {
        am.status = Set(NewsStatus::Triaged);
    }
    if let Some(t) = tags {
        am.tags = Set(t);
    }
    am.updated_at = Set(Utc::now());
    let saved = am.update(&txn).await?;
    txn.commit().await?;
    Ok((saved, warnings))
}

pub async fn set_status(
    db: &DatabaseConnection,
    space_id: Uuid,
    id: Uuid,
    requested: NewsStatus,
) -> Result<news::Model, AppError> {
    let txn = db.begin().await?;
    let n = find_for_update(&txn, space_id, id).await?;
    let linked = news_topic::Entity::find()
        .filter(news_topic::Column::SpaceId.eq(space_id))
        .filter(news_topic::Column::NewsId.eq(n.id))
        .one(&txn)
        .await?
        .is_some();
    let status = next_status(n.status, requested, linked)?;
    let mut am: news::ActiveModel = n.into();
    am.status = Set(status);
    am.updated_at = Set(Utc::now());
    let saved = am.update(&txn).await?;
    txn.commit().await?;
    Ok(saved)
}

/// Deletes the item with its links, under the `news` lock: an analysis write
/// (which holds it shared) never links an item deleted under its feet.
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, id: Uuid) -> Result<(), AppError> {
    let txn = db.begin().await?;
    sql::lock(&txn, space_id, "news").await?;
    let res = news::Entity::delete_many()
        .filter(news::Column::Id.eq(id))
        .filter(news::Column::SpaceId.eq(space_id))
        .exec(&txn)
        .await?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    txn.commit().await?;
    Ok(())
}

#[derive(Debug, FromQueryResult)]
struct Links {
    topics: Vec<String>,
    analyses: Vec<String>,
}

pub async fn view(db: &impl ConnectionTrait, n: news::Model) -> Result<NewsView, AppError> {
    let mut q = Sql::new("");
    let (s, id) = (q.bind(n.space_id), q.bind(n.id));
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
    let Links { topics, analyses } = links;
    Ok(NewsView {
        id: n.id,
        feed_id: n.feed_id,
        guid: n.guid,
        url: n.url,
        canonical_url: n.canonical_url,
        domain: n.domain,
        title: n.title,
        summary: n.summary,
        published_at: n.published_at,
        status: n.status,
        article_markdown: n.article_markdown,
        article_status: n.article_status,
        article_error: n.article_error,
        tags: tags::refs(db, n.space_id, &n.tags).await?,
        topics,
        analyses,
        created_at: n.created_at,
        updated_at: n.updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use NewsStatus as S;

    #[test]
    fn ignore_and_restore() {
        assert_eq!(
            next_status(S::New, S::Ignored, false).ok(),
            Some(S::Ignored)
        );
        assert_eq!(
            next_status(S::Triaged, S::Ignored, true).ok(),
            Some(S::Ignored)
        );
        assert!(matches!(
            next_status(S::Analyzed, S::Ignored, true),
            Err(AppError::Conflict("news_analyzed"))
        ));
        assert_eq!(next_status(S::Ignored, S::New, false).ok(), Some(S::New));
        assert_eq!(next_status(S::Ignored, S::New, true).ok(), Some(S::Triaged));
        assert!(matches!(
            next_status(S::Triaged, S::New, true),
            Err(AppError::Conflict("news_not_ignored"))
        ));
        assert!(matches!(
            next_status(S::New, S::Analyzed, false),
            Err(AppError::Validation(_))
        ));
    }
}
