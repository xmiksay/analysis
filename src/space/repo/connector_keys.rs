//! `connector_keys`: a space's encrypted API key per connector provider, with
//! its unencrypted metadata (last 4 characters, who set it).

use chrono::{DateTime, Utc};
use sea_orm::sea_query::OnConflict;
use sea_orm::{ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QueryOrder, Set};
use uuid::Uuid;

use crate::domain::authors::Author;
use crate::entity::connector_key::{self, Column, Entity};

/// A `connector_keys` row.
pub type KeyModel = connector_key::Model;

/// A key as stored: the sealed secret and its metadata.
pub struct KeyWrite<'a> {
    pub provider: &'a str,
    pub secret: Vec<u8>,
    pub last4: Option<String>,
    pub set_by: Author,
}

/// Inserts the key, or replaces the stored one (with its metadata); the row
/// as this statement left it.
pub async fn upsert(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    key: KeyWrite<'_>,
    now: DateTime<Utc>,
) -> Result<KeyModel, DbErr> {
    Entity::insert(connector_key::ActiveModel {
        space_id: Set(space_id),
        provider: Set(key.provider.to_string()),
        secret: Set(key.secret),
        created_at: Set(now),
        updated_at: Set(now),
        last4: Set(key.last4),
        set_by_user_id: Set(key.set_by.user_id),
        set_by_token_id: Set(key.set_by.token_id),
        set_by_label: Set(Some(key.set_by.label)),
    })
    .on_conflict(
        OnConflict::columns([Column::SpaceId, Column::Provider])
            .update_columns([
                Column::Secret,
                Column::UpdatedAt,
                Column::Last4,
                Column::SetByUserId,
                Column::SetByTokenId,
                Column::SetByLabel,
            ])
            .to_owned(),
    )
    .exec_with_returning(db)
    .await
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
