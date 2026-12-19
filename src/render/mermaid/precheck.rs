//! Cheap checks of a mermaid source before a child process is spent on it
//! (pure). They catch the known blow-ups early; the child's hard limits stay
//! the backstop for everything they miss.
//!
//! - At most [`MAX_LINES`] lines.
//! - Blocks nested at most [`MAX_DEPTH`] deep: `{` … `}` (state and class
//!   bodies) and the keyword blocks closed by `end` (`subgraph`, `loop`,
//!   `alt`, `opt`, `par`, `critical`, `break`, `rect`, `box`). Layout cost
//!   grows steeply with depth (4500 nested states: minutes of CPU).
//! - A gantt chart draws at most [`MAX_GANTT_TICKS`] ticks: the span of its
//!   `YYYY-MM-DD` dates over its `tickInterval` (a 1-day tick over years
//!   1–9999 built a 600 MB string).

/// Lines of a diagram.
pub const MAX_LINES: usize = 2000;
/// Nesting depth of a diagram's blocks.
pub const MAX_DEPTH: usize = 32;
/// Axis ticks of a gantt chart.
pub const MAX_GANTT_TICKS: f64 = 5000.0;

/// Keywords that open a block closed by `end`.
const BLOCKS: &[&str] = &[
    "subgraph", "loop", "alt", "opt", "par", "critical", "break", "rect", "box",
];

/// Why `source` is refused, or `None`.
pub fn refused(source: &str) -> Option<String> {
    let lines = source.lines().count();
    if lines > MAX_LINES {
        return Some(format!("diagram too large: over {MAX_LINES} lines"));
    }
    if depth(source) > MAX_DEPTH {
        return Some(format!(
            "diagram too deep: blocks nested over {MAX_DEPTH} levels"
        ));
    }
    match gantt_ticks(source) {
        Some(t) if t > MAX_GANTT_TICKS => Some(format!(
            "diagram too large: the gantt axis would have over {MAX_GANTT_TICKS} ticks"
        )),
        _ => None,
    }
}

/// The deepest nesting of `{`…`}` and keyword…`end` blocks.
fn depth(source: &str) -> usize {
    let (mut cur, mut max) = (0usize, 0usize);
    for line in source.lines() {
        let line = line.trim();
        // Comments (`%%`) carry no structure.
        if line.starts_with("%%") {
            continue;
        }
        let first = line
            .split(|c: char| c.is_whitespace() || c == '[' || c == '{')
            .next()
            .unwrap_or_default();
        if BLOCKS.contains(&first) {
            cur += 1;
        } else if first == "end" {
            cur = cur.saturating_sub(1);
        }
        for c in line.chars() {
            match c {
                '{' => {
                    cur += 1;
                    max = max.max(cur);
                }
                '}' => cur = cur.saturating_sub(1),
                _ => {}
            }
        }
        max = max.max(cur);
    }
    max
}

/// Days since 0000-03-01 of a proleptic Gregorian date (no validation beyond
/// the field ranges).
fn days(date: &str) -> Option<i64> {
    let b = date.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| date.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    Some(365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d - 1)
}

/// Seconds of a `tickInterval` value (`1day`, `2week`, `30minute`, …).
fn interval_secs(v: &str) -> Option<f64> {
    let v = v.trim();
    let split = v.find(|c: char| !c.is_ascii_digit())?;
    let (n, unit) = v.split_at(split);
    let n: f64 = n.parse().ok()?;
    let unit = match unit.trim() {
        "millisecond" => 0.001,
        "second" => 1.0,
        "minute" => 60.0,
        "hour" => 3600.0,
        "day" => 86_400.0,
        "week" => 7.0 * 86_400.0,
        "month" => 30.0 * 86_400.0,
        _ => return None,
    };
    (n > 0.0).then_some(n * unit)
}

/// The ticks of a gantt chart's axis by its `tickInterval` and the span of
/// its `YYYY-MM-DD` dates; `None`: not a gantt, no interval or no dates.
fn gantt_ticks(source: &str) -> Option<f64> {
    let mut lines = source
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"));
    if lines.next()? != "gantt" {
        return None;
    }
    let (mut interval, mut lo, mut hi) = (None, i64::MAX, i64::MIN);
    for line in lines {
        if let Some(v) = line.strip_prefix("tickInterval") {
            interval = interval_secs(v);
        }
        for word in line.split(|c: char| c.is_whitespace() || c == ',' || c == ':') {
            if let Some(d) = days(word) {
                lo = lo.min(d);
                hi = hi.max(d);
            }
        }
    }
    let secs = interval?;
    (lo <= hi).then(|| (hi - lo + 1) as f64 * 86_400.0 / secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_diagrams_pass() {
        for src in [
            "flowchart TD\n A{x} --> B\n subgraph one\n a-->b\n end\n",
            "stateDiagram-v2\n state A {\n  state B {\n   x --> y\n  }\n }\n",
            "sequenceDiagram\n loop L\n  alt a\n   A->>B: hi\n  else\n   B->>A: no\n  end\n end\n",
            "gantt\n dateFormat YYYY-MM-DD\n tickInterval 1week\n T :a, 2026-01-01, 2026-12-31\n",
            "gantt\n dateFormat YYYY-MM-DD\n T :a, 0001-01-01, 9999-12-31\n",
            "pie\n \"A\" : 1\n",
        ] {
            assert_eq!(refused(src), None, "{src}");
        }
    }

    #[test]
    fn known_blow_ups_are_refused() {
        let gantt = "gantt\ndateFormat YYYY-MM-DD\ntickInterval 1day\nsection S\n\
                     T :a, 0001-01-01, 9999-12-31\n";
        assert!(refused(gantt).is_some_and(|m| m.contains("ticks")));
        let n = 100;
        let states = format!(
            "stateDiagram-v2\n{}A --> B\n{}",
            (0..n)
                .map(|i| format!("state S{i} {{\n"))
                .collect::<String>(),
            "}\n".repeat(n)
        );
        assert!(refused(&states).is_some_and(|m| m.contains("too deep")));
        let subgraphs = format!(
            "flowchart TD\n{}A-->B\n{}",
            "subgraph s\n".repeat(n),
            "end\n".repeat(n)
        );
        assert!(refused(&subgraphs).is_some_and(|m| m.contains("too deep")));
        let wide = format!("flowchart LR\n{}", "a-->b\n".repeat(MAX_LINES));
        assert!(refused(&wide).is_some_and(|m| m.contains("lines")));
    }

    #[test]
    fn dates_and_intervals() {
        assert_eq!(
            days("2026-01-02")
                .zip(days("2026-01-01"))
                .map(|(a, b)| a - b),
            Some(1)
        );
        assert_eq!(
            days("2025-01-01")
                .zip(days("2024-01-01"))
                .map(|(a, b)| a - b),
            Some(366)
        );
        assert_eq!(days("2026-13-01"), None);
        assert_eq!(days("26-01-01"), None);
        assert_eq!(interval_secs(" 2week"), Some(14.0 * 86_400.0));
        assert_eq!(interval_secs("0day"), None);
        assert_eq!(interval_secs("1fortnight"), None);
    }
}
