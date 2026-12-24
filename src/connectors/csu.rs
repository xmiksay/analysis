//! ČSÚ consumer price index: the open-data CSV of `CEN0101E` (every index
//! type, COICOP item, region and month in one ~70 MB long-format file;
//! streamed and filtered as it arrives). A point per month: the base index
//! with the latest base year (`IZ2025` …) of the COICOP `index` for the
//! whole country and all households.

use super::delimited::{Table, at, date, number};
use super::{Error, Http, Obs, Provider, url};

const PATH: &str = "/opendata/sady/CEN0101E/distribuce/csv";

/// The monthly base index of COICOP `index` (`0`: the total).
pub async fn cpi(http: &impl Http, base: &str, index: &str) -> Result<Vec<Obs>, Error> {
    let lines = http
        .get_lines(Provider::Csu, url(base, PATH, &[])?, &needles(index))
        .await?;
    let obs = parse(&lines.join("\n"), index)?;
    if obs.is_empty() {
        return Err(Error::Invalid(format!("no index {index}")));
    }
    Ok(obs)
}

/// Cheap substrings every wanted row carries (the parse checks properly):
/// the country, a base index, the COICOP code in its column.
pub fn needles(index: &str) -> Vec<String> {
    let code = if index.len() <= 2 {
        // A division (or the total) has no group / class: the next columns are empty.
        format!(",\"{index}\",\"\",\"\",")
    } else {
        format!(",\"{index}\",")
    };
    vec![",\"CZ\",".into(), "\"IZ".into(), code]
}

/// The rows of the latest base for `index`: `CZCOICOP2.CZCOP1` (division)
/// / `CZCOICOP2.CZCOP23` (group, class), `EKAKTIOCDS` 0, `UZ02P` CZ,
/// monthly periods (`YYYY-MM`, not the cumulations `…K`).
pub fn parse(body: &str, index: &str) -> Result<Vec<Obs>, Error> {
    let t = Table::parse(body, ',');
    let col = |name: &str| {
        t.col(name)
            .ok_or_else(|| Error::Invalid(format!("no column {name}")))
    };
    let (kind, div, group) = (
        col("TYPUDAJE4A")?,
        col("CZCOICOP2.CZCOP1")?,
        col("CZCOICOP2.CZCOP23")?,
    );
    let (households, region) = (col("EKAKTIOCDS")?, col("UZ02P")?);
    let (period, value) = (col("CASMKMQRM12")?, col("Hodnota")?);
    let item = |r: &[String]| {
        if index.len() <= 2 {
            at(r, div) == index && at(r, group).is_empty()
        } else {
            at(r, group) == index
        }
    };
    let monthly = |p: &str| p.len() == 7 && date(p).is_some();
    let rows: Vec<(u32, &Vec<String>)> = t
        .rows
        .iter()
        .filter(|r| item(r) && at(r, households) == "0" && at(r, region) == "CZ")
        .filter(|r| monthly(at(r, period)))
        .filter_map(|r| Some((at(r, kind).strip_prefix("IZ")?.parse().ok()?, r)))
        .collect();
    let Some(latest) = rows.iter().map(|(b, _)| *b).max() else {
        return Ok(Vec::new());
    };
    Ok(rows
        .into_iter()
        .filter(|(b, _)| *b == latest)
        .filter_map(|(_, r)| Some(Obs::new(date(at(r, period))?, number(at(r, value))?)))
        .collect())
}
