//! PDF → markdown + figures through pdf2md (pdfium), under the limits of an
//! extraction: [`TIMEOUT`] in all, at most [`PAGES_MAX`] pages, at most
//! [`FIGURES_MAX`] figures of at most [`FIGURE_MAX_BYTES`] each, the markdown
//! through the converter's markdown side (safe, allow-listed, ≤ 1 MiB).
//!
//! pdfium is bound once per process by pdf2md itself (`libpdfium.so` from
//! the dynamic loader's search path: `LD_LIBRARY_PATH`, the image's
//! `/usr/local/lib`). pdfium-render keeps one global binding and refuses a
//! second one, so nothing here binds: [`bind`] lets pdf2md do it (a call on
//! an empty path binds, then fails to open), and the page count reuses its
//! binding (`Pdfium::default()` once it exists).
//!
//! pdf2md reads a file: the bytes go to a temporary file in the caller's
//! directory, removed when the job ends. A job that outlives [`TIMEOUT`] runs
//! on (blocking work cannot be cancelled) holding its slot and its file.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use pdfium_render::prelude::Pdfium;
use tokio::sync::OnceCell;
use url::Url;
use uuid::Uuid;

use crate::domain::validate;
use crate::ingest::Slot;
use crate::ingest::convert::{self, Filter, Format, ImageAction, Limits, growth_max};
use crate::ingest::markdown::TRUNCATED;
use crate::storage::sha256_hex;

/// One extraction, everything included.
pub const TIMEOUT: Duration = Duration::from_secs(60);
pub const PAGES_MAX: usize = 300;
/// Figures kept per document (the rest are dropped from the text).
pub const FIGURES_MAX: usize = 100;
pub const FIGURE_MAX_BYTES: usize = 5 * 1024 * 1024;
/// The extracted markdown (also a DB check).
pub const MARKDOWN_MAX_BYTES: usize = 1024 * 1024;
/// The converter's input: pdf2md's raw markdown is cut to it first.
const INPUT_MAX_BYTES: usize = 4 * 1024 * 1024;
/// The host of the figures' placeholder URLs in pdf2md's output (`.invalid`
/// never resolves); absolute, so the converter keeps them as images.
const FIGURE_HOST: &str = "figure.invalid";
/// The longest figure path ([`super::figure_path`]): `/api/attachments/{uuid}/figures/{sha256}`.
const FIGURE_PATH_LEN: usize = "/api/attachments//figures/".len() + 36 + 64;

/// The stored error texts.
pub const UNAVAILABLE: &str = "PDF support unavailable";
pub const UNREADABLE: &str = "not a readable PDF";
pub const NO_CONTENT: &str = "no readable content";
pub const TIMED_OUT: &str = "processing timed out";
pub const FAILED: &str = "processing failed";

/// An extracted PDF.
#[derive(Debug, PartialEq, Eq)]
pub struct Extracted {
    /// Safe markdown; figures as `![](/api/attachments/{id}/figures/{sha256})`.
    pub markdown: String,
    /// The figures the markdown shows: SHA-256 → PNG (or other raster) bytes.
    pub figures: Vec<Figure>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Figure {
    pub sha256: String,
    pub content_type: &'static str,
    pub bytes: Bytes,
}

static BOUND: OnceCell<Result<(), String>> = OnceCell::const_new();

/// Binds pdfium through pdf2md once; `Err`: the library cannot be loaded
/// (logged; pdf2md keeps that answer until a restart).
async fn bind() -> Result<(), &'static str> {
    let bound = BOUND
        .get_or_init(|| async {
            match pdf2md::extract(Path::new("")).await {
                Err(pdf2md::PdfError::PdfiumBind(e)) => Err(e),
                _ => Ok(()),
            }
        })
        .await;
    bound.as_ref().map(drop).map_err(|e| {
        tracing::error!(error = %e, "libpdfium cannot be loaded: PDF extraction is off");
        UNAVAILABLE
    })
}

/// The temporary copy of a PDF, removed on drop.
struct TempPdf(PathBuf);

impl Drop for TempPdf {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Extracts the PDF `bytes` of attachment `id` (temporary file in `dir`)
/// within [`TIMEOUT`], holding `slot` until the job really ends; `Err`: the
/// stored error text.
pub async fn extract(
    id: Uuid,
    bytes: Bytes,
    dir: &Path,
    slot: &Slot,
) -> Result<Extracted, &'static str> {
    bind().await?;
    let path = dir.join(format!("analysis-{}.pdf", Uuid::new_v4()));
    tokio::fs::write(&path, &bytes).await.map_err(|e| {
        tracing::warn!(error = %e, "cannot write a temporary PDF");
        FAILED
    })?;
    let file = TempPdf(path);
    let slot = Arc::clone(slot);
    let job = tokio::spawn(async move {
        let result = run(id, &file.0).await;
        drop((slot, file));
        result
    });
    match tokio::time::timeout(TIMEOUT, job).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err(FAILED),
        Err(_) => Err(TIMED_OUT),
    }
}

async fn run(id: Uuid, path: &Path) -> Result<Extracted, &'static str> {
    let counted = path.to_path_buf();
    let pages = tokio::task::spawn_blocking(move || page_count(&counted))
        .await
        .map_err(|_| FAILED)??;
    if pages > PAGES_MAX {
        return Err("more than 300 pages");
    }
    let config = pdf2md::ExtractConfig {
        image_emitter: Arc::new(|hash, _alt| format!("![](https://{FIGURE_HOST}/{hash})")),
    };
    let doc = pdf2md::extract_with_config(path, config)
        .await
        .map_err(|e| {
            tracing::debug!(attachment = %id, error = %e, "PDF extraction failed");
            match e {
                pdf2md::PdfError::PdfiumBind(_) => UNAVAILABLE,
                pdf2md::PdfError::PdfParse(_) => UNREADABLE,
                pdf2md::PdfError::Io(_) => FAILED,
            }
        })?;
    let figures = doc.figures.into_iter().map(|f| (f.hash, f.bytes)).collect();
    tokio::task::spawn_blocking(move || finish(id, &doc.markdown, figures))
        .await
        .map_err(|_| FAILED)?
}

/// The number of pages (pdfium is bound: [`bind`]).
fn page_count(path: &Path) -> Result<usize, &'static str> {
    let pdfium = Pdfium::default();
    let doc = pdfium
        .load_pdf_from_file(path, None)
        .map_err(|_| UNREADABLE)?;
    usize::try_from(doc.pages().len()).map_err(|_| UNREADABLE)
}

/// pdf2md's `raw` markdown and `figures` (its hash → bytes) as stored: the
/// first [`FIGURES_MAX`] raster figures of at most [`FIGURE_MAX_BYTES`] kept
/// (the others' references dropped), the text converted to safe markdown and
/// each kept figure pointed to its path.
pub fn finish(
    id: Uuid,
    raw: &str,
    figures: Vec<(String, Vec<u8>)>,
) -> Result<Extracted, &'static str> {
    let mut raw = raw.to_string();
    let mut kept: Vec<(String, Figure)> = Vec::new();
    for (hash, bytes) in figures {
        let content_type = crate::media::sniff(&bytes);
        let fits = bytes.len() <= FIGURE_MAX_BYTES && kept.len() < FIGURES_MAX;
        match content_type.filter(|_| fits) {
            Some(content_type) => {
                let sha256 = sha256_hex(&bytes);
                let figure = Figure {
                    sha256,
                    content_type,
                    bytes: bytes.into(),
                };
                kept.push((hash, figure));
            }
            None => raw = raw.replace(&format!("![](https://{FIGURE_HOST}/{hash})"), ""),
        }
    }
    let limits = Limits {
        input_bytes: INPUT_MAX_BYTES,
        output_bytes: MARKDOWN_MAX_BYTES
            - TRUNCATED.len()
            - FIGURES_MAX * growth_max(FIGURE_PATH_LEN),
        ..Limits::default()
    };
    let out = convert::convert(&raw, Format::Markdown, None, &limits, &Filter::default());
    if out.markdown.trim().is_empty() {
        return Err(NO_CONTENT);
    }
    let mut shown: HashSet<String> = HashSet::new();
    let mut markdown = convert::rewrite_images(&out.markdown, |url: &Url| {
        let hash = url.path().trim_start_matches('/');
        let figure = (url.host_str() == Some(FIGURE_HOST))
            .then(|| kept.iter().find(|(h, _)| h == hash))
            .flatten();
        match figure {
            Some((_, f)) => {
                shown.insert(f.sha256.clone());
                ImageAction::Src(super::figure_path(id, &f.sha256))
            }
            // Images in the text itself (not pdf2md's figures) are never shown.
            None => ImageAction::Link,
        }
    });
    if out.truncated {
        markdown.push_str(TRUNCATED);
    }
    let figures = kept
        .into_iter()
        .map(|(_, f)| f)
        .filter(|f| shown.contains(&f.sha256))
        .collect();
    Ok(Extracted {
        markdown: validate::stored_text(markdown),
        figures,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n rest";

    fn fig(hash: &str) -> String {
        format!("![](https://{FIGURE_HOST}/{hash})")
    }

    #[test]
    fn figures_point_to_their_path_and_text_stays_safe() {
        let id = Uuid::nil();
        let raw = format!(
            "# Report\n\n{}\n\n<script>x</script> [a](/analyses/a) ![x](https://evil.example/t.png)\n\n{}",
            fig("h1"),
            fig("h2")
        );
        let got = finish(
            id,
            &raw,
            vec![
                ("h1".into(), PNG.to_vec()),
                ("h2".into(), b"<svg/>".to_vec()),
            ],
        )
        .expect("extracted");
        let sha = sha256_hex(PNG);
        assert!(
            got.markdown
                .contains(&format!("![](/api/attachments/{id}/figures/{sha})")),
            "{}",
            got.markdown
        );
        assert!(!got.markdown.contains("figure.invalid"), "{}", got.markdown);
        assert!(!got.markdown.contains("<script>"), "{}", got.markdown);
        assert!(!got.markdown.contains("![x]"), "{}", got.markdown);
        assert!(!got.markdown.contains("](/analyses/a)"), "{}", got.markdown);
        assert_eq!(got.figures.len(), 1);
        assert_eq!(got.figures[0].sha256, sha);
        assert_eq!(got.figures[0].content_type, "image/png");
    }

    #[test]
    fn figures_are_capped() {
        let mut raw = String::from("text\n\n");
        let mut figures = Vec::new();
        for i in 0..FIGURES_MAX + 5 {
            raw.push_str(&fig(&format!("h{i}")));
            raw.push_str("\n\n");
            let mut png = PNG.to_vec();
            png.extend(i.to_string().bytes());
            figures.push((format!("h{i}"), png));
        }
        let big = [PNG, &vec![0u8; FIGURE_MAX_BYTES][..]].concat();
        raw.push_str(&fig("big"));
        figures.insert(0, ("big".into(), big));
        let got = finish(Uuid::nil(), &raw, figures).expect("extracted");
        assert_eq!(got.figures.len(), FIGURES_MAX);
        assert_eq!(got.markdown.matches("/figures/").count(), FIGURES_MAX);
        assert!(!got.markdown.contains("figure.invalid"));
    }

    #[test]
    fn empty_text_is_no_content() {
        assert_eq!(finish(Uuid::nil(), " \n", Vec::new()), Err(NO_CONTENT));
    }

    #[test]
    fn long_text_is_cut_under_the_cap() {
        let raw = "word ".repeat(400_000);
        let got = finish(Uuid::nil(), &raw, Vec::new()).expect("extracted");
        assert!(got.markdown.len() <= MARKDOWN_MAX_BYTES);
        assert!(got.markdown.ends_with(TRUNCATED));
    }
}
