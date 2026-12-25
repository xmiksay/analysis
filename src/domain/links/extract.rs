//! The links of a markdown text (pure): internal links to records of the space
//! (relative UI paths, [`classify`]) and absolute http(s) URLs. Only markdown
//! links count (inline, reference, autolinks `<…>`): never images, code spans
//! or blocks, raw HTML or bare URLs.

use std::collections::HashSet;
use std::hash::Hash;

use pulldown_cmark::{Event, Options, Parser, Tag};
use uuid::Uuid;

use super::{CrossTarget, LINKS_MAX, Target};
use crate::domain::kinds::LinkTo;
use crate::domain::validate;

/// What one link destination is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Href {
    /// A record path of the space.
    Internal(Target),
    /// A record of another space (`/@{space}/analyses/{slug}`, `/@{space}/topics/{slug}`,
    /// `/@{space}/topics/{slug}/overview/{page}`), resolved at read time with the
    /// reader's permission.
    Cross(CrossTarget),
    /// A record path (`/analyses/…`, `/news/…`, `/topics/…`, `/attachments/…`) of the wrong
    /// shape: it can never resolve (the path as written, without a fragment).
    Malformed(String),
    /// An absolute http(s) URL (trimmed, as written).
    External(String),
    /// Anything else: another app path (`/api/media/…`), a list view, a query
    /// string, a relative or non-http URL.
    Other,
}

/// The links of one text, each distinct one once, in text order: the first
/// [`LINKS_MAX`] of each kind.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extracted {
    pub internal: Vec<Target>,
    pub cross: Vec<CrossTarget>,
    pub malformed: Vec<String>,
    pub external: Vec<String>,
}

/// Distinct items in first-seen order, at most [`LINKS_MAX`].
struct Distinct<T> {
    seen: HashSet<T>,
    items: Vec<T>,
}

impl<T: Clone + Eq + Hash> Default for Distinct<T> {
    fn default() -> Self {
        Self {
            seen: HashSet::new(),
            items: Vec::new(),
        }
    }
}

impl<T: Clone + Eq + Hash> Distinct<T> {
    fn push(&mut self, item: T) {
        if self.items.len() < LINKS_MAX && self.seen.insert(item.clone()) {
            self.items.push(item);
        }
    }

    fn into_vec(self) -> Vec<T> {
        self.items
    }
}

/// The links of markdown `md`.
pub fn extract(md: &str) -> Extracted {
    let (mut internal, mut cross, mut malformed, mut external) = (
        Distinct::default(),
        Distinct::default(),
        Distinct::default(),
        Distinct::default(),
    );
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_FOOTNOTES;
    for event in Parser::new_ext(md, opts) {
        let Event::Start(Tag::Link { dest_url, .. }) = event else {
            continue;
        };
        match classify(&dest_url) {
            Href::Internal(t) => internal.push(t),
            Href::Cross(t) => cross.push(t),
            Href::Malformed(p) => malformed.push(p),
            Href::External(u) => external.push(u),
            Href::Other => {}
        }
    }
    Extracted {
        internal: internal.into_vec(),
        cross: cross.into_vec(),
        malformed: malformed.into_vec(),
        external: external.into_vec(),
    }
}

fn slug(s: &str) -> Option<&str> {
    validate::path_slug(s).ok()
}

/// What a link destination is. Record paths: `/analyses/{slug}`, `/news/{id}`,
/// `/attachments/{id}`, `/topics/{slug}`, `/topics/{slug}/overview/{page}`, `/topics/{slug}/review`,
/// `/digests/{run}` (any RFC 3339 form: its key is the UTC whole second);
/// a `#fragment` is ignored, a `?query` makes it a view ([`Href::Other`]).
/// As the SPA router matches them: one trailing `/` and the case of the fixed
/// segments (`/Analyses/…`, `…/Review`) do not matter.
pub fn classify(href: &str) -> Href {
    let href = href.trim();
    if href.starts_with("//") {
        return Href::Other;
    }
    if let Some(rest) = href.strip_prefix("/@") {
        return cross(rest);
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
    let trimmed = path.strip_suffix('/').unwrap_or(path);
    let mut seg: Vec<String> = trimmed.split('/').map(str::to_string).collect();
    for i in [0, 2] {
        if let Some(s) = seg.get_mut(i) {
            s.make_ascii_lowercase();
        }
    }
    let seg: Vec<&str> = seg.iter().map(String::as_str).collect();
    let target = |kind, key: String| Href::Internal(Target { kind, key });
    let found = match seg.as_slice() {
        ["analyses" | "news" | "topics" | "attachments" | "digests"] => return Href::Other,
        ["analyses", s] => slug(s).map(|s| target(LinkTo::Analysis, s.into())),
        ["news", id] => Uuid::parse_str(id)
            .ok()
            .map(|id| target(LinkTo::News, id.to_string())),
        ["attachments", id] => Uuid::parse_str(id)
            .ok()
            .map(|id| target(LinkTo::Attachment, id.to_string())),
        ["topics", s] => slug(s).map(|s| target(LinkTo::Topic, s.into())),
        ["topics", s, "review"] => slug(s).map(|s| target(LinkTo::Review, s.into())),
        ["topics", s, "overview", p] => slug(s)
            .zip(slug(p))
            .map(|(s, p)| target(LinkTo::OverviewPage, format!("{s}/{p}"))),
        ["digests", r] => crate::domain::digests::parse_run(r)
            .map(|r| target(LinkTo::Digest, crate::domain::digests::run_key(r))),
        [
            "analyses" | "news" | "topics" | "attachments" | "digests",
            ..,
        ] => None,
        _ => return Href::Other,
    };
    found.unwrap_or_else(|| Href::Malformed(format!("/{path}")))
}

/// `rest` of a `/@{rest}` destination: a shared record of another space
/// (analyses, topics, overview pages: the kinds a space shares).
fn cross(rest: &str) -> Href {
    let (space, path) = rest.split_once('/').unwrap_or((rest, ""));
    let malformed = || Href::Malformed(format!("/@{}", rest.split('#').next().unwrap_or_default()));
    let space = space.to_ascii_lowercase();
    if crate::space::slug::shape(
        &space,
        crate::space::slug::MIN_LEN,
        crate::space::slug::MAX_LEN,
    )
    .is_err()
    {
        return malformed();
    }
    match classify(&format!("/{path}")) {
        Href::Internal(target)
            if matches!(
                target.kind,
                LinkTo::Analysis | LinkTo::Topic | LinkTo::OverviewPage
            ) =>
        {
            Href::Cross(CrossTarget { space, target })
        }
        Href::Internal(_) | Href::Malformed(_) => malformed(),
        _ => Href::Other,
    }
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
            // As the SPA router: one trailing `/`, any case of fixed segments.
            ("/topics/a/review/", t(LinkTo::Review, "a")),
            ("/Analyses/rates-2027/", t(LinkTo::Analysis, "rates-2027")),
            ("/TOPICS/e/Overview/gas", t(LinkTo::OverviewPage, "e/gas")),
            ("/topics/e/REVIEW#x", t(LinkTo::Review, "e")),
            // The id is normalized: lowercase, hyphenated.
            (
                &format!("/news/{id}"),
                t(LinkTo::News, "6f9619ff-8b86-d011-b42d-00c04fc964ff"),
            ),
            (
                &format!("/Attachments/{id}/#p"),
                t(LinkTo::Attachment, "6f9619ff-8b86-d011-b42d-00c04fc964ff"),
            ),
            // A run in any RFC 3339 form: its key is the UTC whole second.
            (
                "/Digests/2026-12-25T07:30:00.5+01:00/",
                t(LinkTo::Digest, "2026-12-25T06:30:00Z"),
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
            ("/topics/A/review", "/topics/A/review"),
            ("/analyses/a//", "/analyses/a//"),
            ("/topics/a/overview/B-", "/topics/a/overview/B-"),
            ("/analyses/a/b", "/analyses/a/b"),
            ("/topics/-a", "/topics/-a"),
            ("/attachments/1", "/attachments/1"),
            ("/attachments/a/file", "/attachments/a/file"),
            ("/digests/2026-12-25", "/digests/2026-12-25"),
        ] {
            assert_eq!(classify(href), Href::Malformed(want.into()), "{href}");
        }
    }

    #[test]
    fn other_destinations() {
        for href in [
            "/api/media/0123456789abcdef.png",
            "/analyses",
            "/attachments",
            "/digests",
            "/api/attachments/6f9619ff-8b86-d011-b42d-00c04fc964ff/file",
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
    fn cross_space_paths() {
        let x = |space: &str, kind, key: &str| {
            Href::Cross(CrossTarget {
                space: space.into(),
                target: t(kind, key),
            })
        };
        for (href, want) in [
            ("/@acme/analyses/a", x("acme", LinkTo::Analysis, "a")),
            ("/@Acme/topics/t/#x", x("acme", LinkTo::Topic, "t")),
            (
                "/@acme/topics/t/overview/p",
                x("acme", LinkTo::OverviewPage, "t/p"),
            ),
        ] {
            assert_eq!(classify(href), want, "{href}");
        }
        for (href, want) in [
            ("/@acme/topics/t/review", "/@acme/topics/t/review"),
            (
                "/@acme/digests/2026-12-25T06:00:00Z",
                "/@acme/digests/2026-12-25T06:00:00Z",
            ),
            ("/@ab/analyses/a", "/@ab/analyses/a"),
            ("/@acme/analyses/Bad#x", "/@acme/analyses/Bad"),
            (
                "/@acme/news/6f9619ff-8b86-d011-b42d-00c04fc964ff",
                "/@acme/news/6f9619ff-8b86-d011-b42d-00c04fc964ff",
            ),
        ] {
            assert_eq!(classify(href), Href::Malformed(want.into()), "{href}");
        }
        for href in ["/@acme/analyses", "/@acme", "/@acme/api/media/x.png"] {
            assert_eq!(classify(href), Href::Other, "{href}");
        }
        let got = extract("[a](/@acme/analyses/a) [b](/@acme/analyses/a#y) [c](/analyses/a)");
        assert_eq!(got.cross.len(), 1);
        assert_eq!(got.internal, [t(LinkTo::Analysis, "a")]);
    }

    #[test]
    fn many_links_are_capped_and_deduplicated() {
        let mut md = String::new();
        for i in 0..LINKS_MAX + 50 {
            md.push_str(&format!(
                "[a](/analyses/a-{i}) [a](/analyses/a-{i}) [x](https://x.cz/{i})\n"
            ));
        }
        md.push_str("[bad](/news/1)");
        let got = extract(&md);
        assert_eq!(got.internal.len(), LINKS_MAX);
        assert_eq!(got.internal[0], t(LinkTo::Analysis, "a-0"));
        assert_eq!(
            got.internal[LINKS_MAX - 1],
            t(LinkTo::Analysis, &format!("a-{}", LINKS_MAX - 1))
        );
        assert_eq!(got.external.len(), LINKS_MAX);
        assert_eq!(got.malformed, ["/news/1"]);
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
