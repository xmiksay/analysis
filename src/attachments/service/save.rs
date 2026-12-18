//! Storing a file as an attachment: the blob (its row, then the object,
//! through `blobs::service::put`), then in one transaction the attachment — a new one
//! under the space row's lock (the cap of [`MAX_ATTACHMENTS`] is exact), or
//! the one these bytes already are (deduplicated by SHA-256; a dropped file
//! is stored again).
//!
//! Lock order: the existing attachment, or the space row → the blob row →
//! the new attachment → its links.

use bytes::Bytes;
use chrono::Utc;
use sea_orm::{DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::super::repo::{self, AttachmentModel, Change};
use super::super::{FILE_MAX_BYTES, MAX_ATTACHMENTS, file};
use crate::blobs;
use crate::domain::kinds::{AttachmentSource, ExtractStatus, LinkFrom};
use crate::domain::links::{self, Source};
use crate::domain::tags::{self, Warning};
use crate::domain::validate;
use crate::error::AppError;
use crate::space;
use crate::storage::Storage;

/// Who adds a file: `(user_id, token_id, label)` as `pages::service::actor`.
pub type Creator = (Option<Uuid>, Option<Uuid>, String);

/// The creator of the files the article fetcher stores.
pub fn fetcher() -> Creator {
    (None, None, "article fetcher".into())
}

/// A file to store and its metadata as sent.
pub struct NewFile {
    pub bytes: Bytes,
    /// As sent (sanitized here).
    pub filename: String,
    pub source: AttachmentSource,
    pub origin_url: Option<String>,
    /// Default: the file name.
    pub title: Option<String>,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub creator: Creator,
}

/// Stores `f` in the space: `(attachment, created, warnings)`. Bytes the
/// space has already return their attachment unchanged (`created: false`;
/// its file stored again when it was dropped); the metadata sent is then
/// ignored. A new one beyond [`MAX_ATTACHMENTS`] → `422
/// too_many_attachments`.
pub async fn save(
    db: &DatabaseConnection,
    storage: &Storage,
    space_id: Uuid,
    f: NewFile,
) -> Result<(AttachmentModel, bool, Vec<Warning>), AppError> {
    if f.bytes.len() > FILE_MAX_BYTES {
        return Err(AppError::field("file", "too_large"));
    }
    let filename = file::filename(&f.filename, "file");
    let title = match &f.title {
        Some(t) => crate::extract::text("title", t, validate::TITLE_MAX)?,
        None => filename.chars().take(validate::TITLE_MAX).collect(),
    };
    let description = validate::optional(
        "description",
        f.description.as_deref(),
        validate::DESCRIPTION_MAX,
    )?;
    let content_type = file::sniff(&f.bytes);
    let size = f.bytes.len();
    let sha = blobs::service::put(db, storage, space_id, f.bytes, content_type).await?;
    let now = Utc::now();
    let txn = db.begin().await?;
    let mut existing = repo::lock_by_sha(&txn, space_id, &sha).await?;
    if existing.is_none() {
        space::service::lock(&txn, space_id).await?;
        existing = repo::lock_by_sha(&txn, space_id, &sha).await?;
    }
    if let Some(a) = existing {
        let a = if a.blob_sha256.is_none() {
            blobs::service::keep(&txn, space_id, &sha, size, content_type).await?;
            repo::update(&txn, a, Change::RestoreFile, now).await?
        } else {
            a
        };
        txn.commit().await?;
        return Ok((a, false, Vec::new()));
    }
    if repo::count(&txn, space_id).await? >= MAX_ATTACHMENTS {
        return Err(AppError::Unprocessable("too_many_attachments"));
    }
    let (tags, mut warnings) = tags::service::keep(&txn, space_id, &f.tags).await?;
    blobs::service::keep(&txn, space_id, &sha, size, content_type).await?;
    let (user, token, label) = f.creator;
    let extract_status = if content_type == file::PDF {
        ExtractStatus::Pending
    } else {
        ExtractStatus::None
    };
    let a = AttachmentModel {
        id: Uuid::new_v4(),
        space_id,
        title,
        description,
        filename,
        content_type: content_type.to_string(),
        size: i64::try_from(size).unwrap_or(i64::MAX),
        sha256: sha.clone(),
        blob_sha256: Some(sha),
        tags,
        source: f.source,
        origin_url: f.origin_url,
        extract_status,
        extract_error: None,
        extract_lease_until: None,
        extract_attempts: 0,
        markdown: None,
        file_deleted_at: None,
        created_by_user_id: user,
        created_by_token_id: token,
        created_by_label: label,
        created_at: now,
        updated_at: now,
    };
    let a = repo::insert(&txn, a).await?;
    let from = Source {
        kind: LinkFrom::Attachment,
        id: a.id,
    };
    let texts = [("description", a.description.as_str())];
    warnings.extend(links::service::replace(&txn, space_id, from, &texts, true).await?);
    txn.commit().await?;
    Ok((a, true, warnings))
}
