//! The store worker: downloads the queued images of `store` sources once and
//! keeps them as blobs. Runs only with a blob storage configured; without one
//! the queue just waits (and `GET` serves through the proxy).
//!
//! Like the article worker: claim one `pending` row per free slot (lease
//! [`LEASE`], `FOR UPDATE SKIP LOCKED`, fair across spaces), download it
//! through the ingest [`Fetcher`] with the proxy's checks ([`download`]: the
//! egress rule, 10 s, 5 MiB, a raster image by its bytes), write the object,
//! then in one transaction the `blobs` row (inserted or locked) and the
//! media row's result — only under the claim's lease, else rolled back (the
//! object is the GC's). A failed download is recorded (`failed` + the
//! reason; a later registration queues it again); a storage failure leaves
//! the row for another claim after the lease.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use sea_orm::{DatabaseConnection, TransactionTrait};
use tokio::sync::Semaphore;
use tokio::time::MissedTickBehavior;

use super::repo::{self, StoreClaim, StoreOutcome};
use super::service::download;
use crate::blobs;
use crate::error::AppError;
use crate::ingest::{self, Fetcher};
use crate::storage::Storage;

pub const TICK: Duration = Duration::from_secs(10);
/// A crashed worker's claims are claimed again after it.
pub const LEASE: chrono::Duration = chrono::Duration::minutes(10);
/// Downloads at once in this process (each buffers up to 5 MiB).
pub const SLOTS: usize = 2;

/// Downloads and stores one claimed image; `false` when the claim was lost
/// meanwhile (nothing recorded).
pub async fn process(
    db: &DatabaseConnection,
    fetcher: &Fetcher,
    storage: &Storage,
    claim: &StoreClaim,
) -> Result<bool, AppError> {
    let image = match download(fetcher, &claim.url, fetcher.timeouts.media).await {
        Ok(image) => image,
        Err(error) => {
            tracing::debug!(media = %claim.id, %error, "image not stored");
            let failed = StoreOutcome::Failed { error: &error };
            return Ok(repo::record_store(db, claim, failed).await?);
        }
    };
    let size = image.bytes.len();
    let sha = blobs::service::put(storage, claim.space_id, image.bytes)
        .await
        .context("write the image blob")?;
    let txn = db.begin().await?;
    blobs::service::keep(&txn, claim.space_id, &sha, size, image.content_type).await?;
    let stored = StoreOutcome::Stored { sha256: &sha };
    if repo::record_store(&txn, claim, stored).await? {
        txn.commit().await?;
        Ok(true)
    } else {
        txn.rollback().await?;
        Ok(false)
    }
}

/// Stores queued images, one per free slot, until none is claimable; the
/// number claimed.
pub async fn store_due(
    db: &DatabaseConnection,
    fetcher: &Fetcher,
    storage: &Storage,
) -> Result<usize, AppError> {
    let slots = Arc::new(Semaphore::new(SLOTS));
    ingest::drain(
        &slots,
        || async { Ok(repo::claim_store(db, LEASE, 1).await?.pop()) },
        |claim: StoreClaim, _slot| {
            let (db, fetcher, storage) = (db.clone(), fetcher.clone(), storage.clone());
            async move {
                // The lease runs out and the image is claimed again.
                if let Err(e) = process(&db, &fetcher, &storage, &claim).await {
                    tracing::warn!(media = %claim.id, error = %e, "image not recorded");
                }
            }
        },
    )
    .await
}

/// Starts the store worker.
pub fn spawn(db: DatabaseConnection, fetcher: Fetcher, storage: Storage) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            if let Err(e) = store_due(&db, &fetcher, &storage).await {
                tracing::warn!(error = %e, "image store round failed");
            }
        }
    });
}
