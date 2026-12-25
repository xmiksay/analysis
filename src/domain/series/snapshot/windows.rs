//! The windows of `change_1m` / `change_1y` / `change_5y`, anchored at the
//! series' last point (not at now): a monthly series' 1m compares with the
//! previous month, a stale series still shows how it moved.

use chrono::{DateTime, Datelike, Months, NaiveDate, Utc};

/// `change_1m`, `change_1y`, `change_5y`: calendar months back from the last point.
pub const WINDOW_MONTHS: [u32; 3] = [1, 12, 60];

/// The last day of `d`'s month.
fn month_end(d: NaiveDate) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(d.year(), d.month(), 1)?
        .checked_add_months(Months::new(1))?
        .pred_opt()
}

/// The UTC date a change over `months` starts from: the last point's date −
/// `months` (the day clamped to the month's end). A last point on a month's
/// last day maps to the last day of the earlier month, so a series dated at
/// month ends compares Nov 30 with Oct 31, not with Sep 30 (Oct 30 would be
/// before Oct 31). `None` past the calendar's start.
pub fn window_date(last: DateTime<Utc>, months: u32) -> Option<NaiveDate> {
    let day = last.date_naive();
    let back = day.checked_sub_months(Months::new(months))?;
    if month_end(day)? == day {
        month_end(back)
    } else {
        Some(back)
    }
}

/// The base of a change is the last point at or before its window's date —
/// the whole day, whatever the time of day of either point (a month-start
/// series stored at local midnight, 22:00 or 23:00 UTC of the day before
/// across DST, still finds the previous month's point).
fn day_end(d: NaiveDate) -> Option<DateTime<Utc>> {
    Some(d.and_hms_micro_opt(23, 59, 59, 999_999)?.and_utc())
}

/// The instants the three windows of [`WINDOW_MONTHS`] start from (the end of
/// [`window_date`]); `None` past the calendar's start (no change then:
/// unreachable for a stored point, whose year has 4 digits).
pub fn window_starts(last: DateTime<Utc>) -> Option<[DateTime<Utc>; 3]> {
    let [m, y, y5] = WINDOW_MONTHS.map(|m| window_date(last, m).and_then(day_end));
    Some([m?, y?, y5?])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s)
            .expect(s)
            .with_timezone(&Utc)
    }

    fn date(s: &str) -> NaiveDate {
        s.parse().expect(s)
    }

    #[test]
    fn a_daily_series_counts_back_calendar_months() {
        let [m, y, y5] = window_starts(at("2026-12-23T15:30:00Z")).expect("in range");
        assert_eq!(m, at("2026-11-23T23:59:59.999999Z"));
        assert_eq!(y, at("2025-12-23T23:59:59.999999Z"));
        assert_eq!(y5, at("2021-12-23T23:59:59.999999Z"));
        // A day past the shorter month's end clamps to it.
        assert_eq!(
            window_date(at("2026-03-30T00:00:00Z"), 1),
            Some(date("2026-02-28"))
        );
    }

    #[test]
    fn a_monthly_series_compares_with_the_previous_month() {
        // Dated on the first: Dec 1 → Nov 1, a year back Dec 1.
        let dates = |last| WINDOW_MONTHS.map(|m| window_date(at(last), m));
        assert_eq!(
            dates("2026-12-01T00:00:00Z"),
            [
                Some(date("2026-11-01")),
                Some(date("2025-12-01")),
                Some(date("2021-12-01"))
            ]
        );
        // Dated at month ends: the earlier month's end, never a day before it.
        for (last, start) in [
            ("2026-11-30", "2026-10-31"),
            ("2026-02-28", "2026-01-31"),
            ("2026-03-31", "2026-02-28"),
            ("2028-03-31", "2028-02-29"),
            ("2026-12-31", "2026-11-30"),
        ] {
            let last = at(&format!("{last}T00:00:00Z"));
            assert_eq!(window_date(last, 1), Some(date(start)), "{last}");
        }
        // A year back from a leap day's month end: Feb 28; to one: Feb 29.
        assert_eq!(
            window_date(at("2028-02-29T00:00:00Z"), 12),
            Some(date("2027-02-28"))
        );
        assert_eq!(
            window_date(at("2029-02-28T00:00:00Z"), 12),
            Some(date("2028-02-29"))
        );
    }

    #[test]
    fn a_window_covers_its_whole_start_day() {
        // Local midnights across DST: Apr 1 CEST and Mar 1 CET in UTC. The
        // window of Apr 1 (Mar 31, a month end) ends with Feb 28, which holds
        // the Mar 1 point (23:00 UTC).
        let [m, ..] = window_starts(at("2026-03-31T22:00:00Z")).expect("in range");
        assert!(at("2026-02-28T23:00:00Z") <= m, "{m}");
        assert!(at("2026-03-01T00:00:00Z") > m, "{m}");
    }

    #[test]
    fn windows_before_the_calendar_have_no_base() {
        let first = DateTime::<Utc>::MIN_UTC;
        assert_eq!(window_date(first, 1), None);
        assert_eq!(window_starts(first), None);
    }
}
