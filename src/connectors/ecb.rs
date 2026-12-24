//! ECB Data Portal: one series by key (`FLOW.DIMENSIONS`) as SDMX CSV,
//! data only (`TIME_PERIOD`, `OBS_VALUE`); daily, monthly, quarterly or
//! annual periods. No observation in the window: an empty body.

use super::delimited::{Table, at, date, number};
use super::{Error, Http, Obs, Provider, Window, url};

pub async fn fetch(http: &impl Http, base: &str, key: &str, w: Window) -> Result<Vec<Obs>, Error> {
    let (flow, rest) = key
        .split_once('.')
        .ok_or_else(|| Error::Invalid("ECB key".into()))?;
    let (from, to) = (w.from.to_string(), w.to.to_string());
    let path = format!("/service/data/{flow}/{rest}");
    let query = [
        ("format", "csvdata"),
        ("detail", "dataonly"),
        ("startPeriod", from.as_str()),
        ("endPeriod", to.as_str()),
    ];
    let body = http.get(Provider::Ecb, url(base, &path, &query)?).await?;
    parse(&String::from_utf8_lossy(&body))
}

pub fn parse(body: &str) -> Result<Vec<Obs>, Error> {
    let t = Table::parse(body, ',');
    if t.header.is_empty() {
        return Ok(Vec::new());
    }
    let (Some(p), Some(v)) = (t.col("TIME_PERIOD"), t.col("OBS_VALUE")) else {
        return Err(Error::Invalid("no TIME_PERIOD / OBS_VALUE".into()));
    };
    Ok(t.rows
        .iter()
        .filter_map(|r| Some(Obs::new(date(at(r, p))?, number(at(r, v))?)))
        .collect())
}
