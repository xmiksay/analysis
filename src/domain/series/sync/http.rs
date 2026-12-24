//! The connectors' HTTP: the ingest [`Fetcher`] (egress rule, timeout, size
//! cap) behind a gate per provider — one request at a time in this process
//! and a pause after each, so a provider's rate limit holds whatever runs
//! (the worker, manual syncs).

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::Instant;
use url::Url;

use crate::connectors::{Http, HttpError, Provider};
use crate::ingest::Fetcher;
use crate::ingest::fetch::{Conditional, FetchError, Fetched, Headers, Target};

/// The pause after a request, per provider (in [`Provider::ALL`] order).
#[derive(Clone, Copy, Debug)]
pub struct Pauses(pub [Duration; 7]);

impl Default for Pauses {
    /// ČNB / ČSÚ / ECB: polite; FRED 120/min; ARAD asks not to overload it;
    /// Tiingo's free 50/h; Twelve Data's free 8/min.
    fn default() -> Self {
        let s = Duration::from_secs;
        Self([s(2), s(2), s(2), s(1), s(5), s(75), s(8)])
    }
}

impl Pauses {
    /// No pause (tests).
    pub fn none() -> Self {
        Self([Duration::ZERO; 7])
    }
}

/// When each provider's last request ended.
type Gates = Arc<[Mutex<Option<Instant>>; 7]>;

#[derive(Clone, Debug)]
pub struct Gated {
    fetcher: Fetcher,
    gates: Gates,
    pauses: Pauses,
}

impl Gated {
    pub fn new(fetcher: Fetcher, pauses: Pauses) -> Self {
        Self {
            fetcher,
            gates: Arc::new(std::array::from_fn(|_| Mutex::new(None))),
            pauses,
        }
    }

    /// Runs `req` under `provider`'s gate, after its pause.
    async fn gated<T>(&self, provider: Provider, req: impl Future<Output = T>) -> T {
        let i = provider.index();
        let (gate, pause) = (&self.gates[i], self.pauses.0[i]);
        let mut last = gate.lock().await;
        if let Some(at) = *last {
            tokio::time::sleep_until(at + pause).await;
        }
        let out = req.await;
        *last = Some(Instant::now());
        out
    }
}

fn http_error(e: FetchError) -> HttpError {
    match e {
        FetchError::Status(n) => HttpError::Status(n),
        e => HttpError::Failed(e.to_string()),
    }
}

impl Http for Gated {
    async fn get(&self, provider: Provider, url: Url) -> Result<Vec<u8>, HttpError> {
        let get = self.fetcher.get(
            url.as_str(),
            Target::Series,
            Conditional::default(),
            Headers::default(),
        );
        match self.gated(provider, get).await.map_err(http_error)? {
            Fetched::Body(b) => Ok(b.bytes),
            Fetched::NotModified => Err(HttpError::Status(304)),
        }
    }

    async fn get_lines(
        &self,
        provider: Provider,
        url: Url,
        needles: &[String],
    ) -> Result<Vec<String>, HttpError> {
        let get = self
            .fetcher
            .get_lines(url.as_str(), Target::Series, needles);
        self.gated(provider, get).await.map_err(http_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn one_request_at_a_time_with_a_pause() {
        let pause = Duration::from_millis(200);
        let mut pauses = Pauses::none();
        pauses.0[Provider::Tiingo.index()] = pause;
        let g = Gated::new(Fetcher::new(true).expect("fetcher"), pauses);
        let start = Instant::now();
        let (a, b) = tokio::join!(
            g.gated(Provider::Tiingo, async { Instant::now() }),
            g.gated(Provider::Tiingo, async { Instant::now() }),
        );
        assert!(a.max(b) - a.min(b) >= pause);
        assert!(start.elapsed() >= pause);
        // Another provider does not wait for it.
        let other = Instant::now();
        g.gated(Provider::Cnb, async {}).await;
        g.gated(Provider::Cnb, async {}).await;
        assert!(other.elapsed() < pause);
    }
}
