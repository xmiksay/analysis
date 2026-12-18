//! Storing a blob: the object, then its row (see the module docs).

use bytes::Bytes;
use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::repo;
use crate::error::AppError;
use crate::storage::{self, Storage};

/// Writes `bytes` as a blob object of the space (replacing an equal one,
/// which renews its age); its SHA-256.
pub async fn put(
    storage: &Storage,
    space_id: Uuid,
    bytes: Bytes,
) -> Result<String, storage::Error> {
    let sha = storage::sha256_hex(&bytes);
    storage
        .put(&storage::blob_key(space_id, &sha), bytes)
        .await?;
    Ok(sha)
}

/// The row of a blob [`put`] just wrote, inserted or locked (held until the
/// caller's commit, so the GC skips it); reference it in the same
/// transaction.
pub async fn keep(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    sha256: &str,
    size: usize,
    content_type: &str,
) -> Result<(), AppError> {
    let size = i64::try_from(size).unwrap_or(i64::MAX);
    repo::keep(db, space_id, sha256, size, content_type).await?;
    Ok(())
}
