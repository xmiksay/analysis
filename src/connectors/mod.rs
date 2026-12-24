//! Series connectors (phase 12 A): named sources that keep a series current.
//! A connector is a [`ConnectorKind`] with validated `params` ([`params`])
//! and a [`ConnectorTransform`]; [`fetch`] turns it into dated observations
//! of a [`Window`] (the sync writes them as points). Fixed URLs per kind
//! ([`Bases`]: production hosts; tests point them at a local server), every
//! request through the app's [`Http`] (the egress-guarded fetcher, one
//! request at a time per [`Provider`] with a pause).
//!
//! Self-contained (a crate candidate, like the converter): no `crate::`
//! paths; the app implements [`Http`] and stores the results.

pub mod arad;
pub mod cnb;
pub mod csu;
pub mod delimited;
pub mod ecb;
pub mod fred;
mod kind;
pub mod params;
pub mod schedule;
pub mod tiingo;
pub mod transform;
pub mod twelvedata;

use std::future::Future;

use chrono::{Months, NaiveDate};
use url::Url;

pub use kind::{
    Attribution, Connector, ConnectorInput, ConnectorKind, ConnectorTransform, Provider,
};

/// Days every daily run rewrites (late corrections).
pub const RECENT_DAYS: u64 = 10;
/// Years a new (or changed) connector fetches.
pub const BACKFILL_YEARS: u32 = 10;
/// A daily `csu_cpi` run fetches its ~70 MB file only once its last point
/// is this old: the next month is published about 40 days after its first
/// day, so the file is read on the days around a publication, not daily.
pub const CSU_FETCH_AFTER_DAYS: i64 = 60;

/// One dated value; OHLC and volume where the source has them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Obs {
    pub date: NaiveDate,
    /// The close of an OHLCV observation.
    pub value: f64,
    pub ohlc: Option<Ohlc>,
    pub volume: Option<f64>,
}

impl Obs {
    pub fn new(date: NaiveDate, value: f64) -> Self {
        Self {
            date,
            value,
            ohlc: None,
            volume: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ohlc {
    pub open: f64,
    pub high: f64,
    pub low: f64,
}

/// The days a run writes (inclusive).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub backfill: bool,
}

impl Window {
    /// A run's window: the backfill, or the last [`RECENT_DAYS`] reaching
    /// back to the series' `last` stored point — a monthly or quarterly value
    /// is dated the first of its period and published weeks later, so a
    /// window of days alone would never reach it (at most the backfill's
    /// start).
    pub fn for_run(today: NaiveDate, backfill: bool, last: Option<NaiveDate>) -> Self {
        let w = Self::new(today, backfill);
        let full = Self::new(today, true);
        match last {
            Some(last) if !backfill && last < w.from => Self {
                from: last.max(full.from),
                ..w
            },
            _ => w,
        }
    }

    /// The last [`RECENT_DAYS`] up to `today`, or [`BACKFILL_YEARS`] with `backfill`.
    pub fn new(today: NaiveDate, backfill: bool) -> Self {
        let from = if backfill {
            today.checked_sub_months(Months::new(12 * BACKFILL_YEARS))
        } else {
            today.checked_sub_days(chrono::Days::new(RECENT_DAYS))
        };
        Self {
            from: from.unwrap_or(today),
            to: today,
            backfill,
        }
    }
}

/// The production base URL of each provider (tests: a local server).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bases {
    pub cnb: String,
    pub csu: String,
    pub ecb: String,
    pub fred: String,
    pub arad: String,
    pub tiingo: String,
    pub twelvedata: String,
}

impl Default for Bases {
    fn default() -> Self {
        Self {
            cnb: "https://www.cnb.cz".into(),
            csu: "https://data.csu.gov.cz".into(),
            ecb: "https://data-api.ecb.europa.eu".into(),
            fred: "https://api.stlouisfed.org".into(),
            arad: "https://www.cnb.cz".into(),
            tiingo: "https://api.tiingo.com".into(),
            twelvedata: "https://api.twelvedata.com".into(),
        }
    }
}

impl Bases {
    /// Every provider on one base (tests).
    pub fn all(base: &str) -> Self {
        let b = base.trim_end_matches('/').to_string();
        Self {
            cnb: b.clone(),
            csu: b.clone(),
            ecb: b.clone(),
            fred: b.clone(),
            arad: b.clone(),
            tiingo: b.clone(),
            twelvedata: b,
        }
    }
}

/// `base` + `path` with `query` (values escaped).
pub(crate) fn url(base: &str, path: &str, query: &[(&str, &str)]) -> Result<Url, Error> {
    let mut u =
        Url::parse(&format!("{base}{path}")).map_err(|_| Error::Invalid("connector URL".into()))?;
    if !query.is_empty() {
        u.query_pairs_mut().extend_pairs(query);
    }
    Ok(u)
}

/// Why a run failed; the `Display` text is the stored `sync_error` (never
/// a URL: keys travel in them).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("key_missing")]
    KeyMissing,
    #[error("rate_limited")]
    RateLimited,
    #[error("{0}")]
    Fetch(String),
    #[error("invalid response: {0}")]
    Invalid(String),
}

/// A failed request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HttpError {
    Status(u16),
    /// The fetcher's own text (`timed out`, `connection failed` …).
    Failed(String),
}

impl From<HttpError> for Error {
    fn from(e: HttpError) -> Self {
        match e {
            HttpError::Status(429) => Self::RateLimited,
            HttpError::Status(n) => Self::Fetch(format!("HTTP {n}")),
            HttpError::Failed(s) => Self::Fetch(s),
        }
    }
}

/// The HTTP of the connectors (the app's egress-guarded, paced client).
pub trait Http: Sync {
    /// `GET url` → the body.
    fn get(
        &self,
        provider: Provider,
        url: Url,
    ) -> impl Future<Output = Result<Vec<u8>, HttpError>> + Send;

    /// `GET url` streamed as UTF-8 lines: the first line, then only the
    /// lines containing every one of `needles` (a large file, filtered as it
    /// arrives).
    fn get_lines(
        &self,
        provider: Provider,
        url: Url,
        needles: &[String],
    ) -> impl Future<Output = Result<Vec<String>, HttpError>> + Send;
}

/// A connector and what it needs to fetch.
#[derive(Clone, Copy, Debug)]
pub struct Source<'a> {
    pub connector: &'a Connector,
    /// The space's key of the provider (keyed providers only).
    pub key: Option<&'a str>,
    pub bases: &'a Bases,
    /// The series' latest stored point before this run.
    pub last: Option<Last>,
}

/// A stored point: its day and value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Last {
    pub date: NaiveDate,
    pub value: f64,
}

/// Whether a daily run can skip the fetch: `csu_cpi`'s last point is
/// younger than [`CSU_FETCH_AFTER_DAYS`] (no new month can be out yet).
pub fn skips(c: &Connector, window: Window, last: Option<Last>) -> bool {
    let young = last.is_some_and(|l| (window.to - l.date).num_days() < CSU_FETCH_AFTER_DAYS);
    c.kind == ConnectorKind::CsuCpi && !window.backfill && young
}

/// The observations of `window` (transformed, one per day, oldest first);
/// a split since the last stored point widens it to a full backfill.
pub async fn fetch(http: &impl Http, src: Source<'_>, window: Window) -> Result<Vec<Obs>, Error> {
    let c = src.connector;
    let key = match (c.kind.provider().needs_key(), src.key) {
        (false, _) => "",
        (true, Some(k)) => k,
        (true, None) => return Err(Error::KeyMissing),
    };
    if skips(c, window, src.last) {
        return Ok(Vec::new());
    }
    let wide = match c.transform {
        ConnectorTransform::YoyPct => Window {
            from: transform::base_from(window.from),
            ..window
        },
        ConnectorTransform::None => window,
    };
    let b = src.bases;
    let last = src.last;
    // A stored close compares with an adjusted one only untransformed.
    let close = last.filter(|_| c.transform == ConnectorTransform::None);
    let (obs, refetched) = match c.kind {
        ConnectorKind::CnbFx => (
            cnb::fx(http, &b.cnb, c.param("currency"), wide).await?,
            false,
        ),
        ConnectorKind::CnbRepo => (cnb::repo(http, &b.cnb).await?, false),
        ConnectorKind::CnbPribor => (
            cnb::pribor(http, &b.cnb, c.param("tenor"), wide).await?,
            false,
        ),
        ConnectorKind::CsuCpi => (csu::cpi(http, &b.csu, c.param("index")).await?, false),
        ConnectorKind::Ecb => (ecb::fetch(http, &b.ecb, c.param("key"), wide).await?, false),
        ConnectorKind::Fred => (
            fred::fetch(http, &b.fred, c.param("id"), key, wide).await?,
            false,
        ),
        ConnectorKind::Arad => {
            let ind = c.param("indicator");
            (arad::fetch(http, &b.arad, ind, key, wide).await?, false)
        }
        ConnectorKind::Tiingo => {
            tiingo::fetch(http, &b.tiingo, c.param("symbol"), key, wide, last).await?
        }
        ConnectorKind::Twelvedata => {
            let sym = c.param("symbol");
            twelvedata::fetch(http, &b.twelvedata, sym, key, wide, close).await?
        }
    };
    let window = if refetched {
        Window::new(window.to, true)
    } else {
        window
    };
    let keep_prior = c.kind == ConnectorKind::CnbRepo && window.backfill;
    Ok(finish(obs, c.transform, window, keep_prior))
}

/// Sorted, one per day (the last wins), OHLC made consistent with the close,
/// transformed and cut to `window` (`keep_prior`: also the last one before
/// it, the value a step series starts the window with).
pub fn finish(
    mut obs: Vec<Obs>,
    t: ConnectorTransform,
    window: Window,
    keep_prior: bool,
) -> Vec<Obs> {
    obs.sort_by_key(|o| o.date);
    let mut out: Vec<Obs> = Vec::with_capacity(obs.len());
    for o in obs {
        if out.last().is_some_and(|l| l.date == o.date) {
            out.pop();
        }
        out.push(consistent(o));
    }
    if t == ConnectorTransform::YoyPct {
        out = transform::yoy(&out);
    }
    let prior = out.iter().rposition(|o| o.date < window.from);
    out.into_iter()
        .enumerate()
        .filter(|(i, o)| {
            (o.date >= window.from && o.date <= window.to) || (keep_prior && Some(*i) == prior)
        })
        .map(|(_, o)| o)
        .collect()
}

/// Adjusted prices are rounded by the provider: the low and high widen to
/// cover the open and close, so the point passes the OHLC rule.
fn consistent(mut o: Obs) -> Obs {
    if let Some(ohlc) = o.ohlc.as_mut() {
        ohlc.low = ohlc.low.min(ohlc.open).min(o.value);
        ohlc.high = ohlc.high.max(ohlc.open).max(o.value);
    }
    o
}

#[cfg(test)]
mod tests;
