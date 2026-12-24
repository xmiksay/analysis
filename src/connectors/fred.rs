//! FRED (St. Louis Fed) `series/observations` as JSON: `{observations:
//! [{date, value}]}`, a missing value is `"."`.

use serde::Deserialize;

use super::delimited::{date, number};
use super::{Error, Http, Obs, Provider, Window, url};

const PATH: &str = "/fred/series/observations";

#[derive(Deserialize)]
struct Body {
    observations: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    date: String,
    value: String,
}

pub async fn fetch(
    http: &impl Http,
    base: &str,
    id: &str,
    key: &str,
    w: Window,
) -> Result<Vec<Obs>, Error> {
    let (from, to) = (w.from.to_string(), w.to.to_string());
    let query = [
        ("series_id", id),
        ("api_key", key),
        ("file_type", "json"),
        ("observation_start", from.as_str()),
        ("observation_end", to.as_str()),
    ];
    let body = http.get(Provider::Fred, url(base, PATH, &query)?).await?;
    parse(&body)
}

pub fn parse(body: &[u8]) -> Result<Vec<Obs>, Error> {
    let b: Body =
        serde_json::from_slice(body).map_err(|_| Error::Invalid("not FRED observations".into()))?;
    Ok(b.observations
        .iter()
        .filter_map(|r| Some(Obs::new(date(&r.date)?, number(&r.value)?)))
        .collect())
}
