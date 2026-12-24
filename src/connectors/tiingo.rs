//! Tiingo end-of-day prices (`/tiingo/daily/{symbol}/prices`, JSON): the
//! adjusted OHLCV (`adjOpen` … `adjVolume`) per day. A `splitFactor` ≠ 1 in
//! a daily window adjusts every earlier price: the whole history is fetched
//! again.

use serde::Deserialize;

use super::delimited::date;
use super::{Error, Http, Obs, Ohlc, Provider, Window, url};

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
) -> Result<(Vec<Obs>, bool), Error> {
    let (obs, split) = get(http, base, symbol, key, w).await?;
    if split && !w.backfill {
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
) -> Result<(Vec<Obs>, bool), Error> {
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

/// The adjusted OHLCV per day, and whether a row reports a split.
pub fn parse(body: &[u8]) -> Result<(Vec<Obs>, bool), Error> {
    let rows: Vec<Row> =
        serde_json::from_slice(body).map_err(|_| Error::Invalid("not Tiingo prices".into()))?;
    let split = rows
        .iter()
        .any(|r| r.split_factor.is_some_and(|f| (f - 1.0).abs() > 1e-9));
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
