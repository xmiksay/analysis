//! An in-process feed and article server on 127.0.0.1 (a fresh port per
//! test). Feed items link to `http://localhost:{port}/…` (a domain name, as
//! news URLs need) or to `*.example` hosts that are never fetched.

use std::io::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use flate2::Compression;
use flate2::write::GzEncoder;

use crate::{media_pages, pages, pdf_pages, site_pages};

const MIB: usize = 1024 * 1024;

#[derive(Default)]
pub struct Knobs {
    /// `/flaky` answers 500 while set.
    pub failing: AtomicBool,
    /// `/moving` links its one item to `/moved/{n}`.
    pub moving: AtomicU32,
    /// `304` answers of `/etag`.
    pub not_modified: AtomicU32,
    /// Requests of `/article/…`.
    pub article_hits: AtomicU32,
    /// Requests of `/img/dot.png`.
    pub image_hits: AtomicU32,
    /// The `Accept` header of the last article request.
    pub article_accept: Mutex<Option<String>>,
    /// Requests of `/site/…`.
    pub seen: site_pages::Seen,
}

#[derive(Clone)]
pub struct St {
    /// `http://localhost:{port}`.
    pub local: String,
    pub knobs: Arc<Knobs>,
}

pub struct Server {
    /// `http://127.0.0.1:{port}`.
    pub base: String,
    /// `http://localhost:{port}`.
    pub local: String,
    pub knobs: Arc<Knobs>,
}

impl Server {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let local = format!("http://localhost:{port}");
        let knobs = Arc::new(Knobs::default());
        let st = St {
            local: local.clone(),
            knobs: knobs.clone(),
        };
        let app = Router::new()
            .route("/rss", get(rss))
            .route("/atom", get(atom))
            .route("/rdf", get(rdf))
            .route("/etag", get(etag))
            .route("/redirect/{n}", get(redirect))
            .route("/flaky", get(flaky))
            .route("/slow", get(slow))
            .route("/big", get(big))
            .route("/bomb", get(bomb))
            .route("/shared/{feed}", get(shared))
            .route("/moving", get(moving))
            .route("/ignore", get(ignore))
            .route("/controls", get(controls))
            .route("/articles", get(articles))
            .route("/article/{n}", get(article))
            .route("/pdf", get(pdf))
            .route("/md", get(pages::markdown))
            .route("/heavy", get(pages::heavy))
            .route("/content", get(pages::content))
            .route("/entry-bomb", get(pages::entry_bomb))
            .merge(site_pages::routes())
            .merge(media_pages::routes())
            .merge(pdf_pages::routes())
            .with_state(st);
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self {
            base: format!("http://127.0.0.1:{port}"),
            local,
            knobs,
        }
    }

    /// A feed URL of this server.
    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }
}

pub fn xml(body: String) -> Response {
    ([(header::CONTENT_TYPE, "application/rss+xml")], body).into_response()
}

pub fn item(title: &str, link: &str, guid: Option<&str>, date: &str) -> String {
    let guid = guid
        .map(|g| format!("<guid>{g}</guid>"))
        .unwrap_or_default();
    format!(
        "<item><title>{title}</title><link>{link}</link>{guid}<pubDate>{date}</pubDate>\
         <description>&lt;p&gt;About {title}&lt;/p&gt;</description></item>"
    )
}

pub fn channel(title: &str, items: &[String]) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?><rss version="2.0"><channel><title>{title}</title>{}</channel></rss>"#,
        items.concat()
    )
}

/// Three items on `localhost` (articles), published on Dec 1, 3 and 2.
async fn rss(State(s): State<St>) -> Response {
    let l = &s.local;
    xml(channel(
        "Local News",
        &[
            item(
                "One",
                &format!("{l}/article/1"),
                Some("g1"),
                "Tue, 01 Dec 2026 10:00:00 GMT",
            ),
            item(
                "Three",
                &format!("{l}/article/3"),
                Some("g3"),
                "Thu, 03 Dec 2026 10:00:00 GMT",
            ),
            item(
                "Two",
                &format!("{l}/article/2"),
                Some("g2"),
                "Wed, 02 Dec 2026 10:00:00 GMT",
            ),
        ],
    ))
}

async fn atom() -> Response {
    let body = r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom">
        <title>Atom News</title><id>urn:atom</id><updated>2026-12-02T00:00:00Z</updated>
        <entry><id>urn:a1</id><title>A1</title><updated>2026-12-02T00:00:00Z</updated>
          <link href="https://atom.example/a1"/><summary>S</summary></entry>
        <entry><id>urn:a2</id><title>A2</title><updated>2026-12-01T00:00:00Z</updated>
          <link href="https://atom.example/a2"/></entry></feed>"#;
    ([(header::CONTENT_TYPE, "application/atom+xml")], body).into_response()
}

async fn rdf() -> Response {
    let body = r#"<?xml version="1.0"?><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns="http://purl.org/rss/1.0/">
        <channel rdf:about="https://rdf.example/"><title>RDF News</title><link>https://rdf.example/</link></channel>
        <item rdf:about="https://rdf.example/1"><title>R1</title><link>https://rdf.example/1</link></item>
        </rdf:RDF>"#;
    ([(header::CONTENT_TYPE, "application/rdf+xml")], body).into_response()
}

async fn etag(State(s): State<St>, headers: HeaderMap) -> Response {
    if headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        == Some("\"v1\"")
    {
        s.knobs.not_modified.fetch_add(1, Ordering::Relaxed);
        return StatusCode::NOT_MODIFIED.into_response();
    }
    let body = channel(
        "Etag",
        &[item(
            "E",
            "https://etag.example/1",
            Some("e1"),
            "Tue, 01 Dec 2026 10:00:00 GMT",
        )],
    );
    (
        [
            (header::CONTENT_TYPE, "application/rss+xml"),
            (header::ETAG, "\"v1\""),
            (header::LAST_MODIFIED, "Tue, 01 Dec 2026 10:00:00 GMT"),
        ],
        body,
    )
        .into_response()
}

/// `/redirect/{n}` → … → `/redirect/0` → `/atom`: `n + 1` redirects.
async fn redirect(Path(n): Path<u32>) -> Redirect {
    match n {
        0 => Redirect::temporary("/atom"),
        n => Redirect::temporary(&format!("/redirect/{}", n - 1)),
    }
}

async fn flaky(State(s): State<St>) -> Response {
    if s.knobs.failing.load(Ordering::Relaxed) {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    atom().await
}

async fn slow() -> Response {
    tokio::time::sleep(Duration::from_secs(60)).await;
    atom().await
}

/// 11 MiB streamed without a `Content-Length`.
async fn big() -> Response {
    let chunks = (0..11).map(|_| Ok::<_, std::io::Error>(vec![b' '; MIB]));
    (
        [(header::CONTENT_TYPE, "application/rss+xml")],
        Body::from_stream(futures::stream::iter(chunks)),
    )
        .into_response()
}

/// 64 MiB of spaces, gzip-compressed to a few dozen KiB.
async fn bomb() -> Response {
    let mut gz = GzEncoder::new(Vec::new(), Compression::best());
    let zeros = vec![b' '; MIB];
    for _ in 0..64 {
        gz.write_all(&zeros).expect("gzip");
    }
    let body = gz.finish().expect("gzip");
    (
        [
            (header::CONTENT_TYPE, "application/rss+xml"),
            (header::CONTENT_ENCODING, "gzip"),
        ],
        body,
    )
        .into_response()
}

/// The same story in two feeds (other GUIDs, the URL differing only by `www.`
/// and a tracking parameter), plus one item of each feed's own.
async fn shared(Path(feed): Path<String>) -> Response {
    let link = if feed == "a" {
        "https://www.news.example/story?utm_source=a".to_string()
    } else {
        "https://news.example/story".to_string()
    };
    xml(channel(
        &format!("Shared {feed}"),
        &[
            item(
                "Story",
                &link,
                Some(&format!("{feed}-story")),
                "Tue, 01 Dec 2026 10:00:00 GMT",
            ),
            item(
                "Own",
                &format!("https://news.example/{feed}"),
                None,
                "Tue, 01 Dec 2026 11:00:00 GMT",
            ),
        ],
    ))
}

/// One item (GUID `m1`) whose link changes with `Knobs::moving`.
async fn moving(State(s): State<St>) -> Response {
    let n = s.knobs.moving.load(Ordering::Relaxed);
    xml(channel(
        "Moving",
        &[item(
            "M",
            &format!("https://moving.example/{n}"),
            Some("m1"),
            "Tue, 01 Dec 2026 10:00:00 GMT",
        )],
    ))
}

/// One item on `ignored.example`, one on `localhost` (an article).
async fn ignore(State(s): State<St>) -> Response {
    xml(channel(
        "Mixed",
        &[
            item(
                "Ignored",
                "https://ignored.example/x",
                Some("i1"),
                "Tue, 01 Dec 2026 10:00:00 GMT",
            ),
            item(
                "Kept",
                &format!("{}/article/7", s.local),
                Some("i2"),
                "Tue, 01 Dec 2026 10:00:00 GMT",
            ),
        ],
    ))
}

/// NULs and other C0 controls (raw bytes) in the feed title and an entry's
/// title, guid, link and summary, next to an oversized and a clean entry.
async fn controls(State(s): State<St>) -> Response {
    let poisoned = format!(
        "<item><title>Bad\0 \x01title\r\nhere</title><link>{}/article/8\0x</link>\
         <guid>g\0\x02 8</guid><description>Sum\0mary\x0b\r\nline</description></item>",
        s.local
    );
    let clean = item(
        "Clean",
        &format!("{}/article/9", s.local),
        Some("g9"),
        "Tue, 01 Dec 2026 10:00:00 GMT",
    );
    // A link over the 2048-byte URL cap.
    let long = format!("{}/article/{}", s.local, "a".repeat(3000));
    let oversized = item(
        "Oversized",
        &long,
        Some("g10"),
        "Tue, 01 Dec 2026 10:00:00 GMT",
    );
    xml(channel("Ctl\0\x1f Feed", &[poisoned, oversized, clean]))
}

/// An HTML article, a PDF and a missing page.
async fn articles(State(s): State<St>) -> Response {
    let l = &s.local;
    xml(channel(
        "Articles",
        &[
            item(
                "Html",
                &format!("{l}/article/1"),
                Some("a1"),
                "Tue, 01 Dec 2026 10:00:00 GMT",
            ),
            item(
                "Pdf",
                &format!("{l}/pdf"),
                Some("a2"),
                "Tue, 01 Dec 2026 10:00:00 GMT",
            ),
            item(
                "Missing",
                &format!("{l}/missing"),
                Some("a3"),
                "Tue, 01 Dec 2026 10:00:00 GMT",
            ),
        ],
    ))
}

async fn article(State(s): State<St>, Path(n): Path<u32>, headers: HeaderMap) -> Response {
    s.knobs.article_hits.fetch_add(1, Ordering::Relaxed);
    pages::record_accept(&s, &headers);
    let para = format!(
        "Article {n} explains the matter in detail, with enough words for readability to keep it. "
    )
    .repeat(10);
    let body = format!(
        "<html><head><title>Article {n}</title><script>tracker()</script></head><body>\
         <nav><a href='/'>Home</a> <a href='/about'>About</a></nav>\
         <article><h1>Article {n}</h1><p>{para}</p><p onclick='steal()'>{para} \
         <a href='/related'>related</a> <a href='javascript:alert(1)'>bad</a></p>\
         <iframe src='https://ads.example/'></iframe></article>\
         <footer>Copyright footer</footer></body></html>"
    );
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], body).into_response()
}

async fn pdf() -> Response {
    ([(header::CONTENT_TYPE, "application/pdf")], "%PDF-1.4 ...").into_response()
}
