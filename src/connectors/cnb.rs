//! ČNB's pipe-separated files (decimal comma): the yearly FX rates
//! (`rok.txt?rok=`), the 2T repo rate history (a row per change) and the
//! yearly PRIBOR fixings (`rok.txt?year=`; the daily file answers the last
//! fixing for any later date, so the yearly one is read).

use chrono::Datelike as _;

use super::delimited::{date, fields, lines, number};
use super::params::TENORS;
use super::{Error, Http, Obs, Provider, Window, url};

const FX: &str =
    "/cs/financni-trhy/devizovy-trh/kurzy-devizoveho-trhu/kurzy-devizoveho-trhu/rok.txt";
const REPO: &str = "/cs/casto-kladene-dotazy/.galleries/vyvoj_repo_historie.txt";
const PRIBOR: &str = "/cs/financni-trhy/penezni-trh/pribor/\
                      fixing-urokovych-sazeb-na-mezibankovnim-trhu-depozit-pribor/rok.txt";

async fn text(http: &impl Http, u: url::Url) -> Result<String, Error> {
    let body = http.get(Provider::Cnb, u).await?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// The CZK rate of one unit of `currency` per day of the window's years.
pub async fn fx(
    http: &impl Http,
    base: &str,
    currency: &str,
    w: Window,
) -> Result<Vec<Obs>, Error> {
    let (mut out, mut listed) = (Vec::new(), false);
    for year in w.from.year()..=w.to.year() {
        let y = year.to_string();
        let body = text(http, url(base, FX, &[("rok", &y)])?).await?;
        let (obs, found) = parse_fx(&body, currency);
        listed |= found;
        out.extend(obs);
    }
    if listed {
        Ok(out)
    } else {
        Err(Error::Invalid(format!("{currency} is not listed")))
    }
}

/// A yearly FX file: `Datum|1 AUD|…|100 JPY|…` header lines (repeated when
/// the list changes), then `DD.MM.YYYY|rate|…`; the rate per one unit.
/// `true` when a header listed the currency.
pub fn parse_fx(body: &str, currency: &str) -> (Vec<Obs>, bool) {
    let (mut out, mut found) = (Vec::new(), false);
    let mut col: Option<(usize, f64)> = None;
    for line in lines(body) {
        let f = fields(line, '|');
        if f.first().is_some_and(|h| h.trim() == "Datum") {
            col = f.iter().enumerate().find_map(|(i, h)| {
                let (amount, code) = h.trim().split_once(' ')?;
                (code == currency).then_some((i, number(amount)?))
            });
            found |= col.is_some();
            continue;
        }
        let Some((i, amount)) = col else { continue };
        let (Some(d), Some(v)) = (
            f.first().and_then(|d| date(d)),
            f.get(i).and_then(|v| number(v)),
        ) else {
            continue;
        };
        if amount > 0.0 {
            out.push(Obs::new(d, v / amount));
        }
    }
    (out, found)
}

/// The 2T repo rate: a point per change, the whole history.
pub async fn repo(http: &impl Http, base: &str) -> Result<Vec<Obs>, Error> {
    let body = text(http, url(base, REPO, &[])?).await?;
    let obs = parse_repo(&body);
    if obs.is_empty() {
        return Err(Error::Invalid("no repo rates".into()));
    }
    Ok(obs)
}

/// `PLATNA_OD|CNB_REPO_SAZBA_V_%` then `YYYYMMDD|rate`.
pub fn parse_repo(body: &str) -> Vec<Obs> {
    lines(body)
        .filter_map(|l| {
            let f = fields(l, '|');
            Some(Obs::new(date(f.first()?)?, number(f.get(1)?)?))
        })
        .collect()
}

/// PRIBOR of `tenor` per day of the window's years.
pub async fn pribor(
    http: &impl Http,
    base: &str,
    tenor: &str,
    w: Window,
) -> Result<Vec<Obs>, Error> {
    let mut out = Vec::new();
    for year in w.from.year()..=w.to.year() {
        let y = year.to_string();
        let body = text(http, url(base, PRIBOR, &[("year", &y)])?).await?;
        out.extend(parse_pribor(&body, tenor)?);
    }
    Ok(out)
}

/// A yearly PRIBOR file: a line of tenor labels (`|1 den||7 dní|…`, each
/// over its PRIBID / PRIBOR pair), `Datum|PRIBID|PRIBOR|…`, then the days;
/// `No data …` (a year without fixings yet): none.
pub fn parse_pribor(body: &str, tenor: &str) -> Result<Vec<Obs>, Error> {
    let mut lines = lines(body);
    let Some(labels) = lines.next() else {
        return Ok(Vec::new());
    };
    if labels.starts_with("No data") {
        return Ok(Vec::new());
    }
    let label = TENORS
        .iter()
        .find(|(t, _)| *t == tenor)
        .map_or("", |(_, l)| *l);
    // The PRIBOR column is the one right after the label's (PRIBID).
    let col = fields(labels, '|')
        .iter()
        .position(|l| l.trim() == label)
        .map(|i| i + 1)
        .ok_or_else(|| Error::Invalid(format!("tenor {tenor} is not published")))?;
    Ok(lines
        .filter_map(|l| {
            let f = fields(l, '|');
            Some(Obs::new(date(f.first()?)?, number(f.get(col)?)?))
        })
        .collect())
}
