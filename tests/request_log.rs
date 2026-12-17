//! Request logging under the default filter: one INFO line per response with
//! method, path (never the query string), status and latency.

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use analysis::app::DEFAULT_LOG;
use common::{app_without_db, get};
use tracing_subscriber::EnvFilter;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log buffer").extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Logs of the requests to `uris`, through the full router, with the default filter.
async fn logs_of(uris: &[&str]) -> String {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::new(DEFAULT_LOG))
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    // Current-thread runtime: every span and event of the request stays on this thread.
    let _guard = tracing::subscriber::set_default(subscriber);
    for uri in uris {
        get(app_without_db().await, uri).await;
    }
    let bytes = captured.0.lock().expect("log buffer").clone();
    String::from_utf8(bytes).expect("utf-8 logs")
}

#[tokio::test]
async fn response_is_logged_at_info_without_query() {
    let logs = logs_of(&["/api/nope?token=s3cret"]).await;
    let line = logs
        .lines()
        .find(|l| l.contains("finished processing request"))
        .unwrap_or_else(|| panic!("no response line in:\n{logs}"));
    assert!(line.contains(" INFO "), "{line}");
    assert!(line.contains("method=GET"), "{line}");
    assert!(line.contains("path=/api/nope"), "{line}");
    assert!(line.contains("status=404"), "{line}");
    assert!(line.contains("latency="), "{line}");
    assert!(!logs.contains("s3cret"), "{logs}");
}

#[tokio::test]
async fn server_error_is_not_logged_twice() {
    let logs = logs_of(&["/api/health"]).await;
    assert!(logs.contains("status=503"), "{logs}");
    // The cause is AppError's one WARN line; TraceLayer adds no ERROR line.
    assert_eq!(logs.matches(" WARN ").count(), 1, "{logs}");
    assert!(!logs.contains(" ERROR "), "{logs}");
}

#[tokio::test]
async fn invitation_tokens_are_redacted() {
    let logs = logs_of(&["/api/invitations/s3cret/accept", "/invite/s3cret"]).await;
    assert!(
        logs.contains("path=/api/invitations/<redacted>/accept"),
        "{logs}"
    );
    assert!(logs.contains("path=/invite/<redacted>"), "{logs}");
    assert!(!logs.contains("s3cret"), "{logs}");
}
