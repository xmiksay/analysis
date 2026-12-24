//! `connector_keys`: a space's encrypted API key per connector provider.

use chrono::{DateTime, Utc};
use sea_orm::sea_query::OnConflict;
use sea_orm::{ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QueryOrder, Set};
use uuid::Uuid;

use crate::entity::connector_key::{self, Column, Entity};

/// A `connector_keys` row.
pub type KeyModel = connector_key::Model;

/// Inserts the key, or replaces the stored one.
pub async fn upsert(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    provider: &str,
    secret: Vec<u8>,
    now: DateTime<Utc>,
) -> Result<(), DbErr> {
    Entity::insert(connector_key::ActiveModel {
        space_id: Set(space_id),
        provider: Set(provider.to_string()),
        secret: Set(secret),
        created_at: Set(now),
        updated_at: Set(now),
    })
    .on_conflict(
        OnConflict::columns([Column::SpaceId, Column::Provider])
            .update_columns([Column::Secret, Column::UpdatedAt])
            .to_owned(),
    )
    .exec(db)
    .await
    .map(drop)
}

/// The key of one provider.
pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    provider: &str,
) -> Result<Option<KeyModel>, DbErr> {
    Entity::find()
        .filter(Column::SpaceId.eq(space_id))
        .filter(Column::Provider.eq(provider))
        .one(db)
        .await
}

/// The space's keys by provider.
pub async fn list(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Vec<KeyModel>, DbErr> {
    Entity::find()
        .filter(Column::SpaceId.eq(space_id))
        .order_by_asc(Column::Provider)
        .all(db)
        .await
}

/// Deletes the key of `provider`; the number of rows deleted.
pub async fn delete(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    provider: &str,
) -> Result<u64, DbErr> {
    Ok(Entity::delete_many()
        .filter(Column::SpaceId.eq(space_id))
        .filter(Column::Provider.eq(provider))
        .exec(db)
        .await?
        .rows_affected)
}
