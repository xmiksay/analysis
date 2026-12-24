//! ČNB ARAD REST API `/data` (ARAD-REST-API v1.4): a delimited table
//! `indicator_id;snapshot_id;period;value` in windows-1250 (not JSON, per
//! the ČNB's documentation), periods `YYYYMMDD`. Asked for `;` and a
//! decimal point, oldest first.

use super::delimited::{Table, at, date, number};
use super::{Error, Http, Obs, Provider, Window, url};

const PATH: &str = "/aradb/api/v1/data";

pub async fn fetch(
    http: &impl Http,
    base: &str,
    indicator: &str,
    key: &str,
    w: Window,
) -> Result<Vec<Obs>, Error> {
    let fmt = |d: chrono::NaiveDate| d.format("%Y%m%d").to_string();
    let (from, to) = (fmt(w.from), fmt(w.to));
    let query = [
        ("indicator_id_list", indicator),
        ("api_key", key),
        ("period_from", from.as_str()),
        ("period_to", to.as_str()),
        ("delimiter", "semicolon"),
        ("decimal_separator", "point"),
        ("period_sort", "asc"),
    ];
    let body = http.get(Provider::Arad, url(base, PATH, &query)?).await?;
    let (text, _, _) = encoding_rs::WINDOWS_1250.decode(&body);
    parse(&text, indicator)
}

pub fn parse(body: &str, indicator: &str) -> Result<Vec<Obs>, Error> {
    let t = Table::parse(body, ';');
    let col = |name: &str| {
        t.col(name)
            .ok_or_else(|| Error::Invalid(format!("no column {name}")))
    };
    let (id, period, value) = (col("indicator_id")?, col("period")?, col("value")?);
    Ok(t.rows
        .iter()
        .filter(|r| at(r, id) == indicator)
        .filter_map(|r| Some(Obs::new(date(at(r, period))?, number(at(r, value))?)))
        .collect())
}
