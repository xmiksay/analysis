//! The extraction's temporary files: pdf2md reads a file, so each PDF is
//! copied to `analysis-{uuid}.pdf` in the temp directory
//! (`ANALYSIS__TEMP_DIR`) and removed when its job ends. At start the
//! directory is probed (an error logged, never fatal: only the extraction
//! needs it) and copies a killed process left behind are removed.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::Context;
use bytes::Bytes;
use uuid::Uuid;

const PREFIX: &str = "analysis-";
const SUFFIX: &str = ".pdf";
/// A copy older than this is a dead process' (an extraction ends in minutes).
pub const STALE_AFTER: Duration = Duration::from_secs(60 * 60);

/// The temporary copy of a PDF, removed on drop.
pub struct TempPdf(PathBuf);

impl TempPdf {
    /// Writes `bytes` to a new copy in `dir`.
    pub async fn write(dir: &Path, bytes: &Bytes) -> anyhow::Result<Self> {
        let path = dir.join(format!("{PREFIX}{}{SUFFIX}", Uuid::new_v4()));
        tokio::fs::write(&path, bytes)
            .await
            .with_context(|| format!("write a temporary PDF to {}", dir.display()))?;
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempPdf {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Whether `name` is one of our copies.
fn ours(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .and_then(|n| n.strip_suffix(SUFFIX))
        .is_some_and(|id| Uuid::parse_str(id).is_ok())
}

/// Checks that `dir` takes a file (logs an ERROR if not) and removes our
/// copies older than [`STALE_AFTER`] (the number removed).
pub async fn prepare(dir: &Path) -> usize {
    if let Err(e) = probe(dir).await {
        tracing::error!(
            dir = %dir.display(), error = format!("{e:#}"),
            "the temp directory is not writable: PDF extraction will fail until it is \
             (ANALYSIS__TEMP_DIR; a read-only root filesystem needs a volume there)"
        );
    }
    match sweep(dir, STALE_AFTER).await {
        Ok(0) => 0,
        Ok(n) => {
            tracing::info!(dir = %dir.display(), removed = n, "stale temporary PDFs removed");
            n
        }
        Err(e) => {
            tracing::warn!(dir = %dir.display(), error = format!("{e:#}"), "temp dir sweep failed");
            0
        }
    }
}

async fn probe(dir: &Path) -> anyhow::Result<()> {
    let copy = TempPdf::write(dir, &Bytes::from_static(b"probe")).await?;
    drop(copy);
    Ok(())
}

/// Removes our copies in `dir` last modified more than `age` ago.
pub async fn sweep(dir: &Path, age: Duration) -> anyhow::Result<usize> {
    let mut entries = tokio::fs::read_dir(dir)
        .await
        .with_context(|| format!("read {}", dir.display()))?;
    let mut removed = 0;
    while let Some(entry) = entries.next_entry().await.context("read the temp dir")? {
        if !entry.file_name().to_str().is_some_and(ours) {
            continue;
        }
        let Ok(meta) = entry.metadata().await else {
            continue;
        };
        let old = meta
            .modified()
            .ok()
            .and_then(|m| SystemTime::now().duration_since(m).ok())
            .is_some_and(|d| d > age);
        if meta.is_file() && old && tokio::fs::remove_file(entry.path()).await.is_ok() {
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_names_are_swept() {
        assert!(ours(&format!("analysis-{}.pdf", Uuid::nil())));
        for name in [
            "analysis-x.pdf",
            "analysis-.pdf",
            "other.pdf",
            &format!("analysis-{}.pdf.bak", Uuid::nil()),
            &format!("x-analysis-{}.pdf", Uuid::nil()),
        ] {
            assert!(!ours(name), "{name}");
        }
    }
}
