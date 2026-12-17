//! A fetched feed (RSS 0.9x / 1.0 / 2.0, Atom; `feed-rs`) → news items.
//!
//! `feed-rs` reads XML with quick-xml, which resolves only the predefined and
//! character entities: no DTD, no external entities (XXE), no entity expansion.
//! At most [`MAX_ENTRIES`] entries are read; an entry without a usable http(s)
//! link is skipped. A title or summary is processed from at most
//! [`TEXT_INPUT_MAX`] bytes, an entry's content from at most
//! [`CONTENT_INPUT_MAX`]: sanitizing / converting stays cheap per entry.
//! Titles are plain text (HTML reduced to its text), summaries markdown.
//!
//! An entry's full content (RSS 2.0 `content:encoded`, Atom `<content>`) may
//! become its article, per the feed's `articles` setting ([`FeedArticles`]):
//! `auto` takes it from [`FEED_ARTICLE_MIN_CHARS`] characters of text on.

use chrono::{DateTime, Utc};
use feed_rs::model::{Entry, Text};
use sha2::{Digest, Sha256};
use url::Url;

use super::{html, text};
use crate::domain::kinds::FeedArticles;
use crate::domain::news::{ARTICLE_MAX_BYTES, FeedArticle, FeedItem, TITLE_MAX};
use crate::domain::validate::{self, GUID_MAX_BYTES, SUMMARY_MAX};

/// Entries read per fetch (feeds list the newest first).
pub const MAX_ENTRIES: usize = 500;
/// The input of one title / summary conversion.
pub const TEXT_INPUT_MAX: usize = 64 * 1024;
/// The input of one entry's content conversion (500 entries per feed).
pub const CONTENT_INPUT_MAX: usize = 256 * 1024;
/// `auto`: the text length (sanitized, whitespace runs counted once) from
/// which an entry's content is the article rather than a teaser.
pub const FEED_ARTICLE_MIN_CHARS: usize = 1500;

#[derive(Debug, PartialEq, Eq)]
pub struct Parsed {
    /// The feed's own title (one line, may be empty).
    pub title: String,
    pub items: Vec<FeedItem>,
    /// Entries without a usable link.
    pub skipped: u32,
}

/// The stored error when a body is not a feed (the parser's message may quote
/// the document, so it is not kept).
pub const INVALID_FEED: &str = "not a valid RSS / Atom feed";

/// Parses `bytes` fetched from `base` (relative links resolve against it).
pub fn parse(
    bytes: &[u8],
    base: &Url,
    now: DateTime<Utc>,
    articles: FeedArticles,
) -> Result<Parsed, &'static str> {
    let feed = feed_rs::parser::Builder::new()
        .base_uri(Some(base.as_str()))
        // No invented ids: an entry without one dedups by canonical URL only.
        .id_generator(|_, _, _| String::new())
        .build()
        .parse(bytes)
        .map_err(|_| INVALID_FEED)?;
    let title = feed
        .title
        .as_ref()
        .map(|t| html::cut_chars(&text_line(t), TITLE_MAX))
        .unwrap_or_default();
    let mut items = Vec::new();
    let mut skipped = 0;
    for entry in feed.entries.into_iter().take(MAX_ENTRIES) {
        match item(entry, base, now, articles) {
            Some(i) => items.push(i),
            None => skipped += 1,
        }
    }
    Ok(Parsed {
        title,
        items,
        skipped,
    })
}

fn is_html(t: &Text) -> bool {
    t.content_type.to_string().contains("html")
}

/// A text construct as one plain line (HTML reduced to its text).
fn text_line(t: &Text) -> String {
    let content = html::head(&t.content, TEXT_INPUT_MAX);
    if is_html(t) {
        text::html_line(content)
    } else {
        html::one_line(content)
    }
}

/// A summary / content as markdown: HTML sanitized, plain text escaped.
fn text_markdown(content: &str, html: bool, page: &Url) -> String {
    let content = html::head(content, TEXT_INPUT_MAX);
    if html {
        html::to_markdown(content, Some(page))
    } else {
        html::text_to_markdown(content)
    }
}

/// An entry's full content as an article: sanitized markdown (≤ the article
/// cap) and its text length.
fn content_article(content: &str, html: bool, page: &Url) -> (String, usize) {
    let content = html::head(content, CONTENT_INPUT_MAX);
    let (md, chars) = if html {
        html::to_markdown_measured(content, Some(page))
    } else {
        let chars = html::one_line(content).chars().count();
        (html::text_to_markdown(content), chars)
    };
    (html::cut_bytes(md, ARTICLE_MAX_BYTES), chars)
}

/// The entry's id as stored: trimmed, `None` when empty, hashed (`sha256:…`)
/// when longer than the column allows.
pub fn guid(id: &str) -> Option<String> {
    let id = id.trim();
    if id.is_empty() {
        return None;
    }
    if id.len() <= GUID_MAX_BYTES {
        return Some(id.to_string());
    }
    let digest = Sha256::digest(id.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    Some(format!("sha256:{hex}"))
}

/// The entry's page: its `alternate` (or untyped) link, else the first one,
/// resolved against `base`.
fn link(entry: &Entry, base: &Url) -> Option<Url> {
    let preferred = entry
        .links
        .iter()
        .find(|l| l.rel.as_deref().is_none_or(|r| r == "alternate"))
        .or_else(|| entry.links.first())?;
    base.join(preferred.href.trim()).ok()
}

/// One entry as a news item; `None` without a usable http(s) link.
pub fn item(
    entry: Entry,
    base: &Url,
    now: DateTime<Utc>,
    articles: FeedArticles,
) -> Option<FeedItem> {
    let page = link(&entry, base)?;
    let (url, canonical_url, domain) = validate::url("url", page.as_str()).ok()?;
    let title = entry
        .title
        .as_ref()
        .map(text_line)
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| url.clone());
    let content = entry.content.as_ref().and_then(|c| {
        let html = c.content_type.to_string().contains("html");
        Some((c.body.as_deref()?, html))
    });
    // Converted only when it may become the article.
    let full = match articles {
        FeedArticles::Fetch => None,
        FeedArticles::Auto | FeedArticles::Feed => {
            content.map(|(body, html)| content_article(body, html, &page))
        }
    };
    let summary = match (&entry.summary, &full, content) {
        (Some(s), _, _) => text_markdown(&s.content, is_html(s), &page),
        (None, Some((md, _)), _) => md.clone(),
        (None, None, Some((body, html))) => text_markdown(body, html, &page),
        (None, None, None) => String::new(),
    };
    let article = match (articles, full) {
        (FeedArticles::Fetch, _) => FeedArticle::Fetch,
        (FeedArticles::Feed, Some((md, _))) if !md.is_empty() => FeedArticle::Content(md),
        (FeedArticles::Feed, _) => FeedArticle::None,
        (FeedArticles::Auto, Some((md, chars)))
            if chars >= FEED_ARTICLE_MIN_CHARS && !md.is_empty() =>
        {
            FeedArticle::Content(md)
        }
        (FeedArticles::Auto, _) => FeedArticle::Fetch,
    };
    let published_at = entry
        .published
        .as_ref()
        .or(entry.updated.as_ref())
        .and_then(|z| {
            let ts = z.timestamp();
            DateTime::from_timestamp(ts.as_second(), u32::try_from(ts.subsec_nanosecond()).ok()?)
        })
        // A date in the future would sort above everything else.
        .map_or(now, |t| t.min(now));
    Some(FeedItem {
        url,
        canonical_url,
        domain,
        guid: guid(&entry.id),
        title: html::cut_chars(&title, TITLE_MAX),
        summary: html::cut_markdown(&summary, SUMMARY_MAX),
        published_at,
        article,
    })
}

#[cfg(test)]
mod tests;
