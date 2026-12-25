//! The snapshot as a markdown table for the agent.

use std::fmt::Write as _;

use chrono::{DateTime, Utc};

use super::{ChangeUnit, SeriesSnapshot, round_value};
use crate::domain::kinds::SeriesPolarity;

fn date(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%d").to_string()
}

/// A change as read: `+1.25 %`, `-0.25 pb`, `—` for none.
pub fn format_change(v: Option<f64>, unit: ChangeUnit) -> String {
    let Some(v) = v else { return "—".into() };
    let suffix = match unit {
        ChangeUnit::Pct => "%",
        ChangeUnit::Pp => "pb",
    };
    format!("{v:+.2} {suffix}")
}

/// A value in the table: rounded, without trailing zeros (`4`, `22.915`).
pub(super) fn value(v: f64) -> String {
    round_value(v).to_string()
}

/// Whether a rise is good news: `good`, `bad` or `neutral` (`—` means no data).
fn rise(p: SeriesPolarity) -> &'static str {
    match p {
        SeriesPolarity::UpGood => "good",
        SeriesPolarity::UpBad => "bad",
        SeriesPolarity::Neutral => "neutral",
    }
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|")
}

/// The snapshot as a markdown table (one row per series; `Rise`: whether a
/// rise is good news).
pub fn markdown(s: &SeriesSnapshot) -> String {
    let mut out = format!(
        "Series snapshot as of {} (UTC)\n\n\
         | Series | Unit | Last | Date | 1d | 1m | 1y | 5y | 52w min–max | Changed | Vol ×3m | Max gap 1m | Rise |\n\
         |---|---|---|---|---|---|---|---|---|---|---|---|---|\n",
        s.as_of.format("%Y-%m-%d %H:%M")
    );
    let dash = || "—".to_string();
    for r in &s.rows {
        let range = match (r.min_52w, r.max_52w) {
            (Some(lo), Some(hi)) => format!("{}–{}", value(lo.value), value(hi.value)),
            _ => dash(),
        };
        let gap = match (r.max_gap_pct, r.max_gap_at) {
            (Some(g), Some(at)) => format!("{g:+.2} % ({})", date(at)),
            _ => dash(),
        };
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            cell(&r.series),
            cell(&r.unit),
            r.last.map_or_else(dash, |p| value(p.value)),
            r.last.map_or_else(dash, |p| date(p.ts)),
            format_change(r.change_1d, r.change_unit),
            format_change(r.change_1m, r.change_unit),
            format_change(r.change_1y, r.change_unit),
            format_change(r.change_5y, r.change_unit),
            range,
            r.last_change.map_or_else(dash, date),
            r.volume_ratio.map_or_else(dash, |v| format!("{v:.2}×")),
            gap,
            rise(r.polarity),
        );
    }
    if s.truncated {
        let _ = writeln!(
            out,
            "\n{} series matched: the first {} by slug are shown.",
            s.total,
            s.rows.len()
        );
    }
    out
}
