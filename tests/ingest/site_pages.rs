//! Test server routes for the source records: `/site/{file}` pages (with a
//! `.md` variant or not) and a feed of them, recording the request headers.

use std::sync::Mutex;

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use crate::server::{St, channel, item, xml};

/// `(path, User-Agent, Accept-Language)` of a request.
pub type Request = (String, Option<String>, Option<String>);

/// The `/site/…` requests, in order.
#[derive(Default)]
pub struct Seen {
    pub requests: Mutex<Vec<Request>>,
}

impl Seen {
    pub fn all(&self) -> Vec<Request> {
        self.requests.lock().expect("seen").clone()
    }

    /// The paths requested, in order.
    pub fn paths(&self) -> Vec<String> {
        self.all().into_iter().map(|(p, _, _)| p).collect()
    }
}

pub fn routes() -> Router<St> {
    Router::new()
        .route("/site/feed", get(feed))
        .route("/site/{file}", get(page))
}

fn record(s: &St, path: &str, headers: &HeaderMap) {
    let h = |name| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    };
    let entry = (
        path.to_string(),
        h(header::USER_AGENT),
        h(header::ACCEPT_LANGUAGE),
    );
    if let Ok(mut r) = s.knobs.seen.requests.lock() {
        r.push(entry);
    }
}

const PAGE: &str = "<html><head><title>T</title></head><body><nav>Menu Home</nav>\
    <article><h1>Story</h1><p>The story text. <span class=ad>Buy now</span></p></article>\
    <footer>Footer text</footer></body></html>";

fn typed(content_type: &'static str, body: &'static str) -> Response {
    ([(header::CONTENT_TYPE, content_type)], body).into_response()
}

/// `{name}.html` pages: `page` (no variant), `doc` (a `text/markdown`
/// variant), `txt` (a `text/plain` one), `htmlvar` (a variant answering
/// HTML), `gone` (none: 404).
async fn page(State(s): State<St>, Path(file): Path<String>, headers: HeaderMap) -> Response {
    record(&s, &format!("/site/{file}"), &headers);
    match file.as_str() {
        "doc.md" => typed(
            "text/markdown; charset=utf-8",
            "# Doc\n\nFrom the *variant*.",
        ),
        "txt.md" => typed("text/plain", "# Txt\n\nPlain variant."),
        "htmlvar.md" => typed("text/html", "<p>Not markdown</p>"),
        "index.md" => typed("text/markdown", "# Index"),
        f if f.ends_with(".md") => StatusCode::NOT_FOUND.into_response(),
        _ => typed("text/html; charset=utf-8", PAGE),
    }
}

/// Two items linking `/site/page.html` and `/site/doc.html`.
async fn feed(State(s): State<St>, headers: HeaderMap) -> Response {
    record(&s, "/site/feed", &headers);
    let l = &s.local;
    xml(channel(
        "Site",
        &[
            item(
                "Page",
                &format!("{l}/site/page.html"),
                Some("s1"),
                "Tue, 01 Dec 2026 10:00:00 GMT",
            ),
            item(
                "Doc",
                &format!("{l}/site/doc.html"),
                Some("s2"),
                "Tue, 01 Dec 2026 10:00:00 GMT",
            ),
        ],
    ))
}
