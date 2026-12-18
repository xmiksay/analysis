//! The blob GC: once a day (one replica: the `jobs` lease row `gc`) and by
//! `analysis gc [--dry-run]`.
//!
//! 1. **Rows**: a `blobs` row that nothing references (no media row,
//!    attachment or attachment figure) and that is older than [`AGE`] is deleted — `FOR UPDATE
//!    SKIP LOCKED`, so a row a writer holds (just stored or referenced, see
//!    [`service::keep`](super::service::keep)) is left for the next run.
//! 2. **Objects**: every object of the storage is listed; one named
//!    `{space_id}/blobs/{sha256}` that has no `blobs` row and was last
//!    modified more than [`AGE`] ago is deleted (a deleted space's rows are
//!    gone, so its objects go too). Other keys are left alone.
//!
//! An upload writes the object first and its row after (in the transaction
//! that references it): the age guard keeps the object meanwhile, and an
//! upload of the same bytes rewrites the object, renewing its age. What it
//! cannot cover is an upload of exactly an orphaned object's bytes between
//! the GC's row check and its delete; serving then finds the object missing,
//! falls back to the proxy and queues the image again.

use std::collections::HashSet;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use chrono::Utc;
use futures_util::StreamExt as _;
use sea_orm::DatabaseConnection;
use uuid::Uuid;

use super::repo;
use crate::storage::{self, Object, Storage};

/// How old an unreferenced row or an object without a row must be to go.
pub const AGE: chrono::Duration = chrono::Duration::hours(24);
/// How often a replica checks whether the daily run is due.
pub const TICK: Duration = Duration::from_secs(3600);
/// How long a run holds the `gc` lease (another replica may start after it).
pub const LEASE: chrono::Duration = chrono::Duration::hours(1);
/// The daily run's spacing (from the end of the last completed one).
pub const EVERY: chrono::Duration = chrono::Duration::hours(24);
const JOB: &str = "gc";
/// Objects checked against the rows per query.
const BATCH: usize = 500;

/// What a run deleted (or, dry, would delete) and kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Collected {
    /// Unreferenced `blobs` rows.
    pub rows: u64,
    /// Objects without a row.
    pub objects: u64,
    /// Objects without a row, younger than [`AGE`].
    pub young: u64,
    /// Objects with a row.
    pub kept: u64,
    /// Objects that are not blobs (left alone).
    pub other: u64,
}

/// One pass over the rows and the objects (see the module docs); `dry`:
/// count only.
pub async fn collect(db: &DatabaseConnection, storage: &Storage, dry: bool) -> Result<Collected> {
    let mut done = Collected {
        rows: if dry {
            repo::count_garbage(db, AGE).await
        } else {
            repo::delete_garbage(db, AGE).await
        }
        .context("blob rows")?,
        ..Collected::default()
    };
    let cutoff = Utc::now() - AGE;
    let mut candidates: Vec<(Object, Uuid, String)> = Vec::new();
    let mut objects = storage.list(None);
    while let Some(object) = objects.next().await {
        let object = object.context("list the storage")?;
        let Some((space, sha)) = storage::parse_blob_key(&object.key) else {
            done.other += 1;
            continue;
        };
        if object.last_modified >= cutoff {
            // Young: in an upload, or its row may still come.
            done.young += 1;
            continue;
        }
        candidates.push((object, space, sha));
        if candidates.len() >= BATCH {
            sweep(db, storage, std::mem::take(&mut candidates), dry, &mut done).await?;
        }
    }
    sweep(db, storage, candidates, dry, &mut done).await?;
    Ok(done)
}

/// Deletes the `candidates` that have no row.
async fn sweep(
    db: &DatabaseConnection,
    storage: &Storage,
    candidates: Vec<(Object, Uuid, String)>,
    dry: bool,
    done: &mut Collected,
) -> Result<()> {
    let keys: Vec<(Uuid, String)> = candidates.iter().map(|(_, s, h)| (*s, h.clone())).collect();
    let rows: HashSet<(Uuid, String)> = repo::existing(db, &keys).await.context("blob rows")?;
    for ((object, _, _), key) in candidates.into_iter().zip(keys) {
        if rows.contains(&key) {
            done.kept += 1;
            continue;
        }
        if !dry {
            storage
                .delete(&object.key)
                .await
                .context("delete an object")?;
        }
        done.objects += 1;
    }
    Ok(())
}

/// A run under the `gc` lease: `every` = only when the last completed run is
/// that old (the daily task); `None` without the lease (held, or not due).
async fn leased(
    db: &DatabaseConnection,
    storage: &Storage,
    every: Option<chrono::Duration>,
) -> Result<Option<Collected>> {
    let Some(lease) = repo::claim_job(db, JOB, LEASE, every)
        .await
        .context("claim the gc lease")?
    else {
        return Ok(None);
    };
    let ran = collect(db, storage, false).await;
    repo::finish_job(db, JOB, lease, ran.is_ok())
        .await
        .context("release the gc lease")?;
    ran.map(Some)
}

/// `analysis gc`: a run now (`dry`: counts only, without the lease); fails
/// while another run holds the lease.
pub async fn run_now(db: &DatabaseConnection, storage: &Storage, dry: bool) -> Result<Collected> {
    if dry {
        return collect(db, storage, true).await;
    }
    match leased(db, storage, None).await? {
        Some(done) => Ok(done),
        None => bail!("another gc run holds the lease; try again later"),
    }
}

/// Checks every [`TICK`] (the first at once) whether the daily run is due
/// and runs it; the counts and failures are logged.
pub fn spawn(db: DatabaseConnection, storage: Storage) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(TICK);
        loop {
            tick.tick().await;
            match leased(&db, &storage, Some(EVERY)).await {
                Ok(Some(c)) => tracing::info!(
                    rows = c.rows,
                    objects = c.objects,
                    young = c.young,
                    kept = c.kept,
                    other = c.other,
                    "blob gc done"
                ),
                Ok(None) => {}
                Err(e) => tracing::warn!(error = %format!("{e:#}"), "blob gc failed"),
            }
        }
    })
}
