//! PDF → markdown + figures through pdf2md (pdfium), under the limits of an
//! extraction: [`TIMEOUT`] in all, at most [`PAGES_MAX`] pages none larger
//! than [`PAGE_AREA_MAX`], at most [`FIGURES_MAX`] figures of at most
//! [`FIGURE_MAX_BYTES`] each, the markdown through the converter's markdown
//! side (safe, allow-listed, ≤ 1 MiB).
//!
//! pdf2md has no limits or cancellation of its own
//! (<https://github.com/xmiksay/pdfparser/issues/1>), and pdfium parses
//! untrusted bytes in C++: every extraction runs in a child process of this
//! binary ([`child`], `analysis extract-pdf`) under `RLIMIT_AS`
//! ([`MEMORY_MB`]) and `RLIMIT_CPU`, killed at [`TIMEOUT`] ([`process`]).
//! The server never loads pdfium. A crafted PDF costs its child, not the
//! server: past a limit it is `processing failed` / `processing timed out`,
//! and the extraction slot frees when the child is reaped.
//!
//! In the child, pdfium is bound once by pdf2md itself (`libpdfium.so` from
//! the dynamic loader's search path: `LD_LIBRARY_PATH`, the image's
//! `/usr/local/lib`). pdfium-render keeps one global binding and refuses a
//! second one, so the child lets pdf2md bind (a call on an empty path binds,
//! then fails to open), and the page check reuses its binding
//! (`Pdfium::default()` once it exists).

pub mod child;
pub mod process;
mod wire;

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use bytes::Bytes;
use pdfium_render::prelude::Pdfium;
use url::Url;
use uuid::Uuid;

use crate::domain::validate;
use crate::ingest::convert::{self, Filter, Format, ImageAction, Limits, growth_max};
use crate::ingest::markdown::TRUNCATED;
use crate::storage::sha256_hex;

/// One extraction, everything included.
pub const TIMEOUT: Duration = Duration::from_secs(60);
/// The child's address space, MiB: the binary and libpdfium, the document
/// (≤ 50 MiB), one page rendered at 2.5× (≤ ~105 MB, [`PAGE_AREA_MAX`]),
/// every figure pdf2md emits (also those `finish` drops: a figure-heavy
/// report holds hundreds of MiB) and the text. Measured: one 16 MP image
/// needs 128–256 MiB. Past it the child aborts: `processing failed`.
pub const MEMORY_MB: u64 = 1024;
pub const PAGES_MAX: usize = 300;
/// The largest page, width × height in points: A2 (1191 × 1684 pt) fits.
/// pdf2md renders a page with vector figures whole at 2.5× scale into an RGBA
/// bitmap and converts it to an image (a second copy): 2.1e6 pt² ≈ 13 M px ≈
/// 105 MB at peak; 3000 × 3000 pt would be ≈ 450 MB per extraction.
pub const PAGE_AREA_MAX: f64 = 2.1e6;
/// Figures kept per document (the rest are dropped from the text).
pub const FIGURES_MAX: usize = 100;
pub const FIGURE_MAX_BYTES: usize = 5 * 1024 * 1024;
/// The extracted markdown (also a DB check).
pub const MARKDOWN_MAX_BYTES: usize = 1024 * 1024;
/// The converter's input: pdf2md's raw markdown (a text document) is cut to it first.
pub const INPUT_MAX_BYTES: usize = 4 * 1024 * 1024;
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
pub const TOO_MANY_PAGES: &str = "more than 300 pages";
pub const PAGE_TOO_LARGE: &str = "page too large";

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

/// Extracts the PDF `bytes` of attachment `id` (temporary file in `dir`)
/// in a child process within [`TIMEOUT`] ([`process::extract_with`]); the
/// caller holds the extraction slot until this returns.
pub async fn extract(
    id: Uuid,
    bytes: Bytes,
    dir: &Path,
) -> anyhow::Result<Result<Extracted, &'static str>> {
    process::extract_with(&process::Limits::default(), id, bytes, dir).await
}

/// At most [`PAGES_MAX`] pages, none larger than [`PAGE_AREA_MAX`]: read from
/// the page tree without loading a page (in the child, after pdf2md bound pdfium: [`child`]).
fn check_pages(path: &Path) -> Result<(), &'static str> {
    let pdfium = Pdfium::default();
    let doc = pdfium
        .load_pdf_from_file(path, None)
        .map_err(|_| UNREADABLE)?;
    let pages = doc.pages();
    if usize::try_from(pages.len()).map_err(|_| UNREADABLE)? > PAGES_MAX {
        return Err(TOO_MANY_PAGES);
    }
    for i in pages.as_range() {
        let size = pages.page_size(i).map_err(|_| UNREADABLE)?;
        if !page_fits(size.width().value, size.height().value) {
            return Err(PAGE_TOO_LARGE);
        }
    }
    Ok(())
}

/// Whether a page of `width` × `height` points is within [`PAGE_AREA_MAX`].
fn page_fits(width: f32, height: f32) -> bool {
    let area = f64::from(width.abs()) * f64::from(height.abs());
    area.is_finite() && area <= PAGE_AREA_MAX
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
        // Once per SHA-256: pdf2md may emit equal bytes under two hashes, and
        // the figure rows are keyed by (attachment, sha256).
        .filter(|f| shown.remove(&f.sha256))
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
    fn pages_are_bounded_by_area() {
        assert!(page_fits(612.0, 792.0));
        assert!(page_fits(1191.0, 1684.0));
        assert!(page_fits(-1191.0, 1684.0));
        assert!(!page_fits(1449.0, 1450.0));
        assert!(!page_fits(3000.0, 3000.0));
        assert!(!page_fits(14_400.0, 14_400.0));
        assert!(!page_fits(f32::INFINITY, 1.0));
        assert!(!page_fits(f32::NAN, 1.0));
    }

    #[test]
    fn equal_figures_are_returned_once() {
        let raw = format!(
            "a\n\n{}\n\nb\n\n{}\n\nc\n\n{}",
            fig("h1"),
            fig("h2"),
            fig("h1")
        );
        let figures = vec![("h1".into(), PNG.to_vec()), ("h2".into(), PNG.to_vec())];
        let got = finish(Uuid::nil(), &raw, figures).expect("extracted");
        assert_eq!(got.figures.len(), 1);
        assert_eq!(got.figures[0].sha256, sha256_hex(PNG));
        assert_eq!(got.markdown.matches("/figures/").count(), 3);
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
