//! The public page of a share (pure): server-rendered HTML of its snapshot.
//! Raw HTML in the markdown is shown as text, links only to `http(s)` /
//! `mailto:` (others become their label), images only the share's own frozen
//! ones; minimal inline CSS allowed by its hash in a strict CSP; `noindex`;
//! labels in Czech or English by `Accept-Language`.

use std::sync::LazyLock;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Utc};
use pulldown_cmark::{CowStr, Event, Parser, Tag, TagEnd};
use sha2::{Digest as _, Sha256};

use super::snapshot::{local_image, options, public_link};
use crate::domain::kinds::ShareKind;

/// The page's labels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Cs,
    En,
}

impl Lang {
    /// The preferred of Czech and English in an `Accept-Language` value
    /// (highest `q`, first on a tie); English when neither is named.
    pub fn from_accept(header: Option<&str>) -> Self {
        let mut best: Option<(f32, Lang)> = None;
        for item in header.unwrap_or_default().split(',') {
            let mut parts = item.split(';');
            let tag = parts.next().unwrap_or_default().trim().to_ascii_lowercase();
            let q = parts
                .find_map(|p| p.trim().strip_prefix("q="))
                .and_then(|q| q.parse::<f32>().ok())
                .unwrap_or(1.0);
            let lang = match tag.split('-').next() {
                Some("cs") => Lang::Cs,
                Some("en") => Lang::En,
                _ => continue,
            };
            if q > 0.0 && best.is_none_or(|(b, _)| q > b) {
                best = Some((q, lang));
            }
        }
        best.map_or(Lang::En, |(_, l)| l)
    }

    fn code(self) -> &'static str {
        match self {
            Lang::Cs => "cs",
            Lang::En => "en",
        }
    }

    fn kind(self, kind: ShareKind) -> &'static str {
        match (self, kind) {
            (Lang::Cs, ShareKind::Analysis) => "Analýza",
            (Lang::Cs, ShareKind::News) => "Zpráva",
            (Lang::Cs, ShareKind::OverviewPage) => "Přehled",
            (Lang::Cs, ShareKind::Review) => "Shrnutí",
            (Lang::En, ShareKind::Analysis) => "Analysis",
            (Lang::En, ShareKind::News) => "News",
            (Lang::En, ShareKind::OverviewPage) => "Overview",
            (Lang::En, ShareKind::Review) => "Review",
        }
    }

    fn snapshot(self) -> &'static str {
        match self {
            Lang::Cs => "snímek z",
            Lang::En => "snapshot of",
        }
    }

    fn source(self) -> &'static str {
        match self {
            Lang::Cs => "Zdroj",
            Lang::En => "Source",
        }
    }

    fn pdf(self) -> &'static str {
        match self {
            Lang::Cs => "Stáhnout PDF",
            Lang::En => "Download PDF",
        }
    }
}

/// What the page shows.
pub struct Page<'a> {
    pub token: &'a str,
    pub kind: ShareKind,
    pub title: &'a str,
    pub markdown: &'a str,
    pub source_url: Option<&'a str>,
    pub snapshot_at: DateTime<Utc>,
    /// A PDF can be rendered (`ANALYSIS__MDCAST_URL` set): its link shown.
    pub pdf: bool,
}

const CSS: &str = "body{margin:0;font:16px/1.6 system-ui,sans-serif;color:#1f2328;background:#fff}\
main{max-width:46rem;margin:0 auto;padding:1.5rem 1rem 3rem}\
header{border-bottom:1px solid #d0d7de;margin-bottom:1.5rem}\
.meta{color:#59636e;font-size:.875rem;margin:0}h1{line-height:1.25}\
a{color:#0969da}img,svg{max-width:100%;height:auto}main{overflow-wrap:break-word}\
pre{overflow:auto;background:#f6f8fa;padding:.75rem}code{font-size:.875em}\
table{border-collapse:collapse;display:block;overflow-x:auto}td,th{border:1px solid #d0d7de;padding:.25rem .5rem}\
blockquote{margin:0;padding-left:1rem;border-left:3px solid #d0d7de;color:#59636e}\
@media(prefers-color-scheme:dark){body{color:#e6edf3;background:#0d1117}\
a{color:#4493f8}pre{background:#161b22}.meta,blockquote{color:#9198a1}}";

/// The CSP of the page: nothing but its own images and its inline style.
pub static CSP: LazyLock<String> = LazyLock::new(|| {
    let hash = STANDARD.encode(Sha256::digest(CSS.as_bytes()));
    format!(
        "default-src 'none'; img-src 'self'; style-src 'sha256-{hash}'; base-uri 'none'; \
         form-action 'none'; frame-ancestors 'none'"
    )
});

/// Characters of the `description` meta (the start of the text).
const DESCRIPTION_MAX: usize = 200;

/// The whole page.
pub fn render(page: &Page, lang: Lang) -> String {
    let title = escape(page.title);
    let description = escape(&description(page.markdown));
    let date = page.snapshot_at.format("%Y-%m-%d");
    let source = page.source_url.map_or_else(String::new, |u| {
        let u = escape(u);
        format!(
            "<p class=\"meta\">{}: <a href=\"{u}\" rel=\"nofollow noopener noreferrer\">{u}</a></p>",
            lang.source()
        )
    });
    format!(
        "<!doctype html>\n<html lang=\"{code}\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<meta name=\"robots\" content=\"noindex, nofollow\">\
<title>{title}</title><meta name=\"description\" content=\"{description}\">\
<meta property=\"og:type\" content=\"article\"><meta property=\"og:title\" content=\"{title}\">\
<meta property=\"og:description\" content=\"{description}\"><style>{CSS}</style></head>\
<body><main><header><p class=\"meta\">{kind} · {snapshot} {date}</p><h1>{title}</h1>{source}\
{pdf}</header><article>{body}</article></main></body></html>\n",
        code = lang.code(),
        kind = lang.kind(page.kind),
        snapshot = lang.snapshot(),
        pdf = if page.pdf {
            format!(
                "<p><a href=\"/s/{}/pdf\">{}</a></p>",
                escape(page.token),
                lang.pdf()
            )
        } else {
            String::new()
        },
        body = body(page.markdown, page.token),
    )
}

/// The snapshot's markdown as HTML (see the module docs).
pub fn body(md: &str, token: &str) -> String {
    body_with(md, public_link, |src| {
        local_image(src).map(|(sha, _)| format!("/s/{token}/img/{sha}"))
    })
}

/// A public text's markdown as HTML: raw HTML as text, a link only where
/// `keep_link` says (others become their label; an app path `/…` without
/// `rel`), an image only where `image` gives its source (others become their
/// alt text). Also the public spaces' pages (`sharing::public`).
pub fn body_with(
    md: &str,
    keep_link: impl Fn(&str) -> bool,
    image_src: impl Fn(&str) -> Option<String>,
) -> String {
    let link = |d: &str| keep_link(d).then(|| d.trim().to_string());
    body_with_links(md, link, image_src)
}

/// [`body_with`], each link's destination given by `link` (`None`: its label
/// only): the feeds make the app's paths absolute.
pub fn body_with_links(
    md: &str,
    link: impl Fn(&str) -> Option<String>,
    image_src: impl Fn(&str) -> Option<String>,
) -> String {
    let mut events: Vec<Event> = Vec::new();
    // Per open link: whether its tag was written.
    let mut links: Vec<bool> = Vec::new();
    // The image being read: its frozen source (if any) and alt text.
    let mut image: Option<(Option<String>, String)> = None;
    let mut depth = 0usize;
    for event in Parser::new_ext(md, options()) {
        if depth > 0 {
            match event {
                Event::Start(Tag::Image { .. }) => depth += 1,
                Event::End(TagEnd::Image) => {
                    depth -= 1;
                    if depth == 0
                        && let Some((src, alt)) = image.take()
                    {
                        events.push(match src {
                            Some(src) => Event::Html(
                                format!(
                                    "<img src=\"{src}\" alt=\"{}\" loading=\"lazy\">",
                                    escape(&alt)
                                )
                                .into(),
                            ),
                            None => Event::Text(alt.into()),
                        });
                    }
                }
                Event::Text(t) | Event::Code(t) => {
                    if let Some((_, alt)) = &mut image {
                        alt.push_str(&t);
                    }
                }
                Event::SoftBreak | Event::HardBreak => {
                    if let Some((_, alt)) = &mut image {
                        alt.push(' ');
                    }
                }
                _ => {}
            }
            continue;
        }
        match event {
            Event::Html(t) | Event::InlineHtml(t) => events.push(Event::Text(t)),
            Event::Start(Tag::Link { dest_url, .. }) => {
                let href = link(&dest_url);
                links.push(href.is_some());
                if let Some(href) = href {
                    let rel = if dest_url.trim().starts_with('/') {
                        ""
                    } else {
                        " rel=\"nofollow noopener noreferrer\""
                    };
                    events.push(Event::Html(
                        format!("<a href=\"{}\"{rel}>", escape(&href)).into(),
                    ));
                }
            }
            Event::End(TagEnd::Link) => {
                if links.pop().unwrap_or(false) {
                    events.push(Event::Html(CowStr::Borrowed("</a>")));
                }
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                depth = 1;
                let src = image_src(&dest_url);
                image = Some((src.map(|s| escape(&s)), String::new()));
            }
            e => events.push(e),
        }
    }
    let mut out = String::with_capacity(md.len() * 3 / 2);
    pulldown_cmark::html::push_html(&mut out, events.into_iter());
    out
}

/// The start of the text (its words, without markup), at most
/// [`DESCRIPTION_MAX`] characters.
pub fn description(md: &str) -> String {
    let mut text = String::new();
    for event in Parser::new_ext(md, options()) {
        match event {
            Event::Text(t) | Event::Code(t) => text.push_str(&t),
            Event::End(
                TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link,
            ) => {}
            Event::SoftBreak | Event::HardBreak | Event::End(_) => text.push(' '),
            _ => {}
        }
        if text.chars().count() > DESCRIPTION_MAX * 2 {
            break;
        }
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let joined = words.join(" ");
    match joined.char_indices().nth(DESCRIPTION_MAX) {
        Some((at, _)) => format!("{}…", joined[..at].trim_end()),
        None => joined,
    }
}

/// `s` as HTML text or a quoted attribute value.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
#[path = "html_tests.rs"]
mod tests;
