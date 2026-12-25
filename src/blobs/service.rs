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

/// A blob row to [`keep`]: its SHA-256, size and type.
pub type Kept<'a> = (&'a str, usize, &'a str);

/// [`keep`] of several rows in one statement, in the global lock order (by
/// SHA-256, each once): two writes holding shared blobs in their own text
/// order would deadlock.
pub async fn keep_all(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    blobs: Vec<Kept<'_>>,
) -> Result<(), AppError> {
    let rows: Vec<(&str, i64, &str)> = in_lock_order(blobs)
        .into_iter()
        .map(|(sha, size, ct)| (sha, i64::try_from(size).unwrap_or(i64::MAX), ct))
        .collect();
    repo::keep_all(db, space_id, &rows).await?;
    Ok(())
}

fn in_lock_order(mut blobs: Vec<Kept<'_>>) -> Vec<Kept<'_>> {
    blobs.sort_unstable_by(|a, b| a.0.cmp(b.0));
    blobs.dedup_by(|a, b| a.0 == b.0);
    blobs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blobs_are_kept_by_sha256_each_once() {
        let blobs = vec![
            ("cc", 1, "image/png"),
            ("aa", 2, "image/png"),
            ("cc", 1, "image/png"),
            ("bb", 3, "image/jpeg"),
        ];
        let order: Vec<&str> = in_lock_order(blobs).into_iter().map(|b| b.0).collect();
        assert_eq!(order, ["aa", "bb", "cc"]);
    }
}
