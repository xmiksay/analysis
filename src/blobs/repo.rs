//! Data access of `blobs` and of the `jobs` lease rows. Times are the
//! database's `now()`.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use crate::repo_util::Sql;

/// A blob that no row references: no media row, attachment (its file),
/// attachment figure, share image or share document.
const UNREFERENCED: &str = "NOT EXISTS (SELECT 1 FROM media m \
     WHERE m.space_id = b.space_id AND m.blob_sha256 = b.sha256) \
     AND NOT EXISTS (SELECT 1 FROM attachments a \
     WHERE a.space_id = b.space_id AND a.blob_sha256 = b.sha256) \
     AND NOT EXISTS (SELECT 1 FROM attachment_figures f \
     WHERE f.space_id = b.space_id AND f.sha256 = b.sha256) \
     AND NOT EXISTS (SELECT 1 FROM share_images si \
     WHERE si.space_id = b.space_id AND si.sha256 = b.sha256) \
     AND NOT EXISTS (SELECT 1 FROM share_documents sd \
     WHERE sd.space_id = b.space_id AND sd.sha256 = b.sha256)";

/// The `content_type` of the GC's claim row ([`claim_orphan`]): it is
/// rolled back in the transaction that inserted it, so no committed row
/// ever carries it.
pub const GC_CLAIM: &str = "application/x-gc-claim";

/// Upserts the row of a blob about to be written and resets its
/// `created_at` (young: the row GC leaves it for a day); committed before
/// the object is written. Waits for a GC holding the key
/// ([`claim_orphan`]), then inserts.
pub async fn register(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    sha256: &str,
    size: i64,
    content_type: &str,
) -> anyhow::Result<()> {
    upsert(
        db,
        space_id,
        sha256,
        size,
        content_type,
        ", created_at = now()",
    )
    .await
}

/// Inserts the row or, when it exists, locks it (`ON CONFLICT DO UPDATE`
/// waits for a concurrent delete and then inserts): either way it exists and
/// is held until commit.
pub async fn keep(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    sha256: &str,
    size: i64,
    content_type: &str,
) -> anyhow::Result<()> {
    upsert(db, space_id, sha256, size, content_type, "").await
}

/// [`keep`] of several rows in one statement, taken in SHA-256 order; `rows`
/// `(sha256, size, content_type)` with distinct SHA-256s (a key twice fails
/// the upsert).
pub async fn keep_all(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    rows: &[(&str, i64, &str)],
) -> anyhow::Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let mut q = Sql::new("");
    let shas: Vec<String> = rows.iter().map(|r| r.0.to_string()).collect();
    let sizes: Vec<i64> = rows.iter().map(|r| r.1).collect();
    let types: Vec<String> = rows.iter().map(|r| r.2.to_string()).collect();
    let (space, shas, sizes, types) =
        (q.bind(space_id), q.bind(shas), q.bind(sizes), q.bind(types));
    q.push(&format!(
        "INSERT INTO blobs (space_id, sha256, size, content_type) \
         SELECT {space}, r.sha, r.size, r.ct \
         FROM unnest({shas}::text[], {sizes}::bigint[], {types}::text[]) AS r(sha, size, ct) \
         ORDER BY r.sha \
         ON CONFLICT (space_id, sha256) DO UPDATE \
         SET size = EXCLUDED.size, content_type = EXCLUDED.content_type"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}

async fn upsert(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    sha256: &str,
    size: i64,
    content_type: &str,
    also: &str,
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let (space, sha, size, ct) = (
        q.bind(space_id),
        q.bind(sha256),
        q.bind(size),
        q.bind(content_type),
    );
    q.push(&format!(
        "INSERT INTO blobs (space_id, sha256, size, content_type) \
         VALUES ({space}, {sha}, {size}, {ct}) \
         ON CONFLICT (space_id, sha256) DO UPDATE \
         SET size = EXCLUDED.size, content_type = EXCLUDED.content_type{also}"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}

/// The GC's claim on the key of an object without a row: inserts a
/// [`GC_CLAIM`] row unless one exists (`ON CONFLICT DO NOTHING`, which waits
/// for an uncommitted writer's insert). `true`: the object may go —
/// claimed, or its space is gone (no writer can add a row for it). The
/// caller deletes the object and rolls the transaction back: a writer's
/// [`register`] of the key waits for it meanwhile.
pub async fn claim_orphan(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    sha256: &str,
) -> anyhow::Result<bool> {
    let mut q = Sql::new("");
    let (space, sha, ct) = (q.bind(space_id), q.bind(sha256), q.bind(GC_CLAIM));
    q.push(&format!(
        "WITH claim AS (INSERT INTO blobs (space_id, sha256, size, content_type) \
         SELECT {space}, {sha}, 0, {ct} WHERE EXISTS (SELECT 1 FROM spaces WHERE id = {space}) \
         ON CONFLICT (space_id, sha256) DO NOTHING RETURNING 1) \
         SELECT (EXISTS (SELECT 1 FROM claim) \
         OR NOT EXISTS (SELECT 1 FROM spaces WHERE id = {space})) AS free"
    ));
    let rows: Vec<Free> = q.all(db).await?;
    Ok(rows.into_iter().next().is_some_and(|f| f.free))
}

#[derive(FromQueryResult)]
struct Free {
    free: bool,
}

/// `created_at` older than `age` seconds and unreferenced (all spaces).
fn garbage(q: &mut Sql, age: chrono::Duration) -> String {
    let age = q.bind(age.num_seconds());
    format!("b.created_at < now() - make_interval(secs => {age}::float8) AND {UNREFERENCED}")
}

/// Locks up to `limit` garbage rows older than `age` (`FOR UPDATE SKIP
/// LOCKED`: a row a writer holds is skipped); their keys.
pub async fn lock_garbage(
    db: &impl ConnectionTrait,
    age: chrono::Duration,
    limit: u64,
) -> anyhow::Result<Vec<(Uuid, String)>> {
    let mut q = Sql::new("");
    let cond = garbage(&mut q, age);
    let limit = q.bind(i64::try_from(limit).unwrap_or(i64::MAX));
    q.push(&format!(
        "SELECT b.space_id, b.sha256 FROM blobs b WHERE {cond} \
         ORDER BY b.space_id, b.sha256 LIMIT {limit} FOR UPDATE SKIP LOCKED"
    ));
    let rows: Vec<Key> = q.all(db).await?;
    Ok(rows.into_iter().map(|k| (k.space_id, k.sha256)).collect())
}

/// Deletes those of `keys` (locked by [`lock_garbage`]) that are still
/// unreferenced — a statement of its own, so its snapshot sees a reference
/// committed before the lock; the number deleted.
pub async fn delete_unreferenced(
    db: &impl ConnectionTrait,
    keys: &[(Uuid, String)],
) -> anyhow::Result<u64> {
    if keys.is_empty() {
        return Ok(0);
    }
    let mut q = Sql::new("");
    let set = in_keys(&mut q, keys);
    q.push(&format!(
        "DELETE FROM blobs b WHERE (b.space_id, b.sha256) IN {set} AND {UNREFERENCED}"
    ));
    Ok(db.execute(q.stmt()).await?.rows_affected())
}

/// How many rows the row GC would delete now.
pub async fn count_garbage(
    db: &impl ConnectionTrait,
    age: chrono::Duration,
) -> anyhow::Result<u64> {
    let mut q = Sql::new("");
    let cond = garbage(&mut q, age);
    q.push(&format!("SELECT count(*) FROM blobs b WHERE {cond}"));
    q.count(db).await
}

/// `(SELECT * FROM unnest(spaces, shas))` of `keys`, bound to `q`.
fn in_keys(q: &mut Sql, keys: &[(Uuid, String)]) -> String {
    let spaces: Vec<Uuid> = keys.iter().map(|(s, _)| *s).collect();
    let shas: Vec<String> = keys.iter().map(|(_, h)| h.clone()).collect();
    let (spaces, shas) = (q.bind(spaces), q.bind(shas));
    format!("(SELECT * FROM unnest({spaces}::uuid[], {shas}::text[]))")
}

#[derive(FromQueryResult)]
struct Key {
    space_id: Uuid,
    sha256: String,
}

/// Which of `keys` have a row; `minus_garbage`: not counting the rows the
/// row GC would delete with that age (a dry run's view).
pub async fn existing(
    db: &impl ConnectionTrait,
    keys: &[(Uuid, String)],
    minus_garbage: Option<chrono::Duration>,
) -> anyhow::Result<HashSet<(Uuid, String)>> {
    if keys.is_empty() {
        return Ok(HashSet::new());
    }
    let mut q = Sql::new("");
    let set = in_keys(&mut q, keys);
    let minus = match minus_garbage {
        Some(age) => format!(" AND NOT ({})", garbage(&mut q, age)),
        None => String::new(),
    };
    q.push(&format!(
        "SELECT b.space_id, b.sha256 FROM blobs b WHERE (b.space_id, b.sha256) IN {set}{minus}"
    ));
    let rows: Vec<Key> = q.all(db).await?;
    Ok(rows.into_iter().map(|k| (k.space_id, k.sha256)).collect())
}

#[derive(FromQueryResult)]
struct Lease {
    lease_until: DateTime<Utc>,
}

/// Leases the job `name` for `lease` when no live lease holds it and, with
/// `every`, its last completed run is at least that old (or none); the
/// lease (as stored) or `None`.
pub async fn claim_job(
    db: &impl ConnectionTrait,
    name: &str,
    lease: chrono::Duration,
    every: Option<chrono::Duration>,
) -> anyhow::Result<Option<DateTime<Utc>>> {
    let mut q = Sql::new("");
    let name = q.bind(name);
    let lease = q.bind(lease.num_seconds());
    let due = match every {
        Some(every) => format!(
            " AND (jobs.last_run_at IS NULL OR jobs.last_run_at \
               <= now() - make_interval(secs => {}::float8))",
            q.bind(every.num_seconds())
        ),
        None => String::new(),
    };
    q.push(&format!(
        "INSERT INTO jobs (name, lease_until) \
         VALUES ({name}, now() + make_interval(secs => {lease}::float8)) \
         ON CONFLICT (name) DO UPDATE SET lease_until = EXCLUDED.lease_until \
         WHERE jobs.lease_until <= now(){due} RETURNING lease_until"
    ));
    let rows: Vec<Lease> = q.all(db).await?;
    Ok(rows.into_iter().next().map(|l| l.lease_until))
}

/// Ends the lease `lease_until` of `name`; `completed` records the run.
pub async fn finish_job(
    db: &impl ConnectionTrait,
    name: &str,
    lease_until: DateTime<Utc>,
    completed: bool,
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let (name, lease) = (q.bind(name), q.bind(lease_until));
    let ran = if completed {
        ", last_run_at = now()"
    } else {
        ""
    };
    q.push(&format!(
        "UPDATE jobs SET lease_until = now(){ran} WHERE name = {name} AND lease_until = {lease}"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}

/// Extends the lease `lease_until` of `name` to `lease` from now; the new
/// lease, `None` when it was lost (ran out and taken).
pub async fn renew_job(
    db: &impl ConnectionTrait,
    name: &str,
    lease_until: DateTime<Utc>,
    lease: chrono::Duration,
) -> anyhow::Result<Option<DateTime<Utc>>> {
    let mut q = Sql::new("");
    let (name, until, lease) = (
        q.bind(name),
        q.bind(lease_until),
        q.bind(lease.num_seconds()),
    );
    q.push(&format!(
        "UPDATE jobs SET lease_until = now() + make_interval(secs => {lease}::float8) \
         WHERE name = {name} AND lease_until = {until} RETURNING lease_until"
    ));
    let rows: Vec<Lease> = q.all(db).await?;
    Ok(rows.into_iter().next().map(|l| l.lease_until))
}
