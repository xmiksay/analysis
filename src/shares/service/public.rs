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

use std::collections::HashMap;

use bytes::Bytes;
use sea_orm::{DatabaseConnection, TransactionTrait};

use super::document::{self, Source};
use crate::blobs;
use crate::error::AppError;
use crate::mdcast::Renderer;
use crate::shares::repo::{self, Hold, ShareModel};
use crate::shares::{PDF, snapshot};
use crate::storage::{self, Storage};

/// The type of a stored PDF blob.
const PDF_TYPE: &str = "application/pdf";

/// The share of `token` (malformed, unknown or expired: 404); the use is
/// recorded.
pub async fn open(db: &DatabaseConnection, token: &str) -> Result<ShareModel, AppError> {
    let shaped = token.len() == 43
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !shaped {
        return Err(AppError::NotFound);
    }
    let s = repo::by_token(db, token).await?.ok_or(AppError::NotFound)?;
    repo::touch(db, s.id).await?;
    Ok(s)
}

/// The share without recording a use (its images).
pub async fn peek(db: &DatabaseConnection, token: &str) -> Result<ShareModel, AppError> {
    repo::by_token(db, token).await?.ok_or(AppError::NotFound)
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
    if !repo::has_image(db, s.space_id, s.id, sha256).await? {
        return Err(AppError::NotFound);
    }
    let storage = storage.ok_or(AppError::NotFound)?;
    let bytes = match storage.get(&storage::blob_key(s.space_id, sha256)).await {
        Ok(b) => b,
        Err(storage::Error::NotFound) => return Err(AppError::NotFound),
        Err(e) => return Err(read_failed(e)),
    };
    let content_type = crate::media::sniff(&bytes).ok_or(AppError::NotFound)?;
    Ok((bytes, content_type))
}

/// The share's PDF: the stored one, else rendered now (and stored, with a
/// blob storage).
pub async fn pdf(
    db: &DatabaseConnection,
    storage: Option<&Storage>,
    renderer: Option<&Renderer>,
    s: &ShareModel,
) -> Result<Bytes, AppError> {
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
    let images = match storage {
        Some(storage) => images(storage, s).await?,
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
    let bytes = renderer.pdf(doc).await?;
    if let Some(storage) = storage {
        store(db, storage, s, bytes.clone(), missing).await?;
    }
    Ok(bytes)
}

/// The share's frozen images (SHA-256 → bytes); a missing one is left out.
async fn images(storage: &Storage, s: &ShareModel) -> Result<HashMap<String, Bytes>, AppError> {
    let plan = snapshot::plan(&s.markdown, |src| {
        snapshot::local_image(src).map(|(sha, _)| sha.to_string())
    });
    let mut out = HashMap::new();
    for sha in plan.images() {
        if out.contains_key(sha) {
            continue;
        }
        match storage.get(&storage::blob_key(s.space_id, sha)).await {
            Ok(b) => {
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
