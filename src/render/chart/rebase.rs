//! `rebase: true` (pure): the lines as % change from one shared base time,
//! the latest of their first drawn points, so every line starts from the
//! same date (a series read only partly — its latest points — included).

use chrono::{DateTime, Utc};

use crate::domain::series::{FieldPath, Point};

/// Rebases each series to its value at the base time (its last point at or
/// before it) and drops its points before it; series without points stay
/// empty. A base value of 0, or a change beyond a finite number: why not.
pub(super) fn rebase(series: &mut [(&FieldPath, Vec<Point>)]) -> Result<(), String> {
    let Some(base_ts) = series
        .iter()
        .filter_map(|(_, pts)| pts.first().map(|p| p.ts))
        .max()
    else {
        return Ok(());
    };
    for (path, pts) in series.iter_mut() {
        let Some(base) = pts.iter().rev().find(|p| p.ts <= base_ts).map(|p| p.value) else {
            continue;
        };
        if base == 0.0 {
            return Err(format!(
                "`{path}` is 0 at the rebase date {}: it cannot be rebased",
                date(base_ts)
            ));
        }
        let mut out = Vec::with_capacity(pts.len());
        for p in pts.iter().filter(|p| p.ts >= base_ts) {
            let pct = (p.value - base) / base.abs() * 100.0;
            if !pct.is_finite() {
                return Err(format!("`{path}` changes too much to be rebased"));
            }
            out.push(Point::new(p.ts, pct));
        }
        *pts = out;
    }
    Ok(())
}

fn date(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone};

    use super::*;

    fn pts(from_day: i64, values: &[f64]) -> Vec<Point> {
        let t0 = Utc
            .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
            .single()
            .expect("t0");
        values
            .iter()
            .enumerate()
            .map(|(i, v)| Point::new(t0 + Duration::days(from_day + i as i64), *v))
            .collect()
    }

    fn values(p: &[Point]) -> Vec<f64> {
        p.iter().map(|p| p.value).collect()
    }

    #[test]
    fn one_base_for_all_lines() {
        let (a, b) = (
            FieldPath::parse("a").expect("a"),
            FieldPath::parse("b").expect("b"),
        );
        // `a` from day 0, `b` from day 2: both rebased at day 2.
        let mut s = vec![
            (&a, pts(0, &[10.0, 40.0, 50.0, 75.0])),
            (&b, pts(2, &[-4.0, -2.0])),
        ];
        rebase(&mut s).expect("rebased");
        assert_eq!(values(&s[0].1), [0.0, 50.0]);
        assert_eq!(s[0].1[0].ts, s[1].1[0].ts);
        // A negative base: the change against its magnitude.
        assert_eq!(values(&s[1].1), [0.0, 50.0]);
        // The base point of a series with a gap there: its last one before.
        let mut gap = vec![(&a, pts(0, &[20.0])), (&b, pts(3, &[1.0, 2.0]))];
        let day4 = gap[1].1[1].ts;
        gap[0].1.push(Point::new(day4, 30.0));
        rebase(&mut gap).expect("rebased");
        assert_eq!(values(&gap[0].1), [50.0]);
        assert_eq!(values(&gap[1].1), [0.0, 100.0]);
        let mut empty = vec![(&a, Vec::new()), (&b, pts(0, &[5.0, 6.0]))];
        rebase(&mut empty).expect("rebased");
        assert!(empty[0].1.is_empty());
        assert_eq!(values(&empty[1].1), [0.0, 20.0]);
    }

    #[test]
    fn refuses_a_zero_or_endless_base() {
        let a = FieldPath::parse("a").expect("a");
        let v = FieldPath::parse("a.volume").expect("v");
        let mut zero = vec![(&a, pts(0, &[0.0, 1.0]))];
        assert_eq!(
            rebase(&mut zero).expect_err("zero"),
            "`a` is 0 at the rebase date 2026-01-01: it cannot be rebased"
        );
        let mut huge = vec![(&v, pts(0, &[1e-300, 1e300]))];
        assert_eq!(
            rebase(&mut huge).expect_err("huge"),
            "`a.volume` changes too much to be rebased"
        );
    }
}
