//! The connector columns of `series` and the sync worker's data access:
//! claiming a due series with a lease (`FOR UPDATE SKIP LOCKED`: one run of
//! a series at a time, across processes), recording the run while the lease
//! is still its own, the failed series of the work queue. Times are the
//! database's `now()`, except the next run time (computed by the app).

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use super::SeriesModel;
use crate::repo_util::Sql;

/// A connector as stored: kind, params (a JSON object), transform.
pub struct Stored<'a> {
    pub kind: &'a str,
    pub params: serde_json::Value,
    pub transform: &'a str,
}

/// A leased series. `lease_until` is the stored value: the run is recorded
/// only while the row still carries it.
#[derive(Clone, Debug, PartialEq, FromQueryResult)]
pub struct SyncClaim {
    pub id: Uuid,
    pub space_id: Uuid,
    pub slug: String,
    pub connector_kind: String,
    pub connector_params: serde_json::Value,
    pub connector_transform: String,
    /// The connector's version when claimed.
    pub version: i32,
    /// The run fetches the full history.
    pub backfill: bool,
    pub lease_until: DateTime<Utc>,
}

/// The row of a series whose last run failed.
#[derive(Debug, FromQueryResult)]
pub struct Failed {
    pub slug: String,
    pub sync_error: String,
    pub synced_at: Option<DateTime<Utc>>,
}

const FREE: &str = "(s.sync_lease_until IS NULL OR s.sync_lease_until <= now())";
const RETURNING: &str = "RETURNING s.id, s.space_id, s.slug, s.connector_kind, \
     s.connector_params, s.connector_transform, s.connector_version AS version, \
     s.sync_backfill AS backfill, s.sync_lease_until AS lease_until";

fn lease_sql(q: &mut Sql, lease: chrono::Duration) -> String {
    format!(
        "now() + make_interval(secs => {}::float8)",
        q.bind(lease.num_seconds())
    )
}

/// Sets the connector of the series (in the caller's transaction, the row
/// locked) and moves its version: due at once with a full backfill, the
/// last run's state cleared. `None`: no connector, no sync state. A run in
/// progress keeps its lease (no second run starts meanwhile); its version
/// is stale now, so it writes no points and its record only ends the lease.
pub async fn set_connector(
    db: &impl ConnectionTrait,
    series_id: Uuid,
    c: Option<Stored<'_>>,
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let id = q.bind(series_id);
    let set = match c {
        Some(c) => format!(
            "connector_kind = {}, connector_params = {}, connector_transform = {}, \
             sync_due_at = now(), sync_backfill = true",
            q.bind(c.kind),
            q.bind(c.params),
            q.bind(c.transform)
        ),
        None => "connector_kind = NULL, connector_params = NULL, connector_transform = NULL, \
                 sync_due_at = NULL, sync_backfill = false"
            .to_string(),
    };
    q.push(&format!(
        "UPDATE series SET {set}, connector_version = connector_version + 1, synced_at = NULL, \
           sync_error = NULL, synced_points = NULL, updated_at = now() WHERE id = {id}"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}

/// Claims the earliest due series of `kinds` (any space) for `lease`. A
/// pending backfill stays pending until a run of it succeeds.
pub async fn claim_due(
    db: &impl ConnectionTrait,
    kinds: &[&str],
    lease: chrono::Duration,
) -> anyhow::Result<Option<SyncClaim>> {
    let mut q = Sql::new("");
    let lease = lease_sql(&mut q, lease);
    let kinds = q.bind(kinds.iter().map(|k| k.to_string()).collect::<Vec<_>>());
    q.push(&format!(
        "WITH c AS (SELECT s.id FROM series s \
           WHERE s.connector_kind = ANY({kinds}::text[]) AND s.sync_due_at <= now() AND {FREE} \
           ORDER BY s.sync_due_at, s.id LIMIT 1 FOR UPDATE OF s SKIP LOCKED) \
         UPDATE series s SET sync_lease_until = {lease} FROM c WHERE s.id = c.id {RETURNING}"
    ));
    Ok(q.all(db).await?.into_iter().next())
}

/// Claims the series for a run now (due or not); `backfill` makes a backfill
/// pending. `None` while a run holds it (or without a connector). Waits for
/// a write holding the row (not skipped: that is no run).
pub async fn claim_one(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    series_id: Uuid,
    lease: chrono::Duration,
    backfill: bool,
) -> anyhow::Result<Option<SyncClaim>> {
    let mut q = Sql::new("");
    let lease = lease_sql(&mut q, lease);
    let (space, id, backfill) = (q.bind(space_id), q.bind(series_id), q.bind(backfill));
    q.push(&format!(
        "WITH c AS (SELECT s.id FROM series s \
           WHERE s.space_id = {space} AND s.id = {id} AND s.connector_kind IS NOT NULL \
           AND {FREE} FOR UPDATE OF s) \
         UPDATE series s SET sync_lease_until = {lease}, \
           sync_backfill = s.sync_backfill OR {backfill} FROM c WHERE s.id = c.id {RETURNING}"
    ));
    Ok(q.all(db).await?.into_iter().next())
}

/// The claimed series locked (`FOR NO KEY UPDATE`, in the caller's
/// transaction) while the lease and the connector version are still the
/// run's; `None`: they are not (lease run out, connector changed or removed,
/// series deleted).
pub async fn lock_claimed(
    db: &impl ConnectionTrait,
    claim: &SyncClaim,
) -> anyhow::Result<Option<SeriesModel>> {
    let mut q = Sql::new("");
    let (id, lease, version) = (
        q.bind(claim.id),
        q.bind(claim.lease_until),
        q.bind(claim.version),
    );
    q.push(&format!(
        "SELECT * FROM series WHERE id = {id} AND sync_lease_until = {lease} \
         AND connector_version = {version} FOR NO KEY UPDATE"
    ));
    Ok(q.all(db).await?.into_iter().next())
}

/// Ends the run's lease and, while its connector version is current,
/// records it: its error, the points written, the next due time; a success
/// settles a pending backfill. `false`: the lease is no longer this run's.
pub async fn record(
    db: &impl ConnectionTrait,
    claim: &SyncClaim,
    error: Option<&str>,
    points: i32,
    next: DateTime<Utc>,
) -> anyhow::Result<bool> {
    let mut q = Sql::new("");
    let (id, lease, version, error, points, next) = (
        q.bind(claim.id),
        q.bind(claim.lease_until),
        q.bind(claim.version),
        q.bind(error.map(str::to_string)),
        q.bind(points),
        q.bind(next),
    );
    let mine = format!("connector_version = {version}");
    q.push(&format!(
        "UPDATE series SET sync_lease_until = NULL, \
           synced_at = CASE WHEN {mine} THEN now() ELSE synced_at END, \
           sync_error = CASE WHEN {mine} THEN {error}::text ELSE sync_error END, \
           synced_points = CASE WHEN {mine} THEN {points} ELSE synced_points END, \
           sync_backfill = CASE WHEN {mine} AND {error}::text IS NULL THEN false \
             ELSE sync_backfill END, \
           sync_due_at = CASE WHEN {mine} THEN {next} ELSE sync_due_at END \
         WHERE id = {id} AND sync_lease_until = {lease}"
    ));
    Ok(db.execute(q.stmt()).await?.rows_affected() == 1)
}

/// Makes the space's series of `kinds` that failed for their key due now
/// (a key was set); the number made due.
pub async fn due_for_key(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    kinds: &[&str],
    errors: &[&str],
) -> anyhow::Result<u64> {
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    let kinds = q.bind(kinds.iter().map(|k| k.to_string()).collect::<Vec<_>>());
    let errors = q.bind(errors.iter().map(|k| k.to_string()).collect::<Vec<_>>());
    q.push(&format!(
        "UPDATE series SET sync_due_at = now() WHERE space_id = {s} \
         AND connector_kind = ANY({kinds}::text[]) AND sync_error = ANY({errors}::text[])"
    ));
    Ok(db.execute(q.stmt()).await?.rows_affected())
}

/// The space's series whose last run failed, by slug.
pub async fn failed(db: &impl ConnectionTrait, space_id: Uuid) -> anyhow::Result<Vec<Failed>> {
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    q.push(&format!(
        "SELECT slug, sync_error, synced_at FROM series \
         WHERE space_id = {s} AND sync_error IS NOT NULL ORDER BY slug"
    ));
    q.all(db).await
}
