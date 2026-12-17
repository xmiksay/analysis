//! The HTTP client of the feed poller and the article fetcher: attacker-chosen
//! URLs, so every connection goes through the egress rule (`egress.rs`).
//!
//! - The URL and every redirect target must pass [`egress::fetch_url_allowed`]
//!   (http / https, no credentials, IP literals public); names resolve through
//!   [`egress::PublicResolver`] (no private addresses), both lifted by
//!   `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS`. No proxy, at most 5 redirects.
//! - A per-request timeout covers connect, headers and the whole body.
//! - The body cap counts **decompressed** bytes (reqwest decodes gzip before
//!   [`reqwest::Response::chunk`]), so a gzip bomb stops at the cap.
//! - Errors are short fixed texts (stored as a feed's `last_error` / an
//!   article's `article_error`): never the URL or the response.

use std::time::Duration;

use anyhow::Context as _;
use reqwest::header::{self, HeaderMap};
use reqwest::{StatusCode, redirect};
use url::Url;

use crate::egress;

/// `User-Agent` of every fetch (generic: names no instance or space).
pub const USER_AGENT: &str = concat!("analysis-feed/", env!("CARGO_PKG_VERSION"));
pub const MAX_REDIRECTS: usize = 5;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Stored validators longer than this are dropped (also a DB check).
const VALIDATOR_MAX: usize = 1024;
const MIB: usize = 1024 * 1024;

/// What is fetched: its timeout, body cap and `Accept`.
#[derive(Clone, Copy, Debug)]
pub struct Target {
    pub timeout: Duration,
    pub max_bytes: usize,
    pub accept: &'static str,
}

pub const FEED: Target = Target {
    timeout: Duration::from_secs(20),
    max_bytes: 10 * MIB,
    accept: "application/rss+xml, application/atom+xml, application/rdf+xml, \
             application/xml;q=0.9, text/xml;q=0.9, */*;q=0.5",
};

pub const ARTICLE: Target = Target {
    timeout: Duration::from_secs(15),
    max_bytes: 5 * MIB,
    accept: "text/html, application/xhtml+xml;q=0.9, */*;q=0.5",
};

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

/// The egress-guarded client (cheap to clone).
#[derive(Clone, Debug)]
pub struct Fetcher {
    client: reqwest::Client,
    allow_private: bool,
}

impl Fetcher {
    /// `allow_private`: `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS`.
    pub fn new(allow_private: bool) -> anyhow::Result<Self> {
        let policy = redirect::Policy::custom(move |attempt| {
            // `previous` holds the original URL too.
            if attempt.previous().len() > MAX_REDIRECTS {
                attempt.error("too many redirects")
            } else if !egress::fetch_url_allowed(attempt.url(), allow_private) {
                attempt.error("redirect target not allowed")
            } else {
                attempt.follow()
            }
        });
        let mut builder = reqwest::Client::builder()
            .redirect(policy)
            .no_proxy()
            .user_agent(USER_AGENT)
            .connect_timeout(CONNECT_TIMEOUT);
        if !allow_private {
            builder = builder.dns_resolver(egress::PublicResolver);
        }
        Ok(Self {
            client: builder.build().context("build the fetch client")?,
            allow_private,
        })
    }

    /// `GET url` within `target`'s limits; `304` (only with validators) →
    /// [`Fetched::NotModified`], any other non-2xx → [`FetchError::Status`].
    pub async fn get(
        &self,
        url: &str,
        target: Target,
        cond: Conditional<'_>,
    ) -> Result<Fetched, FetchError> {
        let url = Url::parse(url).map_err(|_| FetchError::Refused)?;
        if !egress::fetch_url_allowed(&url, self.allow_private) {
            return Err(FetchError::Refused);
        }
        let mut req = self
            .client
            .get(url)
            .timeout(target.timeout)
            .header(header::ACCEPT, target.accept);
        if let Some(etag) = cond.etag {
            req = req.header(header::IF_NONE_MATCH, etag);
        }
        if let Some(lm) = cond.last_modified {
            req = req.header(header::IF_MODIFIED_SINCE, lm);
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
        if res
            .content_length()
            .is_some_and(|n| n > target.max_bytes as u64)
        {
            return Err(FetchError::TooLarge(target.max_bytes));
        }
        let headers = res.headers().clone();
        let url = res.url().clone();
        let mut bytes = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|e| FetchError::classify(&e))? {
            if bytes.len() + chunk.len() > target.max_bytes {
                return Err(FetchError::TooLarge(target.max_bytes));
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

/// An article must be HTML: `text/html` or `application/xhtml+xml`.
pub fn is_html(content_type: Option<&str>) -> bool {
    content_type
        .map(essence)
        .is_some_and(|e| e == "text/html" || e == "application/xhtml+xml")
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
mod tests {
    use super::*;

    #[test]
    fn html_content_types() {
        for ok in [
            "text/html",
            "text/html; charset=utf-8",
            "TEXT/HTML",
            "application/xhtml+xml",
        ] {
            assert!(is_html(Some(ok)), "{ok}");
        }
        for bad in [
            "application/pdf",
            "text/plain",
            "image/png",
            "application/json",
            "",
        ] {
            assert!(!is_html(Some(bad)), "{bad}");
        }
        assert!(!is_html(None));
    }

    #[test]
    fn decodes_the_declared_charset() {
        // "Žluťoučký" in windows-1250.
        let cp1250 = [0x8E, 0x6C, 0x75, 0x9D, 0x6F, 0x75, 0xE8, 0x6B, 0xFD];
        assert_eq!(
            decode(&cp1250, Some("text/html; charset=\"windows-1250\"")),
            "Žluťoučký"
        );
        assert_eq!(decode("čau".as_bytes(), Some("text/html")), "čau");
        assert_eq!(decode("čau".as_bytes(), None), "čau");
        assert_eq!(
            decode(&[0xFF], Some("text/html; charset=bogus")),
            "\u{FFFD}"
        );
    }

    #[test]
    fn errors_are_short_fixed_texts() {
        assert_eq!(FetchError::Status(500).to_string(), "HTTP 500");
        assert_eq!(
            FetchError::TooLarge(10 * MIB).to_string(),
            "response larger than 10 MiB"
        );
        assert_eq!(FetchError::Timeout.to_string(), "timed out");
    }

    #[tokio::test]
    async fn refuses_disallowed_urls_before_connecting() {
        let f = Fetcher::new(false).expect("client");
        for url in [
            "http://127.0.0.1:1/feed",
            "file:///etc/passwd",
            "https://u:p@example.com/",
            "not a url",
        ] {
            assert_eq!(
                f.get(url, FEED, Conditional::default()).await.err(),
                Some(FetchError::Refused),
                "{url}"
            );
        }
        assert_eq!(
            f.get("http://localhost:1/feed", FEED, Conditional::default())
                .await
                .err(),
            Some(FetchError::PrivateAddress)
        );
    }
}
