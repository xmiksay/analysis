//! Graceful shutdown: SIGINT / SIGTERM stop accepting connections, in-flight
//! requests drain for at most [`DRAIN`].

use std::future::Future;
use std::time::Duration;

use tokio::sync::oneshot;

/// Under k8s' default 30 s `terminationGracePeriodSeconds`, so the process
/// exits on its own (and logs it) before the kubelet's SIGKILL.
pub const DRAIN: Duration = Duration::from_secs(25);

/// Resolves on SIGINT (Ctrl-C) or SIGTERM (k8s pod stop).
pub async fn signal() {
    let interrupt = async {
        if let Err(e) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %e, "listen for SIGINT");
            std::future::pending::<()>().await;
        }
    };
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(e) => {
                tracing::error!(error = %e, "listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    tokio::select! {
        () = interrupt => tracing::info!("SIGINT received, shutting down"),
        () = terminate => tracing::info!("SIGTERM received, shutting down"),
    }
}

/// Runs `server` to completion, but gives up `limit` after `signalled` fires:
/// `None` means the drain timed out and the remaining requests are dropped.
/// A dropped sender (the server ended without a signal) sets no deadline.
pub async fn bounded<F: Future>(
    server: F,
    signalled: oneshot::Receiver<()>,
    limit: Duration,
) -> Option<F::Output> {
    let deadline = async {
        match signalled.await {
            Ok(()) => tokio::time::sleep(limit).await,
            Err(_) => std::future::pending().await,
        }
    };
    tokio::select! {
        out = server => Some(out),
        () = deadline => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: Duration = Duration::from_millis(20);

    #[tokio::test]
    async fn stuck_drain_is_cut_off_after_the_limit() {
        let (tx, rx) = oneshot::channel();
        tx.send(()).expect("receiver alive");
        let out = bounded(std::future::pending::<()>(), rx, LIMIT).await;
        assert!(out.is_none());
    }

    #[tokio::test]
    async fn finished_drain_returns_the_server_result() {
        let (tx, rx) = oneshot::channel();
        tx.send(()).expect("receiver alive");
        let server = async {
            tokio::time::sleep(LIMIT / 4).await;
            7
        };
        assert_eq!(bounded(server, rx, LIMIT * 10).await, Some(7));
    }

    #[tokio::test]
    async fn no_deadline_without_a_signal() {
        let (tx, rx) = oneshot::channel::<()>();
        drop(tx);
        let server = async {
            tokio::time::sleep(LIMIT * 3).await;
            "done"
        };
        assert_eq!(bounded(server, rx, LIMIT).await, Some("done"));
    }
}
