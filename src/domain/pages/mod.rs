//! Overview pages (per topic, unique slug per topic) and the topic's review,
//! both versioned in one pair of tables: `pages` holds the current text, each
//! write with a changed summary or body adds a `page_versions` row (an
//! unchanged one only updates the title / position).

pub mod routes;
pub mod write;

pub use write::{Write, delete, write};

use chrono::{DateTime, Utc};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::kinds::PageKind;
use crate::domain::sql::{Page, Paged};
use crate::domain::tags::{self, TagRef};
use crate::domain::{staleness, topics, validate};
use crate::entity::{page, page_version, topic};
use crate::error::AppError;

/// Which page of a topic.
#[derive(Clone, Debug)]
pub enum Target {
    /// An overview page by slug.
    Page(String),
    Review,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PageInput {
    pub title: String,
    #[serde(default)]
    pub summary: Option<String>,
    /// Markdown, ≤ 200 KiB.
    pub body: String,
    /// Order among the topic's pages; omitted: kept (a new page goes last:
    /// the highest position + 1, 0 for the first).
    #[serde(default)]
    pub position: Option<i32>,
    /// Tag slugs (≤ 100 sent, ≤ 20 kept; unknown ones dropped with a warning);
    /// omitted: kept (none for a new page).
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReviewInput {
    #[serde(default)]
    pub summary: Option<String>,
    /// Markdown, ≤ 200 KiB.
    pub body: String,
    /// Tag slugs, as for a page; omitted: kept.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

/// Who wrote a version: a user or an API token, with its label at the time.
#[derive(Debug, Serialize, ToSchema)]
pub struct Author {
    pub user_id: Option<Uuid>,
    pub token_id: Option<Uuid>,
    pub label: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PageView {
    pub topic: String,
    pub kind: PageKind,
    /// `null` for the review.
    pub slug: Option<String>,
    pub title: Option<String>,
    pub position: i32,
    pub summary: String,
    pub body: String,
    pub version_id: Uuid,
    pub version_at: DateTime<Utc>,
    pub author: Author,
    /// The existing tags, in stored order (of the page, not the version).
    pub tags: Vec<TagRef>,
    pub stale: bool,
    pub newer_analyses: i64,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct VersionSummary {
    pub id: Uuid,
    pub summary: String,
    pub created_at: DateTime<Utc>,
    pub author: Author,
    pub current: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct VersionView {
    pub id: Uuid,
    pub summary: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub author: Author,
    pub current: bool,
}

fn author(v: &page_version::Model) -> Author {
    Author {
        user_id: v.author_user_id,
        token_id: v.author_token_id,
        label: v.author_label.clone(),
    }
}

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic_id: Uuid,
    target: &Target,
) -> Result<Option<page::Model>, AppError> {
    let q = page::Entity::find()
        .filter(page::Column::SpaceId.eq(space_id))
        .filter(page::Column::TopicId.eq(topic_id));
    let q = match target {
        Target::Page(slug) => q
            .filter(page::Column::Kind.eq(PageKind::Page))
            .filter(page::Column::Slug.eq(validate::path_slug(slug)?)),
        Target::Review => q.filter(page::Column::Kind.eq(PageKind::Review)),
    };
    Ok(q.one(db).await?)
}

/// The topic and its page, or 404.
pub async fn get(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic_slug: &str,
    target: &Target,
) -> Result<(topic::Model, page::Model), AppError> {
    let t = topics::find(db, space_id, topic_slug).await?;
    let p = find(db, space_id, t.id, target)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok((t, p))
}

pub async fn view(
    db: &impl ConnectionTrait,
    t: &topic::Model,
    p: page::Model,
) -> Result<PageView, AppError> {
    let v = page_version::Entity::find_by_id(p.version_id)
        .filter(page_version::Column::SpaceId.eq(p.space_id))
        .one(db)
        .await?
        .ok_or_else(|| anyhow::anyhow!("page {} without its current version", p.id))?;
    let target = (p.kind == PageKind::Page).then_some(p.id);
    let (stale, newer_analyses) = staleness::of(db, p.space_id, t.id, target).await?;
    Ok(PageView {
        topic: t.slug.clone(),
        kind: p.kind,
        slug: p.slug,
        title: p.title,
        position: p.position,
        summary: p.summary,
        body: p.body,
        version_id: p.version_id,
        version_at: p.version_at,
        author: author(&v),
        tags: tags::refs(db, p.space_id, &p.tags).await?,
        stale,
        newer_analyses,
        created_at: p.created_at,
    })
}

/// The page's versions, newest first, without bodies.
pub async fn versions(
    db: &impl ConnectionTrait,
    p: &page::Model,
    page: Page,
) -> Result<Paged<VersionSummary>, AppError> {
    let base = page_version::Entity::find()
        .filter(page_version::Column::SpaceId.eq(p.space_id))
        .filter(page_version::Column::PageId.eq(p.id));
    let total = base.clone().count(db).await?;
    let items = base
        .order_by_desc(page_version::Column::CreatedAt)
        .order_by_desc(page_version::Column::Id)
        .limit(page.limit)
        .offset(page.offset)
        .all(db)
        .await?
        .into_iter()
        .map(|v| VersionSummary {
            id: v.id,
            summary: v.summary.clone(),
            created_at: v.created_at,
            author: author(&v),
            current: v.id == p.version_id,
        })
        .collect();
    Ok(Paged { items, total })
}

pub async fn version(
    db: &impl ConnectionTrait,
    p: &page::Model,
    id: Uuid,
) -> Result<VersionView, AppError> {
    let v = page_version::Entity::find_by_id(id)
        .filter(page_version::Column::SpaceId.eq(p.space_id))
        .filter(page_version::Column::PageId.eq(p.id))
        .one(db)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(VersionView {
        id: v.id,
        author: author(&v),
        current: v.id == p.version_id,
        summary: v.summary,
        body: v.body,
        created_at: v.created_at,
    })
}
