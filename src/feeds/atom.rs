//! An Atom 1.0 document (RFC 4287), pure: the feed's `id`, `title`,
//! `updated`, `author`, `link rel="alternate"` / `rel="self"`, and per entry
//! its `id`, `title`, `updated`, `published`, `link rel="alternate"`,
//! `summary` and the HTML `content` (escaped, `type="html"`).

use chrono::{DateTime, SecondsFormat, Utc};

/// `s` as XML text or a quoted attribute value; line breaks kept (an entry's
/// `<pre>`), the other characters XML 1.0 cannot carry dropped.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if c.is_control() && c < '\u{80}' => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

pub struct Feed {
    pub id: String,
    pub title: String,
    pub updated: DateTime<Utc>,
    pub author: String,
    /// The page of the feed's records in the app.
    pub alternate: String,
    /// The feed's own URL (without its token).
    pub self_href: String,
    pub entries: Vec<Entry>,
}

pub struct Entry {
    pub id: String,
    pub title: String,
    pub updated: DateTime<Utc>,
    pub published: DateTime<Utc>,
    pub alternate: String,
    /// Plain text; left out when empty.
    pub summary: String,
    pub html: String,
}

fn stamp(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn link(rel: &str, kind: &str, href: &str) -> String {
    format!(
        "<link rel=\"{rel}\" type=\"{kind}\" href=\"{}\"/>",
        esc(href)
    )
}

pub fn render(feed: &Feed) -> String {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <feed xmlns=\"http://www.w3.org/2005/Atom\">\
         <id>{id}</id><title>{title}</title><updated>{updated}</updated>\
         <author><name>{author}</name></author>{alternate}{this}\
         <generator>analysis</generator>",
        id = esc(&feed.id),
        title = esc(&feed.title),
        updated = stamp(feed.updated),
        author = esc(&feed.author),
        alternate = link("alternate", "text/html", &feed.alternate),
        this = link("self", "application/atom+xml", &feed.self_href),
    );
    for e in &feed.entries {
        out.push_str(&format!(
            "\n<entry><id>{id}</id><title>{title}</title><updated>{updated}</updated>\
             <published>{published}</published>{alternate}",
            id = esc(&e.id),
            title = esc(&e.title),
            updated = stamp(e.updated),
            published = stamp(e.published),
            alternate = link("alternate", "text/html", &e.alternate),
        ));
        if !e.summary.is_empty() {
            out.push_str(&format!("<summary>{}</summary>", esc(&e.summary)));
        }
        out.push_str(&format!(
            "<content type=\"html\">{}</content></entry>",
            esc(&e.html)
        ));
    }
    out.push_str("\n</feed>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).expect("time").to_utc()
    }

    #[test]
    fn writes_the_required_elements_escaped() {
        let feed = Feed {
            id: "https://acme.x.cz/digests".into(),
            title: "Acme & co — digests".into(),
            updated: at("2026-12-25T07:00:00.5+01:00"),
            author: "Acme <ops>".into(),
            alternate: "https://acme.x.cz/digests".into(),
            self_href: "https://acme.x.cz/feeds/acme/digests.atom?x=1&y=2".into(),
            entries: vec![Entry {
                id: "https://acme.x.cz/digests/2026-12-25T06:00:00Z".into(),
                title: "Run \"1\"".into(),
                updated: at("2026-12-25T06:10:00Z"),
                published: at("2026-12-25T06:00:00Z"),
                alternate: "https://acme.x.cz/digests/2026-12-25T06:00:00Z".into(),
                summary: String::new(),
                html: "<p>a &amp; b</p><svg/>".into(),
            }],
        };
        let xml = render(&feed);
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<feed xmlns=\"http://www.w3.org/2005/Atom\">"));
        for part in [
            "<id>https://acme.x.cz/digests</id>",
            "<title>Acme &amp; co — digests</title>",
            "<updated>2026-12-25T06:00:00Z</updated>",
            "<author><name>Acme &lt;ops&gt;</name></author>",
            "<link rel=\"alternate\" type=\"text/html\" href=\"https://acme.x.cz/digests\"/>",
            "href=\"https://acme.x.cz/feeds/acme/digests.atom?x=1&amp;y=2\"",
            "<title>Run &quot;1&quot;</title>",
            "<published>2026-12-25T06:00:00Z</published>",
            "<content type=\"html\">&lt;p&gt;a &amp;amp; b&lt;/p&gt;&lt;svg/&gt;</content>",
        ] {
            assert!(xml.contains(part), "{part}\n{xml}");
        }
        assert!(!xml.contains("<summary>"), "an empty summary is left out");
        assert!(xml.ends_with("</feed>\n"));
    }

    #[test]
    fn escaping_keeps_line_breaks_and_drops_what_xml_cannot_carry() {
        assert_eq!(esc("<pre>a\n\tb</pre>"), "&lt;pre&gt;a\n\tb&lt;/pre&gt;");
        assert_eq!(esc("a\u{1}b\u{7f}c\u{FFFF}"), "abc");
        assert_eq!(esc("\"x\" & é"), "&quot;x&quot; &amp; é");
    }
}
