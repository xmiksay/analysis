//! Twelve Data `time_series` (interval `1day`, `adjust=all`, JSON with the
//! numbers as strings). Errors come as a `200` with `{"status": "error",
//! "code": …}` (`429`: out of credits). A daily window first asks `/splits`
//! for the window: a split there makes the whole history fetched again.

use serde::Deserialize;
use serde_json::Value;

use super::delimited::{date, number};
use super::{Error, Http, Obs, Ohlc, Provider, Window, url};

#[derive(Deserialize)]
struct Series {
    #[serde(default)]
    values: Vec<Bar>,
}

#[derive(Deserialize)]
struct Bar {
    datetime: String,
    open: Option<String>,
    high: Option<String>,
    low: Option<String>,
    close: String,
    volume: Option<String>,
}

pub async fn fetch(
    http: &impl Http,
    base: &str,
    symbol: &str,
    key: &str,
    w: Window,
) -> Result<(Vec<Obs>, bool), Error> {
    let split = !w.backfill && split_in(http, base, symbol, key, w).await?;
    let w = if split { Window::new(w.to, true) } else { w };
    let (from, to) = (w.from.to_string(), w.to.to_string());
    let query = [
        ("symbol", symbol),
        ("interval", "1day"),
        ("start_date", from.as_str()),
        ("end_date", to.as_str()),
        ("order", "asc"),
        ("outputsize", "5000"),
        ("adjust", "all"),
        ("apikey", key),
    ];
    let body = http
        .get(Provider::Twelvedata, url(base, "/time_series", &query)?)
        .await?;
    Ok((parse(&body)?, split))
}

async fn split_in(
    http: &impl Http,
    base: &str,
    symbol: &str,
    key: &str,
    w: Window,
) -> Result<bool, Error> {
    let (from, to) = (w.from.to_string(), w.to.to_string());
    let query = [
        ("symbol", symbol),
        ("start_date", from.as_str()),
        ("end_date", to.as_str()),
        ("apikey", key),
    ];
    let body = http
        .get(Provider::Twelvedata, url(base, "/splits", &query)?)
        .await?;
    splits(&body)
}

/// The `status: error` body as an error; a window without bars is no data.
fn checked(body: &[u8]) -> Result<Option<Value>, Error> {
    let v: Value =
        serde_json::from_slice(body).map_err(|_| Error::Invalid("not Twelve Data JSON".into()))?;
    if v["status"] != "error" {
        return Ok(Some(v));
    }
    let message = v["message"].as_str().unwrap_or_default();
    match v["code"].as_u64() {
        Some(429) => Err(Error::RateLimited),
        Some(400) if message.starts_with("No data") => Ok(None),
        Some(code) => Err(Error::Fetch(format!("Twelve Data error {code}"))),
        None => Err(Error::Fetch("Twelve Data error".into())),
    }
}

/// The daily adjusted OHLCV.
pub fn parse(body: &[u8]) -> Result<Vec<Obs>, Error> {
    let Some(v) = checked(body)? else {
        return Ok(Vec::new());
    };
    let s: Series =
        serde_json::from_value(v).map_err(|_| Error::Invalid("not a Twelve Data series".into()))?;
    let num = |s: &Option<String>| s.as_deref().and_then(number);
    Ok(s.values
        .iter()
        .filter_map(|b| {
            let ohlc = match (num(&b.open), num(&b.high), num(&b.low)) {
                (Some(open), Some(high), Some(low)) => Some(Ohlc { open, high, low }),
                _ => None,
            };
            Some(Obs {
                ohlc,
                volume: num(&b.volume).filter(|v| *v >= 0.0),
                ..Obs::new(date(b.datetime.get(..10)?)?, number(&b.close)?)
            })
        })
        .collect())
}

/// Whether `/splits` lists one.
pub fn splits(body: &[u8]) -> Result<bool, Error> {
    Ok(checked(body)?
        .and_then(|v| v["splits"].as_array().map(|a| !a.is_empty()))
        .unwrap_or(false))
}
