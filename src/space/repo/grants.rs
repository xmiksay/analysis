//! `owner_grants`: pending CLI owner grants by e-mail.

use chrono::{DateTime, Utc};
use sea_orm::sea_query::OnConflict;
use sea_orm::{ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QueryOrder, Set};
use uuid::Uuid;

use crate::entity::owner_grant;

/// An `owner_grants` row.
pub type GrantModel = owner_grant::Model;

/// Inserts the grant, or renews its `created_at`.
pub async fn upsert(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    email: &str,
    now: DateTime<Utc>,
) -> Result<(), DbErr> {
    owner_grant::Entity::insert(owner_grant::ActiveModel {
        space_id: Set(space_id),
        email: Set(email.to_string()),
        created_at: Set(now),
    })
    .on_conflict(
        OnConflict::columns([owner_grant::Column::SpaceId, owner_grant::Column::Email])
            .update_column(owner_grant::Column::CreatedAt)
            .to_owned(),
    )
    .exec(db)
    .await
    .map(drop)
}

/// Deletes the grant of `email` created after `after`; the number of rows deleted.
pub async fn consume(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    email: &str,
    after: DateTime<Utc>,
) -> Result<u64, DbErr> {
    Ok(owner_grant::Entity::delete_many()
        .filter(owner_grant::Column::SpaceId.eq(space_id))
        .filter(owner_grant::Column::Email.eq(email))
        .filter(owner_grant::Column::CreatedAt.gt(after))
        .exec(db)
        .await?
        .rows_affected)
}

/// The grants of the space by e-mail.
pub async fn list(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Vec<GrantModel>, DbErr> {
    owner_grant::Entity::find()
        .filter(owner_grant::Column::SpaceId.eq(space_id))
        .order_by_asc(owner_grant::Column::Email)
        .all(db)
        .await
}

/// Deletes the grant of `email`; the number of rows deleted.
pub async fn delete(db: &impl ConnectionTrait, space_id: Uuid, email: &str) -> Result<u64, DbErr> {
    Ok(owner_grant::Entity::delete_many()
        .filter(owner_grant::Column::SpaceId.eq(space_id))
        .filter(owner_grant::Column::Email.eq(email))
        .exec(db)
        .await?
        .rows_affected)
}
