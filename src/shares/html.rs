//! The public page of a share (pure): server-rendered HTML of its snapshot.
//! Raw HTML in the markdown is shown as text, links only to `http(s)` /
//! `mailto:` (others become their label), images only the share's own frozen
//! ones; minimal inline CSS allowed by its hash in a strict CSP; `noindex`;
//! labels in Czech or English by `Accept-Language`.

use std::sync::LazyLock;

use chrono::{DateTime, Utc};

use super::snapshot::{local_image, public_link};
use crate::domain::kinds::ShareKind;
use crate::public_html::{self as kit, Head, Label, Lang, body_with, escape, page_css};

/// The label of a share's kind.
fn kind_label(kind: ShareKind) -> Label {
    match kind {
        ShareKind::Analysis => Label::Analysis,
        ShareKind::News => Label::NewsItem,
        ShareKind::OverviewPage => Label::Overview,
        ShareKind::Review => Label::Review,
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

const CSS: &str = page_css!("", "", "", "");

/// The CSP of the page: nothing but its own images and its inline style.
pub static CSP: LazyLock<String> = LazyLock::new(|| kit::csp(CSS));

/// The whole page.
pub fn render(page: &Page, lang: Lang) -> String {
    let title = escape(page.title);
    let date = page.snapshot_at.format("%Y-%m-%d");
    let source = page.source_url.map_or_else(String::new, |u| {
        let u = escape(u);
        format!(
            "<p class=\"meta\">{}: <a href=\"{u}\" rel=\"nofollow noopener noreferrer\">{u}</a></p>",
            lang.label(Label::Source)
        )
    });
    let pdf = if page.pdf {
        format!(
            "<p><a href=\"/s/{}/pdf\">{}</a></p>",
            escape(page.token),
            lang.label(Label::DownloadPdf)
        )
    } else {
        String::new()
    };
    let main = format!(
        "<main><header><p class=\"meta\">{kind} · {snapshot} {date}</p><h1>{title}</h1>{source}\
{pdf}</header><article>{body}</article></main>",
        kind = lang.label(kind_label(page.kind)),
        snapshot = lang.label(Label::SnapshotOf),
        body = body(page.markdown, page.token),
    );
    let head = Head {
        lang,
        indexable: false,
        canonical: None,
        title: page.title,
        text: page.markdown,
        site_name: None,
        css: CSS,
    };
    kit::document(&head, &main)
}

/// The snapshot's markdown as HTML (see the module docs).
pub fn body(md: &str, token: &str) -> String {
    body_with(md, public_link, |src| {
        local_image(src).map(|(sha, _)| format!("/s/{token}/img/{sha}"))
    })
}

#[cfg(test)]
#[path = "html_tests.rs"]
mod tests;
