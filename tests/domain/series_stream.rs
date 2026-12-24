//! The connectors' streamed file read (`Fetcher::get_lines`, ČSÚ's CSV):
//! a stalled body fails after the idle timeout, a slow steady one is read.

use std::time::Duration;

use crate::series_stub::Stub;

#[tokio::test]
async fn a_streamed_file_fails_when_it_stalls() {
    use analysis::ingest::Fetcher;
    use analysis::ingest::fetch::{FetchError, Timeouts};

    let stub = Stub::start().await;
    let timeouts = Timeouts {
        series: Duration::from_millis(500),
        ..Timeouts::default()
    };
    let fetcher = Fetcher::with_timeouts(true, timeouts).expect("fetcher");
    let start = std::time::Instant::now();
    let got = fetcher
        .get_lines(&format!("{}/stall", stub.base), &[])
        .await;
    assert_eq!(got, Err(FetchError::Timeout));
    assert!(start.elapsed() < Duration::from_secs(4));
    // A slow but steady file is read whole (the total budget is the bulk one).
    let got = fetcher
        .get_lines(&format!("{}/steady", stub.base), &[])
        .await;
    assert_eq!(got.expect("steady"), ["head", "match"]);
}
