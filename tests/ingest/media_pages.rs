//! Test server routes for the image proxy: an article with images, images
//! (true and false ones), and a feed whose content carries an image.

use axum::Router;
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;

use crate::server::{St, channel, xml};

/// A 1×1 PNG's first bytes (enough for the signature check).
pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";

pub fn routes() -> Router<St> {
    Router::new()
        .route("/img/article", get(article))
        .route("/img/feed", get(feed))
        .route("/img/dot.png", get(png))
        .route("/img/plain", get(png_as_text))
        .route("/img/pic.svg", get(svg))
        .route("/img/page.png", get(html_as_png))
        .route("/img/big.png", get(big))
        .route(
            "/img/moved.png",
            get(|| async { Redirect::temporary("/img/dot.png") }),
        )
}

/// Relative image URLs resolve against the page (`http://localhost:{port}`).
const BODY: &str = "<html><body><article><h1>Pictures</h1><p>The story with pictures.</p>\
    <p><img src=\"/img/dot.png\" alt=\"Dot\"> <img src=\"/img/pic.svg\" alt=\"Svg\"> \
    <img src=\"/img/page.png\" alt=\"Page\"> <img src=\"/img/big.png\" alt=\"Big\"> \
    <img src=\"/img/plain\" alt=\"Plain\"> <img src=\"/img/moved.png\" alt=\"Moved\"> \
    <img src=\"data:image/png;base64,AAAA\" alt=\"Data\"></p></article></body></html>";

async fn article() -> Response {
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], BODY).into_response()
}

/// One item whose content (long enough to be the article) shows `dot.png`.
async fn feed(State(s): State<St>) -> Response {
    let text = "Words of the feed's own article. ".repeat(60);
    let content = format!(
        "<p>{text}</p><p><img src=\"{}/img/dot.png\" alt=\"Dot\"></p>",
        s.local
    );
    let item = format!(
        "<item><title>Fed</title><link>{}/img/fed</link><guid>fed</guid>\
         <pubDate>Tue, 01 Dec 2026 10:00:00 GMT</pubDate>\
         <content:encoded><![CDATA[{content}]]></content:encoded></item>",
        s.local
    );
    let rss = channel("Images", &[item]).replace(
        "<rss version=\"2.0\">",
        "<rss version=\"2.0\" xmlns:content=\"http://purl.org/rss/1.0/modules/content/\">",
    );
    xml(rss)
}

async fn png() -> Response {
    ([(header::CONTENT_TYPE, "image/png")], PNG).into_response()
}

/// A PNG labelled `text/plain`: the bytes decide.
async fn png_as_text() -> Response {
    ([(header::CONTENT_TYPE, "text/plain")], PNG).into_response()
}

async fn svg() -> Response {
    let body = r#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#;
    ([(header::CONTENT_TYPE, "image/svg+xml")], body).into_response()
}

/// HTML labelled `image/png`.
async fn html_as_png() -> Response {
    let body = "<html><script>alert(1)</script></html>";
    ([(header::CONTENT_TYPE, "image/png")], body).into_response()
}

/// A PNG over the 5 MiB cap, without a `Content-Length` (streamed).
async fn big() -> Response {
    let chunks = (0..7).map(|i| {
        let chunk = if i == 0 {
            PNG.to_vec()
        } else {
            vec![0u8; 1024 * 1024]
        };
        Ok::<_, std::io::Error>(chunk)
    });
    let body = axum::body::Body::from_stream(futures::stream::iter(chunks));
    ([(header::CONTENT_TYPE, "image/png")], body).into_response()
}
