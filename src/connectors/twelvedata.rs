//! Twelve Data `time_series` (interval `1day`, `adjust=all`, JSON with the
//! numbers as strings). Errors come as a `200` with `{"status": "error",
//! "code": …}` (`429`: out of credits). No split endpoint is asked (it
//! would cost a request per series and day): a split shows as the stored
//! close of a day in the window moved by the new adjustment.

use serde::Deserialize;
use serde_json::Value;

use super::delimited::{date, number};
use super::{Error, Http, Last, Obs, Ohlc, Provider, Window, url};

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

/// The prices of `w`; a stored close of the window's days (`last`) that the
/// new adjusted close moved by more than [`SPLIT_RATIO`] means a split
/// adjusted the history: it is fetched again whole.
pub async fn fetch(
    http: &impl Http,
    base: &str,
    symbol: &str,
    key: &str,
    w: Window,
    last: Option<Last>,
) -> Result<(Vec<Obs>, bool), Error> {
    let obs = get(http, base, symbol, key, w).await?;
    if w.backfill || !last.is_some_and(|l| adjusted(&obs, l)) {
        return Ok((obs, false));
    }
    let all = Window::new(w.to, true);
    Ok((get(http, base, symbol, key, all).await?, true))
}

/// The smallest relative move of a stored close that counts as a split
/// (the smallest common one, 3:2, moves it by a third; a dividend
/// adjustment by about 1 %).
pub const SPLIT_RATIO: f64 = 0.2;

/// Whether the close of `last`'s day moved by more than [`SPLIT_RATIO`].
pub fn adjusted(obs: &[Obs], last: Last) -> bool {
    obs.iter().find(|o| o.date == last.date).is_some_and(|o| {
        last.value != 0.0 && ((o.value - last.value) / last.value).abs() > SPLIT_RATIO
    })
}

async fn get(
    http: &impl Http,
    base: &str,
    symbol: &str,
    key: &str,
    w: Window,
) -> Result<Vec<Obs>, Error> {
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
    parse(&body)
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
