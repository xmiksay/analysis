//! The PDF service of shares and exports: `ANALYSIS__MDCAST_URL` (unset = no
//! PDF), `ANALYSIS__MDCAST_TOKEN` (its Bearer token) and
//! `ANALYSIS__MDCAST_CONCURRENCY` (renders at once; the names of
//! invoiceapp's settings).

use url::Url;

use super::{Lookup, Secret, value};

pub const MDCAST_URL: &str = "ANALYSIS__MDCAST_URL";
pub const MDCAST_TOKEN: &str = "ANALYSIS__MDCAST_TOKEN";
pub const MDCAST_CONCURRENCY: &str = "ANALYSIS__MDCAST_CONCURRENCY";
/// Renders at once when `ANALYSIS__MDCAST_CONCURRENCY` is unset.
pub const DEFAULT_CONCURRENCY: u32 = 4;
const CONCURRENCY_MAX: u32 = 64;

/// An mdcast-server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MdcastConfig {
    /// `http(s)://host[:port][/prefix]` without credentials.
    pub url: Url,
    pub token: Option<Secret>,
    /// 1–64 renders at once.
    pub concurrency: u32,
}

/// The mdcast settings; `None` when `ANALYSIS__MDCAST_URL` is unset. Every
/// problem is reported (joined), never a value.
pub fn mdcast(get: Lookup) -> Result<Option<MdcastConfig>, String> {
    let mut errors = Vec::new();
    let concurrency = match value(get, MDCAST_CONCURRENCY) {
        None => DEFAULT_CONCURRENCY,
        Some(raw) => match raw.parse::<u32>() {
            Ok(n) if (1..=CONCURRENCY_MAX).contains(&n) => n,
            _ => {
                errors.push(format!(
                    "{MDCAST_CONCURRENCY} must be a whole number from 1 to {CONCURRENCY_MAX}"
                ));
                DEFAULT_CONCURRENCY
            }
        },
    };
    let url = match value(get, MDCAST_URL) {
        None => None,
        Some(raw) => {
            let url = Url::parse(&raw).ok().filter(|u| {
                matches!(u.scheme(), "http" | "https")
                    && u.has_host()
                    && u.username().is_empty()
                    && u.password().is_none()
                    && u.query().is_none()
            });
            if url.is_none() {
                errors.push(format!(
                    "{MDCAST_URL} must be an http(s) URL without credentials or query \
                     (the token is {MDCAST_TOKEN})"
                ));
            }
            url
        }
    };
    if !errors.is_empty() {
        return Err(errors.join("\n  - "));
    }
    Ok(url.map(|url| MdcastConfig {
        url,
        token: value(get, MDCAST_TOKEN).map(Secret::new),
        concurrency,
    }))
}
