//! Tiingo end-of-day prices (`/tiingo/daily/{symbol}/prices`, JSON): the
//! adjusted OHLCV (`adjOpen` … `adjVolume`) per day. A `splitFactor` ≠ 1
//! after the last stored point adjusts every earlier price: the whole
//! history is fetched again (once: the refetched points are newer than the
//! split, so the next runs see it as known).

use serde::Deserialize;

use super::delimited::date;
use chrono::NaiveDate;

use super::{Error, Http, Last, Obs, Ohlc, Provider, Window, url};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    date: String,
    adj_open: Option<f64>,
    adj_high: Option<f64>,
    adj_low: Option<f64>,
    adj_close: Option<f64>,
    adj_volume: Option<f64>,
    split_factor: Option<f64>,
}

/// The observations and whether a split made it refetch the whole history.
pub async fn fetch(
    http: &impl Http,
    base: &str,
    symbol: &str,
    key: &str,
    w: Window,
    last: Option<Last>,
) -> Result<(Vec<Obs>, bool), Error> {
    let (obs, splits) = get(http, base, symbol, key, w).await?;
    let new_split = last.is_some_and(|l| splits.iter().any(|d| *d > l.date));
    if new_split && !w.backfill {
        let all = Window::new(w.to, true);
        return Ok((get(http, base, symbol, key, all).await?.0, true));
    }
    Ok((obs, false))
}

async fn get(
    http: &impl Http,
    base: &str,
    symbol: &str,
    key: &str,
    w: Window,
) -> Result<(Vec<Obs>, Vec<NaiveDate>), Error> {
    let (from, to) = (w.from.to_string(), w.to.to_string());
    let path = format!("/tiingo/daily/{symbol}/prices");
    let query = [
        ("startDate", from.as_str()),
        ("endDate", to.as_str()),
        ("format", "json"),
        ("token", key),
    ];
    let body = http
        .get(Provider::Tiingo, url(base, &path, &query)?)
        .await?;
    parse(&body)
}

/// The adjusted OHLCV per day, and the days that report a split.
pub fn parse(body: &[u8]) -> Result<(Vec<Obs>, Vec<NaiveDate>), Error> {
    let rows: Vec<Row> =
        serde_json::from_slice(body).map_err(|_| Error::Invalid("not Tiingo prices".into()))?;
    let split = rows
        .iter()
        .filter(|r| r.split_factor.is_some_and(|f| (f - 1.0).abs() > 1e-9))
        .filter_map(|r| date(r.date.get(..10)?))
        .collect();
    let obs = rows
        .iter()
        .filter_map(|r| {
            let day = date(r.date.get(..10)?)?;
            let close = r.adj_close?;
            let ohlc = match (r.adj_open, r.adj_high, r.adj_low) {
                (Some(open), Some(high), Some(low)) => Some(Ohlc { open, high, low }),
                _ => None,
            };
            Some(Obs {
                ohlc,
                volume: r.adj_volume.filter(|v| *v >= 0.0),
                ..Obs::new(day, close)
            })
        })
        .collect();
    Ok((obs, split))
}
