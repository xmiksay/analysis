//! Shares of a space: create (a snapshot), list, get, refresh (a new
//! snapshot under the same token), the expiry (a merge) and revoke (a
//! delete); the public side ([`public`]) and the members' direct export
//! ([`export`]).
//!
//! A snapshot's images are written as blobs first ([`blobs::service::put`]:
//! row committed, then the object), then referenced in the transaction that
//! stores the share, which holds their rows ([`blobs::service::keep`]): the
//! GC cannot take them in between. Lock order: the space row (create: the
//! cap), else the share row; then the blob rows.

pub mod document;
pub mod export;
pub mod freeze;
pub mod origin;
pub mod public;

use chrono::{DateTime, Utc};
use sea_orm::{DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use self::freeze::{Frozen, Public, Sources};
use super::repo::{self, Hold, ShareModel};
use super::{MAX_SHARES, NewShare, ShareInput, ShareWarning, SharesQuery};
use crate::blobs;
use crate::domain::authors;
use crate::domain::kinds::ShareKind;
use crate::domain::paging::{Page, Paged};
use crate::error::AppError;
use crate::space;
use crate::space::scope::SpaceScope;

/// Snapshot markdown above this is refused (also a DB check).
const MARKDOWN_MAX: usize = 2 * 1024 * 1024;

/// An expiry must lie ahead.
fn check_expiry(at: Option<DateTime<Utc>>) -> Result<(), AppError> {
    match at {
        Some(at) if at <= Utc::now() => Err(AppError::field("expires_at", "in_past")),
        _ => Ok(()),
    }
}

/// The record's text made public, its images written as blobs.
async fn take(src: Sources<'_>, space_id: Uuid, markdown: &str) -> Result<Public, AppError> {
    let public = freeze::public(src, space_id, markdown, src.storage.is_some()).await?;
    if public.markdown.len() > MARKDOWN_MAX {
        return Err(AppError::field("key", "too_large"));
    }
    if let Some(storage) = src.storage {
        for f in &public.images {
            blobs::service::put(src.db, storage, space_id, f.bytes.clone(), f.content_type).await?;
        }
    }
    Ok(public)
}

/// Holds the blob rows of `images` in the caller's transaction; their SHA-256s.
async fn keep(
    txn: &impl sea_orm::ConnectionTrait,
    space_id: Uuid,
    images: &[Frozen],
) -> Result<Vec<String>, AppError> {
    let rows = images
        .iter()
        .map(|f| (f.sha256.as_str(), f.bytes.len(), f.content_type))
        .collect();
    blobs::service::keep_all(txn, space_id, rows).await?;
    Ok(images.iter().map(|f| f.sha256.clone()).collect())
}

/// A new share of the record `input.kind` / `input.key` (unknown: 422
/// `key` = `unknown`), beyond [`MAX_SHARES`] 422 `too_many_shares`.
pub async fn create(
    src: Sources<'_>,
    scope: &SpaceScope,
    input: NewShare,
) -> Result<(ShareModel, Vec<ShareWarning>), AppError> {
    let space_id = scope.space_id;
    check_expiry(input.expires_at)?;
    let origin = match origin::load(src.db, space_id, input.kind, &input.key).await {
        Err(AppError::NotFound) => return Err(AppError::field("key", "unknown")),
        other => other?,
    };
    let public = take(src, space_id, &origin.markdown).await?;
    let (user, token, label) = authors::actor(src.db, scope).await?;
    let now = Utc::now();
    let share = ShareModel {
        id: Uuid::new_v4(),
        space_id,
        token: crate::token::random().map_err(AppError::Internal)?,
        kind: input.kind,
        origin: origin.key,
        title: origin.title,
        markdown: public.markdown,
        source_url: origin.source_url,
        snapshot_at: now,
        expires_at: input.expires_at,
        last_used_at: None,
        created_by_user_id: user,
        created_by_token_id: token,
        created_by_label: label,
        created_at: now,
    };
    let txn = src.db.begin().await?;
    space::service::lock(&txn, space_id).await?;
    // At the cap, the expired shares the hourly purge has not reached yet
    // make room; the cap still bounds the rows a space holds.
    if repo::count(&txn, space_id).await? >= MAX_SHARES
        && (repo::delete_expired(&txn, Some(space_id)).await? == 0
            || repo::count(&txn, space_id).await? >= MAX_SHARES)
    {
        return Err(AppError::Unprocessable("too_many_shares"));
    }
    let shas = keep(&txn, space_id, &public.images).await?;
    let share = repo::insert(&txn, share).await?;
    repo::replace_images(&txn, space_id, share.id, &shas).await?;
    txn.commit().await?;
    Ok((share, public.warnings))
}

/// A new snapshot of the share's record under the same token; its previous
/// images and documents are dropped (the GC collects their blobs). The
/// record gone: 409 `origin_gone`.
pub async fn refresh(
    src: Sources<'_>,
    space_id: Uuid,
    id: Uuid,
) -> Result<(ShareModel, Vec<ShareWarning>), AppError> {
    let s = get(src.db, space_id, id).await?;
    let origin = match origin::load(src.db, space_id, s.kind, &s.origin).await {
        Err(AppError::NotFound) => return Err(AppError::Conflict("origin_gone")),
        other => other?,
    };
    let public = take(src, space_id, &origin.markdown).await?;
    let txn = src.db.begin().await?;
    let s = repo::lock(&txn, space_id, id, Hold::Change)
        .await?
        .ok_or(AppError::NotFound)?;
    let shas = keep(&txn, space_id, &public.images).await?;
    repo::replace_images(&txn, space_id, id, &shas).await?;
    repo::drop_documents(&txn, space_id, id).await?;
    let s = repo::resnapshot(
        &txn,
        s,
        origin.title,
        public.markdown,
        origin.source_url,
        Utc::now(),
    )
    .await?;
    txn.commit().await?;
    Ok((s, public.warnings))
}

/// The expiry sent merged over the share's (omitted: kept, `null`: never).
pub async fn update(
    db: &DatabaseConnection,
    space_id: Uuid,
    id: Uuid,
    input: ShareInput,
) -> Result<ShareModel, AppError> {
    if let Some(at) = input.expires_at.as_ref().value() {
        check_expiry(Some(*at))?;
    }
    let txn = db.begin().await?;
    let s = repo::lock(&txn, space_id, id, Hold::Change)
        .await?
        .ok_or(AppError::NotFound)?;
    if input.expires_at.is_missing() {
        return Ok(s);
    }
    let expires_at = input.expires_at.or_keep(s.expires_at);
    let s = repo::set_expiry(&txn, s, expires_at).await?;
    txn.commit().await?;
    Ok(s)
}

/// Revokes the share at once (its images and documents go with it); an
/// expired one not purged yet is deleted too.
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, id: Uuid) -> Result<(), AppError> {
    match repo::delete(db, space_id, id).await? {
        0 => Err(AppError::NotFound),
        _ => Ok(()),
    }
}

pub async fn get(
    db: &DatabaseConnection,
    space_id: Uuid,
    id: Uuid,
) -> Result<ShareModel, AppError> {
    repo::find(db, space_id, id)
        .await?
        .ok_or(AppError::NotFound)
}

/// The space's shares, newest first (not the expired ones: they are gone,
/// only not purged yet); `key` needs `kind`.
pub async fn list(
    db: &DatabaseConnection,
    space_id: Uuid,
    q: &SharesQuery,
) -> Result<Paged<ShareModel>, AppError> {
    let page = Page::new(q.limit, q.offset)?;
    let key = q.key.as_deref().map(str::trim);
    if key.is_some() && q.kind.is_none() {
        return Err(AppError::field("kind", "required"));
    }
    let key = match (q.kind, key) {
        (Some(ShareKind::News), Some(k)) => Some(
            Uuid::parse_str(k)
                .map(|id| id.to_string())
                .map_err(|_| AppError::field("key", "invalid"))?,
        ),
        (_, k) => k.map(str::to_string),
    };
    let (items, total) = repo::list(
        db,
        space_id,
        q.kind,
        key.as_deref(),
        page.limit,
        page.offset,
    )
    .await?;
    Ok(Paged { items, total })
}

/// Deletes the expired shares of every space (the hourly cleanup); how many.
pub async fn purge_expired(db: &DatabaseConnection) -> anyhow::Result<u64> {
    repo::delete_expired(db, None).await
}
