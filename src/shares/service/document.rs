//! The PDF document of a snapshot or export (pure): mdcast's default layout,
//! a header (title, kind, snapshot date, a news item's source URL; labels in
//! English: one stored document per share), the text, its images as assets
//! under their share-local keys. An image whose bytes are missing, or that
//! typst cannot draw (AVIF), becomes its alt text.

use std::collections::HashMap;

use bytes::Bytes;
use chrono::{DateTime, Utc};

use crate::domain::kinds::ShareKind;
use crate::mdcast::Document;
use crate::shares::snapshot::{self, escape, safe_url};

fn kind_label(kind: ShareKind) -> &'static str {
    match kind {
        ShareKind::Analysis => "Analysis",
        ShareKind::News => "News",
        ShareKind::OverviewPage => "Overview",
        ShareKind::Review => "Review",
    }
}

/// What a document is made of.
pub struct Source<'a> {
    pub kind: ShareKind,
    pub title: &'a str,
    pub at: DateTime<Utc>,
    pub source_url: Option<&'a str>,
    /// Public markdown (images as share-local destinations).
    pub markdown: &'a str,
}

/// The document of `s`; `images`: SHA-256 → bytes.
pub fn build(s: &Source, images: &HashMap<String, Bytes>) -> Document {
    let mut assets: Vec<(String, Bytes)> = Vec::new();
    let plan = snapshot::plan(s.markdown, |src| {
        snapshot::local_image(src)
            .filter(|(_, ext)| *ext != "avif")
            .map(|(sha, ext)| (sha.to_string(), ext.to_string()))
    });
    let body = plan.apply(|(sha, ext)| {
        let bytes = images.get(sha)?;
        let key = snapshot::local_dest(sha, ext);
        if !assets.iter().any(|(k, _)| *k == key) {
            assets.push((key.clone(), bytes.clone()));
        }
        Some(key)
    });
    let date = s.at.format("%Y-%m-%d").to_string();
    let mut md = format!(
        "# {}\n\n*{} · {date}*\n",
        escape(s.title),
        kind_label(s.kind)
    );
    match s.source_url.map(|u| (u, safe_url(u))) {
        Some((_, Some(url))) => md.push_str(&format!("\nSource: <{url}>\n")),
        Some((raw, None)) => md.push_str(&format!("\nSource: {}\n", escape(raw))),
        None => {}
    }
    md.push('\n');
    md.push_str(&body);
    Document {
        title: s.title.to_string(),
        date,
        markdown: md,
        images: assets,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_body_and_assets() {
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        let md = format!(
            "Text ![one](img/{a}.png) ![two](img/{b}.png) ![av](img/{a}.avif) ![x](https://x.cz/a.png)"
        );
        let images = HashMap::from([(a.clone(), Bytes::from_static(b"png"))]);
        let at = DateTime::parse_from_rfc3339("2026-12-19T10:00:00Z")
            .expect("date")
            .with_timezone(&Utc);
        let s = Source {
            kind: ShareKind::News,
            title: "T *1*",
            at,
            source_url: Some("https://x.cz/n"),
            markdown: &md,
        };
        let d = build(&s, &images);
        assert_eq!(d.title, "T *1*");
        assert_eq!(d.date, "2026-12-19");
        assert_eq!(
            d.markdown,
            format!(
                "# T \\*1\\*\n\n*News · 2026-12-19*\n\nSource: <https://x.cz/n>\n\nText ![one](img/{a}.png) two av x"
            )
        );
        assert_eq!(d.images.len(), 1);
        assert_eq!(d.images[0].0, format!("img/{a}.png"));
    }

    #[test]
    fn a_source_url_cannot_inject_markdown() {
        let at = Utc::now();
        let doc = |url| {
            build(
                &Source {
                    kind: ShareKind::News,
                    title: "T",
                    at,
                    source_url: Some(url),
                    markdown: "Body",
                },
                &HashMap::new(),
            )
            .markdown
        };
        let md = doc("https://x.cz/a>\n# Head ![i](img/x.png)");
        assert!(
            md.contains("\nSource: <https://x.cz/a%3E#%20Head%20![i](img/x.png)>\n"),
            "{md}"
        );
        assert!(!md.contains("\n# Head"), "{md}");
        let md = doc("not a url ![i](img/x.png)");
        assert!(md.contains("Source: not a url \\!\\[i\\]"), "{md}");
    }
}
