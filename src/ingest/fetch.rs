//! The HTTP client of the feed poller and the article fetcher: attacker-chosen
//! URLs, so every connection goes through the egress rule (`egress.rs`).
//!
//! - The URL and every redirect target must pass [`egress::fetch_url_allowed`]
//!   (http / https, ports 80 / 443 / 8080 / 8443, no credentials, IP literals
//!   public); names resolve through
//!   [`egress::PublicResolver`] (no private addresses), both lifted by
//!   `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS`. No proxy, at most 5 redirects.
//! - A per-request timeout covers connect, headers and the whole body.
//! - The body cap counts **decompressed** bytes (reqwest decodes gzip before
//!   [`reqwest::Response::chunk`]), so a gzip bomb stops at the cap.
//! - Errors are short fixed texts (stored as a feed's `last_error` / an
//!   article's `article_error`): never the URL or the response.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{StatusCode, redirect};
use tokio::sync::Semaphore;
use url::Url;

use super::convert::Format;
use super::{Slot, acquire};
use crate::egress;

/// `User-Agent` of every fetch (generic: names no instance or space).
pub const USER_AGENT: &str = concat!("analysis-feed/", env!("CARGO_PKG_VERSION"));
pub const MAX_REDIRECTS: usize = 5;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Stored validators longer than this are dropped (also a DB check).
const VALIDATOR_MAX: usize = 1024;
const MIB: usize = 1024 * 1024;
/// Feed fetches + parses at once in this process (the worker and poll-now
/// share them): a parsed feed costs a multiple of its body in memory.
pub const FEED_SLOTS: usize = 2;
/// Article fetches + conversions at once in this process.
pub const ARTICLE_SLOTS: usize = 4;
/// Image proxy fetches (`/api/media`) at once in this process: each buffers
/// up to [`Target::max_bytes`].
pub const MEDIA_SLOTS: usize = 8;

/// What is fetched: its body cap and `Accept` (its timeout: [`Timeouts`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Feed,
    Article,
    /// An image for the `/api/media` proxy.
    Media,
}

impl Target {
    pub const fn max_bytes(self) -> usize {
        5 * MIB
    }

    const fn accept(self) -> &'static str {
        match self {
            Self::Feed => {
                "application/rss+xml, application/atom+xml, application/rdf+xml, \
                 application/xml;q=0.9, text/xml;q=0.9, */*;q=0.5"
            }
            // Content negotiation: a site may answer with markdown for agents.
            Self::Article => "text/markdown, text/html;q=0.9, application/xhtml+xml;q=0.9",
            Self::Media => "image/avif, image/webp, image/png, image/jpeg, image/gif",
        }
    }
}

/// The time limits of a fetch (connect, headers and the whole body) and of
/// the CPU work on its result (parse / sanitize / convert, off the runtime).
#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    pub feed: Duration,
    pub article: Duration,
    /// The whole `/api/media` request, waiting for a slot included.
    pub media: Duration,
    pub processing: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            feed: Duration::from_secs(20),
            article: Duration::from_secs(15),
            media: Duration::from_secs(10),
            processing: Duration::from_secs(10),
        }
    }
}

/// A fetch that failed; the `Display` text is what gets stored.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FetchError {
    #[error("URL not allowed")]
    Refused,
    #[error("address not allowed")]
    PrivateAddress,
    #[error("timed out")]
    Timeout,
    #[error("redirect refused (more than {MAX_REDIRECTS}, or a target not allowed)")]
    Redirect,
    #[error("connection failed")]
    Connect,
    #[error("HTTP {0}")]
    Status(u16),
    #[error("response larger than {} MiB", .0 / MIB)]
    TooLarge(usize),
    #[error("invalid response body")]
    Body,
    #[error("request failed")]
    Other,
}

impl FetchError {
    fn classify(e: &reqwest::Error) -> Self {
        if e.is_timeout() {
            return Self::Timeout;
        }
        if e.is_redirect() {
            return Self::Redirect;
        }
        // `PublicResolver`'s refusal surfaces as a connect error; tell it apart.
        let mut source: Option<&dyn std::error::Error> = Some(e);
        while let Some(s) = source {
            if s.to_string().contains("has no public address") {
                return Self::PrivateAddress;
            }
            source = s.source();
        }
        if e.is_connect() {
            Self::Connect
        } else if e.is_body() || e.is_decode() {
            Self::Body
        } else {
            Self::Other
        }
    }
}

/// Headers a site's settings add to an article fetch (feeds never send any).
#[derive(Clone, Copy, Debug, Default)]
pub struct Headers<'a> {
    /// Replaces [`USER_AGENT`].
    pub user_agent: Option<&'a str>,
    pub accept_language: Option<&'a str>,
}

/// The validators of a previous fetch, sent as `If-None-Match` / `If-Modified-Since`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Conditional<'a> {
    pub etag: Option<&'a str>,
    pub last_modified: Option<&'a str>,
}

#[derive(Debug)]
pub struct Body {
    pub bytes: Vec<u8>,
    pub content_type: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    /// After redirects.
    pub url: Url,
}

#[derive(Debug)]
pub enum Fetched {
    /// `304`: nothing changed since the validators.
    NotModified,
    Body(Body),
}

/// Whether a redirect to `url` may be followed after `previous` URLs (the
/// original one included).
fn redirect_allowed(url: &Url, previous: usize, allow_private: bool) -> Result<(), &'static str> {
    if previous > MAX_REDIRECTS {
        Err("too many redirects")
    } else if !egress::fetch_url_allowed(url, allow_private) {
        Err("redirect target not allowed")
    } else {
        Ok(())
    }
}

/// The egress-guarded client and its limits (cheap to clone; clones share
/// the feed and article slots).
#[derive(Clone, Debug)]
pub struct Fetcher {
    client: reqwest::Client,
    allow_private: bool,
    pub timeouts: Timeouts,
    feed_slots: Arc<Semaphore>,
    article_slots: Arc<Semaphore>,
    media_slots: Arc<Semaphore>,
}

impl Fetcher {
    /// `allow_private`: `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS`.
    pub fn new(allow_private: bool) -> anyhow::Result<Self> {
        Self::with_timeouts(allow_private, Timeouts::default())
    }

    pub fn with_timeouts(allow_private: bool, timeouts: Timeouts) -> anyhow::Result<Self> {
        let policy = redirect::Policy::custom(move |attempt| {
            match redirect_allowed(attempt.url(), attempt.previous().len(), allow_private) {
                Ok(()) => attempt.follow(),
                Err(why) => attempt.error(why),
            }
        });
        let mut builder = reqwest::Client::builder()
            .redirect(policy)
            .no_proxy()
            // No cookie store (reqwest's `cookies` feature is off); no `Referer`
            // on redirects either: a URL never leaks to the next host.
            .referer(false)
            .user_agent(USER_AGENT)
            .connect_timeout(CONNECT_TIMEOUT);
        if !allow_private {
            builder = builder.dns_resolver(egress::PublicResolver);
        }
        Ok(Self {
            client: builder.build().context("build the fetch client")?,
            allow_private,
            timeouts,
            feed_slots: Arc::new(Semaphore::new(FEED_SLOTS)),
            article_slots: Arc::new(Semaphore::new(ARTICLE_SLOTS)),
            media_slots: Arc::new(Semaphore::new(MEDIA_SLOTS)),
        })
    }

    /// The [`FEED_SLOTS`] of this process.
    pub(super) fn feed_slots(&self) -> &Arc<Semaphore> {
        &self.feed_slots
    }

    /// The [`ARTICLE_SLOTS`] of this process.
    pub(super) fn article_slots(&self) -> &Arc<Semaphore> {
        &self.article_slots
    }

    /// Waits for one of the [`FEED_SLOTS`]; held for a feed's fetch + parse.
    pub async fn feed_slot(&self) -> Slot {
        acquire(&self.feed_slots).await
    }

    /// Waits for one of the [`ARTICLE_SLOTS`]; held for an article's fetch +
    /// conversion.
    pub async fn article_slot(&self) -> Slot {
        acquire(&self.article_slots).await
    }

    /// Waits for one of the [`MEDIA_SLOTS`]; held for an image fetch.
    pub async fn media_slot(&self) -> Slot {
        acquire(&self.media_slots).await
    }

    /// `GET url` within `target`'s limits, with `headers`; `304` (only with
    /// validators) → [`Fetched::NotModified`], any other non-2xx →
    /// [`FetchError::Status`].
    pub async fn get(
        &self,
        url: &str,
        target: Target,
        cond: Conditional<'_>,
        headers: Headers<'_>,
    ) -> Result<Fetched, FetchError> {
        let url = Url::parse(url).map_err(|_| FetchError::Refused)?;
        if !egress::fetch_url_allowed(&url, self.allow_private) {
            return Err(FetchError::Refused);
        }
        let timeout = match target {
            Target::Feed => self.timeouts.feed,
            Target::Article => self.timeouts.article,
            Target::Media => self.timeouts.media,
        };
        let mut req = self
            .client
            .get(url)
            .timeout(timeout)
            .header(header::ACCEPT, target.accept());
        if let Some(etag) = cond.etag {
            req = req.header(header::IF_NONE_MATCH, etag);
        }
        if let Some(lm) = cond.last_modified {
            req = req.header(header::IF_MODIFIED_SINCE, lm);
        }
        // Validated at save (printable ASCII); a value refused here is a refusal.
        let value = |v: &str| HeaderValue::from_str(v).map_err(|_| FetchError::Refused);
        if let Some(ua) = headers.user_agent {
            req = req.header(header::USER_AGENT, value(ua)?);
        }
        if let Some(lang) = headers.accept_language {
            req = req.header(header::ACCEPT_LANGUAGE, value(lang)?);
        }
        let mut res = req.send().await.map_err(|e| FetchError::classify(&e))?;
        let status = res.status();
        if status == StatusCode::NOT_MODIFIED
            && (cond.etag.is_some() || cond.last_modified.is_some())
        {
            return Ok(Fetched::NotModified);
        }
        if !status.is_success() {
            return Err(FetchError::Status(status.as_u16()));
        }
        let max_bytes = target.max_bytes();
        if res.content_length().is_some_and(|n| n > max_bytes as u64) {
            return Err(FetchError::TooLarge(max_bytes));
        }
        let headers = res.headers().clone();
        let url = res.url().clone();
        let mut bytes = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|e| FetchError::classify(&e))? {
            if bytes.len() + chunk.len() > max_bytes {
                return Err(FetchError::TooLarge(max_bytes));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(Fetched::Body(Body {
            bytes,
            content_type: header_text(&headers, header::CONTENT_TYPE),
            etag: header_text(&headers, header::ETAG),
            last_modified: header_text(&headers, header::LAST_MODIFIED),
            url,
        }))
    }
}

/// A header as text, when it is visible ASCII of at most [`VALIDATOR_MAX`] bytes.
fn header_text(headers: &HeaderMap, name: header::HeaderName) -> Option<String> {
    let v = headers.get(name)?.to_str().ok()?.trim();
    (!v.is_empty() && v.len() <= VALIDATOR_MAX).then(|| v.to_string())
}

/// The media type of a `Content-Type` (lowercase, no parameters).
fn essence(content_type: &str) -> String {
    content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

/// What an article response is: HTML (`text/html`, `application/xhtml+xml`)
/// or markdown (`text/markdown`, `text/x-markdown`); `None`: unsupported.
pub fn article_format(content_type: Option<&str>) -> Option<Format> {
    match essence(content_type?).as_str() {
        "text/html" | "application/xhtml+xml" => Some(Format::Html),
        "text/markdown" | "text/x-markdown" => Some(Format::Markdown),
        _ => None,
    }
}

/// Whether the answer of a `.md` variant (from `url`, after redirects) is
/// markdown: `text/markdown`, `text/x-markdown`, or `text/plain` from a URL
/// whose path ends with `.md`.
pub fn is_markdown_variant(content_type: Option<&str>, url: &Url) -> bool {
    let Some(ct) = content_type else {
        return false;
    };
    match essence(ct).as_str() {
        "text/markdown" | "text/x-markdown" => true,
        "text/plain" => url.path().to_ascii_lowercase().ends_with(".md"),
        _ => false,
    }
}

/// The body as text: the `Content-Type` charset (a BOM wins), else UTF-8;
/// invalid sequences become U+FFFD.
pub fn decode(bytes: &[u8], content_type: Option<&str>) -> String {
    let label = content_type.and_then(|ct| {
        ct.split(';').skip(1).find_map(|p| {
            let (k, v) = p.split_once('=')?;
            k.trim()
                .eq_ignore_ascii_case("charset")
                .then(|| v.trim().trim_matches('"'))
        })
    });
    let encoding = label
        .and_then(|l| encoding_rs::Encoding::for_label(l.as_bytes()))
        .unwrap_or(encoding_rs::UTF_8);
    encoding.decode(bytes).0.into_owned()
}

#[cfg(test)]
mod tests;
