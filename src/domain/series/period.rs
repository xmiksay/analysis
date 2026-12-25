//! The time grammar of the series reads and writes (pure).
//!
//! - A point's time ([`instant`]): an RFC 3339 timestamp, or a plain date
//!   `YYYY-MM-DD` = 00:00 UTC of that day.
//! - A period bound ([`bound`]): the same, `now`, or relative to now:
//!   `-<n><unit>` with `n` 1–100000 and the unit `h` (hours), `d` (days), `w`
//!   (weeks), `m` (calendar months, the day clamped to the month's end) or `y`
//!   (calendar years) — `-30d`, `-6m`, `-1y`. A plain date as the **end** of a
//!   period covers that whole day (up to 23:59:59.999999 UTC). Periods are
//!   inclusive at both ends.

use chrono::{DateTime, Days, Duration, Months, NaiveDate, NaiveTime, SubsecRound, Utc};

use crate::error::AppError;

/// Which end of a period a bound is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    From,
    To,
}

/// The largest relative amount (`-100000d`: about 270 years back).
const AMOUNT_MAX: u32 = 100_000;

fn date(raw: &str) -> Option<NaiveDate> {
    // `%Y` would accept 5+ digit years and signs: exactly `YYYY-MM-DD`.
    let shaped = raw.len() == 10
        && raw.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        });
    shaped
        .then(|| NaiveDate::parse_from_str(raw, "%Y-%m-%d").ok())
        .flatten()
}

/// Truncated to microseconds, what Postgres stores: two times apart by less
/// would dedup as two points and then bind as one row (a failing upsert).
fn rfc3339(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|t| t.with_timezone(&Utc).trunc_subsecs(6))
}

fn midnight(d: NaiveDate) -> DateTime<Utc> {
    d.and_time(NaiveTime::MIN).and_utc()
}

/// A point's time: RFC 3339, or `YYYY-MM-DD` (00:00 UTC); `None`: neither.
pub fn instant(raw: &str) -> Option<DateTime<Utc>> {
    let raw = raw.trim();
    date(raw).map(midnight).or_else(|| rfc3339(raw))
}

/// `-<n><unit>` before `now`.
fn relative(raw: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let rest = raw.strip_prefix('-')?;
    let unit = rest.chars().last()?;
    let digits = &rest[..rest.len() - unit.len_utf8()];
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = digits.parse().ok()?;
    if n == 0 || n > AMOUNT_MAX {
        return None;
    }
    match unit {
        'h' => now.checked_sub_signed(Duration::hours(i64::from(n))),
        'd' => now.checked_sub_days(Days::new(u64::from(n))),
        'w' => now.checked_sub_days(Days::new(u64::from(n) * 7)),
        'm' => now.checked_sub_months(Months::new(n)),
        'y' => now.checked_sub_months(Months::new(n.checked_mul(12)?)),
        _ => None,
    }
}

/// A period bound of `edge` (grammar: the module docs).
pub fn parse_bound(raw: &str, edge: Edge, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let raw = raw.trim();
    if raw == "now" {
        return Some(now);
    }
    if let Some(d) = date(raw) {
        return match edge {
            Edge::From => Some(midnight(d)),
            Edge::To => d
                .checked_add_days(Days::new(1))
                .map(|next| midnight(next) - Duration::microseconds(1)),
        };
    }
    relative(raw, now).or_else(|| rfc3339(raw))
}

/// An inclusive period; `None`: open at that end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Period {
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
}

impl Period {
    /// The period of the raw `from` / `to` (422 `invalid` on the field that
    /// does not parse, `to` before `from`: 422 `to` = `before_from`).
    pub fn parse(
        from: Option<&str>,
        to: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<Self, AppError> {
        let one = |raw: Option<&str>, edge, field| match raw.map(str::trim) {
            None | Some("") => Ok(None),
            Some(r) => parse_bound(r, edge, now)
                .map(Some)
                .ok_or_else(|| AppError::field(field, "invalid")),
        };
        let p = Self {
            from: one(from, Edge::From, "from")?,
            to: one(to, Edge::To, "to")?,
        };
        if let (Some(f), Some(t)) = (p.from, p.to)
            && t < f
        {
            return Err(AppError::field("to", "before_from"));
        }
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        rfc3339(s).expect(s)
    }

    #[test]
    fn instants_are_rfc3339_or_dates() {
        assert_eq!(instant("2026-03-01"), Some(at("2026-03-01T00:00:00Z")));
        assert_eq!(
            instant(" 2026-03-01T10:30:00+01:00 "),
            Some(at("2026-03-01T09:30:00Z"))
        );
        for bad in [
            "2026-3-1",
            "26-03-01",
            "+2026-03-01",
            "2026-02-30",
            "now",
            "-1d",
            "",
            "2026-03-01T10:30",
        ] {
            assert_eq!(instant(bad), None, "{bad}");
        }
    }

    #[test]
    fn times_are_truncated_to_microseconds() {
        let us = at("2026-01-02T10:00:00.000001Z");
        assert_eq!(instant("2026-01-02T10:00:00.0000019Z"), Some(us));
        assert_eq!(
            parse_bound("2026-01-02T10:00:00.0000019Z", Edge::To, us),
            Some(us)
        );
    }

    #[test]
    fn relative_bounds_count_back_from_now() {
        let now = at("2026-03-31T12:00:00Z");
        let b = |s| parse_bound(s, Edge::From, now);
        assert_eq!(b("now"), Some(now));
        assert_eq!(b("-12h"), Some(at("2026-03-31T00:00:00Z")));
        assert_eq!(b("-30d"), Some(at("2026-03-01T12:00:00Z")));
        assert_eq!(b("-2w"), Some(at("2026-03-17T12:00:00Z")));
        // Calendar months clamp the day.
        assert_eq!(b("-1m"), Some(at("2026-02-28T12:00:00Z")));
        assert_eq!(b("-6m"), Some(at("2025-09-30T12:00:00Z")));
        assert_eq!(b("-1y"), Some(at("2025-03-31T12:00:00Z")));
        for bad in [
            "-0d", "-d", "-1x", "1d", "-1.5d", "--1d", "-100001d", "-1 d",
        ] {
            assert_eq!(b(bad), None, "{bad}");
        }
        assert!(b("-100000d").is_some());
    }

    #[test]
    fn a_date_ends_a_period_at_its_last_microsecond() {
        let now = Utc::now();
        assert_eq!(
            parse_bound("2026-12-01", Edge::From, now),
            Some(at("2026-12-01T00:00:00Z"))
        );
        assert_eq!(
            parse_bound("2026-12-01", Edge::To, now),
            Some(at("2026-12-01T23:59:59.999999Z"))
        );
        assert_eq!(
            parse_bound("2026-12-01T05:00:00Z", Edge::To, now),
            Some(at("2026-12-01T05:00:00Z"))
        );
    }

    #[test]
    fn periods_validate_their_order() {
        let now = at("2026-06-01T00:00:00Z");
        let p = Period::parse(Some("-1y"), None, now).expect("open end");
        assert_eq!(p.from, Some(at("2025-06-01T00:00:00Z")));
        assert_eq!(p.to, None);
        assert_eq!(
            Period::parse(Some(" "), Some(""), now).expect("open"),
            Period::default()
        );
        let err = |f, t| match Period::parse(f, t, now) {
            Err(AppError::Validation(m)) => m.into_iter().collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        assert_eq!(err(Some("x"), None), [("from".into(), "invalid".into())]);
        assert_eq!(err(None, Some("-1q")), [("to".into(), "invalid".into())]);
        assert_eq!(
            err(Some("2026-02-01"), Some("2026-01-01")),
            [("to".into(), "before_from".into())]
        );
        assert!(Period::parse(Some("2026-01-01"), Some("2026-01-01"), now).is_ok());
    }
}
