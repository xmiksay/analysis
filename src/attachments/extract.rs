//! The extraction worker: turns the `pending` PDFs into markdown + figures.
//! Runs only with a blob storage configured (the files are there).
//!
//! Like the article worker: claim one row per free slot (lease [`LEASE`],
//! `FOR UPDATE SKIP LOCKED`, fair across spaces), read the file, extract it
//! ([`pdf::extract`]: 60 s, 300 pages), write the figures' blobs
//! (`blobs::service::put`: each row, then its object), then in one transaction, only under the claim's
//! lease (else rolled back: the blobs are the GC's): the result on the
//! attachment, the news items awaiting it (+ their links), the figures'
//! blob rows and figure rows. A storage failure records nothing (logged;
//! claimed again after the lease).

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use sea_orm::{DatabaseConnection, TransactionTrait};
use tokio::sync::Semaphore;
use tokio::time::MissedTickBehavior;

use super::pdf;
use super::repo::{self, ExtractClaim};
use crate::blobs;
use crate::domain::news;
use crate::error::AppError;
use crate::ingest::{self, Slot};
use crate::storage::{self, Storage};

pub const TICK: Duration = Duration::from_secs(10);
/// A crashed worker's claims are claimed again after it (≫ [`pdf::TIMEOUT`]).
pub const LEASE: chrono::Duration = chrono::Duration::minutes(10);
/// Extractions at once in this process (pdfium serializes its calls anyway).
pub const SLOTS: usize = 2;
/// The stored error of a claimed file the storage does not have.
pub const MISSING: &str = "file missing in the storage";

/// Process-wide: a timed-out extraction still running keeps its slot across
/// rounds, so stuck jobs cannot pile up.
static SLOTS_FREE: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(SLOTS)));

/// Extracts one claimed PDF (temporary file in `dir`) and records the
/// result; `false` when the claim was lost meanwhile (nothing recorded).
pub async fn process(
    db: &DatabaseConnection,
    storage: &Storage,
    dir: &Path,
    claim: &ExtractClaim,
    slot: &Slot,
) -> Result<bool, AppError> {
    let key = storage::blob_key(claim.space_id, &claim.sha256);
    let result = match storage.get(&key).await {
        Ok(bytes) => pdf::extract(claim.id, bytes, dir, slot).await,
        Err(storage::Error::NotFound) => Err(MISSING),
        Err(e) => return Err(AppError::Unavailable(e.into())),
    };
    let mut figures = Vec::new();
    if let Ok(done) = &result {
        for f in &done.figures {
            let sha =
                blobs::service::put(db, storage, claim.space_id, f.bytes.clone(), f.content_type)
                    .await?;
            figures.push((sha, f.bytes.len(), f.content_type));
        }
    }
    if let Err(error) = &result {
        tracing::debug!(attachment = %claim.id, %error, "extraction failed");
    }
    let text = result.as_ref().map(|d| d.markdown.as_str()).map_err(|e| *e);
    let txn = db.begin().await?;
    if !repo::record_extract(&txn, claim, text).await? {
        txn.rollback().await?;
        return Ok(false);
    }
    let finished = news::repo::finish_pdf_articles(&txn, claim.space_id, claim.id, text).await?;
    for id in finished {
        news::service::relink_id(&txn, claim.space_id, id).await?;
    }
    if result.is_ok() {
        for (sha, size, content_type) in &figures {
            blobs::service::keep(&txn, claim.space_id, sha, *size, content_type).await?;
        }
        let shas = figures.into_iter().map(|(sha, _, _)| sha).collect();
        repo::replace_figures(&txn, claim.space_id, claim.id, shas).await?;
    }
    txn.commit().await?;
    Ok(true)
}

/// Extracts the pending PDFs, one per free slot, until none is claimable;
/// the number claimed.
pub async fn extract_due(
    db: &DatabaseConnection,
    storage: &Storage,
    dir: &Path,
) -> Result<usize, AppError> {
    ingest::drain(
        &SLOTS_FREE,
        || async { Ok(repo::claim_extracts(db, LEASE, 1).await?.pop()) },
        |claim: ExtractClaim, slot| {
            let (db, storage, dir) = (db.clone(), storage.clone(), dir.to_path_buf());
            async move {
                // The lease runs out and the extraction is claimed again.
                if let Err(e) = process(&db, &storage, &dir, &claim, &slot).await {
                    tracing::warn!(attachment = %claim.id, error = %e, "extraction not recorded");
                }
            }
        },
    )
    .await
}

/// Starts the extraction worker (temporary files in `dir`).
pub fn spawn(db: DatabaseConnection, storage: Storage, dir: PathBuf) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            if let Err(e) = extract_due(&db, &storage, &dir).await {
                tracing::warn!(error = %e, "extraction round failed");
            }
        }
    });
}
