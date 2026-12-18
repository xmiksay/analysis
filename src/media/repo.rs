//! Data access of `media`.

use std::collections::HashMap;

use sea_orm::sea_query::OnConflict;
use sea_orm::{ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QuerySelect, Set};
use uuid::Uuid;

use crate::entity::media;

/// A `media` row.
pub type MediaModel = media::Model;

/// Inserts the rows whose URL (and key) the space does not have yet (`ON
/// CONFLICT DO NOTHING`, waiting for a concurrent insert of one to end).
pub async fn insert_new(db: &impl ConnectionTrait, mut rows: Vec<MediaModel>) -> Result<(), DbErr> {
    if rows.is_empty() {
        return Ok(());
    }
    // Rows hold their unique keys until commit: concurrent writers of
    // shared URLs take them in one order, so they never deadlock.
    rows.sort_unstable_by(|a, b| a.url.cmp(&b.url));
    let active = rows.into_iter().map(|m| media::ActiveModel {
        id: Set(m.id),
        space_id: Set(m.space_id),
        key: Set(m.key),
        url: Set(m.url),
        created_at: Set(m.created_at),
    });
    media::Entity::insert_many(active)
        .on_conflict(OnConflict::new().do_nothing().to_owned())
        .exec_without_returning(db)
        .await
        .map(drop)
}

/// The stored key of each of `urls` that has a row: url → key.
pub async fn keys_of(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    urls: Vec<String>,
) -> Result<HashMap<String, String>, DbErr> {
    let rows: Vec<(String, String)> = media::Entity::find()
        .select_only()
        .column(media::Column::Url)
        .column(media::Column::Key)
        .filter(media::Column::SpaceId.eq(space_id))
        .filter(media::Column::Url.is_in(urls))
        .into_tuple()
        .all(db)
        .await?;
    Ok(rows.into_iter().collect())
}

/// The row of `key` in the space.
pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    key: &str,
) -> Result<Option<MediaModel>, DbErr> {
    media::Entity::find()
        .filter(media::Column::SpaceId.eq(space_id))
        .filter(media::Column::Key.eq(key))
        .one(db)
        .await
}
