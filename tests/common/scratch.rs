//! [`Scratch`]: a test's own directory.

use std::path::PathBuf;

use analysis::storage::Storage;

use super::unique_schema;

/// A directory of its own under Cargo's `target/tmp` (never the system
/// `/tmp`), removed on drop.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "{name}-{}",
            unique_schema().trim_start_matches("test_")
        ));
        std::fs::create_dir_all(&dir).expect("create a scratch directory");
        Self(dir)
    }

    /// An `fs` blob storage in this directory.
    pub fn storage(&self) -> Storage {
        Storage::local(&self.0).expect("fs storage")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
