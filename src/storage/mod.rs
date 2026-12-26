//! Blob storage: one [`Storage`] over the `object_store` crate, a local
//! directory (`fs`: development, tests) or an S3-compatible bucket (`s3`).
//! Optional: without `ANALYSIS__STORAGE_KIND` there is none.
//!
//! Blobs are content-addressed per space: `{space_id}/blobs/{sha256-hex}`
//! ([`blob_key`]), so the same bytes are stored once per space. The rows
//! that say which blobs a space keeps are `blobs` (`crate::blobs`); objects
//! without a row are collected by its GC.

use std::path::Path as FsPath;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use futures_util::stream::BoxStream;
use futures_util::{StreamExt as _, TryStreamExt as _};
use object_store::aws::AmazonS3Builder;
use object_store::local::LocalFileSystem;
use object_store::path::Path;
use object_store::{ClientOptions, ObjectStore, ObjectStoreExt as _, RetryConfig};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::config::{S3Config, StorageConfig};

/// The directory of a space's blobs under its id.
const BLOBS: &str = "blobs";
/// An unreachable bucket fails a request within these bounds (the crate's
/// default retries for minutes).
const S3_READ_TIMEOUT: Duration = Duration::from_secs(30);
const S3_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const S3_RETRY_TIMEOUT: Duration = Duration::from_secs(15);
const S3_MAX_RETRIES: usize = 2;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("object not found")]
    NotFound,
    #[error("invalid storage key")]
    InvalidKey,
    #[error("storage unavailable: {0}")]
    Unavailable(#[source] object_store::Error),
}

fn map_err(err: object_store::Error) -> Error {
    match err {
        object_store::Error::NotFound { .. } => Error::NotFound,
        e => Error::Unavailable(e),
    }
}

/// Lowercase hex of SHA-256(`bytes`): a blob's name.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A blob's name: 64 lowercase hex digits (checked before a path's
/// `{sha256}` reaches the database).
pub fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `{space_id}/blobs/{sha256}`.
pub fn blob_key(space_id: Uuid, sha256: &str) -> String {
    format!("{space_id}/{BLOBS}/{sha256}")
}

/// The space and SHA-256 of a [`blob_key`]; `None` for any other key
/// (left alone by the GC).
pub fn parse_blob_key(key: &str) -> Option<(Uuid, String)> {
    let mut parts = key.split('/');
    let (space, dir, sha) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || dir != BLOBS || !is_sha256(sha) {
        return None;
    }
    let id = Uuid::parse_str(space).ok()?;
    // Only the canonical (hyphenated, lowercase) form names a space's prefix.
    (id.to_string() == space).then(|| (id, sha.to_string()))
}

/// A listed object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Object {
    pub key: String,
    pub size: u64,
    pub last_modified: DateTime<Utc>,
}

/// The configured backend (cheap to clone). No `Debug`: the S3 client
/// holds the credentials.
#[derive(Clone)]
pub struct Storage {
    store: Arc<dyn ObjectStore>,
    kind: &'static str,
}

impl Storage {
    /// The backend of `cfg`; `fs` creates its directory, nothing touches the
    /// network here.
    pub fn new(cfg: &StorageConfig) -> anyhow::Result<Self> {
        match cfg {
            StorageConfig::Fs { dir } => Self::local(dir),
            StorageConfig::S3(s3) => Self::s3(s3),
        }
    }

    /// A directory: atomic writes (temp file + rename), fsynced.
    pub fn local(dir: &FsPath) -> anyhow::Result<Self> {
        std::fs::create_dir_all(dir).context("create ANALYSIS__STORAGE_DIR")?;
        let store = LocalFileSystem::new_with_prefix(dir)
            .context("open ANALYSIS__STORAGE_DIR")?
            .with_fsync(true);
        Ok(Self {
            store: Arc::new(store),
            kind: "fs",
        })
    }

    fn s3(cfg: &S3Config) -> anyhow::Result<Self> {
        let mut builder = AmazonS3Builder::new()
            .with_bucket_name(&cfg.bucket)
            .with_region(&cfg.region)
            .with_access_key_id(cfg.access_key_id.expose())
            .with_secret_access_key(cfg.secret_access_key.expose())
            .with_virtual_hosted_style_request(!cfg.path_style)
            .with_client_options(
                ClientOptions::new()
                    // No total timeout: a slow but progressing body may take longer.
                    .with_timeout_disabled()
                    .with_read_timeout(S3_READ_TIMEOUT)
                    .with_connect_timeout(S3_CONNECT_TIMEOUT),
            )
            .with_retry(RetryConfig {
                backoff: Default::default(),
                max_retries: S3_MAX_RETRIES,
                retry_timeout: S3_RETRY_TIMEOUT,
            });
        if let Some(endpoint) = &cfg.endpoint {
            builder = builder
                .with_allow_http(endpoint.starts_with("http://"))
                .with_endpoint(endpoint.trim_end_matches('/'));
        }
        let store = builder.build().context("configure the S3 storage")?;
        Ok(Self {
            store: Arc::new(store),
            kind: "s3",
        })
    }

    /// `fs` or `s3`.
    pub fn kind(&self) -> &'static str {
        self.kind
    }

    /// Stores `bytes` under `key`, replacing it (and renewing its
    /// modification time, which the GC's age guard relies on). Readers see
    /// the old object or the new one, never a partial write.
    pub async fn put(&self, key: &str, bytes: Bytes) -> Result<(), Error> {
        self.store
            .put(&parse(key)?, bytes.into())
            .await
            .map(drop)
            .map_err(map_err)
    }

    /// The whole object ([`Error::NotFound`] when missing).
    pub async fn get(&self, key: &str) -> Result<Bytes, Error> {
        let got = self.store.get(&parse(key)?).await.map_err(map_err)?;
        got.bytes().await.map_err(map_err)
    }

    /// The whole object as a stream of chunks (not buffered).
    pub async fn stream(
        &self,
        key: &str,
    ) -> Result<BoxStream<'static, Result<Bytes, Error>>, Error> {
        let got = self.store.get(&parse(key)?).await.map_err(map_err)?;
        Ok(got.into_stream().map_err(map_err).boxed())
    }

    /// Idempotent: a missing object is not an error.
    pub async fn delete(&self, key: &str) -> Result<(), Error> {
        match self.store.delete(&parse(key)?).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(e) => Err(Error::Unavailable(e)),
        }
    }

    /// Every object (under `prefix`, a directory without a trailing `/`),
    /// streamed in no particular order.
    pub fn list(&self, prefix: Option<&str>) -> BoxStream<'static, Result<Object, Error>> {
        let prefix = match prefix.map(parse).transpose() {
            Ok(p) => p,
            Err(e) => return futures_util::stream::once(async { Err(e) }).boxed(),
        };
        self.store
            .list(prefix.as_ref())
            .map_ok(|m| Object {
                key: m.location.to_string(),
                size: m.size,
                last_modified: m.last_modified,
            })
            .map_err(map_err)
            .boxed()
    }
}

/// Keys never have empty, `.` or `..` segments: they cannot leave the root.
fn parse(key: &str) -> Result<Path, Error> {
    Path::parse(key)
        .ok()
        .filter(|p| p.parts().next().is_some())
        .ok_or(Error::InvalidKey)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn sha256_of_abc() {
        assert_eq!(sha256_hex(b"abc"), SHA);
    }

    #[test]
    fn blob_keys_round_trip() {
        let space = Uuid::new_v4();
        let key = blob_key(space, SHA);
        assert_eq!(key, format!("{space}/blobs/{SHA}"));
        assert_eq!(parse_blob_key(&key), Some((space, SHA.to_string())));
        assert!(parse(&key).is_ok());
    }

    #[test]
    fn other_keys_are_not_blobs() {
        let space = Uuid::new_v4();
        let upper = space.to_string().to_uppercase();
        for key in [
            format!("{space}/blobs/{}", &SHA[1..]),
            format!("{space}/blobs/{}", SHA.to_uppercase()),
            format!("{space}/blobs/{SHA}/x"),
            format!("{space}/files/{SHA}"),
            format!("{upper}/blobs/{SHA}"),
            format!("{}/blobs/{SHA}", space.simple()),
            format!("shares/blobs/{SHA}"),
            "x".into(),
            String::new(),
        ] {
            assert_eq!(parse_blob_key(&key), None, "{key}");
        }
    }

    #[test]
    fn sha256_names_are_lowercase_hex() {
        assert!(is_sha256(SHA));
        for bad in [
            &SHA[1..],
            &SHA.to_uppercase(),
            &format!("{}\0", &SHA[1..]),
            "",
        ] {
            assert!(!is_sha256(bad), "{bad:?}");
        }
    }

    #[test]
    fn keys_cannot_escape() {
        for bad in ["", "a//b", "../x", "a/./b", "a/../b"] {
            assert!(matches!(parse(bad), Err(Error::InvalidKey)), "{bad:?}");
        }
    }
}
