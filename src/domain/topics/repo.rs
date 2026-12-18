//! Data access of `topics`.

use chrono::{DateTime, Utc};
use sea_orm::sea_query::LockType;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, Set,
};
use uuid::Uuid;

use crate::entity::topic;

/// A `topics` row.
pub type TopicModel = topic::Model;

/// Every topic of the space, ordered by position, then title.
pub async fn all(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Vec<TopicModel>, DbErr> {
    topic::Entity::find()
        .filter(topic::Column::SpaceId.eq(space_id))
        .order_by_asc(topic::Column::Position)
        .order_by_asc(topic::Column::Title)
        .all(db)
        .await
}

/// `(id, parent_id)` of every topic of the space.
pub async fn edges(
    db: &impl ConnectionTrait,
    space_id: Uuid,
) -> Result<Vec<(Uuid, Option<Uuid>)>, DbErr> {
    topic::Entity::find()
        .select_only()
        .column(topic::Column::Id)
        .column(topic::Column::ParentId)
        .filter(topic::Column::SpaceId.eq(space_id))
        .into_tuple()
        .all(db)
        .await
}

pub async fn by_slug(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
) -> Result<Option<TopicModel>, DbErr> {
    topic::Entity::find()
        .filter(topic::Column::SpaceId.eq(space_id))
        .filter(topic::Column::Slug.eq(slug))
        .one(db)
        .await
}

/// The topics of the space among `slugs` (unordered).
pub async fn by_slugs(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slugs: &[String],
) -> Result<Vec<TopicModel>, DbErr> {
    topic::Entity::find()
        .filter(topic::Column::SpaceId.eq(space_id))
        .filter(topic::Column::Slug.is_in(slugs.iter().map(String::as_str)))
        .all(db)
        .await
}

/// [`by_slugs`], each row locked `FOR KEY SHARE` (in id order) until the
/// transaction ends: what a foreign key check takes, but before the write
/// decides, so a topic delete waits for the linking write — or the write
/// finds the topic gone. Topic updates do not wait.
pub async fn by_slugs_key_share(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slugs: &[String],
) -> Result<Vec<TopicModel>, DbErr> {
    topic::Entity::find()
        .filter(topic::Column::SpaceId.eq(space_id))
        .filter(topic::Column::Slug.is_in(slugs.iter().map(String::as_str)))
        .order_by_asc(topic::Column::Id)
        .lock(LockType::KeyShare)
        .all(db)
        .await
}

/// The topic `id`, its row locked `FOR NO KEY UPDATE` until the transaction
/// ends (a page create: one at a time per topic); `None` when it is gone.
pub async fn lock_for_pages(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<Option<TopicModel>, DbErr> {
    topic::Entity::find_by_id(id)
        .filter(topic::Column::SpaceId.eq(space_id))
        .lock(LockType::NoKeyUpdate)
        .one(db)
        .await
}

/// The topics `ids` of the space, by slug.
pub async fn by_ids(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    ids: Vec<Uuid>,
) -> Result<Vec<TopicModel>, DbErr> {
    topic::Entity::find()
        .filter(topic::Column::SpaceId.eq(space_id))
        .filter(topic::Column::Id.is_in(ids))
        .order_by_asc(topic::Column::Slug)
        .all(db)
        .await
}

pub async fn has_children(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<bool, DbErr> {
    Ok(topic::Entity::find()
        .filter(topic::Column::SpaceId.eq(space_id))
        .filter(topic::Column::ParentId.eq(id))
        .one(db)
        .await?
        .is_some())
}

pub async fn insert(db: &impl ConnectionTrait, t: TopicModel) -> Result<TopicModel, DbErr> {
    topic::ActiveModel {
        id: Set(t.id),
        space_id: Set(t.space_id),
        parent_id: Set(t.parent_id),
        slug: Set(t.slug),
        title: Set(t.title),
        description: Set(t.description),
        position: Set(t.position),
        tags: Set(t.tags),
        created_at: Set(t.created_at),
        updated_at: Set(t.updated_at),
    }
    .insert(db)
    .await
}

/// What a replace of a topic changes (`None`: kept).
pub struct TopicUpdate {
    pub parent_id: Option<Uuid>,
    pub title: String,
    pub description: String,
    pub position: Option<i32>,
    pub tags: Option<Vec<String>>,
    pub now: DateTime<Utc>,
}

pub async fn update(
    db: &impl ConnectionTrait,
    t: TopicModel,
    u: TopicUpdate,
) -> Result<TopicModel, DbErr> {
    let mut am: topic::ActiveModel = t.into();
    if let Some(t) = u.tags {
        am.tags = Set(t);
    }
    am.parent_id = Set(u.parent_id);
    am.title = Set(u.title);
    am.description = Set(u.description);
    if let Some(p) = u.position {
        am.position = Set(p);
    }
    am.updated_at = Set(u.now);
    am.update(db).await
}

pub async fn delete(db: &impl ConnectionTrait, id: Uuid) -> Result<(), DbErr> {
    topic::Entity::delete_by_id(id).exec(db).await.map(drop)
}
