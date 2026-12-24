//! The daily sync time: 23:30 in Prague (after the US close; ČNB and the ECB
//! publish earlier). Prague keeps the EU summer-time rule — CEST (UTC+2)
//! from the last Sunday of March 01:00 UTC to the last Sunday of October
//! 01:00 UTC, CET (UTC+1) otherwise — computed here instead of pulling a
//! time-zone database for one fixed zone. 23:30 never falls into a
//! transition hour (02:00–03:00 local), so it is never skipped or doubled.

use chrono::{DateTime, Datelike, Days, Duration, NaiveDate, NaiveTime, TimeZone, Utc};

/// Local hour and minute of the daily run.
pub const HOUR: u32 = 23;
pub const MINUTE: u32 = 30;

/// The last Sunday of `month` in `year`, 01:00 UTC.
fn switch(year: i32, month: u32) -> Option<DateTime<Utc>> {
    let next = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    }?;
    let last = next.pred_opt()?;
    let sunday =
        last.checked_sub_days(Days::new(u64::from(last.weekday().num_days_from_sunday())))?;
    Some(Utc.from_utc_datetime(&sunday.and_hms_opt(1, 0, 0)?))
}

/// Prague's offset from UTC at `t`, in hours (1 or 2).
pub fn offset_hours(t: DateTime<Utc>) -> i64 {
    let summer = match (switch(t.year(), 3), switch(t.year(), 10)) {
        (Some(start), Some(end)) => t >= start && t < end,
        _ => false,
    };
    if summer { 2 } else { 1 }
}

/// The first daily run time after `now`.
pub fn next_run(now: DateTime<Utc>) -> DateTime<Utc> {
    let fallback = now + Duration::days(1);
    let local = now + Duration::hours(offset_hours(now));
    let Some(time) = NaiveTime::from_hms_opt(HOUR, MINUTE, 0) else {
        return fallback;
    };
    for days in 0..=2 {
        let Some(day) = local.date_naive().checked_add_days(Days::new(days)) else {
            return fallback;
        };
        let wall = Utc.from_utc_datetime(&day.and_time(time));
        // That evening's offset: two hours before the wall time is at or before
        // the real instant and on the same day, far from any switch.
        let at = wall - Duration::hours(offset_hours(wall - Duration::hours(2)));
        if at > now {
            return at;
        }
    }
    fallback
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> DateTime<Utc> {
        s.parse().expect("time")
    }

    #[test]
    fn winter_and_summer_offsets() {
        assert_eq!(offset_hours(t("2026-12-24T12:00:00Z")), 1);
        assert_eq!(offset_hours(t("2026-07-01T12:00:00Z")), 2);
        // 2026: summer time from Sunday 29 March 01:00 UTC to Sunday 25 October 01:00 UTC.
        assert_eq!(offset_hours(t("2026-03-29T00:59:59Z")), 1);
        assert_eq!(offset_hours(t("2026-03-29T01:00:00Z")), 2);
        assert_eq!(offset_hours(t("2026-10-25T00:59:59Z")), 2);
        assert_eq!(offset_hours(t("2026-10-25T01:00:00Z")), 1);
    }

    #[test]
    fn the_next_run_is_2330_prague() {
        // Winter: 22:30 UTC.
        assert_eq!(
            next_run(t("2026-12-24T15:00:00Z")),
            t("2026-12-24T22:30:00Z")
        );
        assert_eq!(
            next_run(t("2026-12-24T22:30:00Z")),
            t("2026-12-25T22:30:00Z")
        );
        // Already past midnight in Prague (23:10 UTC = 00:10 local): that evening.
        assert_eq!(
            next_run(t("2026-12-24T23:10:00Z")),
            t("2026-12-25T22:30:00Z")
        );
        // Summer: 21:30 UTC.
        assert_eq!(
            next_run(t("2026-07-01T08:00:00Z")),
            t("2026-07-01T21:30:00Z")
        );
        assert_eq!(
            next_run(t("2026-07-01T21:45:00Z")),
            t("2026-07-02T21:30:00Z")
        );
        // New year in UTC and in Prague.
        assert_eq!(
            next_run(t("2026-12-31T22:45:00Z")),
            t("2027-01-01T22:30:00Z")
        );
    }

    #[test]
    fn the_run_follows_the_dst_changes() {
        // Saturday before the spring change (CET), then the Sunday (CEST).
        assert_eq!(
            next_run(t("2026-03-28T23:00:00Z")),
            t("2026-03-29T21:30:00Z")
        );
        assert_eq!(
            next_run(t("2026-03-28T12:00:00Z")),
            t("2026-03-28T22:30:00Z")
        );
        // Saturday before the autumn change (CEST), then the Sunday (CET).
        assert_eq!(
            next_run(t("2026-10-24T12:00:00Z")),
            t("2026-10-24T21:30:00Z")
        );
        assert_eq!(
            next_run(t("2026-10-24T21:30:00Z")),
            t("2026-10-25T22:30:00Z")
        );
        // The change night itself (02:00 / 03:00 local).
        assert_eq!(
            next_run(t("2026-10-25T00:30:00Z")),
            t("2026-10-25T22:30:00Z")
        );
        assert_eq!(
            next_run(t("2026-03-29T01:30:00Z")),
            t("2026-03-29T21:30:00Z")
        );
    }
}
