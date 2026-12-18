//! Data access of `media`: registration, lookups and the store queue (claims
//! under a lease, `FOR UPDATE SKIP LOCKED`, fair across spaces like the
//! article claims; results written only under the claim's lease).

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sea_orm::sea_query::OnConflict;
use sea_orm::{
    ActiveEnum, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, FromQueryResult, QueryFilter,
    QuerySelect, Set,
};
use uuid::Uuid;

use crate::domain::kinds::StoreStatus;
use crate::entity::media;
use crate::repo_util::Sql;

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
        store_status: Set(m.store_status),
        store_lease_until: Set(None),
        store_error: Set(None),
        blob_sha256: Set(None),
        stored_at: Set(None),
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

/// Queues the space's rows of `urls` that are neither stored nor queued
/// (registered for the proxy, or failed before) for the store worker; the
/// rows locked in URL order (the order of [`insert_new`]).
pub async fn queue_store(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    urls: Vec<String>,
) -> anyhow::Result<()> {
    if urls.is_empty() {
        return Ok(());
    }
    let mut q = Sql::new("");
    let (space, urls) = (q.bind(space_id), q.bind(urls));
    q.push(&format!(
        "UPDATE media SET store_status = 'pending', store_error = NULL, store_lease_until = NULL \
         WHERE id IN (SELECT id FROM media WHERE space_id = {space} AND url = ANY({urls}) \
           AND (store_status IS NULL OR store_status = 'failed') \
           ORDER BY url FOR NO KEY UPDATE)"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}

/// A claimed image download; the result is written only while the row
/// still carries `lease_until` (microseconds, as stored).
#[derive(Clone, Debug, PartialEq, Eq, FromQueryResult)]
pub struct StoreClaim {
    pub id: Uuid,
    pub space_id: Uuid,
    pub url: String,
    pub lease_until: DateTime<Utc>,
}

/// Claims up to `limit` `pending` rows that no live lease holds (fairly
/// across spaces, oldest first within one) for `lease` (database time).
pub async fn claim_store(
    db: &impl ConnectionTrait,
    lease: chrono::Duration,
    limit: u64,
) -> anyhow::Result<Vec<StoreClaim>> {
    let mut q = Sql::new("");
    let lease = format!(
        "now() + make_interval(secs => {}::float8)",
        q.bind(lease.num_seconds())
    );
    let limit = q.bind(i64::try_from(limit).unwrap_or(i64::MAX));
    let free = "m.store_status = 'pending' \
                AND (m.store_lease_until IS NULL OR m.store_lease_until <= now())";
    q.push(&format!(
        "WITH due AS (SELECT id, space_id, created_at, row_number() OVER \
           (PARTITION BY space_id ORDER BY created_at, id) AS rn FROM media m WHERE {free}), \
         busy AS (SELECT space_id, count(*) AS n FROM media WHERE store_status = 'pending' \
           AND store_lease_until > now() GROUP BY space_id) \
         UPDATE media SET store_lease_until = {lease} WHERE id IN (SELECT m.id FROM media m \
           JOIN due d ON d.id = m.id LEFT JOIN busy b ON b.space_id = d.space_id \
           WHERE d.rn <= {limit} AND {free} \
           ORDER BY d.rn + coalesce(b.n, 0), d.created_at LIMIT {limit} \
           FOR UPDATE OF m SKIP LOCKED) \
         RETURNING id, space_id, url, store_lease_until AS lease_until"
    ));
    q.all(db).await
}

/// The outcome of a claimed download: the blob, or the error text.
pub enum StoreOutcome<'a> {
    Stored { sha256: &'a str },
    Failed { error: &'a str },
}

/// Records `outcome` if the row is still `pending` under `claim`'s lease;
/// `false` when it is not (requeued meanwhile).
pub async fn record_store(
    db: &impl ConnectionTrait,
    claim: &StoreClaim,
    outcome: StoreOutcome<'_>,
) -> anyhow::Result<bool> {
    let mut q = Sql::new("");
    let (status, sha, error) = match outcome {
        StoreOutcome::Stored { sha256 } => (StoreStatus::Stored, Some(sha256), None),
        StoreOutcome::Failed { error } => (StoreStatus::Failed, None, Some(error)),
    };
    let (id, lease, status, sha, error) = (
        q.bind(claim.id),
        q.bind(claim.lease_until),
        q.bind(status.to_value()),
        q.bind(sha.map(str::to_string)),
        q.bind(error.map(str::to_string)),
    );
    q.push(&format!(
        "UPDATE media SET store_status = {status}, blob_sha256 = {sha}, store_error = {error}, \
         stored_at = CASE WHEN {sha}::text IS NULL THEN NULL ELSE now() END, \
         store_lease_until = NULL \
         WHERE id = {id} AND store_status = 'pending' AND store_lease_until = {lease}"
    ));
    Ok(db.execute(q.stmt()).await?.rows_affected() == 1)
}

/// Queues the row again when it still points to `sha256` (its object went
/// missing): the worker stores it anew.
pub async fn requeue(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
    sha256: &str,
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let (space, id, sha) = (q.bind(space_id), q.bind(id), q.bind(sha256));
    q.push(&format!(
        "UPDATE media SET store_status = 'pending', blob_sha256 = NULL, stored_at = NULL, \
         store_lease_until = NULL, store_error = NULL \
         WHERE space_id = {space} AND id = {id} AND blob_sha256 = {sha}"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}
