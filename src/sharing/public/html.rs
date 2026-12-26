//! The public pages of a space (pure): server-rendered HTML like the share
//! page (`shares::html`: the same markdown renderer, raw HTML as text),
//! minimal inline CSS allowed by its hash in a strict CSP, cs / en labels,
//! OG tags. `noindex` unless the space is indexable; then canonical URLs.

use std::collections::HashMap;
use std::sync::LazyLock;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Utc};
use sha2::{Digest as _, Sha256};

use crate::domain::kinds::AnalysisStatus;
use crate::shares::html::{Lang, body_with, description, escape};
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
}

/// A chart block is two images ([`super::with_blocks`]): the wide one, and
/// below 640 px the narrow one (`?layout=narrow`) instead.
const CSS: &str = "body{margin:0;font:16px/1.6 system-ui,sans-serif;color:#1f2328;background:#fff}\
main{max-width:46rem;margin:0 auto;padding:1.5rem 1rem 3rem}\
nav{border-bottom:1px solid #d0d7de;padding:.5rem 1rem;font-size:.875rem}\
header{border-bottom:1px solid #d0d7de;margin-bottom:1.5rem}\
.meta{color:#59636e;font-size:.875rem;margin:0}h1{line-height:1.25}\
.banner{border:1px solid #d4a72c;background:#fff8c5;padding:.5rem .75rem;margin:1rem 0}\
a{color:#0969da}img,svg{max-width:100%;height:auto}main{overflow-wrap:break-word}\
img[src$=\"?layout=narrow\"]{display:none}\
@media(max-width:639px){img[alt=Chart][src*=\"/blocks/\"]{display:none}\
img[alt=Chart][src$=\"?layout=narrow\"]{display:block}}\
pre{overflow:auto;background:#f6f8fa;padding:.75rem}code{font-size:.875em}\
table{border-collapse:collapse;display:block;overflow-x:auto}td,th{border:1px solid #d0d7de;padding:.25rem .5rem}\
blockquote{margin:0;padding-left:1rem;border-left:3px solid #d0d7de;color:#59636e}\
@media(prefers-color-scheme:dark){body{color:#e6edf3;background:#0d1117}\
a{color:#4493f8}pre{background:#161b22}.meta,blockquote{color:#9198a1}\
.banner{background:#272115;border-color:#9e6a03}}";

/// The pages' CSP: their own images and the inline style, nothing else.
pub static CSP: LazyLock<String> = LazyLock::new(|| {
    let hash = STANDARD.encode(Sha256::digest(CSS.as_bytes()));
    format!(
        "default-src 'none'; img-src 'self'; style-src 'sha256-{hash}'; base-uri 'none'; \
         form-action 'none'; frame-ancestors 'none'"
    )
});

/// A label in the page's language.
pub(crate) fn t(lang: Lang, key: &str) -> &'static str {
    let cs = lang == Lang::Cs;
    match key {
        "topics" if cs => "Témata",
        "topics" => "Topics",
        "analyses" if cs => "Nejnovější analýzy",
        "analyses" => "Latest analyses",
        "subtopics" if cs => "Podtémata",
        "subtopics" => "Subtopics",
        "pages" if cs => "Přehledy",
        "pages" => "Overview pages",
        "topic_analyses" if cs => "Analýzy",
        "topic_analyses" => "Analyses",
        "updated" if cs => "aktualizováno",
        "updated" => "updated",
        "analysis" if cs => "Analýza",
        "analysis" => "Analysis",
        "overview" if cs => "Přehled",
        "overview" => "Overview",
        "digests" if cs => "Souhrny běhů",
        "digests" => "Run digests",
        "digest" if cs => "Souhrn běhu",
        "digest" => "Run digest",
        "markets" if cs => "Trhy",
        "markets" => "Markets",
        "as_of" if cs => "stav k",
        "as_of" => "as of",
        "series" if cs => "Řada",
        "series" => "Series",
        "last" if cs => "Poslední",
        "last" => "Last",
        "pages_reviews" if cs => "Přehledy a shrnutí témat",
        "pages_reviews" => "Overview pages and reviews",
        "series_list" if cs => "Řady",
        "series_list" => "Series",
        "superseded" if cs => "Tuto analýzu nahradila novější:",
        "superseded" => "This analysis was superseded by:",
        "news" if cs => "Zprávy",
        "news" => "News",
        "none" if cs => "Zatím nic.",
        "none" => "Nothing yet.",
        "not_found" if cs => "Stránka nenalezena",
        "not_found" => "Page not found",
        "not_found_text" if cs => "Tato stránka neexistuje nebo není veřejná.",
        _ => "This page does not exist or is not public.",
    }
}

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
    let title = escape(title);
    let desc = escape(&description(text));
    let robots = if site.indexable {
        "index, follow"
    } else {
        "noindex, nofollow"
    };
    let canonical = if site.indexable {
        let url = escape(&format!("{}{}", site.base, site.path(path)));
        format!(
            "<link rel=\"canonical\" href=\"{url}\"><meta property=\"og:url\" content=\"{url}\">"
        )
    } else {
        String::new()
    };
    format!(
        "<!doctype html>\n<html lang=\"{code}\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<meta name=\"robots\" content=\"{robots}\">{canonical}\
<title>{title}</title><meta name=\"description\" content=\"{desc}\">\
<meta property=\"og:type\" content=\"article\"><meta property=\"og:title\" content=\"{title}\">\
<meta property=\"og:site_name\" content=\"{name}\">\
<meta property=\"og:description\" content=\"{desc}\"><style>{CSS}</style></head>\
<body><nav><a href=\"{home}\">{name}</a></nav><main>{main}</main></body></html>\n",
        code = if site.lang == Lang::Cs { "cs" } else { "en" },
        name = escape(site.name),
        home = escape(&site.path("/")),
    )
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
        return format!("<p class=\"meta\">{}</p>", t(site.lang, "none"));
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
        digests = link(&site.path("/digests"), t(site.lang, "digests")),
        news = if news {
            format!(" · {}", link(&site.path("/news"), t(site.lang, "news")))
        } else {
            String::new()
        },
        about = if about.is_empty() {
            String::new()
        } else {
            format!("<p>{}</p>", escape(about))
        },
        th = t(site.lang, "topics"),
        tree = tree(site, topics),
        ah = t(site.lang, "analyses"),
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
        main.push_str(&format!("<h2>{}</h2><ul>", t(site.lang, "subtopics")));
        for c in &d.children {
            let href = site.path(&format!("/topics/{c}"));
            main.push_str(&format!("<li>{}</li>", link(&href, c)));
        }
        main.push_str("</ul>");
    }
    if !d.pages.is_empty() {
        main.push_str(&format!("<h2>{}</h2>", t(site.lang, "pages")));
        main.push_str(&page_list(site, &d.topic.slug, &d.pages));
    }
    main.push_str(&format!("<h2>{}</h2>", t(site.lang, "topic_analyses")));
    main.push_str(&analysis_list(site, analyses));
    let path = format!("/topics/{}", d.topic.slug);
    shell(site, &path, &d.topic.title, &d.description, &main)
}

/// An overview page.
pub fn page(site: &Site, p: &SharedPage, body_html: &str) -> String {
    let main = format!(
        "<header><p class=\"meta\">{kind} · {topic} · {updated} {date}</p><h1>{title}</h1>\
         </header><article>{body_html}</article>",
        kind = t(site.lang, "overview"),
        topic = link(&site.path(&format!("/topics/{}", p.topic)), &p.topic_title),
        updated = t(site.lang, "updated"),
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
            t(site.lang, "superseded"),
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
        kind = t(site.lang, "analysis"),
        updated = t(site.lang, "updated"),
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
    let title = t(lang, "not_found");
    format!(
        "<!doctype html>\n<html><head><meta charset=\"utf-8\">\
<meta name=\"robots\" content=\"noindex, nofollow\"><title>{title}</title></head>\
<body><h1>{title}</h1><p>{}</p></body></html>\n",
        t(lang, "not_found_text")
    )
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
