//! The connectors' HTTP: the ingest [`Fetcher`] (egress rule, timeout, size
//! cap) behind a gate per provider — one request at a time in this process
//! and a pause after each, so a provider's rate limit holds whatever runs
//! (the worker, manual syncs).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::Instant;
use url::Url;

use crate::connectors::{Http, HttpError, Provider};
use crate::ingest::Fetcher;
use crate::ingest::fetch::{Conditional, FetchError, Fetched, Headers, Target};

/// The pause after a request, per provider.
#[derive(Clone, Debug, Default)]
pub struct Pauses {
    /// `true`: no pause at all (tests), else [`Pauses::pause`]'s.
    none: bool,
    /// Overrides (tests).
    set: HashMap<Provider, Duration>,
}

impl Pauses {
    /// No pause (tests).
    pub fn none() -> Self {
        Self {
            none: true,
            set: HashMap::new(),
        }
    }

    /// `self` with `provider`'s pause set to `d`.
    pub fn with(mut self, provider: Provider, d: Duration) -> Self {
        self.set.insert(provider, d);
        self
    }

    /// ČNB / ČSÚ / ECB: polite; FRED 120/min; ARAD asks not to overload it;
    /// Tiingo's free 50/h; Twelve Data's free 8/min.
    pub fn of(&self, provider: Provider) -> Duration {
        if let Some(d) = self.set.get(&provider) {
            return *d;
        }
        if self.none {
            return Duration::ZERO;
        }
        Duration::from_secs(match provider {
            Provider::Cnb | Provider::Csu | Provider::Ecb => 2,
            Provider::Fred => 1,
            Provider::Arad => 5,
            Provider::Tiingo => 75,
            Provider::Twelvedata => 8,
        })
    }
}

/// When each provider's last request ended.
type Gates = Arc<HashMap<Provider, Mutex<Option<Instant>>>>;

#[derive(Clone, Debug)]
pub struct Gated {
    fetcher: Fetcher,
    gates: Gates,
    pauses: Pauses,
}

impl Gated {
    pub fn new(fetcher: Fetcher, pauses: Pauses) -> Self {
        let gates = Provider::ALL.map(|p| (p, Mutex::new(None)));
        Self {
            fetcher,
            gates: Arc::new(HashMap::from(gates)),
            pauses,
        }
    }

    /// Runs `req` under `provider`'s gate, after its pause.
    async fn gated<T>(&self, provider: Provider, req: impl Future<Output = T>) -> T {
        // Every provider has a gate (built from `Provider::ALL`).
        let Some(gate) = self.gates.get(&provider) else {
            return req.await;
        };
        let mut last = gate.lock().await;
        if let Some(at) = *last {
            tokio::time::sleep_until(at + self.pauses.of(provider)).await;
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
        let get = self.fetcher.get_lines(url.as_str(), needles);
        self.gated(provider, get).await.map_err(http_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_provider_has_a_pause() {
        let p = Pauses::default();
        assert_eq!(p.of(Provider::Tiingo), Duration::from_secs(75));
        assert_eq!(Pauses::none().of(Provider::Tiingo), Duration::ZERO);
        let g = Gated::new(Fetcher::new(true).expect("fetcher"), p);
        assert!(Provider::ALL.iter().all(|p| g.gates.contains_key(p)));
    }

    #[tokio::test]
    async fn one_request_at_a_time_with_a_pause() {
        let pause = Duration::from_millis(200);
        let pauses = Pauses::none().with(Provider::Tiingo, pause);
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
