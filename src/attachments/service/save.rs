//! Storing an upload as an attachment. Only four kinds are accepted
//! ([`file::kind`]): a PDF, plain text / markdown and HTML are documents —
//! their text is extracted at once ([`extract::document`]) and only the
//! markdown and a PDF's figures are kept, never the bytes; a raster image is
//! stored as a blob. Anything else is `422 file unsupported_type`, a failed
//! extraction `422 file <its fixed text>`; nothing is created then.
//!
//! Bytes the space already has (SHA-256) return their attachment unchanged
//! before any extraction — unless it is a legacy document whose extraction
//! `failed`: then the bytes are extracted and, on success, that row becomes
//! `ok` in place (its markdown and figures, its stored file dropped); a
//! failure is the `422` of a new upload, the row left as it is. Blobs (an
//! image, a PDF's figures) go first
//! (`blobs::service::put`: each row, then its object), then in one
//! transaction the attachment — under the space row's lock (the cap of
//! [`MAX_ATTACHMENTS`] is exact), unless equal bytes won the race.
//!
//! Lock order: the existing attachment, or the space row → the blob rows →
//! the new attachment → its figures and links.

use std::path::Path;

use bytes::Bytes;
use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use url::Url;
use uuid::Uuid;

use super::super::extract;
use super::super::file::{self, Kind};
use super::super::pdf::Extracted;
use super::super::repo::{self, AttachmentModel};
use super::super::{FILE_MAX_BYTES, MAX_ATTACHMENTS};
use crate::blobs;
use crate::domain::kinds::{AttachmentSource, ExtractStatus, LinkFrom};
use crate::domain::links::{self, Source};
use crate::domain::tags::{self, Warning};
use crate::domain::validate;
use crate::error::AppError;
use crate::space;
use crate::storage::{Storage, sha256_hex};

/// Who adds a file: `(user_id, token_id, label)` as `domain::authors::actor`.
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
    /// The URL requested (`origin_url` of the record).
    pub origin_url: Option<String>,
    /// What an HTML page's relative links resolve against: a download's URL
    /// after redirects (`None`: they are dropped).
    pub base: Option<Url>,
    /// A download's server said `text/html` ([`file::kind`]).
    pub served_html: bool,
    /// Default: the file name.
    pub title: Option<String>,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub creator: Creator,
}

/// Where a new attachment's content goes.
pub struct Target<'a> {
    pub db: &'a DatabaseConnection,
    pub storage: &'a Storage,
    /// A PDF's temporary copy (`ANALYSIS__TEMP_DIR`).
    pub temp_dir: &'a Path,
    pub space_id: Uuid,
}

/// What a new attachment keeps: an image's blob, or a document's markdown
/// and figures.
enum Content {
    Image,
    Document(Extracted),
}

/// A legacy document of these bytes whose extraction failed (no
/// re-extraction route: an upload of its bytes retries it).
fn is_retry(a: &AttachmentModel, kind: Kind) -> bool {
    a.extract_status == ExtractStatus::Failed && !matches!(kind, Kind::Image(_))
}

/// The blob rows of a document's figures.
fn figure_rows(done: &Extracted) -> Vec<blobs::service::Kept<'_>> {
    let rows = done.figures.iter();
    rows.map(|f| (f.sha256.as_str(), f.bytes.len(), f.content_type))
        .collect()
}

/// The locked legacy row `a` turned `ok` with `done` (its figures' blob rows
/// held, its file dropped).
async fn extracted(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    a: AttachmentModel,
    done: Extracted,
    now: chrono::DateTime<Utc>,
) -> Result<AttachmentModel, AppError> {
    blobs::service::keep_all(txn, space_id, figure_rows(&done)).await?;
    let figures = done.figures.into_iter().map(|f| f.sha256).collect();
    let a = repo::set_extracted(txn, a, done.markdown, now).await?;
    repo::insert_figures(txn, space_id, a.id, figures).await?;
    Ok(a)
}

/// Stores `f` in the space: `(attachment, created, warnings)`. Bytes the
/// space has already return their attachment unchanged (`created: false`;
/// the metadata sent is then ignored). A new one beyond [`MAX_ATTACHMENTS`]
/// → `422 too_many_attachments`.
pub async fn save(
    t: Target<'_>,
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
    let kind = file::kind(&f.bytes, &f.filename, f.served_html)
        .ok_or_else(|| AppError::field("file", "unsupported_type"))?;
    let sha = sha256_hex(&f.bytes);
    // A legacy failed extraction of these bytes is extracted again, as `id`.
    let retry = match repo::find_by_sha(t.db, t.space_id, &sha).await? {
        Some(a) if is_retry(&a, kind) => Some(a.id),
        Some(a) => return Ok((a, false, Vec::new())),
        None => None,
    };
    let id = retry.unwrap_or_else(Uuid::new_v4);
    let size = f.bytes.len();
    let content = match kind {
        Kind::Image(content_type) => {
            blobs::service::put(t.db, t.storage, t.space_id, f.bytes, content_type).await?;
            Content::Image
        }
        Kind::Pdf | Kind::Text | Kind::Html => {
            let done = extract::document(kind, id, f.bytes, f.base.as_ref(), t.temp_dir).await?;
            let done = done.map_err(|error| AppError::field("file", error))?;
            for fig in &done.figures {
                let (bytes, ct) = (fig.bytes.clone(), fig.content_type);
                blobs::service::put(t.db, t.storage, t.space_id, bytes, ct).await?;
            }
            Content::Document(done)
        }
    };
    let now = Utc::now();
    let txn = t.db.begin().await?;
    let mut existing = repo::lock_by_sha(&txn, t.space_id, &sha).await?;
    if existing.is_none() {
        space::service::lock(&txn, t.space_id).await?;
        existing = repo::lock_by_sha(&txn, t.space_id, &sha).await?;
    }
    if let Some(a) = existing {
        let a = match content {
            Content::Document(done) if a.id == id && is_retry(&a, kind) => {
                extracted(&txn, t.space_id, a, done, now).await?
            }
            // Equal bytes stored (or extracted) meanwhile; the blobs written
            // here are the GC's.
            _ => a,
        };
        txn.commit().await?;
        return Ok((a, false, Vec::new()));
    }
    if repo::count(&txn, t.space_id).await? >= MAX_ATTACHMENTS {
        return Err(AppError::Unprocessable("too_many_attachments"));
    }
    let (tags, mut warnings) = tags::service::keep(&txn, t.space_id, &f.tags).await?;
    let (user, token, label) = f.creator;
    let mut a = AttachmentModel {
        id,
        space_id: t.space_id,
        title,
        description,
        filename,
        content_type: kind.content_type().to_string(),
        size: i64::try_from(size).unwrap_or(i64::MAX),
        sha256: sha.clone(),
        blob_sha256: None,
        tags,
        source: f.source,
        origin_url: f.origin_url,
        extract_status: ExtractStatus::None,
        extract_error: None,
        markdown: None,
        file_deleted_at: None,
        created_by_user_id: user,
        created_by_token_id: token,
        created_by_label: label,
        created_at: now,
        updated_at: now,
    };
    let mut figures = Vec::new();
    match content {
        Content::Image => {
            blobs::service::keep(&txn, t.space_id, &sha, size, kind.content_type()).await?;
            a.blob_sha256 = Some(sha);
        }
        Content::Document(done) => {
            blobs::service::keep_all(&txn, t.space_id, figure_rows(&done)).await?;
            figures = done.figures.into_iter().map(|f| f.sha256).collect();
            a.extract_status = ExtractStatus::Ok;
            a.markdown = Some(done.markdown);
            // The bytes were never stored (the record's file check).
            a.file_deleted_at = Some(now);
        }
    }
    let a = repo::insert(&txn, a).await?;
    repo::insert_figures(&txn, t.space_id, a.id, figures).await?;
    let from = Source {
        kind: LinkFrom::Attachment,
        id: a.id,
    };
    let texts = [("description", a.description.as_str())];
    warnings.extend(links::service::replace(&txn, t.space_id, from, &texts, true).await?);
    txn.commit().await?;
    Ok((a, true, warnings))
}
