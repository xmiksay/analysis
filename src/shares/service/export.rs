//! A member's direct export: the current version of a record as a PDF,
//! made public like a snapshot (links, images) but rendered on each request
//! with its images in memory only; nothing is stored.

use std::collections::HashMap;

use chrono::Utc;
use uuid::Uuid;

use super::document::{self, Source};
use super::freeze::{self, Sources};
use super::origin;
use crate::domain::kinds::ShareKind;
use crate::error::AppError;
use crate::mdcast::{Lane, Renderer};

/// An exported document.
pub struct Exported {
    pub title: String,
    pub pdf: bytes::Bytes,
}

/// The record `kind` / `key` as a PDF (unknown: 404; no renderer, or it
/// fails: 503 `pdf_unavailable`).
pub async fn pdf(
    src: Sources<'_>,
    renderer: Option<&Renderer>,
    space_id: Uuid,
    kind: ShareKind,
    key: &str,
) -> Result<Exported, AppError> {
    let renderer = crate::mdcast::configured(renderer)?;
    let o = origin::load(src.db, space_id, kind, key).await?;
    let public = freeze::public(src, space_id, &o.markdown, true).await?;
    let images: HashMap<String, bytes::Bytes> = public
        .images
        .into_iter()
        .map(|f| (f.sha256, f.bytes))
        .collect();
    let doc = document::build(
        &Source {
            kind,
            title: &o.title,
            at: Utc::now(),
            source_url: o.source_url.as_deref(),
            markdown: &public.markdown,
        },
        &images,
    );
    Ok(Exported {
        pdf: renderer.pdf(doc, Lane::Member).await?,
        title: o.title,
    })
}
