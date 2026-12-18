//! Data access of `blobs` and of the `jobs` lease rows. Times are the
//! database's `now()`.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use crate::repo_util::Sql;

/// A blob that no row references: no media row, attachment (its file) or
/// attachment figure.
const UNREFERENCED: &str = "NOT EXISTS (SELECT 1 FROM media m \
     WHERE m.space_id = b.space_id AND m.blob_sha256 = b.sha256) \
     AND NOT EXISTS (SELECT 1 FROM attachments a \
     WHERE a.space_id = b.space_id AND a.blob_sha256 = b.sha256) \
     AND NOT EXISTS (SELECT 1 FROM attachment_figures f \
     WHERE f.space_id = b.space_id AND f.sha256 = b.sha256)";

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
         ON CONFLICT (space_id, sha256) DO UPDATE SET size = EXCLUDED.size"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}

/// `created_at` older than `age` seconds and unreferenced (all spaces).
fn garbage(q: &mut Sql, age: chrono::Duration) -> String {
    let age = q.bind(age.num_seconds());
    format!("b.created_at < now() - make_interval(secs => {age}::float8) AND {UNREFERENCED}")
}

/// Deletes the rows older than `age` that nothing references, skipping rows
/// a writer holds ([`keep`]); the number deleted.
pub async fn delete_garbage(
    db: &impl ConnectionTrait,
    age: chrono::Duration,
) -> anyhow::Result<u64> {
    let mut q = Sql::new("");
    let cond = garbage(&mut q, age);
    q.push(&format!(
        "DELETE FROM blobs WHERE (space_id, sha256) IN (SELECT b.space_id, b.sha256 \
         FROM blobs b WHERE {cond} FOR UPDATE SKIP LOCKED)"
    ));
    Ok(db.execute(q.stmt()).await?.rows_affected())
}

/// How many rows [`delete_garbage`] would delete.
pub async fn count_garbage(
    db: &impl ConnectionTrait,
    age: chrono::Duration,
) -> anyhow::Result<u64> {
    let mut q = Sql::new("");
    let cond = garbage(&mut q, age);
    q.push(&format!("SELECT count(*) FROM blobs b WHERE {cond}"));
    q.count(db).await
}

#[derive(FromQueryResult)]
struct Key {
    space_id: Uuid,
    sha256: String,
}

/// Which of `keys` have a row.
pub async fn existing(
    db: &impl ConnectionTrait,
    keys: &[(Uuid, String)],
) -> anyhow::Result<HashSet<(Uuid, String)>> {
    if keys.is_empty() {
        return Ok(HashSet::new());
    }
    let mut q = Sql::new("");
    let spaces: Vec<Uuid> = keys.iter().map(|(s, _)| *s).collect();
    let shas: Vec<String> = keys.iter().map(|(_, h)| h.clone()).collect();
    let (spaces, shas) = (q.bind(spaces), q.bind(shas));
    q.push(&format!(
        "SELECT space_id, sha256 FROM blobs WHERE (space_id, sha256) IN \
         (SELECT * FROM unnest({spaces}::uuid[], {shas}::text[]))"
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
