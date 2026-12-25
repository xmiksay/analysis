//! `analysis extract-pdf` (hidden): one PDF extraction in a child process of
//! the server. pdfium is bound first (loading the trusted library is not the
//! PDF's cost, and a missing one stays `PDF support unavailable`; its
//! mappings still count against `RLIMIT_AS`), then the limits are set before
//! a byte of the untrusted PDF is read ([`crate::sandbox::limit`]). stdout
//! carries the result ([`super::wire`], exit 0) or nothing (exit
//! [`exit_code`] of the stored error text); stderr a line on what failed
//! (pdf2md's error, a panic), which the server logs.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use uuid::Uuid;

use super::{
    Extracted, FAILED, FIGURE_HOST, NO_CONTENT, PAGE_TOO_LARGE, TOO_MANY_PAGES, UNAVAILABLE,
    UNREADABLE, check_pages, finish, wire,
};
use crate::sandbox::limit;

/// The limits could not be set: nothing was read.
pub const EXIT_LIMITS: i32 = 5;
/// The output could not be written.
pub const EXIT_OUTPUT: i32 = 6;
/// The stored error texts a child exits with: [`EXIT_ERRORS`] + the index.
const ERRORS: [&str; 6] = [
    UNAVAILABLE,
    UNREADABLE,
    NO_CONTENT,
    FAILED,
    TOO_MANY_PAGES,
    PAGE_TOO_LARGE,
];
const EXIT_ERRORS: i32 = 10;

/// The stack of the child's worker threads: as the server's runtime threads,
/// a backstop for pdfium's and the converter's recursion.
const THREAD_STACK: usize = 16 * 1024 * 1024;

/// The exit code of a stored error text.
pub fn exit_code(error: &str) -> i32 {
    // Any other text (none is produced here) exits as `FAILED` (index 3).
    let at = ERRORS.iter().position(|e| *e == error).unwrap_or(3);
    EXIT_ERRORS + at as i32
}

/// The stored error text of an exit code, if it is one.
pub fn error_of(code: i32) -> Option<&'static str> {
    let at = usize::try_from(code.checked_sub(EXIT_ERRORS)?).ok()?;
    ERRORS.get(at).copied()
}

/// The subcommand: bind, limits, extract `path` as attachment `id`, stdout;
/// the process exit code.
pub fn run(id: Uuid, path: &Path, memory_mb: u64, cpu_secs: u64) -> i32 {
    // pdf2md is async over `spawn_blocking`: the work runs on blocking
    // threads of `THREAD_STACK`, the first one started before the limits.
    let rt = match tokio::runtime::Builder::new_current_thread()
        .thread_stack_size(THREAD_STACK)
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("extract-pdf: build the runtime: {e}");
            return EXIT_LIMITS;
        }
    };
    // An empty path binds pdfium, then fails to open.
    if let Err(pdf2md::PdfError::PdfiumBind(e)) = rt.block_on(pdf2md::extract(Path::new(""))) {
        eprintln!("extract-pdf: bind libpdfium: {e}");
        return exit_code(UNAVAILABLE);
    }
    if let Err(e) = limit(memory_mb, cpu_secs) {
        eprintln!("extract-pdf: set the limits: {e}");
        return EXIT_LIMITS;
    }
    match rt.block_on(extract(id, path)) {
        Ok(e) => {
            let mut stdout = std::io::BufWriter::new(std::io::stdout().lock());
            match wire::write(&e, &mut stdout).and_then(|()| stdout.flush()) {
                Ok(()) => 0,
                Err(_) => EXIT_OUTPUT,
            }
        }
        Err(error) => exit_code(error),
    }
}

/// A blocking step on a thread of [`THREAD_STACK`] (a panic: [`FAILED`]).
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, &'static str> + Send + 'static,
) -> Result<T, &'static str> {
    tokio::task::spawn_blocking(f).await.map_err(|_| FAILED)?
}

async fn extract(id: Uuid, path: &Path) -> Result<Extracted, &'static str> {
    let checked = path.to_path_buf();
    blocking(move || check_pages(&checked)).await?;
    let config = pdf2md::ExtractConfig {
        image_emitter: Arc::new(|hash, _alt| format!("![](https://{FIGURE_HOST}/{hash})")),
    };
    let doc = pdf2md::extract_with_config(path, config)
        .await
        .map_err(|e| {
            eprintln!("extract-pdf: {e}");
            match e {
                pdf2md::PdfError::PdfiumBind(_) => UNAVAILABLE,
                pdf2md::PdfError::PdfParse(_) => UNREADABLE,
                pdf2md::PdfError::Io(_) => FAILED,
            }
        })?;
    let figures = doc.figures.into_iter().map(|f| (f.hash, f.bytes)).collect();
    blocking(move || finish(id, &doc.markdown, figures)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_texts_round_trip_through_exit_codes() {
        for e in ERRORS {
            assert_eq!(error_of(exit_code(e)), Some(e));
        }
        assert_eq!(error_of(0), None);
        assert_eq!(error_of(EXIT_LIMITS), None);
        assert_eq!(error_of(EXIT_ERRORS + ERRORS.len() as i32), None);
        assert_eq!(error_of(101), None);
    }
}
