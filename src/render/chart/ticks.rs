//! Axis ticks (pure): "nice" value steps (1, 2, 5 × 10ⁿ) and calendar
//! time steps with their labels.

use chrono::{DateTime, Datelike, Days, Months, NaiveDate, TimeZone, Utc};

/// A value axis: its ends (tick-aligned) and step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

impl Scale {
    /// About `target` steps over `lo..=hi` (widened when flat).
    pub fn nice(lo: f64, hi: f64, target: u32) -> Self {
        let (mut lo, mut hi) = (lo.min(hi), lo.max(hi));
        if hi - lo < f64::EPSILON * lo.abs().max(1.0) {
            let pad = if lo == 0.0 { 1.0 } else { lo.abs() / 10.0 };
            lo -= pad;
            hi += pad;
        }
        let rough = (hi - lo) / f64::from(target.max(1));
        let mag = 10f64.powf(rough.log10().floor());
        let step = [1.0, 2.0, 5.0, 10.0]
            .iter()
            .map(|m| m * mag)
            .find(|s| *s >= rough)
            .unwrap_or(10.0 * mag);
        Self {
            min: (lo / step).floor() * step,
            max: (hi / step).ceil() * step,
            step,
        }
    }

    /// The tick values, `min` to `max`.
    pub fn ticks(&self) -> Vec<f64> {
        let n = ((self.max - self.min) / self.step).round();
        let n = if n.is_finite() {
            n.clamp(0.0, 100.0) as u32
        } else {
            0
        };
        (0..=n)
            .map(|i| self.min + f64::from(i) * self.step)
            .collect()
    }

    /// `v` as a tick label: as many decimals as the step needs; thousands
    /// and beyond with a suffix (k, M, G, T) once the axis reaches 10 000.
    pub fn label(&self, v: f64) -> String {
        let top = self.min.abs().max(self.max.abs());
        let (div, suffix) = [(1e12, "T"), (1e9, "G"), (1e6, "M"), (1e3, "k")]
            .into_iter()
            .find(|(d, _)| top >= 1e4 && top >= *d)
            .unwrap_or((1.0, ""));
        let step = self.step / div;
        let decimals = (-step.log10().floor()).clamp(0.0, 6.0) as usize;
        let v = v / div;
        // `-0` reads oddly.
        let v = if v.abs() < step / 2.0 { 0.0 } else { v };
        format!("{v:.decimals$}{suffix}")
    }
}

/// A time step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Hours(u32),
    Days(u32),
    Months(u32),
}

const STEPS: &[Step] = &[
    Step::Hours(1),
    Step::Hours(3),
    Step::Hours(6),
    Step::Hours(12),
    Step::Days(1),
    Step::Days(2),
    Step::Days(7),
    Step::Days(14),
    Step::Months(1),
    Step::Months(2),
    Step::Months(3),
    Step::Months(6),
    Step::Months(12),
    Step::Months(24),
    Step::Months(60),
    Step::Months(120),
    Step::Months(240),
    Step::Months(600),
    Step::Months(1200),
];

impl Step {
    fn approx_secs(self) -> i64 {
        match self {
            Self::Hours(h) => i64::from(h) * 3600,
            Self::Days(d) => i64::from(d) * 86_400,
            Self::Months(m) => i64::from(m) * 2_629_746,
        }
    }

    /// The first tick at or after `t`.
    fn first(self, t: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match self {
            Self::Hours(h) => {
                let s = i64::from(h) * 3600;
                Utc.timestamp_opt(t.timestamp().div_euclid(s) * s, 0)
                    .single()
                    .map(|a| {
                        if a < t {
                            a + chrono::Duration::seconds(s)
                        } else {
                            a
                        }
                    })
            }
            // Aligned to Mondays (1970-01-05) for weeks.
            Self::Days(d) => {
                let s = i64::from(d) * 86_400;
                let monday = 4 * 86_400;
                let a = (t.timestamp() - monday).div_euclid(s) * s + monday;
                let a = Utc.timestamp_opt(a, 0).single()?;
                Some(if a < t {
                    a + chrono::Duration::seconds(s)
                } else {
                    a
                })
            }
            Self::Months(m) => {
                let months = i64::from(t.year()) * 12 + i64::from(t.month0());
                let m = i64::from(m);
                let mut k = months.div_euclid(m) * m;
                loop {
                    let y = i32::try_from(k.div_euclid(12)).ok()?;
                    let mo = u32::try_from(k.rem_euclid(12)).ok()? + 1;
                    let a = NaiveDate::from_ymd_opt(y, mo, 1)?
                        .and_hms_opt(0, 0, 0)?
                        .and_utc();
                    if a >= t {
                        return Some(a);
                    }
                    k += m;
                }
            }
        }
    }

    fn next(self, t: DateTime<Utc>) -> Option<DateTime<Utc>> {
        match self {
            Self::Hours(h) => t.checked_add_signed(chrono::Duration::hours(i64::from(h))),
            Self::Days(d) => t.checked_add_days(Days::new(u64::from(d))),
            Self::Months(m) => t.checked_add_months(Months::new(m)),
        }
    }

    /// The label format; `short` drops a day's year and an hour's month for
    /// a narrow axis (an hour keeps its day: `00:00` alone would repeat).
    fn format(self, short: bool) -> &'static str {
        match self {
            Self::Hours(_) if short => "%d %H:%M",
            Self::Hours(_) => "%m-%d %H:%M",
            Self::Days(_) if short => "%m-%d",
            Self::Days(_) => "%Y-%m-%d",
            Self::Months(m) if m % 12 == 0 => "%Y",
            Self::Months(_) => "%Y-%m",
        }
    }
}

/// Labelled time ticks within `from..=to`, at most `max` of them (`short`
/// labels: [`Step::format`]).
pub fn time_ticks(
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    max: u32,
    short: bool,
) -> Vec<(DateTime<Utc>, String)> {
    let span = (to - from).num_seconds().max(1);
    let step = STEPS
        .iter()
        .copied()
        .find(|s| span / s.approx_secs() < i64::from(max))
        .unwrap_or(Step::Months(1200));
    let mut out = Vec::new();
    let mut t = step.first(from);
    while let Some(at) = t {
        if at > to || out.len() >= max as usize {
            break;
        }
        out.push((at, at.format(step.format(short)).to_string()));
        t = step.next(at);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s)
            .expect(s)
            .with_timezone(&Utc)
    }

    #[test]
    fn nice_scales() {
        assert_eq!(
            Scale::nice(23.4, 26.1, 5),
            Scale {
                min: 23.0,
                max: 27.0,
                step: 1.0
            }
        );
        assert_eq!(
            Scale::nice(23.4, 26.1, 10),
            Scale {
                min: 23.0,
                max: 26.5,
                step: 0.5
            }
        );
        assert_eq!(
            Scale::nice(0.0, 97.0, 5),
            Scale {
                min: 0.0,
                max: 100.0,
                step: 20.0
            }
        );
        assert_eq!(
            Scale::nice(-3.0, 4.0, 5),
            Scale {
                min: -4.0,
                max: 4.0,
                step: 2.0
            }
        );
        // Flat data still gets an axis.
        let flat = Scale::nice(5.0, 5.0, 5);
        assert!(flat.min < 5.0 && flat.max > 5.0, "{flat:?}");
        let zero = Scale::nice(0.0, 0.0, 5);
        assert!(zero.min < 0.0 && zero.max > 0.0, "{zero:?}");
        assert_eq!(Scale::nice(0.0, 1.0, 4).ticks(), [0.0, 0.5, 1.0]);
    }

    #[test]
    fn labels_follow_the_step() {
        let s = Scale::nice(23.4, 26.1, 10);
        let labels: Vec<String> = s.ticks().iter().map(|v| s.label(*v)).collect();
        assert_eq!(
            labels,
            [
                "23.0", "23.5", "24.0", "24.5", "25.0", "25.5", "26.0", "26.5"
            ]
        );
        let big = Scale::nice(0.0, 2_400_000.0, 4);
        let labels: Vec<String> = big.ticks().iter().map(|v| big.label(*v)).collect();
        assert_eq!(labels, ["0M", "1M", "2M", "3M"]);
        let k = Scale::nice(0.0, 12_000.0, 4);
        assert_eq!(k.label(5000.0), "5k");
        let small = Scale::nice(-0.02, 0.03, 5);
        assert_eq!(small.label(0.0), "0.00");
        assert_eq!(small.label(-0.01), "-0.01");
    }

    #[test]
    fn time_ticks_follow_the_span() {
        let labels = |f, t| -> Vec<String> {
            time_ticks(at(f), at(t), 7, false)
                .into_iter()
                .map(|(_, l)| l)
                .collect()
        };
        assert_eq!(
            labels("2026-01-01T00:00:00Z", "2027-01-01T00:00:00Z"),
            [
                "2026-01", "2026-03", "2026-05", "2026-07", "2026-09", "2026-11", "2027-01"
            ]
        );
        assert_eq!(
            labels("2000-06-01T00:00:00Z", "2026-01-01T00:00:00Z"),
            ["2005", "2010", "2015", "2020", "2025"]
        );
        assert_eq!(
            labels("2026-03-01T00:00:00Z", "2026-03-09T00:00:00Z"),
            ["2026-03-02", "2026-03-04", "2026-03-06", "2026-03-08"]
        );
        assert_eq!(
            labels("2026-03-01T00:00:00Z", "2026-03-04T00:00:00Z"),
            [
                "03-01 00:00",
                "03-01 12:00",
                "03-02 00:00",
                "03-02 12:00",
                "03-03 00:00",
                "03-03 12:00",
                "03-04 00:00"
            ]
        );
        assert_eq!(
            labels("2026-03-01T10:00:00Z", "2026-03-01T14:00:00Z"),
            [
                "03-01 10:00",
                "03-01 11:00",
                "03-01 12:00",
                "03-01 13:00",
                "03-01 14:00"
            ]
        );
        // Weeks start on Mondays.
        let weeks = time_ticks(
            at("2026-01-01T00:00:00Z"),
            at("2026-02-20T00:00:00Z"),
            8,
            false,
        );
        assert!(
            weeks
                .iter()
                .all(|(t, _)| t.weekday() == chrono::Weekday::Mon),
            "{weeks:?}"
        );
        assert!(
            time_ticks(
                at("2026-01-01T00:00:00Z"),
                at("2026-01-01T00:00:00Z"),
                7,
                false
            )
            .len()
                <= 1
        );
    }

    #[test]
    fn narrow_time_ticks_are_fewer_and_shorter() {
        let labels = |f, t| -> Vec<String> {
            time_ticks(at(f), at(t), 4, true)
                .into_iter()
                .map(|(_, l)| l)
                .collect()
        };
        assert_eq!(
            labels("2026-01-01T00:00:00Z", "2027-01-01T00:00:00Z"),
            ["2026-01", "2026-04", "2026-07", "2026-10"]
        );
        assert_eq!(
            labels("2026-03-01T00:00:00Z", "2026-03-07T00:00:00Z"),
            ["03-02", "03-04", "03-06"]
        );
        assert_eq!(
            labels("2026-03-01T00:00:00Z", "2026-03-02T00:00:00Z"),
            ["01 00:00", "01 12:00", "02 00:00"]
        );
    }
}
