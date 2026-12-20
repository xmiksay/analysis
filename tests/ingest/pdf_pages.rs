//! Test server routes for attachments: the fixture PDF (sent as a generic
//! type: the bytes decide), a corrupt one, one with too many pages, a PDF and
//! a file over the caps, HTML pages (one behind a redirect, one known only
//! by its `Content-Type`), and a feed whose articles are PDFs.

use axum::Router;
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;

use crate::server::{St, channel, item, xml};

/// A one-page PDF: a heading, two lines of text and a 16×16 image.
pub const REPORT: &[u8] = include_bytes!("../fixtures/report.pdf");
const MIB: usize = 1024 * 1024;

pub fn routes() -> Router<St> {
    Router::new()
        .route(
            "/files/report.pdf",
            get(|| async { octets(REPORT.to_vec()) }),
        )
        .route("/files/copy", get(|| async { octets(REPORT.to_vec()) }))
        .route(
            "/files/corrupt.pdf",
            get(|| async { octets(b"%PDF-1.4\nnot really a pdf".to_vec()) }),
        )
        .route("/files/pages.pdf", get(|| async { octets(pages(301)) }))
        .route("/files/big.pdf", get(|| async { octets(padded(6 * MIB)) }))
        .route(
            "/files/huge.pdf",
            get(|| async { octets(padded(51 * MIB)) }),
        )
        .route("/files/big.html", get(big_html))
        .route(
            "/files/docs/page",
            get(|| async {
                let html = "<html><body><h1>Page</h1><a href=\"../other\">other</a></body></html>";
                ([(header::CONTENT_TYPE, "text/html")], html).into_response()
            }),
        )
        .route(
            "/files/moved",
            get(|| async { Redirect::temporary("/files/deep/dir/page") }),
        )
        .route(
            "/files/deep/dir/page",
            get(|| async {
                let html = "<html><h1>Moved</h1><a href=\"../other\">other</a></html>";
                ([(header::CONTENT_TYPE, "text/html")], html).into_response()
            }),
        )
        .route(
            "/files/fragment",
            get(|| async {
                let html = "<p>A <a href=\"x\">fragment</a></p>";
                ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], html).into_response()
            }),
        )
        .route("/pdfs", get(feed))
}

fn octets(bytes: Vec<u8>) -> Response {
    ([(header::CONTENT_TYPE, "application/octet-stream")], bytes).into_response()
}

/// A PDF signature and `len` bytes in all (not a readable PDF).
fn padded(len: usize) -> Vec<u8> {
    let mut b = b"%PDF-1.4\n".to_vec();
    b.resize(len, b' ');
    b
}

async fn big_html() -> Response {
    let body = format!("<html><body><p>{}</p></body></html>", "x".repeat(6 * MIB));
    ([(header::CONTENT_TYPE, "text/html")], body).into_response()
}

/// A valid PDF of `n` empty pages (one shared content stream).
pub fn pages(n: usize) -> Vec<u8> {
    sized_pages(n, 100)
}

/// A valid PDF of `n` empty pages of `side` × `side` points.
pub fn sized_pages(n: usize, side: u32) -> Vec<u8> {
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", i + 4)).collect();
    let mut objs = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")),
        "<< /Length 0 >>\nstream\n\nendstream".to_string(),
    ];
    for _ in 0..n {
        objs.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {side} {side}] /Contents 3 0 R >>"
        ));
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for off in offsets {
        out.extend(format!("{off:010} 00000 n \n").bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .bytes(),
    );
    out
}

/// Two articles of the same PDF bytes, a big one and a corrupt one.
async fn feed(State(s): State<St>) -> Response {
    let l = &s.local;
    let date = "Tue, 01 Dec 2026 10:00:00 GMT";
    xml(channel(
        "Pdfs",
        &[
            item("Report", &format!("{l}/files/report.pdf"), Some("p1"), date),
            item("Copy", &format!("{l}/files/copy"), Some("p2"), date),
            item("Big", &format!("{l}/files/big.pdf"), Some("p3"), date),
            item("Huge", &format!("{l}/files/huge.pdf"), Some("p4"), date),
            item(
                "Large page",
                &format!("{l}/files/big.html"),
                Some("p5"),
                date,
            ),
        ],
    ))
}
