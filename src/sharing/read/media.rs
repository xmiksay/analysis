//! A publisher's images and charts, served to readers and the web only when
//! a shared text shows them: an attachment figure or an article image whose
//! path a shared text names, a chart block that a shared text holds. Nothing
//! here lists them.

use bytes::Bytes;
use sea_orm::ConnectionTrait;
use uuid::Uuid;

use crate::error::AppError;
use crate::ingest::Fetcher;
use crate::media::slots::Slots;
use crate::render::fences::{self, Fence};
use crate::render::{RenderKind, Rendered, Renderer};
use crate::shares::snapshot::options;
use crate::sharing::repo::content;
use crate::sharing::scope::Publisher;
use crate::storage::Storage;
use crate::{attachments, media};

/// Shared texts read to find a chart block.
const CANDIDATES: u64 = 20;

async fn shown(db: &impl ConnectionTrait, p: &Publisher, needle: &str) -> Result<(), AppError> {
    if content::texts_containing(db, p.id(), &[needle], 1)
        .await?
        .is_empty()
    {
        return Err(AppError::NotFound);
    }
    Ok(())
}

/// A figure of the publisher's attachment that a shared text shows.
pub async fn figure(
    db: &impl ConnectionTrait,
    storage: Option<&Storage>,
    p: &Publisher,
    attachment: Uuid,
    sha256: &str,
) -> Result<(Bytes, &'static str), AppError> {
    let path = format!("/api/attachments/{attachment}/figures/{sha256}");
    shown(db, p, &path).await?;
    attachments::service::figure(db, storage, p.id(), attachment, sha256).await
}

/// The publisher's article image `key` that a shared text shows (its stored
/// copy, else fetched through the image proxy's rules).
pub async fn image(
    db: &impl ConnectionTrait,
    fetcher: &Fetcher,
    slots: &Slots,
    storage: Option<&Storage>,
    p: &Publisher,
    key: &str,
) -> Result<media::Image, AppError> {
    if key.len() > media::service::KEY_MAX || key.contains('/') {
        return Err(AppError::NotFound);
    }
    shown(db, p, &format!("{}{key}", media::PATH)).await?;
    match media::service::image(db, fetcher, slots, storage, p.id(), key, &[]).await? {
        media::service::Served::Image(i) => Ok(i),
        // No `If-None-Match` was sent.
        media::service::Served::NotModified { .. } => Err(AppError::NotFound),
    }
}

/// Whether a shared text of the publisher holds the chart block `source`.
pub async fn chart_shared(
    db: &impl ConnectionTrait,
    p: &Publisher,
    source: &str,
) -> Result<bool, AppError> {
    // Every line of the block narrows the candidates, so one shared copy is
    // found among many texts that start a chart alike.
    let needles: Vec<&str> = source
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if needles.is_empty() {
        return Ok(false);
    }
    let texts = content::texts_containing(db, p.id(), &needles, CANDIDATES).await?;
    Ok(texts.iter().any(|t| {
        fences::find(t, options())
            .iter()
            .any(|f| f.kind == RenderKind::Chart && f.body.trim_end() == source.trim_end())
    }))
}

/// The chart / mermaid blocks of a shared text (the public pages draw them
/// as images, by index).
pub fn blocks(md: &str) -> Vec<Fence> {
    fences::find(md, options())
}

/// Block `i` of a shared text drawn with the publisher's series.
pub async fn block(
    db: &impl ConnectionTrait,
    renderer: &Renderer,
    p: &Publisher,
    md: &str,
    i: usize,
) -> Result<Rendered, AppError> {
    let f = blocks(md).into_iter().nth(i).ok_or(AppError::NotFound)?;
    Ok(renderer.render(db, p.id(), f.kind, &f.body).await)
}
