//! A publisher's images and charts, served to readers and the web only when
//! a shared text shows them: an attachment figure or an article image whose
//! path a shared text names, a chart block that a shared text holds. Nothing
//! here lists them.

use bytes::Bytes;
use pulldown_cmark::{Event, Parser, Tag};
use sea_orm::ConnectionTrait;
use uuid::Uuid;

use crate::error::AppError;
use crate::ingest::Fetcher;
use crate::media::slots::Slots;
use crate::render::fences::{self, Fence};
use crate::render::{ChartLayout, RenderKind, Rendered, Renderer};
use crate::shares::snapshot::{ImageRef, options, record_image};
use crate::sharing::repo::content;
use crate::sharing::scope::Publisher;
use crate::storage::Storage;
use crate::{attachments, media};

/// Shared texts read to find a chart block.
const CANDIDATES: u64 = 20;

/// A chart block as a digest's reference.
fn chart_ref(body: &str) -> String {
    format!("chart:{}", body.trim_end())
}

/// What `md` shows of its space, as a digest stores it (`digests.refs`):
/// each article image and attachment figure path, and each chart block
/// (`chart:` + its body), once each.
pub fn references(md: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |r: String| {
        if !out.contains(&r) {
            out.push(r);
        }
    };
    for event in Parser::new_ext(md, options()) {
        if let Event::Start(Tag::Image { dest_url, .. }) = event {
            match record_image(&dest_url) {
                Some(ImageRef::Media(key)) => push(format!("{}{key}", media::PATH)),
                Some(ImageRef::Figure { attachment, sha256 }) => {
                    push(format!("/api/attachments/{attachment}/figures/{sha256}"));
                }
                _ => {}
            }
        }
    }
    for f in fences::find(md) {
        if f.kind == RenderKind::Chart {
            push(chart_ref(&f.body));
        }
    }
    out
}

/// A shared text shows `needle`: one of the analyses', pages' or topics'
/// texts (a scan), or a digest's stored references.
async fn shown(db: &impl ConnectionTrait, p: &Publisher, needle: &str) -> Result<(), AppError> {
    let texts = content::texts_containing(db, p.id(), &[needle], 1).await?;
    if texts.is_empty() && !content::digest_shows(db, p.id(), needle).await? {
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
    if !crate::storage::is_sha256(sha256) {
        return Err(AppError::NotFound);
    }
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
    if !media::is_key(key) {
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
    let in_text = texts.iter().any(|t| {
        fences::find(t)
            .iter()
            .any(|f| f.kind == RenderKind::Chart && f.body.trim_end() == source.trim_end())
    });
    Ok(in_text || content::digest_shows(db, p.id(), &chart_ref(source)).await?)
}

/// The chart / mermaid blocks of a shared text (the public pages draw them
/// as images, by index).
pub fn blocks(md: &str) -> Vec<Fence> {
    fences::find(md)
}

/// Block `i` of a shared text drawn with the publisher's series (a chart in `layout`).
pub async fn block(
    db: &impl ConnectionTrait,
    renderer: &Renderer,
    p: &Publisher,
    md: &str,
    i: usize,
    layout: ChartLayout,
) -> Result<Rendered, AppError> {
    let f = blocks(md).into_iter().nth(i).ok_or(AppError::NotFound)?;
    Ok(renderer.render(db, p.id(), f.kind, &f.body, layout).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_images_and_charts() {
        let md = "![a](/api/media/0123456789abcdef.png) [link](/api/media/ffffffffffffffff.png)\n\
                  ![f](/api/attachments/6f9619ff-8b86-d011-b42d-00c04fc964ff/figures/\
                  aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa)\n\
                  ![x](https://x.cz/i.png)\n\n```chart\nseries: v\n```\n\n\
                  ```mermaid\npie\n```\n\n```chart\nseries: v\n```\n";
        assert_eq!(
            references(md),
            [
                "/api/media/0123456789abcdef.png".to_string(),
                "/api/attachments/6f9619ff-8b86-d011-b42d-00c04fc964ff/figures/\
                 aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                    .to_string(),
                "chart:series: v".to_string(),
            ]
        );
    }
}
