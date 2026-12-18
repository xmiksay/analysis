//! Storing a blob: its row, then the object, then the reference (see the
//! module docs).

use bytes::Bytes;
use sea_orm::{ConnectionTrait, DatabaseConnection};
use uuid::Uuid;

use super::repo;
use crate::error::AppError;
use crate::storage::{self, Storage};

/// Writes `bytes` as a blob of the space; its SHA-256. First the row
/// (upserted with this size and type, `created_at` reset, committed: a GC
/// holding the key is waited for, and from then on the GC keeps the
/// object), then the object (replacing an equal one). The caller then
/// references it in a transaction that [`keep`]s the row. A storage failure
/// is `Unavailable`.
pub async fn put(
    db: &DatabaseConnection,
    storage: &Storage,
    space_id: Uuid,
    bytes: Bytes,
    content_type: &str,
) -> Result<String, AppError> {
    let sha = storage::sha256_hex(&bytes);
    let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
    repo::register(db, space_id, &sha, size, content_type).await?;
    storage
        .put(&storage::blob_key(space_id, &sha), bytes)
        .await
        .map_err(|e| AppError::Unavailable(e.into()))?;
    Ok(sha)
}

/// The row of a blob [`put`] just wrote, inserted or locked (held until the
/// caller's commit, so the row GC skips it); reference it in the same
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
