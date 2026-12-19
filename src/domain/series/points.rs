//! Points of a write and the bucket choice of a chart (pure).

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

use super::period::instant;
use super::{Bucket, MAX_WRITE, Point, PointInput};
use crate::error::AppError;

/// The largest magnitude of a value: a sum of a full series (1 000 000
/// points) stays finite, so no aggregate overflows.
pub const VALUE_MAX: f64 = 1e300;

/// The points of a write, by time; a time sent twice: the last one wins.
/// Empty → 422 `points` = `required`, over [`MAX_WRITE`] `too_many`; an
/// unreadable time `points[i].ts` = `invalid`, a value that is not finite or
/// beyond [`VALUE_MAX`] `points[i].value` = `out_of_range`.
pub fn prepare(input: &[PointInput]) -> Result<Vec<Point>, AppError> {
    if input.is_empty() {
        return Err(AppError::field("points", "required"));
    }
    if input.len() > MAX_WRITE {
        return Err(AppError::field("points", "too_many"));
    }
    let mut by_ts: BTreeMap<DateTime<Utc>, f64> = BTreeMap::new();
    for (i, p) in input.iter().enumerate() {
        let ts =
            instant(&p.ts).ok_or_else(|| AppError::field(&format!("points[{i}].ts"), "invalid"))?;
        if !p.value.is_finite() || p.value.abs() > VALUE_MAX {
            return Err(AppError::field(
                &format!("points[{i}].value"),
                "out_of_range",
            ));
        }
        by_ts.insert(ts, p.value);
    }
    Ok(by_ts
        .into_iter()
        .map(|(ts, value)| Point { ts, value })
        .collect())
}

/// Points per series a chart draws at most (`bucket: auto`).
pub const CHART_POINTS: u64 = 1000;

/// The finest bucket that keeps a series of `count` points spanning
/// `first..=last` within [`CHART_POINTS`]: every point when they fit, else
/// days, weeks or months (months also past that: the latest ones are drawn).
pub fn auto_bucket(count: u64, first: DateTime<Utc>, last: DateTime<Utc>) -> Bucket {
    if count <= CHART_POINTS {
        return Bucket::None;
    }
    let days = u64::try_from((last - first).num_days()).unwrap_or(0) + 1;
    if days <= CHART_POINTS {
        Bucket::Day
    } else if days / 7 < CHART_POINTS {
        Bucket::Week
    } else {
        Bucket::Month
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(ts: &str, value: f64) -> PointInput {
        PointInput {
            ts: ts.into(),
            value,
        }
    }

    fn reason(e: AppError) -> String {
        match e {
            AppError::Validation(f) => f.into_iter().map(|(k, v)| format!("{k} {v}")).collect(),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn a_write_is_sorted_and_deduplicated() {
        let got = prepare(&[
            input("2026-01-02", 2.0),
            input("2026-01-01T00:00:00Z", 1.0),
            input("2026-01-02T00:00:00+00:00", 3.0),
        ])
        .expect("points");
        let values: Vec<f64> = got.iter().map(|p| p.value).collect();
        assert_eq!(values, [1.0, 3.0]);
        assert!(got[0].ts < got[1].ts);
    }

    #[test]
    fn a_write_is_validated() {
        assert_eq!(reason(prepare(&[]).expect_err("empty")), "points required");
        let many = vec![input("2026-01-01", 1.0); MAX_WRITE + 1];
        assert_eq!(reason(prepare(&many).expect_err("many")), "points too_many");
        assert!(prepare(&many[..MAX_WRITE]).is_ok());
        let bad = [input("2026-01-01", 1.0), input("yesterday", 1.0)];
        assert_eq!(
            reason(prepare(&bad).expect_err("ts")),
            "points[1].ts invalid"
        );
        for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 2e300, -2e300] {
            let e = prepare(&[input("2026-01-01", v)]).expect_err("value");
            assert_eq!(reason(e), "points[0].value out_of_range", "{v}");
        }
        assert!(prepare(&[input("2026-01-01", -1e300)]).is_ok());
    }

    #[test]
    fn auto_buckets_keep_a_chart_small() {
        let t = |s: &str| {
            DateTime::parse_from_rfc3339(s)
                .expect(s)
                .with_timezone(&Utc)
        };
        let start = t("2020-01-01T00:00:00Z");
        assert_eq!(
            auto_bucket(1000, start, t("2026-01-01T00:00:00Z")),
            Bucket::None
        );
        // Hourly data over a month: days.
        assert_eq!(
            auto_bucket(720, start, t("2020-01-31T00:00:00Z")),
            Bucket::None
        );
        assert_eq!(
            auto_bucket(5000, start, t("2020-07-01T00:00:00Z")),
            Bucket::Day
        );
        assert_eq!(
            auto_bucket(5000, start, t("2022-09-26T00:00:00Z")),
            Bucket::Day
        );
        assert_eq!(
            auto_bucket(5000, start, t("2030-01-01T00:00:00Z")),
            Bucket::Week
        );
        assert_eq!(
            auto_bucket(50_000, start, t("2120-01-01T00:00:00Z")),
            Bucket::Month
        );
    }
}
