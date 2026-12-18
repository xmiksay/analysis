//! The links of a markdown text (pure): internal links to records of the space
//! (relative UI paths, [`classify`]) and absolute http(s) URLs. Only markdown
//! links count (inline, reference, autolinks `<…>`): never images, code spans
//! or blocks, raw HTML or bare URLs.

use pulldown_cmark::{Event, Options, Parser, Tag};
use uuid::Uuid;

use super::Target;
use crate::domain::kinds::LinkTo;
use crate::domain::validate;

/// What one link destination is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Href {
    /// A record path of the space.
    Internal(Target),
    /// A record path (`/analyses/…`, `/news/…`, `/topics/…`) of the wrong
    /// shape: it can never resolve (the path as written, without a fragment).
    Malformed(String),
    /// An absolute http(s) URL (trimmed, as written).
    External(String),
    /// Anything else: another app path (`/api/media/…`), a list view, a query
    /// string, a relative or non-http URL.
    Other,
}

/// The links of one text, each distinct one once, in text order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extracted {
    pub internal: Vec<Target>,
    pub malformed: Vec<String>,
    pub external: Vec<String>,
}

fn push<T: PartialEq>(v: &mut Vec<T>, item: T) {
    if !v.contains(&item) {
        v.push(item);
    }
}

/// The links of markdown `md`.
pub fn extract(md: &str) -> Extracted {
    let mut out = Extracted::default();
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_FOOTNOTES;
    for event in Parser::new_ext(md, opts) {
        let Event::Start(Tag::Link { dest_url, .. }) = event else {
            continue;
        };
        match classify(&dest_url) {
            Href::Internal(t) => push(&mut out.internal, t),
            Href::Malformed(p) => push(&mut out.malformed, p),
            Href::External(u) => push(&mut out.external, u),
            Href::Other => {}
        }
    }
    out
}

fn slug(s: &str) -> Option<&str> {
    validate::path_slug(s).ok()
}

/// What a link destination is. Record paths: `/analyses/{slug}`, `/news/{id}`,
/// `/topics/{slug}`, `/topics/{slug}/overview/{page}`, `/topics/{slug}/review`;
/// a `#fragment` is ignored, a `?query` makes it a view ([`Href::Other`]).
pub fn classify(href: &str) -> Href {
    let href = href.trim();
    if href.starts_with("//") {
        return Href::Other;
    }
    let Some(rest) = href.strip_prefix('/') else {
        return match url::Url::parse(href) {
            Ok(u) if matches!(u.scheme(), "http" | "https") && u.has_host() => {
                Href::External(href.to_string())
            }
            _ => Href::Other,
        };
    };
    let path = rest.split('#').next().unwrap_or_default();
    if path.contains('?') {
        return Href::Other;
    }
    let seg: Vec<&str> = path.split('/').collect();
    let target = |kind, key: String| Href::Internal(Target { kind, key });
    let found = match seg.as_slice() {
        ["analyses" | "news" | "topics"] | ["analyses" | "news" | "topics", ""] => {
            return Href::Other;
        }
        ["analyses", s] => slug(s).map(|s| target(LinkTo::Analysis, s.into())),
        ["news", id] => Uuid::parse_str(id)
            .ok()
            .map(|id| target(LinkTo::News, id.to_string())),
        ["topics", s] => slug(s).map(|s| target(LinkTo::Topic, s.into())),
        ["topics", s, "review"] => slug(s).map(|s| target(LinkTo::Review, s.into())),
        ["topics", s, "overview", p] => slug(s)
            .zip(slug(p))
            .map(|(s, p)| target(LinkTo::OverviewPage, format!("{s}/{p}"))),
        ["analyses" | "news" | "topics", ..] => None,
        _ => return Href::Other,
    };
    found.unwrap_or_else(|| Href::Malformed(format!("/{path}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(kind: LinkTo, key: &str) -> Target {
        Target {
            kind,
            key: key.into(),
        }
    }

    #[test]
    fn record_paths() {
        let id = "6F9619FF-8B86-D011-B42D-00C04FC964FF";
        for (href, want) in [
            ("/analyses/rates-2027", t(LinkTo::Analysis, "rates-2027")),
            ("/analyses/a#part-2", t(LinkTo::Analysis, "a")),
            (" /topics/energy ", t(LinkTo::Topic, "energy")),
            ("/topics/energy/review", t(LinkTo::Review, "energy")),
            (
                "/topics/energy/overview/gas#x",
                t(LinkTo::OverviewPage, "energy/gas"),
            ),
            // The id is normalized: lowercase, hyphenated.
            (
                &format!("/news/{id}"),
                t(LinkTo::News, "6f9619ff-8b86-d011-b42d-00c04fc964ff"),
            ),
        ] {
            assert_eq!(classify(href), Href::Internal(want), "{href}");
        }
    }

    #[test]
    fn malformed_record_paths() {
        for (href, want) in [
            ("/analyses/Rates", "/analyses/Rates"),
            ("/news/42#x", "/news/42"),
            ("/topics/a/overview", "/topics/a/overview"),
            ("/topics/a/review/", "/topics/a/review/"),
            ("/topics/a/overview/B-", "/topics/a/overview/B-"),
            ("/analyses/a/b", "/analyses/a/b"),
            ("/topics/-a", "/topics/-a"),
        ] {
            assert_eq!(classify(href), Href::Malformed(want.into()), "{href}");
        }
    }

    #[test]
    fn other_destinations() {
        for href in [
            "/api/media/0123456789abcdef.png",
            "/analyses",
            "/news/",
            "/topics?tag=x",
            "/analyses/a?x=1",
            "/",
            "//cdn.example/a",
            "analyses/a",
            "mailto:a@b.cz",
            "ftp://x.cz/a",
            "#top",
            "",
        ] {
            assert_eq!(classify(href), Href::Other, "{href}");
        }
        assert_eq!(
            classify("https://x.cz/a?b=1#c"),
            Href::External("https://x.cz/a?b=1#c".into())
        );
    }

    #[test]
    fn markdown_links_only() {
        let md = r#"See [a](/analyses/a), [again](/analyses/a#x) and <https://x.cz/1>.
![img](/analyses/img) `[code](/analyses/code)` [ref][r] [bad](/news/nope)

    [indented](/topics/code-block)

```
[fenced](/topics/fenced)
```

| t |
|---|
| [cell](/topics/t/review) |

[![logo](https://x.cz/logo.png)](https://x.cz/2) <a href="/topics/html">h</a> https://bare.cz

[r]: /topics/t/overview/p
"#;
        let got = extract(md);
        assert_eq!(
            got.internal,
            [
                t(LinkTo::Analysis, "a"),
                t(LinkTo::OverviewPage, "t/p"),
                t(LinkTo::Review, "t"),
            ]
        );
        assert_eq!(got.malformed, ["/news/nope"]);
        assert_eq!(got.external, ["https://x.cz/1", "https://x.cz/2"]);
    }
}
