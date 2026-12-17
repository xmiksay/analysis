//! A fetched feed (RSS 0.9x / 1.0 / 2.0, Atom; `feed-rs`) → news items.
//!
//! `feed-rs` reads XML with quick-xml, which resolves only the predefined and
//! character entities: no DTD, no external entities (XXE), no entity expansion.
//! At most [`MAX_ENTRIES`] entries are read; an entry without a usable http(s)
//! link is skipped.

use chrono::{DateTime, Utc};
use feed_rs::model::{Entry, Text};
use sha2::{Digest, Sha256};
use url::Url;

use super::html;
use crate::domain::news::{FeedItem, TITLE_MAX};
use crate::domain::validate::{self, GUID_MAX_BYTES, SUMMARY_MAX};

/// Entries read per fetch (feeds list the newest first).
pub const MAX_ENTRIES: usize = 500;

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
pub fn parse(bytes: &[u8], base: &Url, now: DateTime<Utc>) -> Result<Parsed, &'static str> {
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
        match item(entry, base, now) {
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
    if is_html(t) {
        html::one_line(&html::to_markdown(&t.content, None))
    } else {
        html::one_line(&t.content)
    }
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
pub fn item(entry: Entry, base: &Url, now: DateTime<Utc>) -> Option<FeedItem> {
    let page = link(&entry, base)?;
    let (url, canonical_url, domain) = validate::url("url", page.as_str()).ok()?;
    let title = entry
        .title
        .as_ref()
        .map(text_line)
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| url.clone());
    let summary = match (&entry.summary, &entry.content) {
        (Some(s), _) if is_html(s) => html::to_markdown(&s.content, Some(&page)),
        (Some(s), _) => s.content.trim().to_string(),
        (None, Some(c)) => c
            .body
            .as_deref()
            .map(|b| html::to_markdown(b, Some(&page)))
            .unwrap_or_default(),
        (None, None) => String::new(),
    };
    let published_at = entry
        .published
        .as_ref()
        .or(entry.updated.as_ref())
        .and_then(|z| {
            let ts = z.timestamp();
            DateTime::from_timestamp(ts.as_second(), u32::try_from(ts.subsec_nanosecond()).ok()?)
        })
        .unwrap_or(now);
    Some(FeedItem {
        url,
        canonical_url,
        domain,
        guid: guid(&entry.id),
        title: html::cut_chars(&title, TITLE_MAX),
        summary: html::cut_chars(&summary, SUMMARY_MAX),
        published_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://feeds.example/rss").expect("url")
    }

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000, 0).expect("time")
    }

    const RSS: &str = r#"<?xml version="1.0"?><rss version="2.0"><channel>
        <title>Example  News</title>
        <item><title>First &amp; best</title><link>https://www.news.example/a?utm_source=x</link>
          <guid>id-1</guid><pubDate>Tue, 15 Dec 2026 10:00:00 GMT</pubDate>
          <description>&lt;p&gt;Hello &lt;b&gt;world&lt;/b&gt;&lt;script&gt;x()&lt;/script&gt;&lt;/p&gt;</description></item>
        <item><title>Relative</title><link>/b</link></item>
        <item><title>No link</title><description>x</description></item>
        <item><title>Bad scheme</title><link>javascript:alert(1)</link></item>
        </channel></rss>"#;

    #[test]
    fn maps_rss_items() {
        let p = parse(RSS.as_bytes(), &base(), now()).expect("feed");
        assert_eq!(p.title, "Example News");
        assert_eq!(p.skipped, 2);
        assert_eq!(p.items.len(), 2);
        let a = &p.items[0];
        assert_eq!(a.url, "https://www.news.example/a?utm_source=x");
        assert_eq!(a.canonical_url, "https://news.example/a");
        assert_eq!(a.domain, "news.example");
        assert_eq!(a.guid.as_deref(), Some("id-1"));
        assert_eq!(a.title, "First & best");
        assert!(a.summary.contains("Hello **world**"), "{}", a.summary);
        assert!(!a.summary.contains("x()"));
        assert_eq!(a.published_at.to_rfc3339(), "2026-12-15T10:00:00+00:00");
        let b = &p.items[1];
        assert_eq!(b.url, "https://feeds.example/b");
        assert_eq!(b.guid, None);
        assert_eq!(b.published_at, now());
    }

    #[test]
    fn maps_atom_and_rss1() {
        let atom = r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom">
            <title type="html">&lt;b&gt;Atom&lt;/b&gt; feed</title><id>urn:f</id><updated>2026-12-01T00:00:00Z</updated>
            <entry><id>urn:e1</id><title>E1</title><updated>2026-12-02T00:00:00Z</updated>
              <link rel="enclosure" href="https://cdn.example/x.mp3"/>
              <link rel="alternate" href="https://atom.example/e1"/>
              <content type="html">&lt;p&gt;Body&lt;/p&gt;</content></entry></feed>"#;
        let p = parse(atom.as_bytes(), &base(), now()).expect("atom");
        assert_eq!(p.title, "**Atom** feed");
        let e = &p.items[0];
        assert_eq!(e.url, "https://atom.example/e1");
        assert_eq!(e.guid.as_deref(), Some("urn:e1"));
        assert_eq!(e.summary, "Body");
        assert_eq!(e.published_at.to_rfc3339(), "2026-12-02T00:00:00+00:00");

        let rdf = r#"<?xml version="1.0"?><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns="http://purl.org/rss/1.0/">
            <channel rdf:about="https://rdf.example/"><title>RDF</title><link>https://rdf.example/</link></channel>
            <item rdf:about="https://rdf.example/1"><title>One</title><link>https://rdf.example/1</link></item>
            </rdf:RDF>"#;
        let p = parse(rdf.as_bytes(), &base(), now()).expect("rss 1.0");
        assert_eq!(p.title, "RDF");
        assert_eq!(p.items[0].url, "https://rdf.example/1");
        assert_eq!(p.items[0].title, "One");
    }

    #[test]
    fn no_external_entities() {
        let xxe = r#"<?xml version="1.0"?><!DOCTYPE rss [<!ENTITY xxe SYSTEM "file:///etc/passwd">]>
            <rss version="2.0"><channel><title>&xxe;</title>
            <item><title>T &xxe;</title><link>https://x.example/1</link></item></channel></rss>"#;
        if let Ok(p) = parse(xxe.as_bytes(), &base(), now()) {
            assert!(!p.title.contains("root:"));
            assert!(p.items.iter().all(|i| !i.title.contains("root:")));
        }
        assert_eq!(
            parse(b"<html>nope</html>", &base(), now()).err(),
            Some(INVALID_FEED)
        );
    }

    #[test]
    fn caps_entries_and_texts() {
        let long_title = "t".repeat(800);
        let mut xml = String::from(r#"<rss version="2.0"><channel><title>x</title>"#);
        for i in 0..(MAX_ENTRIES + 20) {
            xml += &format!(
                "<item><title>{long_title}</title><link>https://x.example/{i}</link></item>"
            );
        }
        xml += "</channel></rss>";
        let p = parse(xml.as_bytes(), &base(), now()).expect("feed");
        assert_eq!(p.items.len(), MAX_ENTRIES);
        assert_eq!(p.items[0].title.chars().count(), TITLE_MAX);
        assert!(p.items[0].title.ends_with('…'));
    }

    #[test]
    fn long_guids_are_hashed() {
        assert_eq!(guid("  "), None);
        assert_eq!(guid(" a "), Some("a".into()));
        let long = "x".repeat(GUID_MAX_BYTES + 1);
        let h = guid(&long).expect("hash");
        assert!(h.starts_with("sha256:") && h.len() == 71, "{h}");
        assert_eq!(guid(&long), Some(h));
        assert_eq!(
            guid(&"x".repeat(GUID_MAX_BYTES)).map(|g| g.len()),
            Some(1024)
        );
    }
}
