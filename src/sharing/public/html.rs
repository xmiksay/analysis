//! The public pages of a space (pure): server-rendered HTML on the kit of
//! the share page (`crate::public_html`: the same markdown renderer, raw
//! HTML as text, document shell, cs / en labels), minimal inline CSS allowed
//! by its hash in a strict CSP, OG tags. `noindex` unless the space is
//! indexable; then canonical URLs.

use std::collections::HashMap;
use std::sync::LazyLock;

use chrono::{DateTime, Utc};

use crate::domain::kinds::AnalysisStatus;
use crate::public_html::{
    self as kit, Head, Label, Lang, body_with, description, escape, page_css,
};
use crate::shares::snapshot::public_link;
use crate::sharing::views::{
    SharedAnalysis, SharedAnalysisItem, SharedPage, SharedPageSummary, SharedTopic,
    SharedTopicDetail,
};

/// The space a page belongs to and how it is served.
pub struct Site<'a> {
    /// The base host's origin (canonical URLs, the sitemap).
    pub base: &'a str,
    pub slug: &'a str,
    pub name: &'a str,
    pub indexable: bool,
    pub lang: Lang,
}

impl Site<'_> {
    /// `/p/{slug}` + `path`.
    pub fn path(&self, path: &str) -> String {
        format!("/p/{}{path}", self.slug)
    }

    /// A label in the page's language.
    pub fn label(&self, label: Label) -> &'static str {
        self.lang.label(label)
    }
}

/// A chart block is two images ([`super::with_blocks`]): the wide one, and
/// below 640 px the narrow one (`?layout=narrow`) instead.
const CSS: &str = page_css!(
    "nav{border-bottom:1px solid #d0d7de;padding:.5rem 1rem;font-size:.875rem}",
    ".banner{border:1px solid #d4a72c;background:#fff8c5;padding:.5rem .75rem;margin:1rem 0}",
    "img[src$=\"?layout=narrow\"]{display:none}\
     @media(max-width:639px){img[alt=Chart][src*=\"/blocks/\"]{display:none}\
     img[alt=Chart][src$=\"?layout=narrow\"]{display:block}}",
    ".banner{background:#272115;border-color:#9e6a03}"
);

/// The pages' CSP: their own images and the inline style, nothing else.
pub static CSP: LazyLock<String> = LazyLock::new(|| kit::csp(CSS));

/// A shared text's markdown as HTML: links to `http(s)` / `mailto:` and the
/// public spaces' pages, images only of this space's public routes.
pub fn markdown(site: &Site, md: &str) -> String {
    let own = site.path("/");
    body_with(
        md,
        |d| public_link(d) || d.trim().starts_with("/p/"),
        |src| src.starts_with(&own).then(|| src.to_string()),
    )
}

/// The whole page around `main` (`path` below `/p/{slug}`).
pub(super) fn shell(site: &Site, path: &str, title: &str, text: &str, main: &str) -> String {
    let url = format!("{}{}", site.base, site.path(path));
    let head = Head {
        lang: site.lang,
        indexable: site.indexable,
        canonical: site.indexable.then_some(url.as_str()),
        title,
        text,
        site_name: Some(site.name),
        css: CSS,
    };
    let body = format!(
        "<nav><a href=\"{home}\">{name}</a></nav><main>{main}</main>",
        name = escape(site.name),
        home = escape(&site.path("/")),
    );
    kit::document(&head, &body)
}

pub(super) fn date(at: DateTime<Utc>) -> String {
    at.format("%Y-%m-%d").to_string()
}

pub(super) fn link(href: &str, text: &str) -> String {
    format!("<a href=\"{}\">{}</a>", escape(href), escape(text))
}

/// The topic tree as nested lists, children by position then title.
fn tree(site: &Site, items: &[SharedTopic]) -> String {
    let mut kids: HashMap<Option<&str>, Vec<&SharedTopic>> = HashMap::new();
    for t in items {
        kids.entry(t.parent.as_deref()).or_default().push(t);
    }
    fn level(
        site: &Site,
        kids: &HashMap<Option<&str>, Vec<&SharedTopic>>,
        at: Option<&str>,
        depth: usize,
    ) -> String {
        let Some(list) = kids.get(&at).filter(|l| !l.is_empty() && depth < 16) else {
            return String::new();
        };
        let mut out = String::from("<ul>");
        for t in list {
            out.push_str("<li>");
            out.push_str(&link(&site.path(&format!("/topics/{}", t.slug)), &t.title));
            out.push_str(&level(site, kids, Some(&t.slug), depth + 1));
            out.push_str("</li>");
        }
        out.push_str("</ul>");
        out
    }
    level(site, &kids, None, 0)
}

fn analysis_list(site: &Site, items: &[SharedAnalysisItem]) -> String {
    if items.is_empty() {
        return format!("<p class=\"meta\">{}</p>", site.label(Label::Nothing));
    }
    let mut out = String::from("<ul>");
    for a in items {
        out.push_str(&format!(
            "<li>{} <span class=\"meta\">{}</span>{}</li>",
            link(&site.path(&format!("/analyses/{}", a.slug)), &a.title),
            date(a.updated_at),
            if a.summary.is_empty() {
                String::new()
            } else {
                format!("<br>{}", escape(&description(&a.summary)))
            }
        ));
    }
    out.push_str("</ul>");
    out
}

fn page_list(site: &Site, topic: &str, pages: &[SharedPageSummary]) -> String {
    let mut out = String::from("<ul>");
    for p in pages {
        let href = site.path(&format!("/topics/{topic}/overview/{}", p.slug));
        out.push_str(&format!("<li>{}</li>", link(&href, &p.title)));
    }
    out.push_str("</ul>");
    out
}

/// `/p/{slug}/`: the description, a link to the digests (and to the news
/// while `news`: the space shares them), the topic tree and the latest
/// analyses.
pub fn index(
    site: &Site,
    about: &str,
    topics: &[SharedTopic],
    latest: &[SharedAnalysisItem],
    news: bool,
) -> String {
    let main = format!(
        "<header><h1>{name}</h1>{about}<p>{digests}{news}</p></header><h2>{th}</h2>{tree}\
         <h2>{ah}</h2>{list}",
        name = escape(site.name),
        digests = link(&site.path("/digests"), site.label(Label::Digests)),
        news = if news {
            format!(" · {}", link(&site.path("/news"), site.label(Label::News)))
        } else {
            String::new()
        },
        about = if about.is_empty() {
            String::new()
        } else {
            format!("<p>{}</p>", escape(about))
        },
        th = site.label(Label::Topics),
        tree = tree(site, topics),
        ah = site.label(Label::LatestAnalyses),
        list = analysis_list(site, latest),
    );
    shell(site, "/", site.name, about, &main)
}

/// A topic: its description, subtopics, overview pages and analyses.
pub fn topic(
    site: &Site,
    d: &SharedTopicDetail,
    description_html: &str,
    analyses: &[SharedAnalysisItem],
) -> String {
    let mut main = format!(
        "<header><h1>{}</h1></header><article>{description_html}</article>",
        escape(&d.topic.title)
    );
    if !d.children.is_empty() {
        main.push_str(&format!("<h2>{}</h2><ul>", site.label(Label::Subtopics)));
        for c in &d.children {
            let href = site.path(&format!("/topics/{c}"));
            main.push_str(&format!("<li>{}</li>", link(&href, c)));
        }
        main.push_str("</ul>");
    }
    if !d.pages.is_empty() {
        main.push_str(&format!("<h2>{}</h2>", site.label(Label::OverviewPages)));
        main.push_str(&page_list(site, &d.topic.slug, &d.pages));
    }
    main.push_str(&format!("<h2>{}</h2>", site.label(Label::Analyses)));
    main.push_str(&analysis_list(site, analyses));
    let path = format!("/topics/{}", d.topic.slug);
    shell(site, &path, &d.topic.title, &d.description, &main)
}

/// An overview page.
pub fn page(site: &Site, p: &SharedPage, body_html: &str) -> String {
    let main = format!(
        "<header><p class=\"meta\">{kind} · {topic} · {updated} {date}</p><h1>{title}</h1>\
         </header><article>{body_html}</article>",
        kind = site.label(Label::Overview),
        topic = link(&site.path(&format!("/topics/{}", p.topic)), &p.topic_title),
        updated = site.label(Label::Updated),
        date = date(p.updated_at),
        title = escape(&p.title),
    );
    let path = format!("/topics/{}/overview/{}", p.topic, p.slug);
    let text = format!("{}\n\n{}", p.summary, p.body);
    shell(site, &path, &p.title, &text, &main)
}

/// An analysis; a superseded one with a banner naming its successors.
pub fn analysis(site: &Site, a: &SharedAnalysis, body_html: &str) -> String {
    let banner = if a.status == AnalysisStatus::Superseded {
        let by: Vec<String> = a
            .superseded_by
            .iter()
            .map(|s| link(&site.path(&format!("/analyses/{s}")), s))
            .collect();
        format!(
            "<p class=\"banner\">{} {}</p>",
            site.label(Label::Superseded),
            by.join(", ")
        )
    } else {
        String::new()
    };
    let topics: Vec<String> = a
        .topics
        .iter()
        .map(|s| link(&site.path(&format!("/topics/{s}")), s))
        .collect();
    let main = format!(
        "<header><p class=\"meta\">{kind} · {updated} {date}</p><h1>{title}</h1>\
         <p class=\"meta\">{topics}</p></header>{banner}<article>{body_html}</article>",
        kind = site.label(Label::Analysis),
        updated = site.label(Label::Updated),
        date = date(a.updated_at),
        title = escape(&a.title),
        topics = topics.join(" · "),
    );
    let path = format!("/analyses/{}", a.slug);
    let text = format!("{}\n\n{}", a.summary, a.body);
    shell(site, &path, &a.title, &text, &main)
}

/// The page of anything not found (or not public).
pub fn not_found(lang: Lang) -> String {
    kit::not_found_page(lang.label(Label::NotFound), lang.label(Label::NotFoundText))
}

/// `/p/{slug}/sitemap.xml`: the index and each shared record (`(path, lastmod)`).
pub fn sitemap(site: &Site, entries: &[(String, DateTime<Utc>)]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    out.push_str(&format!(
        "<url><loc>{}</loc></url>\n",
        escape(&format!("{}{}", site.base, site.path("/")))
    ));
    for (path, at) in entries {
        out.push_str(&format!(
            "<url><loc>{}</loc><lastmod>{}</lastmod></url>\n",
            escape(&format!("{}{}", site.base, site.path(path))),
            at.format("%Y-%m-%dT%H:%M:%SZ")
        ));
    }
    out.push_str("</urlset>\n");
    out
}

#[cfg(test)]
#[path = "html_tests.rs"]
mod tests;
