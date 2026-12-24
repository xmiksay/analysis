//! `yoy_pct`: each value as its change in % against the value one year
//! earlier, rounded to 2 decimals. The base is the latest observation within [`TOLERANCE_DAYS`]
//! before the same date a year ago: a monthly series finds the same month
//! (the previous one is a month away), a daily one the last trading day.

use chrono::{Days, Months, NaiveDate};

use super::Obs;

/// How far before the date a year earlier the base may lie (weekends, holidays).
pub const TOLERANCE_DAYS: u64 = 7;

/// The first date a window starting at `from` needs for its bases.
pub fn base_from(from: NaiveDate) -> NaiveDate {
    from.checked_sub_months(Months::new(12))
        .and_then(|d| d.checked_sub_days(Days::new(TOLERANCE_DAYS)))
        .unwrap_or(from)
}

/// `obs` (sorted by date) as year-on-year changes in % (2 decimals); one without a base
/// (or a base of 0) is left out; OHLC and volume are dropped.
pub fn yoy(obs: &[Obs]) -> Vec<Obs> {
    obs.iter()
        .filter_map(|o| {
            let target = o.date.checked_sub_months(Months::new(12))?;
            let earliest = target.checked_sub_days(Days::new(TOLERANCE_DAYS))?;
            let i = obs.partition_point(|b| b.date <= target).checked_sub(1)?;
            let base = obs.get(i).filter(|b| b.date >= earliest)?;
            (base.value != 0.0).then(|| Obs::new(o.date, pct(o.value / base.value - 1.0)))
        })
        .collect()
}

/// A ratio − 1 in %, rounded to 2 decimals (more is noise of the index).
fn pct(r: f64) -> f64 {
    let v = (r * 10_000.0).round() / 100.0;
    if v == 0.0 { 0.0 } else { v }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().expect("date")
    }

    fn o(s: &str, v: f64) -> Obs {
        Obs::new(d(s), v)
    }

    #[test]
    fn monthly_values_take_the_same_month() {
        let got = yoy(&[
            o("2025-10-01", 100.6),
            o("2025-11-01", 100.3),
            o("2025-12-01", 100.0),
            o("2026-10-01", 103.0),
            o("2026-11-01", 102.7),
            o("2026-12-01", 100.0),
        ]);
        let got: Vec<(NaiveDate, f64)> = got.iter().map(|o| (o.date, o.value)).collect();
        // Rounded to 2 decimals: 2.3856…, 2.3928215353938187 (102.7 / 100.3)
        // and a change of 0 (never −0).
        assert_eq!(
            got,
            [
                (d("2026-10-01"), 2.39),
                (d("2026-11-01"), 2.39),
                (d("2026-12-01"), 0.0),
            ]
        );
        assert!(got[2].1.is_sign_positive());
        assert_eq!(pct(1.4084507042253502 / 100.0), 1.41);
        assert_eq!(pct(-0.000_04), 0.0);
        assert!(pct(-0.000_04).is_sign_positive());
    }

    #[test]
    fn daily_values_take_the_last_day_before() {
        // 2026-12-20 is a Sunday: its base is Friday 2025-12-19.
        let got = yoy(&[
            o("2025-12-10", 50.0),
            o("2025-12-19", 100.0),
            o("2026-12-20", 110.0),
            o("2026-12-30", 1.0),
        ]);
        // 2026-12-30: the last day before 2025-12-30 (12-19) is beyond the tolerance.
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].date, d("2026-12-20"));
        assert!((got[0].value - 10.0).abs() < 1e-9);
    }

    #[test]
    fn without_a_base_nothing_is_written() {
        assert!(yoy(&[o("2026-01-01", 1.0)]).is_empty());
        // A base too old (beyond the tolerance) or zero.
        assert!(yoy(&[o("2025-06-01", 1.0), o("2026-07-01", 2.0)]).is_empty());
        assert!(yoy(&[o("2025-07-01", 0.0), o("2026-07-01", 2.0)]).is_empty());
        // Leap day: a year earlier is 28 February.
        let got = yoy(&[o("2027-02-28", 2.0), o("2028-02-29", 3.0)]);
        assert_eq!(got.len(), 1);
        assert!((got[0].value - 50.0).abs() < 1e-9);
    }

    #[test]
    fn the_window_reaches_back_for_its_bases() {
        assert_eq!(base_from(d("2026-12-14")), d("2025-12-07"));
    }
}
