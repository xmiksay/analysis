//! The parsers against real responses (ČNB, ČSÚ, ECB fetched 2026-12-24)
//! and documented ones (FRED, ARAD, Tiingo, Twelve Data): [`parsers`];
//! [`fetch`](super::fetch) over a fake [`Http`](super::Http): the URLs
//! asked, keys, splits, transforms, windows: [`fetch`].

use chrono::NaiveDate;

use super::Obs;

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("../../../tests/fixtures/connectors/", $name))
    };
}

mod fetch;
mod parsers;

fn d(s: &str) -> NaiveDate {
    s.parse().expect("date")
}

fn pairs(obs: &[Obs]) -> Vec<(String, f64)> {
    obs.iter()
        .map(|o| (o.date.to_string(), (o.value * 1e6).round() / 1e6))
        .collect()
}
