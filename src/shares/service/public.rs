//! The public side of a share (`/s/{token}`): opened by its token unless
//! expired (each use recorded at most once a minute), its frozen images, its
//! PDF — rendered on the first download, then kept as a blob of the share
//! (one per format) and served from the storage.
//!
//! Concurrent first downloads may each render; the first to record its
//! document wins (`ON CONFLICT DO NOTHING`), the others serve their own
//! bytes. A document is recorded only for the snapshot it was rendered from:
//! the share row is held `FOR SHARE` (a refresh waits) and its
//! `snapshot_at` compared.
//!
//! Anonymous renders have their own slots ([`Lane::Public`]); a render that
//! failed is not tried again for the same snapshot within [`FAILED_FOR`]
//! (this process remembers it, [`Failures`]): a link hammered while mdcast
//! fails costs nothing.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::anyhow;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use sea_orm::{DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::document::{self, Source};
use crate::blobs;
use crate::error::AppError;
use crate::mdcast::{Lane, Renderer};
use crate::shares::repo::{self, Hold, ShareModel};
use crate::shares::{MAX_IMAGE_BYTES, PDF, snapshot};
use crate::storage::{self, Storage};

/// The type of a stored PDF blob.
const PDF_TYPE: &str = "application/pdf";
/// How long a failed render of a snapshot answers 503 without rendering.
pub const FAILED_FOR: Duration = Duration::from_secs(5 * 60);

/// The snapshots (share id, `snapshot_at`) whose PDF failed to render
/// lately, in this process.
#[derive(Debug, Default)]
pub struct Failures(Mutex<HashMap<(Uuid, DateTime<Utc>), Instant>>);

impl Failures {
    /// The snapshot's render failed within [`FAILED_FOR`] before `now`.
    pub fn recent(&self, id: Uuid, at: DateTime<Utc>, now: Instant) -> bool {
        let map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        map.get(&(id, at))
            .is_some_and(|t| now.duration_since(*t) < FAILED_FOR)
    }

    /// Remembers a failed render at `now` (and forgets the stale ones).
    pub fn record(&self, id: Uuid, at: DateTime<Utc>, now: Instant) {
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        map.retain(|_, t| now.duration_since(*t) < FAILED_FOR);
        map.insert((id, at), now);
    }
}

/// The share of `token` (malformed, unknown or expired: 404); the use is
/// recorded.
pub async fn open(db: &DatabaseConnection, token: &str) -> Result<ShareModel, AppError> {
    let s = peek(db, token).await?;
    repo::touch(db, s.id).await?;
    Ok(s)
}

/// The share without recording a use (its images); malformed, unknown or
/// expired: 404.
pub async fn peek(db: &DatabaseConnection, token: &str) -> Result<ShareModel, AppError> {
    if !shaped(token) {
        return Err(AppError::NotFound);
    }
    repo::by_token(db, token).await?.ok_or(AppError::NotFound)
}

/// The shape of a share token (43 chars of base64url), checked before the
/// database.
fn shaped(token: &str) -> bool {
    token.len() == 43
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn read_failed(e: storage::Error) -> AppError {
    AppError::Unavailable(e.into())
}

/// The frozen image `sha256` of the share: its bytes and type.
pub async fn image(
    db: &DatabaseConnection,
    storage: Option<&Storage>,
    s: &ShareModel,
    sha256: &str,
) -> Result<(Bytes, &'static str), AppError> {
    if !storage::is_sha256(sha256) || !repo::has_image(db, s.space_id, s.id, sha256).await? {
        return Err(AppError::NotFound);
    }
    let storage = storage.ok_or(AppError::NotFound)?;
    let bytes = match storage.get(&storage::blob_key(s.space_id, sha256)).await {
        Ok(b) => b,
        Err(storage::Error::NotFound) => return Err(AppError::NotFound),
        Err(e) => return Err(read_failed(e)),
    };
    // A share's frozen SVG is a rendered block (the sanitizer writes this root).
    let svg = bytes.starts_with(b"<svg xmlns=\"http://www.w3.org/2000/svg\"");
    let content_type = crate::media::sniff(&bytes)
        .or(svg.then_some("image/svg+xml"))
        .ok_or(AppError::NotFound)?;
    Ok((bytes, content_type))
}

/// What a share's PDF is rendered with.
#[derive(Clone, Copy)]
pub struct Pdf<'a> {
    pub db: &'a DatabaseConnection,
    pub storage: Option<&'a Storage>,
    pub renderer: Option<&'a Renderer>,
    pub failures: &'a Failures,
}

/// The share's PDF: the stored one, else rendered now (and stored, with a
/// blob storage); a snapshot whose render failed lately: 503 at once.
pub async fn pdf(p: Pdf<'_>, s: &ShareModel) -> Result<Bytes, AppError> {
    let Pdf {
        db,
        storage,
        renderer,
        failures,
    } = p;
    let mut missing = false;
    if let Some(storage) = storage
        && let Some(sha) = repo::document(db, s.space_id, s.id, PDF).await?
    {
        match storage.get(&storage::blob_key(s.space_id, &sha)).await {
            Ok(bytes) => return Ok(bytes),
            Err(storage::Error::NotFound) => {
                tracing::warn!(share = %s.id, "stored share PDF missing, rendered again");
                missing = true;
            }
            Err(e) => return Err(read_failed(e)),
        }
    }
    let renderer = crate::mdcast::configured(renderer)?;
    if failures.recent(s.id, s.snapshot_at, Instant::now()) {
        return Err(crate::mdcast::down(anyhow!(
            "share {}: its PDF failed to render within {FAILED_FOR:?}",
            s.id
        )));
    }
    let images = match storage {
        Some(storage) => images(db, storage, s).await?,
        None => HashMap::new(),
    };
    let doc = document::build(
        &Source {
            kind: s.kind,
            title: &s.title,
            at: s.snapshot_at,
            source_url: s.source_url.as_deref(),
            markdown: &s.markdown,
        },
        &images,
    );
    let bytes = match renderer.pdf(doc, Lane::Public).await {
        Ok(b) => b,
        Err(f) => {
            if !f.busy {
                failures.record(s.id, s.snapshot_at, Instant::now());
            }
            return Err(f.into());
        }
    };
    if let Some(storage) = storage {
        store(db, storage, s, bytes.clone(), missing).await?;
    }
    Ok(bytes)
}

/// The share's frozen images (SHA-256 → bytes): only those recorded for it
/// (`share_images`), in text order, at most [`MAX_IMAGE_BYTES`] of them; a
/// missing one is left out.
async fn images(
    db: &DatabaseConnection,
    storage: &Storage,
    s: &ShareModel,
) -> Result<HashMap<String, Bytes>, AppError> {
    let own: HashSet<String> = repo::images(db, s.space_id, s.id)
        .await?
        .into_iter()
        .collect();
    let plan = snapshot::plan(&s.markdown, |src| {
        snapshot::local_image(src)
            .map(|(sha, _)| sha.to_string())
            .filter(|sha| own.contains(sha))
    });
    let mut out = HashMap::new();
    let mut total = 0usize;
    for sha in plan.images() {
        if out.contains_key(sha) {
            continue;
        }
        match storage.get(&storage::blob_key(s.space_id, sha)).await {
            Ok(b) if total + b.len() > MAX_IMAGE_BYTES => {
                tracing::warn!(share = %s.id, "share PDF images over the byte cap, the rest left out");
                break;
            }
            Ok(b) => {
                total += b.len();
                out.insert(sha.clone(), b);
            }
            Err(storage::Error::NotFound) => {
                tracing::warn!(share = %s.id, "a frozen share image is missing");
            }
            Err(e) => return Err(read_failed(e)),
        }
    }
    Ok(out)
}

/// Records `bytes` as the share's PDF, unless its snapshot changed or it
/// is gone meanwhile, or another download recorded one; `replace`: the
/// recorded one's object is missing.
async fn store(
    db: &DatabaseConnection,
    storage: &Storage,
    s: &ShareModel,
    bytes: Bytes,
    replace: bool,
) -> Result<(), AppError> {
    let size = bytes.len();
    let sha = blobs::service::put(db, storage, s.space_id, bytes, PDF_TYPE).await?;
    let txn = db.begin().await?;
    let Some(now) = repo::lock(&txn, s.space_id, s.id, Hold::Share).await? else {
        return Ok(());
    };
    if now.snapshot_at != s.snapshot_at {
        return Ok(());
    }
    blobs::service::keep(&txn, s.space_id, &sha, size, PDF_TYPE).await?;
    if replace {
        repo::drop_documents(&txn, s.space_id, s.id).await?;
    }
    if !repo::add_document(&txn, s.space_id, s.id, PDF, &sha).await? {
        tracing::debug!(share = %s.id, "a concurrent download stored the PDF");
    }
    txn.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_remembered_per_snapshot_for_a_while() {
        let f = Failures::default();
        let (id, at, now) = (Uuid::new_v4(), Utc::now(), Instant::now());
        assert!(!f.recent(id, at, now));
        f.record(id, at, now);
        assert!(f.recent(id, at, now + Duration::from_secs(299)));
        assert!(!f.recent(id, at, now + FAILED_FOR));
        // A refresh (a new snapshot) or another share renders again.
        assert!(!f.recent(id, at + chrono::Duration::seconds(1), now));
        assert!(!f.recent(Uuid::new_v4(), at, now));
        // Stale entries are forgotten on the next record.
        f.record(Uuid::new_v4(), at, now + FAILED_FOR);
        assert_eq!(f.0.lock().expect("lock").len(), 1);
    }

    #[test]
    fn tokens_are_43_base64url_chars() {
        let ok = "aZ09-_".repeat(7) + "x";
        assert!(shaped(&ok));
        for bad in [&ok[1..], &format!("{ok}x"), &format!("{}\0", &ok[1..]), ""] {
            assert!(!shaped(bad), "{bad:?}");
        }
    }
}
