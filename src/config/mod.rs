//! Runtime configuration from `ANALYSIS__*` environment variables, validated
//! at start so a misconfigured deployment fails with every problem listed.
//! Values are never echoed in errors: they may carry credentials.

use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Result, bail};
use url::{Host, Url};

use crate::crypto::SecretKey;

mod mdcast;
mod storage;
#[cfg(test)]
mod tests;

pub use mdcast::{DEFAULT_CONCURRENCY as DEFAULT_MDCAST_CONCURRENCY, MdcastConfig};
pub use storage::{DEFAULT_S3_REGION, S3Config, StorageConfig};

pub const DEFAULT_LISTEN: &str = "0.0.0.0:3000";

const DATABASE_URL: &str = "ANALYSIS__DATABASE_URL";
const LISTEN: &str = "ANALYSIS__LISTEN";
const PUBLIC_URL: &str = "ANALYSIS__PUBLIC_URL";
const SECRET_KEY: &str = "ANALYSIS__SECRET_KEY";
const ALLOW_PRIVATE_ENDPOINTS: &str = "ANALYSIS__ALLOW_PRIVATE_ENDPOINTS";
const TEMP_DIR: &str = "ANALYSIS__TEMP_DIR";
const MERMAID_MEMORY_MB: &str = "ANALYSIS__MERMAID_MEMORY_MB";
/// The smallest / largest `ANALYSIS__MERMAID_MEMORY_MB`.
const MERMAID_MEMORY_RANGE: std::ops::RangeInclusive<u64> = 128..=8192;
const EXTRACT_SLOT_WAIT_SECS: &str = "ANALYSIS__EXTRACT_SLOT_WAIT_SECS";
/// The smallest / largest `ANALYSIS__EXTRACT_SLOT_WAIT_SECS`.
const EXTRACT_SLOT_WAIT_RANGE: std::ops::RangeInclusive<u64> = 1..=600;

/// A credential: `Debug` never prints it.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Configuration of `analysis serve`.
#[derive(Clone, Debug)]
pub struct Config {
    /// `ANALYSIS__DATABASE_URL` (required): `postgres://…`.
    pub database_url: Secret,
    /// `ANALYSIS__LISTEN` (default [`DEFAULT_LISTEN`]).
    pub listen: SocketAddr,
    /// `ANALYSIS__PUBLIC_URL` (required): scheme + base host (+ port), no path.
    pub public_url: Url,
    /// `ANALYSIS__SECRET_KEY` (required): encrypts the spaces' OIDC / SMTP secrets.
    pub secret_key: SecretKey,
    /// `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` (default false): a space's OIDC / SMTP
    /// endpoints, feeds and articles may be plain-http loopback or private
    /// addresses (`egress.rs`).
    pub allow_private_endpoints: bool,
    /// `ANALYSIS__STORAGE_KIND` + its settings: where blobs are kept (`None`:
    /// no storage, `images: store` behaves like `proxy`).
    pub storage: Option<StorageConfig>,
    /// `ANALYSIS__TEMP_DIR` (default: the system's, `TMPDIR` or `/tmp`): the
    /// PDF extraction's temporary copies (≤ 50 MiB each).
    pub temp_dir: PathBuf,
    /// `ANALYSIS__MDCAST_*`: the PDF service of shares and exports (`None`:
    /// PDFs answer `503 pdf_unavailable`).
    pub mdcast: Option<MdcastConfig>,
    /// `ANALYSIS__MERMAID_MEMORY_MB` (default 512, 128–8192): the address
    /// space of one mermaid render's child process.
    pub mermaid_memory_mb: u64,
    /// `ANALYSIS__EXTRACT_SLOT_WAIT_SECS` (default 10, 1–600): how long a
    /// document waits for an extraction slot before `503 busy`.
    pub extract_slot_wait_secs: u64,
}

/// Configuration of `analysis space …`: no listener.
#[derive(Clone, Debug)]
pub struct CliConfig {
    pub database_url: Secret,
    pub public_url: Url,
    pub secret_key: SecretKey,
    pub allow_private_endpoints: bool,
}

type Lookup<'a> = &'a dyn Fn(&str) -> Option<String>;

impl Config {
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(&env)
    }

    /// `get` returns the value of one variable (tests pass a map instead of the process env).
    pub fn from_lookup(get: Lookup) -> Result<Self> {
        let mut errors = Vec::new();
        let database_url = collect(database_url(get), &mut errors);
        let listen = collect(listen(get), &mut errors);
        let public_url = collect(public_url(get), &mut errors);
        let secret_key = collect(secret_key(get), &mut errors);
        let private = collect(flag(get, ALLOW_PRIVATE_ENDPOINTS), &mut errors);
        let storage = collect(storage::storage(get), &mut errors);
        let mdcast = collect(mdcast::mdcast(get), &mut errors);
        let mermaid = collect(mermaid_memory_mb(get), &mut errors);
        let slot_wait = collect(extract_slot_wait_secs(get), &mut errors);
        match (
            database_url,
            listen,
            public_url,
            secret_key,
            private,
            storage,
            mdcast,
            mermaid,
            slot_wait,
        ) {
            (
                Some(database_url),
                Some(listen),
                Some(public_url),
                Some(secret_key),
                Some(allow_private_endpoints),
                Some(storage),
                Some(mdcast),
                Some(mermaid_memory_mb),
                Some(extract_slot_wait_secs),
            ) => Ok(Self {
                database_url,
                listen,
                public_url,
                secret_key,
                allow_private_endpoints,
                storage,
                temp_dir: value(get, TEMP_DIR).map_or_else(std::env::temp_dir, PathBuf::from),
                mdcast,
                mermaid_memory_mb,
                extract_slot_wait_secs,
            }),
            _ => bail!("invalid configuration:\n  - {}", errors.join("\n  - ")),
        }
    }
}

impl CliConfig {
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(&env)
    }

    pub fn from_lookup(get: Lookup) -> Result<Self> {
        let mut errors = Vec::new();
        let database_url = collect(database_url(get), &mut errors);
        let public_url = collect(public_url(get), &mut errors);
        let secret_key = collect(secret_key(get), &mut errors);
        let private = collect(flag(get, ALLOW_PRIVATE_ENDPOINTS), &mut errors);
        match (database_url, public_url, secret_key, private) {
            (
                Some(database_url),
                Some(public_url),
                Some(secret_key),
                Some(allow_private_endpoints),
            ) => Ok(Self {
                database_url,
                public_url,
                secret_key,
                allow_private_endpoints,
            }),
            _ => bail!("invalid configuration:\n  - {}", errors.join("\n  - ")),
        }
    }
}

/// `ANALYSIS__DATABASE_URL` alone (all `analysis migrate` needs).
pub fn database_url_from_env() -> Result<Secret> {
    database_url(&env).map_err(anyhow::Error::msg)
}

/// The storage settings alone (`analysis gc`): `None` when unset.
pub fn storage_from_env() -> Result<Option<StorageConfig>> {
    storage::storage(&env).map_err(|e| anyhow::anyhow!("invalid configuration:\n  - {e}"))
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

fn collect<T>(r: Result<T, String>, errors: &mut Vec<String>) -> Option<T> {
    r.map_err(|e| errors.push(e)).ok()
}

/// An empty value counts as unset (`.env` files and k8s manifests often carry `KEY=`).
fn value(get: Lookup, key: &str) -> Option<String> {
    get(key)
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn required(get: Lookup, key: &str, example: &str) -> Result<String, String> {
    value(get, key).ok_or_else(|| format!("{key} is required ({example})"))
}

/// A boolean variable: `true` / `false` (also `1` / `0`), default false.
fn flag(get: Lookup, key: &str) -> Result<bool, String> {
    match value(get, key).map(|v| v.to_ascii_lowercase()).as_deref() {
        None | Some("false" | "0") => Ok(false),
        Some("true" | "1") => Ok(true),
        Some(_) => Err(format!("{key} must be true or false")),
    }
}

fn database_url(get: Lookup) -> Result<Secret, String> {
    let raw = required(
        get,
        DATABASE_URL,
        "postgres://user:password@host:5432/analysis",
    )?;
    match Url::parse(&raw) {
        Ok(u) if matches!(u.scheme(), "postgres" | "postgresql") && u.has_host() => Ok(Secret(raw)),
        _ => Err(format!(
            "{DATABASE_URL} must be a postgres:// or postgresql:// URL with a host"
        )),
    }
}

fn mermaid_memory_mb(get: Lookup) -> Result<u64, String> {
    let Some(raw) = value(get, MERMAID_MEMORY_MB) else {
        return Ok(crate::render::mermaid::DEFAULT_MEMORY_MB);
    };
    raw.parse::<u64>()
        .ok()
        .filter(|n| MERMAID_MEMORY_RANGE.contains(n))
        .ok_or_else(|| {
            format!(
                "{MERMAID_MEMORY_MB} must be a whole number of MiB from {} to {}",
                MERMAID_MEMORY_RANGE.start(),
                MERMAID_MEMORY_RANGE.end()
            )
        })
}

fn extract_slot_wait_secs(get: Lookup) -> Result<u64, String> {
    let Some(raw) = value(get, EXTRACT_SLOT_WAIT_SECS) else {
        return Ok(crate::attachments::extract::DEFAULT_SLOT_WAIT.as_secs());
    };
    raw.parse::<u64>()
        .ok()
        .filter(|n| EXTRACT_SLOT_WAIT_RANGE.contains(n))
        .ok_or_else(|| {
            format!(
                "{EXTRACT_SLOT_WAIT_SECS} must be a whole number of seconds from {} to {}",
                EXTRACT_SLOT_WAIT_RANGE.start(),
                EXTRACT_SLOT_WAIT_RANGE.end()
            )
        })
}

fn listen(get: Lookup) -> Result<SocketAddr, String> {
    let raw = value(get, LISTEN).unwrap_or_else(|| DEFAULT_LISTEN.to_string());
    raw.parse()
        .map_err(|_| format!("{LISTEN} must be an IP:port socket address, got {raw:?}"))
}

fn public_url(get: Lookup) -> Result<Url, String> {
    let raw = required(get, PUBLIC_URL, "e.g. https://analysis.example.com")?;
    let url = Url::parse(&raw).ok().filter(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.path() == "/"
            && u.query().is_none()
            && u.fragment().is_none()
            && u.username().is_empty()
            && u.password().is_none()
    });
    let Some(url) = url else {
        return Err(format!(
            "{PUBLIC_URL} must be an http(s) URL of the base host without path, query or \
             credentials (e.g. https://analysis.example.com)"
        ));
    };
    // Spaces live on `{slug}.{host}`, which an IP address cannot have.
    match url.host() {
        Some(Host::Domain(d)) if !d.is_empty() => Ok(url),
        _ => Err(format!(
            "{PUBLIC_URL} must name a DNS host, not an IP address (spaces are served on \
             {{slug}}.{{host}}; use analysis.localhost for local development)"
        )),
    }
}

fn secret_key(get: Lookup) -> Result<SecretKey, String> {
    let raw = required(
        get,
        SECRET_KEY,
        "32 random bytes in base64: openssl rand -base64 32",
    )?;
    SecretKey::from_base64(&raw).ok_or_else(|| {
        format!("{SECRET_KEY} must be 32 bytes in standard base64 (openssl rand -base64 32)")
    })
}
