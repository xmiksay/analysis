//! The server's side of an extraction: the PDF written to a temporary file,
//! `analysis extract-pdf` ([`super::child`]) run on it, killed past the
//! timeout or past [`wire::MAX_BYTES`] of output, its answer decoded. A
//! killed child is reaped before this returns, so the caller's extraction
//! slot frees with it.

use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::Context as _;
use bytes::Bytes;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};
use uuid::Uuid;

use super::{Extracted, FAILED, MEMORY_MB, TIMED_OUT, TIMEOUT, UNAVAILABLE, child, wire};
use crate::attachments::temp::TempPdf;
use crate::sandbox::{self, SIGXCPU};

/// The limits of one child.
#[derive(Clone, Debug)]
pub struct Limits {
    /// The child's address space (`RLIMIT_AS`), MiB.
    pub memory_mb: u64,
    /// Wall clock until the child is killed (its CPU time is capped at the
    /// same number of seconds).
    pub timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory_mb: MEMORY_MB,
            timeout: TIMEOUT,
        }
    }
}

/// The child's stderr kept for the log.
const STDERR_MAX: usize = 4096;

static PROGRAM: OnceLock<PathBuf> = OnceLock::new();

/// The binary children run (`extract-pdf`): `serve` sets this binary at
/// start (a missing path fails there, not at the first PDF), the tests the
/// app binary. Set once.
pub fn set_program(program: PathBuf) {
    // Every test sets the same path: a second call changes nothing.
    let _ = PROGRAM.set(program);
}

/// How a child ended: its status, stdout and (the start of) stderr.
enum Ended {
    Exited(ExitStatus, Bytes, String),
    TooLarge,
    TimedOut,
}

/// Extracts the PDF `bytes` of attachment `id` (temporary file in `dir`) in
/// a child under `limits`: `Ok(Err)` is the stored error text, `Err` a
/// transient failure (the file cannot be written, the child not started or
/// its limits not set: nothing to record).
pub async fn extract_with(
    limits: &Limits,
    id: Uuid,
    bytes: Bytes,
    dir: &Path,
) -> anyhow::Result<Result<Extracted, &'static str>> {
    let file = TempPdf::write(dir, &bytes).await?;
    drop(bytes);
    let ended = run(limits, id, file.path()).await?;
    drop(file);
    classify(id, ended)
}

async fn run(limits: &Limits, id: Uuid, path: &Path) -> anyhow::Result<Ended> {
    let program = PROGRAM
        .get()
        .context("the PDF extraction program is not set")?;
    let mut command = Command::new(program);
    command
        .arg("extract-pdf")
        .arg("--memory-mb")
        .arg(limits.memory_mb.to_string())
        .arg("--cpu-secs")
        .arg(limits.timeout.as_secs().max(1).to_string())
        .arg("--id")
        .arg(id.to_string())
        .arg(path)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // A dropped request (the client gone) kills it too.
        .kill_on_drop(true);
    // pdf2md binds `libpdfium.so` from the loader's search path.
    if let Some(path) = std::env::var_os("LD_LIBRARY_PATH") {
        command.env("LD_LIBRARY_PATH", path);
    }
    let mut child = command
        .spawn()
        .with_context(|| format!("spawn {}", program.display()))?;
    let ended = tokio::time::timeout(limits.timeout, read(&mut child)).await;
    let ended = match ended {
        Ok(Ok((Some(out), err))) => {
            let status = child.wait().await.context("wait for the child")?;
            return Ok(Ended::Exited(status, out, err));
        }
        Ok(Ok((None, _))) => Ended::TooLarge,
        Ok(Err(e)) => {
            sandbox::kill(&mut child, "PDF extraction").await;
            return Err(e);
        }
        Err(_) => Ended::TimedOut,
    };
    sandbox::kill(&mut child, "PDF extraction").await;
    Ok(ended)
}

/// Reads `from` to its end, keeping `max` bytes at most (the rest drained,
/// so the child never blocks on a full pipe).
async fn bounded(from: impl AsyncRead + Unpin, max: usize) -> std::io::Result<Vec<u8>> {
    let mut kept = Vec::new();
    let mut from = from.take(max as u64);
    from.read_to_end(&mut kept).await?;
    tokio::io::copy(&mut from.into_inner(), &mut tokio::io::sink()).await?;
    Ok(kept)
}

/// stdout (`None`: past [`wire::MAX_BYTES`]) and the start of stderr.
async fn read(child: &mut Child) -> anyhow::Result<(Option<Bytes>, String)> {
    let stdout = child.stdout.take().context("child stdout")?;
    let stderr = child.stderr.take().context("child stderr")?;
    let (out, err) = tokio::join!(
        async {
            // Past the cap the child is killed: nothing more to drain.
            let mut out = Vec::new();
            stdout
                .take(wire::MAX_BYTES as u64 + 1)
                .read_to_end(&mut out)
                .await
                .map(|_| out)
        },
        bounded(stderr, STDERR_MAX)
    );
    let out = out.context("read the child's stdout")?;
    let err = err.context("read the child's stderr")?;
    let err = String::from_utf8_lossy(&err).trim().to_string();
    Ok(((out.len() <= wire::MAX_BYTES).then(|| out.into()), err))
}

fn classify(id: Uuid, ended: Ended) -> anyhow::Result<Result<Extracted, &'static str>> {
    let (status, out, stderr) = match ended {
        Ended::TimedOut => {
            tracing::warn!(attachment = %id, "PDF extraction timed out: child killed");
            return Ok(Err(TIMED_OUT));
        }
        Ended::TooLarge => {
            tracing::warn!(attachment = %id, "PDF extraction output too large: child killed");
            return Ok(Err(FAILED));
        }
        Ended::Exited(status, out, stderr) => (status, out, stderr),
    };
    let error = match (status.code(), status.signal()) {
        (Some(0), _) => {
            let decoded = wire::decode(out);
            if decoded.is_none() {
                tracing::warn!(attachment = %id, "PDF extraction child answered malformed output");
            }
            return Ok(decoded.ok_or(FAILED));
        }
        (Some(child::EXIT_LIMITS), _) => {
            anyhow::bail!("the PDF extraction child could not start: {stderr}")
        }
        (Some(code), _) => child::error_of(code),
        // `RLIMIT_CPU`: as good as the wall clock.
        (_, Some(SIGXCPU)) => Some(TIMED_OUT),
        _ => None,
    };
    match error {
        Some(UNAVAILABLE) => {
            tracing::error!(%stderr, "libpdfium cannot be loaded: PDF extraction is off");
        }
        Some(e) => tracing::debug!(attachment = %id, error = e, %stderr, "PDF extraction failed"),
        // SIGABRT (an allocation past `RLIMIT_AS`), SIGSEGV, SIGKILL, a panic
        // (101), no memory left for the output.
        None => tracing::warn!(attachment = %id, ?status, %stderr, "PDF extraction child failed"),
    }
    Ok(Err(error.unwrap_or(FAILED)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exited(raw: i32, out: &[u8]) -> Ended {
        let out = Bytes::copy_from_slice(out);
        Ended::Exited(ExitStatus::from_raw(raw), out, String::new())
    }

    fn of(ended: Ended) -> Result<Extracted, &'static str> {
        classify(Uuid::nil(), ended).expect("not transient")
    }

    #[test]
    fn child_endings_are_classified() {
        let ok = Extracted {
            markdown: "# R".into(),
            figures: Vec::new(),
        };
        let mut out = Vec::new();
        wire::write(&ok, &mut out).expect("written");
        assert_eq!(of(exited(0, &out)), Ok(ok));
        assert_eq!(of(exited(0, b"garbage")), Err(FAILED));
        // Exit codes sit in the high byte of a wait status.
        for e in [super::super::UNREADABLE, super::super::TOO_MANY_PAGES] {
            assert_eq!(of(exited(child::exit_code(e) << 8, b"")), Err(e));
        }
        assert!(classify(Uuid::nil(), exited(child::EXIT_LIMITS << 8, b"")).is_err());
        assert_eq!(of(exited(SIGXCPU, b"")), Err(TIMED_OUT));
        // SIGABRT (the memory cap), SIGKILL, SIGSEGV, a panic.
        for raw in [6, 9, 11, 101 << 8, child::EXIT_OUTPUT << 8] {
            assert_eq!(of(exited(raw, b"")), Err(FAILED), "{raw}");
        }
        assert_eq!(of(Ended::TimedOut), Err(TIMED_OUT));
        assert_eq!(of(Ended::TooLarge), Err(FAILED));
    }

    #[tokio::test]
    async fn stderr_is_kept_bounded_and_drained() {
        let long = vec![b'e'; 3 * STDERR_MAX];
        let kept = bounded(&long[..], STDERR_MAX).await.expect("read");
        assert_eq!(kept.len(), STDERR_MAX);
        let kept = bounded(&b"short"[..], STDERR_MAX).await.expect("read");
        assert_eq!(kept, b"short".to_vec());
    }
}
