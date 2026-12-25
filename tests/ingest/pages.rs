//! More routes of the test server: a markdown article, a heavy page, a feed
//! carrying full content and an entry bomb.

use std::sync::atomic::Ordering;

use axum::extract::State;
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};

use crate::server::{St, channel, xml};

pub fn record_accept(s: &St, headers: &HeaderMap) {
    let accept = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    if let Ok(mut a) = s.knobs.article_accept.lock() {
        *a = accept;
    }
}

/// A markdown answer (content negotiation) with active content in it.
pub async fn markdown(State(s): State<St>, headers: HeaderMap) -> Response {
    s.knobs.article_hits.fetch_add(1, Ordering::Relaxed);
    record_accept(&s, &headers);
    let body = "# Markdown article\n\nPlain **text** explains it.\n\n\
                <script>tracker()</script> <img src=x onerror=\"steal()\">\n\n\
                [bad](javascript:alert(1)) [rel](/related)\n";
    (
        [(header::CONTENT_TYPE, "text/markdown; charset=utf-8")],
        body,
    )
        .into_response()
}

/// About 3 MiB of HTML: its conversion takes far longer than a millisecond.
pub async fn heavy() -> Response {
    let body = format!(
        "<html><body>{}</body></html>",
        "<p>Some <b>text</b> <a href='/x'>link</a></p>".repeat(60_000)
    );
    ([(header::CONTENT_TYPE, "text/html")], body).into_response()
}

fn content_item(title: &str, link: &str, content: Option<&str>) -> String {
    let content = content
        .map(|c| format!("<content:encoded><![CDATA[{c}]]></content:encoded>"))
        .unwrap_or_default();
    format!(
        "<item><title>{title}</title><link>{link}</link><guid>{title}</guid>\
         <description>About {title}</description>{content}</item>"
    )
}

/// `Full` (2000+ characters of content), `Teaser` (a short one) and `Bare`
/// (none), each linking an article of this server.
pub async fn content(State(s): State<St>) -> Response {
    let l = &s.local;
    let long = format!(
        "<p>{}</p><script>evil()</script>",
        "Full story text. ".repeat(130)
    );
    let rss = channel(
        "Content",
        &[
            content_item("Full", &format!("{l}/article/21"), Some(&long)),
            content_item(
                "Teaser",
                &format!("{l}/article/22"),
                Some("<p>Read more…</p>"),
            ),
            content_item("Bare", &format!("{l}/article/23"), None),
        ],
    );
    // `channel` declares no namespaces: the content module's goes on the root.
    xml(rss.replacen(
        "<rss version=\"2.0\">",
        "<rss version=\"2.0\" xmlns:content=\"http://purl.org/rss/1.0/modules/content/\">",
        1,
    ))
}

/// An entry bomb: ~5 MiB of `<item/>` (700 000 empty entries).
pub async fn entry_bomb() -> Response {
    xml(channel("Bomb", &["<item/>".repeat(700_000)]))
}
