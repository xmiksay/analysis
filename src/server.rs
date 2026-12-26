//! The HTTP server with its limits: hyper's HTTP/1 header-read timeout
//! (axum's `serve` sets no timer, so hyper never enforces one) and a request
//! timeout over the router ([`request_timeout`]). Graceful: when `signal`
//! resolves no new connection is accepted and the open ones finish their
//! requests (bounded by the caller, `shutdown::bounded`).

use std::future::Future;
use std::pin::pin;
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto;
use hyper_util::server::graceful::GracefulShutdown;
use hyper_util::service::TowerToHyperService;
use tokio::net::TcpListener;

use crate::error::AppError;

/// How long a client may take to send a request's headers; also how long an
/// idle keep-alive connection stays open (hyper starts the clock when it
/// waits for the next request). Hyper's own default, effective once a timer
/// is set.
pub const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// The longest a request may take, then `503 unavailable` (its handler is
/// dropped, an open transaction rolled back). Above the longest legitimate
/// route but the uploads: a PDF (share / export: 10 s for a render slot +
/// 60 s for mdcast), an MCP tool call (a REST handler), a feed's poll now
/// (20 s fetch), the image proxy (2 s + 10 s).
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
const _: () = assert!(
    REQUEST_TIMEOUT.as_secs()
        > crate::mdcast::QUEUE_WAIT.as_secs() + crate::mdcast::TIMEOUT.as_secs()
);

/// Serves `app` on `listener` until `signal`, then drains the open
/// connections.
pub async fn serve(listener: TcpListener, app: Router, signal: impl Future<Output = ()>) {
    serve_with(listener, app, signal, HEADER_READ_TIMEOUT).await;
}

async fn serve_with(
    listener: TcpListener,
    app: Router,
    signal: impl Future<Output = ()>,
    header_read: Duration,
) {
    let mut builder = auto::Builder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(header_read);
    let graceful = GracefulShutdown::new();
    let mut signal = pin!(signal);
    loop {
        let stream = tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => stream,
                Err(e) => {
                    // Out of file descriptors and the like: let it pass.
                    tracing::warn!(error = %e, "accept a connection");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                }
            },
            () = &mut signal => break,
        };
        let service = TowerToHyperService::new(app.clone());
        let conn = builder
            .serve_connection_with_upgrades(TokioIo::new(stream), service)
            .into_owned();
        let conn = graceful.watch(conn);
        tokio::spawn(async move {
            if let Err(e) = conn.await {
                tracing::debug!(error = %e, "connection ended");
            }
        });
    }
    drop(listener);
    graceful.shutdown().await;
}

/// The attachment uploads: bounded by their own limits instead (a slot within
/// 30 s, the body within 5 min and without a 30 s pause, a PDF extraction
/// within 60 s; `attachments::routes::upload`).
fn exempt(method: &Method, path: &str) -> bool {
    method == Method::POST && matches!(path, "/api/attachments" | "/api/attachments/from-url")
}

/// The request within `limit` (the router's layer: [`REQUEST_TIMEOUT`]),
/// else `503 unavailable`.
pub async fn request_timeout(State(limit): State<Duration>, req: Request, next: Next) -> Response {
    if exempt(req.method(), req.uri().path()) {
        return next.run(req).await;
    }
    match tokio::time::timeout(limit, next.run(req)).await {
        Ok(res) => res,
        Err(_) => AppError::Unavailable(anyhow::anyhow!(
            "the request took longer than {} s",
            limit.as_secs_f32()
        ))
        .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::StatusCode;
    use axum::middleware;
    use axum::routing::{get, post};
    use tower::ServiceExt as _;

    use super::*;

    async fn slow() -> &'static str {
        tokio::time::sleep(Duration::from_millis(200)).await;
        "done"
    }

    fn app() -> Router {
        Router::new()
            .route("/api/slow", get(slow))
            .route("/api/fast", get(|| async { "fast" }))
            .route("/api/attachments", post(slow))
            .layer(middleware::from_fn_with_state(
                Duration::from_millis(20),
                request_timeout,
            ))
    }

    async fn status(method: Method, uri: &str) -> StatusCode {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .expect("request");
        app().oneshot(req).await.expect("response").status()
    }

    #[tokio::test]
    async fn a_slow_request_is_cut_off_but_an_upload() {
        assert_eq!(
            status(Method::GET, "/api/slow").await,
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(
            status(Method::POST, "/api/attachments").await,
            StatusCode::OK
        );
    }

    /// A server of `app()` on a free port with a 100 ms header-read timeout:
    /// its address and the sender that stops it.
    async fn running() -> (
        std::net::SocketAddr,
        tokio::sync::oneshot::Sender<()>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("address");
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let signal = async move {
            let _ = stopped.await;
        };
        let task = tokio::spawn(serve_with(
            listener,
            app(),
            signal,
            Duration::from_millis(100),
        ));
        (addr, stop, task)
    }

    async fn exchange(addr: std::net::SocketAddr, request: &[u8]) -> String {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let mut stream = tokio::net::TcpStream::connect(addr).await.expect("connect");
        stream.write_all(request).await.expect("write");
        let mut out = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut out))
            .await
            .expect("the server closes the connection")
            .expect("read");
        String::from_utf8_lossy(&out).into_owned()
    }

    #[tokio::test]
    async fn serves_closes_slow_headers_and_stops() {
        let (addr, stop, task) = running().await;
        let ok = exchange(
            addr,
            b"GET /api/fast HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n",
        )
        .await;
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        // Headers never finished: the connection is closed, no request served.
        let cut = exchange(addr, b"GET /api/fast HTTP/1.1\r\nhost: x\r\n").await;
        assert!(!cut.contains("200"), "{cut}");
        stop.send(()).expect("stop");
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .expect("drained")
            .expect("served");
    }

    #[test]
    fn only_the_uploads_are_exempt() {
        assert!(exempt(&Method::POST, "/api/attachments/from-url"));
        assert!(!exempt(&Method::GET, "/api/attachments"));
        assert!(!exempt(&Method::POST, "/api/mcp"));
    }
}
