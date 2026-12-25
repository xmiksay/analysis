//! A fetched feed (RSS 0.9x / 1.0 / 2.0, Atom; `feed-rs`) → news items.
//!
//! `feed-rs` reads XML with quick-xml, which resolves only the predefined and
//! character entities: no DTD, no external entities (XXE), no entity expansion.
//! At most [`MAX_ENTRIES`] entries are read; an entry without a usable http(s)
//! link is skipped. A body of more than [`bound::ENTRIES_MAX`] entries or
//! [`bound::NODES_MAX`] elements is refused before `feed-rs` builds them
//! ([`bound`]). A title or summary is processed from at most
//! [`TEXT_INPUT_MAX`] bytes, an entry's content from at most
//! [`CONTENT_INPUT_MAX`]: converting stays cheap per entry. Titles are plain
//! text (HTML reduced to its text), summaries and contents safe markdown
//! ([`super::convert`]). Every text is stored without C0 controls
//! ([`FeedItem::stored`]: Postgres refuses `\0`).
//!
//! An entry's full content (RSS 2.0 `content:encoded`, Atom `<content>`) may
//! become its article, per the feed's `articles` setting ([`FeedArticles`]):
//! `auto` takes it from [`FEED_ARTICLE_MIN_CHARS`] characters of text on.
//! The source record of the entry's exact domain ([`Sites`]) filters HTML
//! content by its exclude selectors (include ones apply to fetched pages
//! only) and may disable fetching (`fetch_articles =
//! false` or `ignore`: the item then has no article unless its content is
//! taken).

use chrono::{DateTime, Utc};
use feed_rs::model::{Entry, Text};
use sha2::{Digest, Sha256};
use url::Url;

use super::convert::{Filter, Format};
use super::markdown::{self, Article};
use crate::domain::kinds::FeedArticles;
use crate::domain::news::{FeedArticle, FeedItem, TITLE_MAX};
use crate::domain::sources::Sites;
use crate::domain::validate::{self, GUID_MAX_BYTES};

/// Entries read per fetch (feeds list the newest first).
pub const MAX_ENTRIES: usize = 500;
/// The input of one title / summary conversion.
pub const TEXT_INPUT_MAX: usize = 64 * 1024;
/// The input of one entry's content conversion (500 entries per feed).
pub const CONTENT_INPUT_MAX: usize = 256 * 1024;
/// `auto`: the text length (markup not counted, whitespace runs counted once) from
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

/// Parses `bytes` fetched from `base` (relative links resolve against it),
/// under the space's source records `sites`.
pub fn parse(
    bytes: &[u8],
    base: &Url,
    now: DateTime<Utc>,
    articles: FeedArticles,
    sites: &Sites,
) -> Result<Parsed, &'static str> {
    bound::check(bytes)?;
    let feed = feed_rs::parser::Builder::new()
        .base_uri(Some(base.as_str()))
        // No invented ids: an entry without one dedups by canonical URL only.
        .id_generator(|_, _, _| String::new())
        .build()
        .parse(bytes)
        .map_err(|_| INVALID_FEED)?;
    let title = feed.title.as_ref().map(text_line).unwrap_or_default();
    let mut items = Vec::new();
    let mut skipped = 0;
    for entry in feed.entries.into_iter().take(MAX_ENTRIES) {
        match item(entry, base, now, articles, sites) {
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
    markdown::title(&t.content, is_html(t), TEXT_INPUT_MAX)
}

fn format(html: bool) -> Format {
    if html { Format::Html } else { Format::Text }
}

/// A summary / content as summary markdown.
fn text_markdown(content: &str, html: bool, page: &Url) -> String {
    markdown::summary(content, format(html), page, TEXT_INPUT_MAX)
}

/// An entry's full content as an article (≤ the article cap), HTML reduced
/// by `filter`.
/// Feed content as the article, by the exclude selectors only: a feed's
/// fragment rarely holds the page's container an include selector names.
fn content_article(content: &str, html: bool, page: &Url, filter: &Filter) -> Article {
    let filter = filter.exclude_only();
    markdown::article(content, format(html), page, CONTENT_INPUT_MAX, &filter)
}

/// The entry's id as stored: controls dropped, trimmed, `None` when empty, hashed (`sha256:…`)
/// when longer than the column allows.
pub fn guid(id: &str) -> Option<String> {
    let id = validate::stored_line(id.to_string());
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
    sites: &Sites,
) -> Option<FeedItem> {
    let page = link(&entry, base)?;
    let (url, canonical_url, domain) = validate::url("url", page.as_str()).ok()?;
    let rules = sites.for_domain(&domain);
    let no_filter = Filter::default();
    let filter = rules.map_or(&no_filter, |r| &r.filter);
    // Fetching disabled: the item gets no article unless its content is taken.
    let fetch = if rules.is_none_or(|r| r.fetches()) {
        FeedArticle::Fetch
    } else {
        FeedArticle::None
    };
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
            content.map(|(body, html)| content_article(body, html, &page, filter))
        }
    };
    let summary = match (&entry.summary, content) {
        (Some(s), _) => text_markdown(&s.content, is_html(s), &page),
        (None, Some((body, html))) => text_markdown(body, html, &page),
        (None, None) => String::new(),
    };
    let (article, article_note) = match (articles, full) {
        (FeedArticles::Fetch, _) => (fetch, None),
        (FeedArticles::Feed, Some(a)) if !a.markdown.is_empty() => {
            (FeedArticle::Content(a.markdown), a.note)
        }
        (FeedArticles::Feed, _) => (FeedArticle::None, None),
        (FeedArticles::Auto, Some(a))
            if a.text_chars >= FEED_ARTICLE_MIN_CHARS && !a.markdown.is_empty() =>
        {
            (FeedArticle::Content(a.markdown), a.note)
        }
        (FeedArticles::Auto, _) => (fetch, None),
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
    Some(
        FeedItem {
            url,
            canonical_url,
            domain,
            guid: guid(&entry.id),
            title: markdown::cut_chars(&title, TITLE_MAX),
            summary,
            published_at,
            article,
            article_note,
        }
        .stored(),
    )
}

mod bound;
pub use bound::{TOO_MANY_NODES, UNSUPPORTED_ENCODING};

#[cfg(test)]
mod tests;
