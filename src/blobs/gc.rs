//! The blob GC: once a day (one replica: the `jobs` lease row `gc`) and by
//! `analysis gc [--dry-run]`.
//!
//! 1. **Rows**: a `blobs` row that nothing references (no media row,
//!    attachment, attachment figure, share image or share document) and that is older than [`AGE`] is deleted — `FOR UPDATE
//!    SKIP LOCKED`, so a row a writer holds (just stored or referenced, see
//!    [`service::keep`](super::service::keep)) is left for the next run.
//! 2. **Objects**: every object of the storage is listed; one named
//!    `{space_id}/blobs/{sha256}` that has no `blobs` row and was last
//!    modified more than [`AGE`] ago is deleted (a deleted space's rows are
//!    gone, so its objects go too). Other keys are left alone.
//!
//! Every step runs in small batches; a leased run renews its lease after
//! each (a lost lease ends the run). A database error ends the run; an
//! object the storage fails to delete is logged and counted
//! ([`Collected::failed`]) and the run goes on with the next one.
//!
//! A writer ([`service::put`](super::service::put)) upserts and commits the
//! row before it writes the object, and the object step takes each key it
//! deletes as a claim: a [`repo::GC_CLAIM`] row inserted `ON CONFLICT DO
//! NOTHING` in a transaction that deletes the object and is then rolled
//! back. A row already there (or a writer's uncommitted insert, waited for)
//! means skip; a writer arriving meanwhile waits for the rollback, then
//! inserts its row and writes the object again. The row step locks its
//! candidates `FOR UPDATE SKIP LOCKED` and deletes those still unreferenced
//! in a second statement (a fresh snapshot: a reference committed in
//! between keeps its row).

use std::collections::HashSet;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use chrono::{DateTime, Utc};
use futures_util::StreamExt as _;
use sea_orm::{DatabaseConnection, TransactionTrait};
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
    /// Objects without a row the storage failed to delete (logged; the
    /// next run tries again).
    pub failed: u64,
}

/// What became of one object without a row.
enum Swept {
    Deleted,
    /// A row turned up (the claim was not inserted).
    Kept,
    /// The storage failed to delete it.
    Failed,
}

/// One pass over the rows and the objects (see the module docs) without
/// the lease; `dry`: count only.
pub async fn collect(db: &DatabaseConnection, storage: &Storage, dry: bool) -> Result<Collected> {
    let mut run = Run::new(db, storage, dry, None);
    run.pass().await?;
    Ok(run.done)
}

/// A pass in progress.
struct Run<'a> {
    db: &'a DatabaseConnection,
    storage: &'a Storage,
    dry: bool,
    /// The `gc` lease held (`lease_until` as stored), renewed per batch.
    lease: Option<DateTime<Utc>>,
    done: Collected,
}

impl<'a> Run<'a> {
    fn new(
        db: &'a DatabaseConnection,
        storage: &'a Storage,
        dry: bool,
        lease: Option<DateTime<Utc>>,
    ) -> Self {
        Self {
            db,
            storage,
            dry,
            lease,
            done: Collected::default(),
        }
    }

    async fn pass(&mut self) -> Result<()> {
        self.rows().await?;
        let cutoff = Utc::now() - AGE;
        let mut candidates: Vec<(Object, Uuid, String)> = Vec::new();
        let mut objects = self.storage.list(None);
        while let Some(object) = objects.next().await {
            let object = object.context("list the storage")?;
            let Some((space, sha)) = storage::parse_blob_key(&object.key) else {
                self.done.other += 1;
                continue;
            };
            if object.last_modified >= cutoff {
                // Young: left for a day whatever its row (a margin; a
                // writer commits the row before the object anyway).
                self.done.young += 1;
                continue;
            }
            candidates.push((object, space, sha));
            if candidates.len() >= BATCH {
                self.sweep(std::mem::take(&mut candidates)).await?;
            }
        }
        self.sweep(candidates).await
    }

    /// The row step, [`BATCH`] rows per transaction.
    async fn rows(&mut self) -> Result<()> {
        if self.dry {
            self.done.rows = repo::count_garbage(self.db, AGE)
                .await
                .context("count blob rows")?;
            return Ok(());
        }
        loop {
            let txn = self.db.begin().await.context("begin")?;
            let keys = repo::lock_garbage(&txn, AGE, BATCH as u64)
                .await
                .context("lock blob rows")?;
            self.done.rows += repo::delete_unreferenced(&txn, &keys)
                .await
                .context("delete blob rows")?;
            txn.commit().await.context("commit blob rows")?;
            self.renew().await?;
            if keys.len() < BATCH {
                return Ok(());
            }
        }
    }

    /// Deletes the `candidates` that have no row, each under a claim.
    async fn sweep(&mut self, candidates: Vec<(Object, Uuid, String)>) -> Result<()> {
        let keys: Vec<(Uuid, String)> =
            candidates.iter().map(|(_, s, h)| (*s, h.clone())).collect();
        // A dry run sees the rows the row step would have deleted as gone.
        let minus = self.dry.then_some(AGE);
        let rows: HashSet<(Uuid, String)> = repo::existing(self.db, &keys, minus)
            .await
            .context("blob rows")?;
        for ((object, space, sha), key) in candidates.into_iter().zip(keys) {
            let swept = if rows.contains(&key) {
                Swept::Kept
            } else if self.dry {
                Swept::Deleted
            } else {
                self.delete(&object, space, &sha).await?
            };
            match swept {
                Swept::Deleted => self.done.objects += 1,
                Swept::Kept => self.done.kept += 1,
                Swept::Failed => self.done.failed += 1,
            }
        }
        self.renew().await
    }

    /// Deletes the object of a key without a row under the GC's claim. A
    /// storage error is logged and reported ([`Swept::Failed`]), a database
    /// error returned.
    async fn delete(&self, object: &Object, space: Uuid, sha: &str) -> Result<Swept> {
        let txn = self.db.begin().await.context("begin")?;
        if !repo::claim_orphan(&txn, space, sha)
            .await
            .context("claim a blob key")?
        {
            txn.rollback().await.context("rollback")?;
            return Ok(Swept::Kept);
        }
        let deleted = self.storage.delete(&object.key).await;
        // The claim row never commits; a writer waiting on it goes on.
        txn.rollback().await.context("release the claim")?;
        Ok(match deleted {
            Ok(()) => Swept::Deleted,
            Err(e) => {
                tracing::warn!(key = %object.key, error = %e, "blob gc: delete an object");
                Swept::Failed
            }
        })
    }

    /// Renews the lease, if held; a lost one ends the run.
    async fn renew(&mut self) -> Result<()> {
        if let Some(until) = self.lease {
            let renewed = repo::renew_job(self.db, JOB, until, LEASE)
                .await
                .context("renew the gc lease")?;
            self.lease = Some(renewed.context("lost the gc lease")?);
        }
        Ok(())
    }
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
    let mut run = Run::new(db, storage, false, Some(lease));
    let ran = run.pass().await;
    if let Some(until) = run.lease {
        repo::finish_job(db, JOB, until, ran.is_ok())
            .await
            .context("release the gc lease")?;
    }
    ran.map(|()| Some(run.done))
}

/// `analysis gc`: a run now (`dry`: counts only, without the lease); fails
/// while another run holds the lease. Objects that failed to delete are in
/// [`Collected::failed`], not an error (the run completed).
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
                    failed = c.failed,
                    "blob gc done"
                ),
                Ok(None) => {}
                Err(e) => tracing::warn!(error = %format!("{e:#}"), "blob gc failed"),
            }
        }
    })
}
