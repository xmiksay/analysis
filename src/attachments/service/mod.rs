//! Attachment reads and writes: the view and the list, the metadata merge,
//! the delete, dropping the file, queueing the extraction again, and the
//! stored file and figures. Storing a file: [`save`].
//!
//! Lock order: the attachment row first (a delete: then the news items
//! referencing it, in id order), then what references it.

pub mod save;

use bytes::Bytes;
use chrono::Utc;
use futures_util::stream::BoxStream;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::repo::{self, AttachmentModel, Change, Filter, Hold};
use super::window::MarkdownWindow;
use super::{
    AttachmentInput, AttachmentSummary, AttachmentView, AttachmentsQuery, STORAGE_NOT_CONFIGURED,
    file,
};
use crate::domain::kinds::{ExtractStatus, LinkFrom, LinkTo};
use crate::domain::links::{self, Source, Target};
use crate::domain::news;
use crate::domain::pages::Author;
use crate::domain::paging::{Page, Paged};
use crate::domain::tags::{self, Saved};
use crate::domain::validate;
use crate::error::AppError;
use crate::storage::{self, Storage};

fn me(id: Uuid) -> Source {
    Source {
        kind: LinkFrom::Attachment,
        id,
    }
}

/// The detail view of `a`.
pub async fn view(
    db: &impl ConnectionTrait,
    a: AttachmentModel,
) -> Result<AttachmentView, AppError> {
    let target = Target::new(LinkTo::Attachment, a.id.to_string());
    let mut texts = vec![a.description.as_str()];
    texts.extend(a.markdown.as_deref());
    let links = links::service::info(db, a.space_id, &target, me(a.id), &texts).await?;
    Ok(AttachmentView {
        tags: tags::service::refs(db, a.space_id, &a.tags).await?,
        links,
        id: a.id,
        title: a.title,
        description: a.description,
        filename: a.filename,
        content_type: a.content_type,
        size: a.size,
        sha256: a.sha256,
        source: a.source,
        origin_url: a.origin_url,
        extract_status: a.extract_status,
        extract_error: a.extract_error,
        markdown_total: a.markdown.as_ref().map(|m| m.chars().count() as u64),
        next_offset: None,
        markdown: a.markdown,
        file_deleted_at: a.file_deleted_at,
        created_by: Author {
            user_id: a.created_by_user_id,
            token_id: a.created_by_token_id,
            label: a.created_by_label,
        },
        created_at: a.created_at,
        updated_at: a.updated_at,
    })
}

async fn found(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<AttachmentModel, AppError> {
    repo::find(db, space_id, id)
        .await?
        .ok_or(AppError::NotFound)
}

/// The detail view, its markdown cut to `window`.
pub async fn get(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
    window: &MarkdownWindow,
) -> Result<AttachmentView, AppError> {
    window.check()?;
    let mut v = view(db, found(db, space_id, id).await?).await?;
    if let Some(md) = v.markdown.take() {
        let w = window.apply(&md);
        (v.markdown, v.next_offset) = (Some(w.text), w.next);
    }
    Ok(v)
}

/// One page of the matching attachments, newest first.
pub async fn list(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    f: &AttachmentsQuery,
) -> Result<Paged<AttachmentSummary>, AppError> {
    let page = Page::new(f.limit, f.offset)?;
    let tag = match &f.tag {
        Some(t) => Some(tags::service::filter(db, space_id, t).await?),
        None => None,
    };
    let filter = Filter {
        text: f.q.as_deref().map(str::trim).filter(|t| !t.is_empty()),
        tag,
        content_type: f
            .content_type
            .as_deref()
            .map(|c| c.trim().to_ascii_lowercase())
            .filter(|c| !c.is_empty()),
    };
    let (items, total) = repo::list(db, space_id, filter, page.limit, page.offset).await?;
    Ok(Paged { items, total })
}

/// The metadata sent merged over the stored attachment (title, description,
/// tags; the file never changes); its links replaced when the description
/// changed.
pub async fn update(
    db: &DatabaseConnection,
    space_id: Uuid,
    id: Uuid,
    input: AttachmentInput,
) -> Result<Saved<AttachmentView>, AppError> {
    let txn = db.begin().await?;
    let a = repo::lock(&txn, space_id, id, Hold::Change)
        .await?
        .ok_or(AppError::NotFound)?;
    let title = input.title.required("title", Some(a.title.clone()))?;
    let title = crate::extract::text("title", &title, validate::TITLE_MAX)?;
    let description = input.description.or_empty(Some(a.description.clone()));
    let description =
        validate::optional("description", Some(&description), validate::DESCRIPTION_MAX)?;
    let (tags, mut warnings) =
        tags::service::merge(&txn, space_id, &input.tags, Some(&a.tags)).await?;
    let changed = description != a.description;
    let change = Change::Meta {
        title,
        description,
        tags,
    };
    let a = repo::update(&txn, a, change, Utc::now()).await?;
    let texts = [("description", a.description.as_str())];
    warnings.extend(links::service::replace(&txn, space_id, me(id), &texts, changed).await?);
    let item = view(&txn, a).await?;
    txn.commit().await?;
    Ok(Saved { item, warnings })
}

/// Deletes the attachment: news awaiting its extraction become `failed`
/// (`attachment deleted`), the others keep their article and lose the
/// reference; its figures and links go with it, its blobs to the GC.
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, id: Uuid) -> Result<(), AppError> {
    let txn = db.begin().await?;
    repo::lock(&txn, space_id, id, Hold::Delete)
        .await?
        .ok_or(AppError::NotFound)?;
    news::repo::attachment_deleted(&txn, space_id, id).await?;
    repo::delete(&txn, space_id, id).await?;
    txn.commit().await?;
    Ok(())
}

/// "Keep only the markdown": drops the file (its blob goes to the GC) of an
/// attachment whose extraction is `ok`; else `409 extraction_not_ok`, a
/// dropped one `409 file_deleted`.
pub async fn drop_file(
    db: &DatabaseConnection,
    space_id: Uuid,
    id: Uuid,
) -> Result<AttachmentView, AppError> {
    let txn = db.begin().await?;
    let a = repo::lock(&txn, space_id, id, Hold::Change)
        .await?
        .ok_or(AppError::NotFound)?;
    if a.file_deleted_at.is_some() {
        return Err(AppError::Conflict("file_deleted"));
    }
    if a.extract_status != ExtractStatus::Ok {
        return Err(AppError::Conflict("extraction_not_ok"));
    }
    let a = repo::update(&txn, a, Change::DropFile, Utc::now()).await?;
    let item = view(&txn, a).await?;
    txn.commit().await?;
    Ok(item)
}

/// Queues the extraction of a PDF again (the markdown stays until it ends):
/// `409 not_a_pdf`, `file_deleted`, `storage_not_configured`.
pub async fn extract_again(
    db: &DatabaseConnection,
    has_storage: bool,
    space_id: Uuid,
    id: Uuid,
) -> Result<AttachmentView, AppError> {
    let txn = db.begin().await?;
    let a = repo::lock(&txn, space_id, id, Hold::Change)
        .await?
        .ok_or(AppError::NotFound)?;
    if a.content_type != file::PDF {
        return Err(AppError::Conflict("not_a_pdf"));
    }
    if a.file_deleted_at.is_some() {
        return Err(AppError::Conflict("file_deleted"));
    }
    if !has_storage {
        return Err(AppError::Conflict(STORAGE_NOT_CONFIGURED));
    }
    let a = repo::update(&txn, a, Change::Extract, Utc::now()).await?;
    let item = view(&txn, a).await?;
    txn.commit().await?;
    Ok(item)
}

/// What `GET …/file` answers.
pub enum Served {
    File {
        attachment: Box<AttachmentModel>,
        body: BoxStream<'static, Result<Bytes, storage::Error>>,
    },
    /// The client has these bytes (`If-None-Match`).
    NotModified { sha256: String },
}

/// The stored file: `410 file_deleted` once dropped, `409
/// storage_not_configured` without a storage, `503` when the storage fails.
pub async fn file(
    db: &impl ConnectionTrait,
    storage: Option<&Storage>,
    space_id: Uuid,
    id: Uuid,
    if_none_match: &[&str],
) -> Result<Served, AppError> {
    let a = found(db, space_id, id).await?;
    let Some(sha) = a.blob_sha256.clone() else {
        return Err(AppError::Gone("file_deleted"));
    };
    let storage = storage.ok_or(AppError::Conflict(STORAGE_NOT_CONFIGURED))?;
    if crate::media::etag_matches(if_none_match, &sha) {
        return Ok(Served::NotModified { sha256: sha });
    }
    let body = storage
        .stream(&storage::blob_key(space_id, &sha))
        .await
        .map_err(|e| AppError::Unavailable(e.into()))?;
    Ok(Served::File {
        attachment: Box::new(a),
        body,
    })
}

/// `sha256` is a figure of the attachment, else 404.
pub async fn figure_exists(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
    sha256: &str,
) -> Result<(), AppError> {
    if repo::has_figure(db, space_id, id, sha256).await? {
        Ok(())
    } else {
        Err(AppError::NotFound)
    }
}

/// A figure of the attachment's extracted markdown: its bytes and type.
pub async fn figure(
    db: &impl ConnectionTrait,
    storage: Option<&Storage>,
    space_id: Uuid,
    id: Uuid,
    sha256: &str,
) -> Result<(Bytes, &'static str), AppError> {
    figure_exists(db, space_id, id, sha256).await?;
    let storage = storage.ok_or(AppError::Conflict(STORAGE_NOT_CONFIGURED))?;
    let bytes = storage
        .get(&storage::blob_key(space_id, sha256))
        .await
        .map_err(|e| AppError::Unavailable(e.into()))?;
    let content_type = crate::media::sniff(&bytes).ok_or(AppError::NotFound)?;
    Ok((bytes, content_type))
}

/// What a news article that is attachment `id` gets: `None` when it is
/// gone; else the extraction's markdown, its error, or `None` while it is
/// pending. The row is held `FOR SHARE` until the article is stored: an
/// extraction recording its result (`FOR NO KEY UPDATE`) waits for that
/// commit and then finds the article awaiting it, or this waits for the
/// result — never a `pending` article whose extraction already ended
/// (`FOR KEY SHARE` would not conflict with that update).
pub async fn for_article(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<Option<Option<Result<String, String>>>, AppError> {
    let Some(a) = repo::lock(db, space_id, id, Hold::Share).await? else {
        return Ok(None);
    };
    Ok(Some(match (a.extract_status, a.markdown) {
        (ExtractStatus::Pending, _) => None,
        (ExtractStatus::Ok, Some(md)) => Some(Ok(md)),
        (_, _) => Some(Err(a
            .extract_error
            .unwrap_or_else(|| super::pdf::NO_CONTENT.to_string()))),
    }))
}
