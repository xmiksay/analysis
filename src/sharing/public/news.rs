//! A public space's news while it shares them (phase 15): `/p/{space}/news`,
//! the latest 50, each linking to its original (external, so not in the
//! sitemap). The page's HTML is pure ([`list_html`]).

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;

use super::html::{Site, date, link, shell};
use super::{html_response, or_gone, site};
use crate::app::AppState;
use crate::error::AppError;
use crate::public_html::{Label, Lang, description, escape};
use crate::shares::snapshot::safe_url;
use crate::sharing::read::{self, Style};
use crate::sharing::scope;
use crate::sharing::views::{SharedNewsItem, SharedNewsQuery};

/// Items on the page.
const LATEST: u64 = 50;

/// An item's title as a link to its original (text when the URL is not
/// `http(s)`); the reader leaves this site.
fn original(item: &SharedNewsItem) -> String {
    match safe_url(&item.url) {
        Some(url) => format!(
            "<a href=\"{}\" rel=\"nofollow noopener noreferrer\">{}</a>",
            escape(&url),
            escape(&item.title)
        ),
        None => escape(&item.title),
    }
}

/// `/p/{slug}/news`: the latest items — title (its original), domain, date,
/// topics, summary.
pub fn list_html(site: &Site, items: &[SharedNewsItem]) -> String {
    let mut main = format!("<header><h1>{}</h1></header>", site.label(Label::News));
    if items.is_empty() {
        main.push_str(&format!(
            "<p class=\"meta\">{}</p>",
            site.label(Label::Nothing)
        ));
    } else {
        main.push_str("<ul>");
        for n in items {
            let topics: Vec<String> = n
                .topics
                .iter()
                .map(|tp| link(&site.path(&format!("/topics/{}", tp.slug)), &tp.title))
                .collect();
            let mut meta = vec![
                escape(&n.domain),
                date(n.published_at.unwrap_or(n.created_at)),
            ];
            if !topics.is_empty() {
                meta.push(topics.join(", "));
            }
            let summary = description(&n.summary);
            main.push_str(&format!(
                "<li>{} <span class=\"meta\">{}</span>{}</li>",
                original(n),
                meta.join(" · "),
                if summary.is_empty() {
                    String::new()
                } else {
                    format!("<br>{}", escape(&summary))
                }
            ));
        }
        main.push_str("</ul>");
    }
    shell(site, "/news", site.label(Label::News), "", &main)
}

pub async fn list(
    State(state): State<AppState>,
    Path(space): Path<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let lang = Lang::from_headers(&headers);
    let r = async {
        let p = scope::public(&state.db, &space).await?;
        let q = SharedNewsQuery {
            limit: Some(LATEST),
            ..SharedNewsQuery::default()
        };
        let items = read::news(&state.db, &p, &Style::Web, &q).await?;
        let base = state.hosts.base_url();
        let body = list_html(&site(&base, &p, lang), &items.items);
        Ok(html_response(body, p.indexable()))
    };
    or_gone(r.await, lang)
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use uuid::Uuid;

    use super::*;
    use crate::domain::kinds::NewsStatus;
    use crate::sharing::views::SharedNewsLink;

    fn site() -> Site<'static> {
        Site {
            base: "https://analysis.test",
            slug: "pub",
            name: "Pub",
            indexable: false,
            lang: Lang::En,
        }
    }

    fn item(url: &str) -> SharedNewsItem {
        SharedNewsItem {
            id: Uuid::nil(),
            title: "Widgets <up>".into(),
            url: url.into(),
            domain: "news.example".into(),
            published_at: Utc.with_ymd_and_hms(2026, 12, 24, 8, 0, 0).single(),
            created_at: Utc::now(),
            summary: "Widgets **rose** [a](https://x.example)".into(),
            status: NewsStatus::Triaged,
            topics: vec![SharedNewsLink {
                slug: "t".into(),
                title: "Topic T".into(),
            }],
            analyses: Vec::new(),
            cross_links: Vec::new(),
        }
    }

    #[test]
    fn each_item_links_its_original() {
        let html = list_html(&site(), &[item("https://news.example/a?x=1&y=2")]);
        assert!(
            html.contains(
                "<a href=\"https://news.example/a?x=1&amp;y=2\" rel=\"nofollow noopener noreferrer\">\
                 Widgets &lt;up&gt;</a>"
            ),
            "{html}"
        );
        assert!(
            html.contains("news.example · 2026-12-24 · <a href=\"/p/pub/topics/t\">Topic T</a>"),
            "{html}"
        );
        assert!(html.contains("<br>Widgets rose a"), "plain summary: {html}");
        assert!(html.contains("<h1>News</h1>"), "{html}");
    }

    #[test]
    fn an_unsafe_url_is_text_and_an_empty_list_says_so() {
        let html = list_html(&site(), &[item("javascript:alert(1)")]);
        assert!(!html.contains("javascript:"), "{html}");
        assert!(html.contains("<li>Widgets &lt;up&gt; "), "{html}");
        let empty = list_html(&site(), &[]);
        assert!(empty.contains("Nothing yet."), "{empty}");
    }
}
