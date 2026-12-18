//! Data access of `feeds` (the workers' claims: `ingest::repo`).

use chrono::{DateTime, Utc};
use sea_orm::sea_query::LockType;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, PaginatorTrait,
    QueryFilter, QueryOrder, QuerySelect, Set,
};
use uuid::Uuid;

use super::FeedFields;
use crate::entity::feed;

/// A `feeds` row.
pub type FeedModel = feed::Model;

pub async fn list(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Vec<FeedModel>, DbErr> {
    feed::Entity::find()
        .filter(feed::Column::SpaceId.eq(space_id))
        .order_by_asc(feed::Column::Url)
        .all(db)
        .await
}

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<Option<FeedModel>, DbErr> {
    feed::Entity::find_by_id(id)
        .filter(feed::Column::SpaceId.eq(space_id))
        .one(db)
        .await
}

pub async fn by_url(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    url: &str,
) -> Result<Option<FeedModel>, DbErr> {
    feed::Entity::find()
        .filter(feed::Column::SpaceId.eq(space_id))
        .filter(feed::Column::Url.eq(url))
        .one(db)
        .await
}

/// The feed of `url`, its row locked (`FOR NO KEY UPDATE`) until the
/// transaction ends.
pub async fn by_url_for_update(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    url: &str,
) -> Result<Option<FeedModel>, DbErr> {
    feed::Entity::find()
        .filter(feed::Column::SpaceId.eq(space_id))
        .filter(feed::Column::Url.eq(url))
        .lock(LockType::NoKeyUpdate)
        .one(db)
        .await
}

/// Locks the feed's row `FOR UPDATE` (what its delete takes; also against the
/// `KEY SHARE` of an ingest's inserts); whether it exists.
pub async fn lock_for_delete(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<bool, DbErr> {
    Ok(feed::Entity::find_by_id(id)
        .select_only()
        .column(feed::Column::Id)
        .filter(feed::Column::SpaceId.eq(space_id))
        .lock(LockType::Update)
        .into_tuple::<Uuid>()
        .one(db)
        .await?
        .is_some())
}

/// How many feeds the space has.
pub async fn count(db: &impl ConnectionTrait, space_id: Uuid) -> Result<u64, DbErr> {
    feed::Entity::find()
        .filter(feed::Column::SpaceId.eq(space_id))
        .count(db)
        .await
}

pub async fn insert(db: &impl ConnectionTrait, f: FeedModel) -> Result<FeedModel, DbErr> {
    feed::ActiveModel {
        id: Set(f.id),
        space_id: Set(f.space_id),
        url: Set(f.url),
        title: Set(f.title),
        poll_interval_minutes: Set(f.poll_interval_minutes),
        enabled: Set(f.enabled),
        articles: Set(f.articles),
        etag: Set(f.etag),
        last_modified: Set(f.last_modified),
        last_polled_at: Set(f.last_polled_at),
        next_poll_at: Set(f.next_poll_at),
        poll_lease_until: Set(f.poll_lease_until),
        last_error: Set(f.last_error),
        last_error_at: Set(f.last_error_at),
        consecutive_failures: Set(f.consecutive_failures),
        created_at: Set(f.created_at),
        updated_at: Set(f.updated_at),
    }
    .insert(db)
    .await
}

/// An existing feed's settings after an upsert (merged by the service).
pub struct FeedUpdate {
    pub fields: FeedFields,
    /// Set when the schedule changed (interval, re-enabled).
    pub next_poll_at: Option<DateTime<Utc>>,
    pub now: DateTime<Utc>,
}

pub async fn update(
    db: &impl ConnectionTrait,
    f: FeedModel,
    u: FeedUpdate,
) -> Result<FeedModel, DbErr> {
    let mut am: feed::ActiveModel = f.into();
    am.title = Set(u.fields.title);
    am.poll_interval_minutes = Set(u.fields.poll_interval_minutes);
    am.enabled = Set(u.fields.enabled);
    am.articles = Set(u.fields.articles);
    if let Some(n) = u.next_poll_at {
        am.next_poll_at = Set(n);
    }
    am.updated_at = Set(u.now);
    am.update(db).await
}

/// Deletes the feed (its news keep `feed_id = NULL`); the number of rows deleted.
pub async fn delete(db: &impl ConnectionTrait, space_id: Uuid, id: Uuid) -> Result<u64, DbErr> {
    Ok(feed::Entity::delete_many()
        .filter(feed::Column::Id.eq(id))
        .filter(feed::Column::SpaceId.eq(space_id))
        .exec(db)
        .await?
        .rows_affected)
}
