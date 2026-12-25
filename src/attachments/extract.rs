//! A document's text, extracted while its upload (or the article fetcher's
//! job) waits: a PDF through pdf2md ([`pdf::extract`]: 60 s, 300 pages, the
//! figures), plain text / markdown and HTML through the converter (its
//! markdown resp. HTML side). Either holds one of [`SLOTS`] process-wide
//! extraction slots; none free within the slot wait ([`set_slot_wait`],
//! default [`DEFAULT_SLOT_WAIT`]) → `503 busy`.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use bytes::Bytes;
use tokio::sync::Semaphore;
use url::Url;
use uuid::Uuid;

use super::file::Kind;
use super::pdf::{self, Extracted};
use crate::domain::validate;
use crate::error::AppError;
use crate::ingest::convert::{self, Filter, Format, ImageAction, Limits};
use crate::ingest::markdown::TRUNCATED;
use crate::ingest::{Slot, off_runtime};

/// Extractions at once in this process (pdfium serializes its calls anyway).
pub const SLOTS: usize = 2;
/// How long a document waits for a slot unless [`set_slot_wait`] says otherwise.
pub const DEFAULT_SLOT_WAIT: Duration = Duration::from_secs(10);

/// The slot wait in milliseconds: process-wide like the slots it waits for.
static SLOT_WAIT_MS: AtomicU64 = AtomicU64::new(DEFAULT_SLOT_WAIT.as_millis() as u64);

/// Sets how long a document waits for a slot (`ANALYSIS__EXTRACT_SLOT_WAIT_SECS`,
/// set at start).
pub fn set_slot_wait(wait: Duration) {
    let ms = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
    SLOT_WAIT_MS.store(ms, Ordering::Relaxed);
}

/// Process-wide: a timed-out PDF extraction still running keeps its slot, so
/// stuck jobs cannot pile up.
static SLOTS_FREE: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(SLOTS)));

/// The extraction slots in use (timed-out jobs still running included).
pub fn busy() -> usize {
    SLOTS - SLOTS_FREE.available_permits()
}

async fn slot() -> Result<Slot, AppError> {
    let wait = Duration::from_millis(SLOT_WAIT_MS.load(Ordering::Relaxed));
    acquire(&SLOTS_FREE, wait).await
}

/// A permit of `free` within `wait`, else `503 busy`.
async fn acquire(free: &Arc<Semaphore>, wait: Duration) -> Result<Slot, AppError> {
    match tokio::time::timeout(wait, free.clone().acquire_owned()).await {
        Ok(Ok(p)) => Ok(Arc::new(p)),
        _ => Err(AppError::Busy(anyhow::anyhow!("no extraction slot free"))),
    }
}

/// The document `bytes` of `kind` as attachment `id`'s markdown (+ a PDF's
/// figures); relative links resolve against `base`, a PDF goes through a
/// temporary file in `dir`. `Ok(Err)`: the fixed error text (the upload's
/// 422), `Err`: no slot free (`503 busy`) or a transient failure. An image
/// is not a document: `Ok(Err(`[`pdf::FAILED`]`))`.
pub async fn document(
    kind: Kind,
    id: Uuid,
    bytes: Bytes,
    base: Option<&Url>,
    dir: &Path,
) -> Result<Result<Extracted, &'static str>, AppError> {
    let format = match kind {
        Kind::Pdf => {
            let slot = slot().await?;
            return pdf::extract(id, bytes, dir, &slot)
                .await
                .map_err(AppError::Unavailable);
        }
        Kind::Text => Format::Markdown,
        Kind::Html => Format::Html,
        Kind::Image(_) => return Ok(Err(pdf::FAILED)),
    };
    let slot = slot().await?;
    let base = base.cloned();
    let done = off_runtime(pdf::TIMEOUT, &slot, move || {
        text(&bytes, format, base.as_ref())
    })
    .await;
    Ok(done.and_then(|r| r).map(|markdown| Extracted {
        markdown,
        figures: Vec::new(),
    }))
}

/// UTF-8 text in `format` as stored markdown: at most
/// [`pdf::INPUT_MAX_BYTES`] read, at most 1 MiB written (`*[Article
/// truncated]*`), safe as every stored markdown; its images become links
/// (the extracted text shows no images of its own).
pub fn text(bytes: &[u8], format: Format, base: Option<&Url>) -> Result<String, &'static str> {
    let cut = bytes.get(..pdf::INPUT_MAX_BYTES).unwrap_or(bytes);
    let input = String::from_utf8_lossy(cut);
    let limits = Limits {
        input_bytes: pdf::INPUT_MAX_BYTES,
        output_bytes: pdf::MARKDOWN_MAX_BYTES - TRUNCATED.len(),
        ..Limits::default()
    };
    let out = convert::convert(&input, format, base, &limits, &Filter::default());
    if out.markdown.trim().is_empty() {
        return Err(pdf::NO_CONTENT);
    }
    let mut markdown = convert::rewrite_images(&out.markdown, |_| ImageAction::Link);
    if out.truncated {
        markdown.push_str(TRUNCATED);
    }
    Ok(validate::stored_text(markdown))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_is_sanitized_to_markdown() {
        let html = b"<!doctype html><html><head><script>alert(1)</script></head><body>\
            <h1>Report</h1><p onclick=x>Text <a href=\"javascript:x\">bad</a> \
            <a href=\"/rel\">rel</a> <a href=\"https://a.cz/x\">ok</a></p>\
            <img src=\"https://evil.example/t.png\" alt=\"t\"></body></html>";
        let md = text(html, Format::Html, None).expect("markdown");
        assert!(md.starts_with("# Report"), "{md}");
        assert!(md.contains("[ok](https://a.cz/x)"), "{md}");
        for gone in ["<", "alert", "javascript", "](/rel)", "![", "onclick"] {
            assert!(!md.contains(gone), "{gone}: {md}");
        }
        let base = Url::parse("https://a.cz/docs/").expect("url");
        let md = text(html, Format::Html, Some(&base)).expect("markdown");
        assert!(md.contains("[rel](https://a.cz/rel)"), "{md}");
    }

    #[test]
    fn markdown_stays_markdown_without_raw_html() {
        let md = text(
            b"# Notes\n\n- a\n- b\n\n<script>x</script>\n\n![i](https://a.cz/i.png)",
            Format::Markdown,
            None,
        )
        .expect("markdown");
        assert!(md.starts_with("# Notes"), "{md}");
        assert!(md.contains("- a"), "{md}");
        assert!(!md.contains("<script>") && !md.contains("!["), "{md}");
    }

    #[tokio::test]
    async fn a_full_pool_is_busy_after_the_wait_and_a_freed_slot_is_taken() {
        let free = Arc::new(Semaphore::new(SLOTS));
        let wait = Duration::from_millis(50);
        let mut held = Vec::new();
        for _ in 0..SLOTS {
            held.push(acquire(&free, wait).await.expect("a free slot"));
        }
        let started = std::time::Instant::now();
        let busy = acquire(&free, wait).await;
        assert!(matches!(busy, Err(AppError::Busy(_))), "the limit holds");
        assert!(started.elapsed() >= wait);

        // A waiter gets the slot freed while it waits.
        let waiter = tokio::spawn({
            let free = free.clone();
            async move { acquire(&free, Duration::from_secs(10)).await.is_ok() }
        });
        tokio::time::sleep(Duration::from_millis(20)).await;
        held.pop();
        assert!(waiter.await.expect("waiter"));
    }

    #[test]
    fn empty_and_long_text() {
        assert_eq!(text(b" \n\n", Format::Markdown, None), Err(pdf::NO_CONTENT));
        assert_eq!(
            text(b"<html><script>x</script></html>", Format::Html, None),
            Err(pdf::NO_CONTENT)
        );
        let long = "word ".repeat(400_000);
        let md = text(long.as_bytes(), Format::Markdown, None).expect("markdown");
        assert!(md.len() <= pdf::MARKDOWN_MAX_BYTES);
        assert!(md.ends_with(TRUNCATED));
    }
}
