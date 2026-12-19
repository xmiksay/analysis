//! An in-process server on 127.0.0.1 standing in for the internet (images)
//! and for mdcast-server (`/v1/render` with the 409 blob negotiation,
//! `/v1/blobs`): nothing leaves the machine.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::extract::{Multipart, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use mdcast_client::mdcast_api::wire::{MissingBlob, MissingBlobsError, RenderMarkdownRequest};

/// A PNG by its signature (all the app checks).
pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR stub png";
pub const GIF: &[u8] = b"GIF89a\x01\0\x01\0 stub gif";
pub const TOKEN: &str = "stub-token";
/// Bytes of a `/big/{n}.png` image (under the image proxy's 5 MiB).
pub const BIG: usize = 5_000_000;

#[derive(Default)]
pub struct Seen {
    /// Every render request that got a PDF.
    pub renders: Mutex<Vec<RenderMarkdownRequest>>,
    /// Digests uploaded.
    blobs: Mutex<HashSet<String>>,
    pub uploads: AtomicUsize,
    pub image_hits: AtomicUsize,
    /// Answer renders with a 500 naming internals.
    pub fail: AtomicBool,
    /// Hold each render: `entered` is notified, then it waits for `release`.
    pub hold: AtomicBool,
    pub entered: tokio::sync::Notify,
    pub release: tokio::sync::Notify,
}

pub struct Stub {
    pub addr: SocketAddr,
    pub seen: Arc<Seen>,
}

impl Stub {
    pub async fn start() -> Self {
        let seen = Arc::new(Seen::default());
        let app = Router::new()
            .route("/img.png", get(png))
            .route(
                "/img.gif",
                get(|| async { ([(header::CONTENT_TYPE, "image/gif")], GIF) }),
            )
            .route("/big/{n}", get(big))
            .route("/v1/render", post(render))
            .route("/v1/blobs", post(blobs))
            .with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serve");
        });
        Self { addr, seen }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    pub fn renders(&self) -> usize {
        self.seen.renders.lock().expect("lock").len()
    }

    pub fn last_render(&self) -> RenderMarkdownRequest {
        self.seen
            .renders
            .lock()
            .expect("lock")
            .last()
            .cloned()
            .expect("a render")
    }
}

async fn png(State(seen): State<Arc<Seen>>) -> impl IntoResponse {
    seen.image_hits.fetch_add(1, Ordering::SeqCst);
    ([(header::CONTENT_TYPE, "image/png")], PNG)
}

/// A distinct PNG of [`BIG`] bytes per `n`.
async fn big(Path(n): Path<String>) -> impl IntoResponse {
    let mut body = PNG.to_vec();
    body.extend_from_slice(n.as_bytes());
    body.resize(BIG, b'.');
    ([(header::CONTENT_TYPE, "image/png")], body)
}

async fn render(
    State(seen): State<Arc<Seen>>,
    headers: HeaderMap,
    Json(req): Json<RenderMarkdownRequest>,
) -> Response {
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    if bearer != Some(&format!("Bearer {TOKEN}")) {
        return (StatusCode::UNAUTHORIZED, "no").into_response();
    }
    if seen.hold.load(Ordering::SeqCst) {
        seen.entered.notify_one();
        seen.release.notified().await;
    }
    if seen.fail.load(Ordering::SeqCst) {
        let body = serde_json::json!({"code": "internal", "message": "panic at /srv/secret.rs"});
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response();
    }
    let missing: Vec<MissingBlob> = {
        let have = seen.blobs.lock().expect("lock");
        req.assets
            .entries()
            .filter(|(_, d)| !have.contains(&d.to_string()))
            .map(|(k, d)| MissingBlob {
                key: k.to_string(),
                digest: d.clone(),
            })
            .collect()
    };
    if !missing.is_empty() {
        let body = MissingBlobsError {
            message: "missing".into(),
            missing,
        };
        return (StatusCode::CONFLICT, Json(body)).into_response();
    }
    let n = {
        let mut r = seen.renders.lock().expect("lock");
        r.push(req);
        r.len()
    };
    (
        [(header::CONTENT_TYPE, "application/pdf")],
        format!("%PDF-1.7\n% stub render {n}\n"),
    )
        .into_response()
}

async fn blobs(State(seen): State<Arc<Seen>>, mut form: Multipart) -> StatusCode {
    while let Ok(Some(field)) = form.next_field().await {
        let name = field.name().unwrap_or_default().to_string();
        let _ = field.bytes().await;
        seen.uploads.fetch_add(1, Ordering::SeqCst);
        seen.blobs.lock().expect("lock").insert(name);
    }
    StatusCode::NO_CONTENT
}
