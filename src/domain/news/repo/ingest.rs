//! A feed's batch: the dedup lookups and the one multi-row insert of
//! `news::service::ingest`, and the lock a feed delete takes on its news.

use std::collections::HashSet;

use sea_orm::sea_query::{LockType, OnConflict};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
};
use uuid::Uuid;

use super::{NewsModel, active};
use crate::entity::news;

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
    // Rows are inserted in VALUES order, each holding its unique keys until
    // commit: two feeds sharing entries must take them in one order or each
    // waits for the other's. The canonical URL is the only key concurrent
    // ingests share (the guid key is per feed, a feed is polled under a lease).
    let mut items = items;
    items.sort_unstable_by(|a, b| a.canonical_url.cmp(&b.canonical_url));
    news::Entity::insert_many(items.into_iter().map(active))
        .on_conflict(OnConflict::new().do_nothing().to_owned())
        .exec_with_returning_keys(db)
        .await
}

/// Locks the news of feed `feed_id` (`FOR NO KEY UPDATE`, in id order, as
/// every multi-row news lock): its delete then nulls their `feed_id` (the FK's
/// `SET NULL`) without waiting for a row in scan order.
pub async fn lock_of_feed(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    feed_id: Uuid,
) -> Result<(), DbErr> {
    news::Entity::find()
        .select_only()
        .column(news::Column::Id)
        .filter(news::Column::SpaceId.eq(space_id))
        .filter(news::Column::FeedId.eq(feed_id))
        .order_by_asc(news::Column::Id)
        .lock(LockType::NoKeyUpdate)
        .into_tuple::<Uuid>()
        .all(db)
        .await
        .map(drop)
}
