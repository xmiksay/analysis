//! Data access of `pages` (overview pages and reviews) and `page_versions`.

use chrono::{DateTime, Utc};
use sea_orm::sea_query::LockType;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, FromQueryResult,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Set,
};
use uuid::Uuid;

use crate::domain::kinds::PageKind;
use crate::entity::{page, page_version};

/// A `pages` row.
pub type PageModel = page::Model;
/// A `page_versions` row.
pub type VersionModel = page_version::Model;

/// The topic's page of `kind` (an overview page: the one of `slug`).
pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic_id: Uuid,
    kind: PageKind,
    slug: Option<&str>,
) -> Result<Option<PageModel>, DbErr> {
    of_kind(space_id, topic_id, kind, slug).one(db).await
}

/// [`find`], the row locked (`FOR NO KEY UPDATE`) until the transaction ends.
pub async fn find_for_update(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic_id: Uuid,
    kind: PageKind,
    slug: Option<&str>,
) -> Result<Option<PageModel>, DbErr> {
    of_kind(space_id, topic_id, kind, slug)
        .lock(LockType::NoKeyUpdate)
        .one(db)
        .await
}

fn of_kind(
    space_id: Uuid,
    topic_id: Uuid,
    kind: PageKind,
    slug: Option<&str>,
) -> sea_orm::Select<page::Entity> {
    let mut q = page::Entity::find()
        .filter(page::Column::SpaceId.eq(space_id))
        .filter(page::Column::TopicId.eq(topic_id))
        .filter(page::Column::Kind.eq(kind));
    if let Some(slug) = slug {
        q = q.filter(page::Column::Slug.eq(slug));
    }
    q
}

/// A page of a topic's listing: the `pages` row without its body.
#[derive(Clone, Debug, FromQueryResult)]
pub struct PageRow {
    pub id: Uuid,
    pub kind: PageKind,
    pub slug: Option<String>,
    pub title: Option<String>,
    pub position: i32,
    pub summary: String,
    pub version_at: DateTime<Utc>,
    pub tags: Vec<String>,
}

/// Every page and the review of the topic, by position, then slug; without
/// the bodies (up to 200 KiB each), which a listing never shows.
pub async fn of_topic(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic_id: Uuid,
) -> Result<Vec<PageRow>, DbErr> {
    use page::Column as C;
    page::Entity::find()
        .select_only()
        .columns([
            C::Id,
            C::Kind,
            C::Slug,
            C::Title,
            C::Position,
            C::Summary,
            C::VersionAt,
            C::Tags,
        ])
        .filter(C::SpaceId.eq(space_id))
        .filter(C::TopicId.eq(topic_id))
        .order_by_asc(C::Position)
        .order_by_asc(C::Slug)
        .into_model::<PageRow>()
        .all(db)
        .await
}

/// The number of overview pages of the topic (the review aside).
pub async fn count_pages(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic_id: Uuid,
) -> Result<u64, DbErr> {
    page::Entity::find()
        .filter(page::Column::SpaceId.eq(space_id))
        .filter(page::Column::TopicId.eq(topic_id))
        .filter(page::Column::Kind.eq(PageKind::Page))
        .count(db)
        .await
}

/// The highest position of the topic's overview pages (but `except`).
pub async fn max_position(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic_id: Uuid,
    except: Option<Uuid>,
) -> Result<Option<i32>, DbErr> {
    let mut q = page::Entity::find()
        .select_only()
        .column_as(page::Column::Position.max(), "max")
        .filter(page::Column::SpaceId.eq(space_id))
        .filter(page::Column::TopicId.eq(topic_id))
        .filter(page::Column::Kind.eq(PageKind::Page));
    if let Some(id) = except {
        q = q.filter(page::Column::Id.ne(id));
    }
    Ok(q.into_tuple::<Option<i32>>().one(db).await?.flatten())
}

pub async fn insert(db: &impl ConnectionTrait, p: PageModel) -> Result<PageModel, DbErr> {
    page::ActiveModel {
        id: Set(p.id),
        space_id: Set(p.space_id),
        topic_id: Set(p.topic_id),
        kind: Set(p.kind),
        slug: Set(p.slug),
        title: Set(p.title),
        position: Set(p.position),
        summary: Set(p.summary),
        body: Set(p.body),
        version_id: Set(p.version_id),
        version_at: Set(p.version_at),
        tags: Set(p.tags),
        created_at: Set(p.created_at),
        updated_at: Set(p.updated_at),
    }
    .insert(db)
    .await
}

/// A new current version of a page: its text, id and time.
pub struct Current {
    pub summary: String,
    pub body: String,
    pub version_id: Uuid,
    pub version_at: DateTime<Utc>,
}

/// An existing page's fields after a write (merged by the service); `current`:
/// a new version (`None`: the text is unchanged).
pub struct PageUpdate {
    /// `None` for the review.
    pub title: Option<String>,
    pub position: i32,
    pub tags: Vec<String>,
    pub current: Option<Current>,
    pub now: DateTime<Utc>,
}

pub async fn update(
    db: &impl ConnectionTrait,
    p: PageModel,
    u: PageUpdate,
) -> Result<PageModel, DbErr> {
    let mut am: page::ActiveModel = p.into();
    am.title = Set(u.title);
    am.position = Set(u.position);
    am.tags = Set(u.tags);
    if let Some(c) = u.current {
        am.summary = Set(c.summary);
        am.body = Set(c.body);
        am.version_id = Set(c.version_id);
        am.version_at = Set(c.version_at);
    }
    am.updated_at = Set(u.now);
    am.update(db).await
}

/// Deletes the page (its versions cascade).
pub async fn delete(db: &impl ConnectionTrait, id: Uuid) -> Result<(), DbErr> {
    page::Entity::delete_by_id(id).exec(db).await.map(drop)
}

pub async fn insert_version(db: &impl ConnectionTrait, v: VersionModel) -> Result<(), DbErr> {
    page_version::ActiveModel {
        id: Set(v.id),
        space_id: Set(v.space_id),
        page_id: Set(v.page_id),
        summary: Set(v.summary),
        body: Set(v.body),
        author_user_id: Set(v.author_user_id),
        author_token_id: Set(v.author_token_id),
        author_label: Set(v.author_label),
        created_at: Set(v.created_at),
    }
    .insert(db)
    .await
    .map(drop)
}

/// Version `id` of the space, of page `page_id` when given.
pub async fn version(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    page_id: Option<Uuid>,
    id: Uuid,
) -> Result<Option<VersionModel>, DbErr> {
    let mut q =
        page_version::Entity::find_by_id(id).filter(page_version::Column::SpaceId.eq(space_id));
    if let Some(page_id) = page_id {
        q = q.filter(page_version::Column::PageId.eq(page_id));
    }
    q.one(db).await
}

/// One page of the page's versions, newest first, and their number.
pub async fn versions(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    page_id: Uuid,
    limit: u64,
    offset: u64,
) -> Result<(Vec<VersionModel>, u64), DbErr> {
    let base = page_version::Entity::find()
        .filter(page_version::Column::SpaceId.eq(space_id))
        .filter(page_version::Column::PageId.eq(page_id));
    let total = base.clone().count(db).await?;
    let items = base
        .order_by_desc(page_version::Column::CreatedAt)
        .order_by_desc(page_version::Column::Id)
        .limit(limit)
        .offset(offset)
        .all(db)
        .await?;
    Ok((items, total))
}
