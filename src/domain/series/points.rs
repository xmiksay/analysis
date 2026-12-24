//! Points of a write, how they are read and the bucket choice of a chart
//! (pure).

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

use super::period::instant;
use super::{Agg, Bucket, MAX_WRITE, Point, PointField, PointInput};
use crate::error::AppError;

/// The largest magnitude of a value: a sum of a full series (1 000 000
/// points) stays finite, so no aggregate overflows.
pub const VALUE_MAX: f64 = 1e300;

/// The points of a write, by time; a time sent twice: the last one wins.
/// Empty → 422 `points` = `required`, over [`MAX_WRITE`] `too_many`; an
/// unreadable time `points[i].ts` = `invalid`, a number that is not finite or
/// beyond [`VALUE_MAX`] (`volume` also below 0) `points[i].{field}` =
/// `out_of_range`; OHLC: [`check_ohlc`].
pub fn prepare(input: &[PointInput]) -> Result<Vec<Point>, AppError> {
    if input.is_empty() {
        return Err(AppError::field("points", "required"));
    }
    if input.len() > MAX_WRITE {
        return Err(AppError::field("points", "too_many"));
    }
    let mut by_ts: BTreeMap<DateTime<Utc>, Point> = BTreeMap::new();
    for (i, p) in input.iter().enumerate() {
        let ts =
            instant(&p.ts).ok_or_else(|| AppError::field(&format!("points[{i}].ts"), "invalid"))?;
        let numbers = [
            ("value", Some(p.value)),
            ("open", p.open),
            ("high", p.high),
            ("low", p.low),
            ("volume", p.volume),
        ];
        for (name, v) in numbers {
            let Some(v) = v else { continue };
            let below = name == "volume" && v < 0.0;
            if !v.is_finite() || v.abs() > VALUE_MAX || below {
                return Err(AppError::field(
                    &format!("points[{i}].{name}"),
                    "out_of_range",
                ));
            }
        }
        check_ohlc(p)
            .map_err(|(name, reason)| AppError::field(&format!("points[{i}].{name}"), reason))?;
        by_ts.insert(
            ts,
            Point {
                ts,
                value: p.value,
                open: p.open,
                high: p.high,
                low: p.low,
                close: None,
                volume: p.volume,
            },
        );
    }
    Ok(by_ts.into_values().collect())
}

/// `open`, `high`, `low` all three or none (the first missing: `required`);
/// with them `low ≤ min(open, value)` (else `low` = `invalid`) and
/// `high ≥ max(open, value)` (else `high` = `invalid`).
pub fn check_ohlc(p: &PointInput) -> Result<(), (&'static str, &'static str)> {
    let (Some(open), Some(high), Some(low)) = (p.open, p.high, p.low) else {
        if p.open.is_none() && p.high.is_none() && p.low.is_none() {
            return Ok(());
        }
        let missing = [("open", p.open), ("high", p.high), ("low", p.low)]
            .into_iter()
            .find(|(_, v)| v.is_none())
            .map_or("open", |(name, _)| name);
        return Err((missing, "required"));
    };
    if low > open.min(p.value) {
        return Err(("low", "invalid"));
    }
    if high < open.max(p.value) {
        return Err(("high", "invalid"));
    }
    Ok(())
}

/// How a series is read: which field, bucketed how.
#[derive(Clone, Copy, Debug, Default)]
pub struct Read {
    pub field: PointField,
    pub bucket: Bucket,
    pub agg: Agg,
}

/// Points per series a chart draws at most (`bucket: auto`).
pub const CHART_POINTS: u64 = 1000;

/// Candles per chart that stay legible (`bucket: auto`).
pub const CHART_CANDLES: u64 = 250;

/// The finest bucket that keeps a series of `count` points spanning
/// `first..=last` within `limit` ([`CHART_POINTS`], [`CHART_CANDLES`]): every
/// point when they fit, else days, weeks or months (months also past that:
/// the latest ones are drawn).
pub fn auto_bucket(limit: u64, count: u64, first: DateTime<Utc>, last: DateTime<Utc>) -> Bucket {
    if count <= limit {
        return Bucket::None;
    }
    let days = u64::try_from((last - first).num_days()).unwrap_or(0) + 1;
    if days <= limit {
        Bucket::Day
    } else if days / 7 < limit {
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
            ..PointInput::default()
        }
    }

    fn ohlcv(open: f64, high: f64, low: f64, close: f64, volume: Option<f64>) -> PointInput {
        PointInput {
            open: Some(open),
            high: Some(high),
            low: Some(low),
            volume,
            ..input("2026-01-01", close)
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
    fn ohlcv_points_are_validated() {
        let got = prepare(&[ohlcv(10.0, 12.0, 9.0, 11.0, Some(1e6))]).expect("ohlcv");
        let p = got[0];
        assert_eq!(
            (p.value, p.open, p.high, p.low, p.volume),
            (11.0, Some(10.0), Some(12.0), Some(9.0), Some(1e6))
        );
        // The extremes may equal open or close; a volume alone is fine.
        assert!(prepare(&[ohlcv(10.0, 11.0, 10.0, 11.0, None)]).is_ok());
        let vol = PointInput {
            volume: Some(0.0),
            ..input("2026-01-01", 1.0)
        };
        assert!(prepare(&[vol]).is_ok());
        let e = |p: PointInput| reason(prepare(&[input("2026-01-02", 1.0), p]).expect_err("bad"));
        let partial = PointInput {
            open: Some(1.0),
            low: Some(1.0),
            ..input("2026-01-01", 1.0)
        };
        assert_eq!(e(partial), "points[1].high required");
        let only_low = PointInput {
            low: Some(1.0),
            ..input("2026-01-01", 1.0)
        };
        assert_eq!(e(only_low), "points[1].open required");
        assert_eq!(
            e(ohlcv(10.0, 12.0, 10.5, 11.0, None)),
            "points[1].low invalid"
        );
        assert_eq!(
            e(ohlcv(10.0, 12.0, 9.0, 8.0, None)),
            "points[1].low invalid"
        );
        assert_eq!(
            e(ohlcv(10.0, 10.5, 9.0, 11.0, None)),
            "points[1].high invalid"
        );
        assert_eq!(
            e(ohlcv(13.0, 12.0, 9.0, 11.0, None)),
            "points[1].high invalid"
        );
        assert_eq!(
            e(ohlcv(10.0, 12.0, 9.0, 11.0, Some(-1.0))),
            "points[1].volume out_of_range"
        );
        assert_eq!(
            e(ohlcv(f64::NAN, 12.0, 9.0, 11.0, None)),
            "points[1].open out_of_range"
        );
        assert_eq!(
            e(ohlcv(10.0, 2e300, 9.0, 11.0, None)),
            "points[1].high out_of_range"
        );
        assert_eq!(
            e(ohlcv(10.0, 12.0, 9.0, 11.0, Some(f64::INFINITY))),
            "points[1].volume out_of_range"
        );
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
            auto_bucket(CHART_POINTS, 1000, start, t("2026-01-01T00:00:00Z")),
            Bucket::None
        );
        // Hourly data over a month: days.
        assert_eq!(
            auto_bucket(CHART_POINTS, 720, start, t("2020-01-31T00:00:00Z")),
            Bucket::None
        );
        assert_eq!(
            auto_bucket(CHART_POINTS, 5000, start, t("2020-07-01T00:00:00Z")),
            Bucket::Day
        );
        assert_eq!(
            auto_bucket(CHART_POINTS, 5000, start, t("2022-09-26T00:00:00Z")),
            Bucket::Day
        );
        assert_eq!(
            auto_bucket(CHART_POINTS, 5000, start, t("2030-01-01T00:00:00Z")),
            Bucket::Week
        );
        assert_eq!(
            auto_bucket(CHART_POINTS, 50_000, start, t("2120-01-01T00:00:00Z")),
            Bucket::Month
        );
        // Candles: a year of trading days is weeks, 5 years months.
        let candles = |count, last| auto_bucket(CHART_CANDLES, count, start, t(last));
        assert_eq!(candles(250, "2020-12-31T00:00:00Z"), Bucket::None);
        assert_eq!(candles(252, "2020-12-31T00:00:00Z"), Bucket::Week);
        assert_eq!(candles(300, "2020-08-01T00:00:00Z"), Bucket::Day);
        assert_eq!(candles(1260, "2024-12-31T00:00:00Z"), Bucket::Month);
    }
}
