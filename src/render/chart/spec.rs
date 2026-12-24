//! The body of a ```` ```chart ```` block (pure): `key: value` lines.
//!
//! ```text
//! series: cnb-eur-buy, nvda.volume    # required: 1–8 series (field paths)
//! from: -1y                           # optional: a period bound (series::period)
//! to: 2026-12-01                      # optional
//! bucket: auto                        # auto (default) | none | day | week | month
//! fn: avg                             # avg (default) | min | max | first | last | sum
//! title: EUR rates                    # optional, ≤ 200 characters
//! area: true                          # optional: fill under the lines
//! style: line                         # line (default) | step | candle
//! rebase: true                        # optional: lines as % change from their first point
//! bars: nvda.volume                   # optional: these series as bars
//! ```
//!
//! `style: candle` draws the first series (a bare slug: its OHLC) as candles,
//! the others as lines; it excludes `rebase`. `bars` names further series,
//! not also in `series`; both together ≤ 8.
//!
//! A `#` at a line's start or after a blank starts a comment. Keys are
//! lowercase, each at most once; an unknown key, a bad value or a missing
//! `series` is an error (shown as the chart).

use chrono::Utc;

use crate::domain::series::period::Period;
use crate::domain::series::{Agg, Bucket, FieldPath, PointField};
use crate::space::slug;

/// Series per chart.
pub const MAX_SERIES: usize = 8;
const TITLE_MAX: usize = 200;

/// The bucket of a chart: chosen by the data (`auto`) or fixed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChartBucket {
    #[default]
    Auto,
    Fixed(Bucket),
}

/// How the series of `series` are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    #[default]
    Line,
    /// Each value held until the next point.
    Step,
    /// The first series as candles (OHLC), the others as lines.
    Candle,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChartSpec {
    /// A slug draws the close; `slug.field` that field.
    pub series: Vec<FieldPath>,
    /// Raw period bounds, resolved when the data are read (`-30d` moves).
    pub from: Option<String>,
    pub to: Option<String>,
    pub bucket: ChartBucket,
    pub agg: Agg,
    pub title: Option<String>,
    pub area: bool,
    pub style: Style,
    /// Lines as % change from their first point.
    pub rebase: bool,
    /// Series drawn as bars.
    pub bars: Vec<FieldPath>,
}

/// `line` without its comment.
fn uncommented(line: &str) -> &str {
    let mut prev_blank = true;
    for (i, c) in line.char_indices() {
        if c == '#' && prev_blank {
            return &line[..i];
        }
        prev_blank = c.is_whitespace();
    }
    line
}

/// The distinct field paths of a comma-separated list (line `line_no`).
fn paths(value: &str, line_no: usize) -> Result<Vec<FieldPath>, String> {
    let bad = |what: &str| format!("line {line_no}: invalid {what}");
    let mut out: Vec<FieldPath> = Vec::new();
    for s in value.split(',').map(str::trim) {
        let path = FieldPath::parse(s).ok_or_else(|| bad("series field"))?;
        if slug::shape(&path.slug, 1, crate::domain::validate::SLUG_MAX).is_err() {
            return Err(bad("series slug"));
        }
        if !out.contains(&path) {
            out.push(path);
        }
        if out.len() > MAX_SERIES {
            return Err(format!("at most {MAX_SERIES} series per chart"));
        }
    }
    Ok(out)
}

fn bool_value(v: &str) -> Option<bool> {
    match v {
        "true" | "yes" => Some(true),
        "false" | "no" => Some(false),
        _ => None,
    }
}

/// The chart a block's body describes, or why not (a message for its reader).
pub fn parse(body: &str) -> Result<ChartSpec, String> {
    let mut spec = ChartSpec::default();
    let mut seen: Vec<String> = Vec::new();
    for (n, raw) in body.lines().enumerate() {
        let line = uncommented(raw).trim();
        if line.is_empty() {
            continue;
        }
        let line_no = n + 1;
        let (key, value) = line
            .split_once(':')
            .ok_or_else(|| format!("line {line_no}: expected `key: value`"))?;
        let (key, value) = (key.trim(), value.trim());
        if seen.iter().any(|k| k == key) {
            return Err(format!("line {line_no}: `{key}` given twice"));
        }
        seen.push(key.to_string());
        let bad = |what: &str| format!("line {line_no}: invalid {what}");
        match key {
            "series" => spec.series = paths(value, line_no)?,
            "bars" => spec.bars = paths(value, line_no)?,
            "from" | "to" => {
                let (from, to) = if key == "from" {
                    (Some(value), None)
                } else {
                    (None, Some(value))
                };
                Period::parse(from, to, Utc::now()).map_err(|_| bad(key))?;
                let slot = if key == "from" {
                    &mut spec.from
                } else {
                    &mut spec.to
                };
                *slot = Some(value.to_string());
            }
            "bucket" => {
                spec.bucket = match value {
                    "auto" => ChartBucket::Auto,
                    "none" => ChartBucket::Fixed(Bucket::None),
                    "day" => ChartBucket::Fixed(Bucket::Day),
                    "week" => ChartBucket::Fixed(Bucket::Week),
                    "month" => ChartBucket::Fixed(Bucket::Month),
                    _ => return Err(bad("bucket")),
                }
            }
            "fn" => {
                spec.agg = serde_json::from_value(serde_json::Value::String(value.into()))
                    .map_err(|_| bad("fn"))?;
            }
            "title" => {
                if value.chars().count() > TITLE_MAX {
                    return Err(bad("title (too long)"));
                }
                spec.title = (!value.is_empty()).then(|| value.to_string());
            }
            "area" => spec.area = bool_value(value).ok_or_else(|| bad("area"))?,
            "rebase" => spec.rebase = bool_value(value).ok_or_else(|| bad("rebase"))?,
            "style" => {
                spec.style = match value {
                    "line" => Style::Line,
                    "step" => Style::Step,
                    "candle" => Style::Candle,
                    _ => return Err(bad("style")),
                }
            }
            _ => return Err(format!("line {line_no}: unknown key `{key}`")),
        }
    }
    if spec.series.is_empty() {
        return Err("`series` is required".into());
    }
    if let Some(both) = spec.series.iter().find(|p| spec.bars.contains(p)) {
        return Err(format!("`{both}` is in both `series` and `bars`"));
    }
    if spec.series.len() + spec.bars.len() > MAX_SERIES {
        return Err(format!("at most {MAX_SERIES} series per chart"));
    }
    if spec.style == Style::Candle {
        if spec.rebase {
            return Err("`rebase` does not go with `style: candle`".into());
        }
        if spec
            .series
            .first()
            .is_some_and(|p| p.field != PointField::Close)
        {
            return Err("`style: candle` draws the first series' OHLC: name it by its slug".into());
        }
    }
    if let (Some(f), Some(t)) = (&spec.from, &spec.to) {
        Period::parse(Some(f), Some(t), Utc::now()).map_err(|_| "`to` is before `from`")?;
    }
    Ok(spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_key() {
        let s = parse(
            "# EUR\nseries: cnb-eur-buy, cnb-eur-sell , cnb-eur-buy.close, nvda.volume\n\
             from: -1y        # or a date\n\
             to: 2026-12-01\nbucket: week\nfn: last\ntitle: EUR#1 rates # comment\narea: yes\n",
        )
        .expect("spec");
        assert_eq!(
            s,
            ChartSpec {
                series: ["cnb-eur-buy", "cnb-eur-sell", "nvda.volume"]
                    .into_iter()
                    .map(|p| FieldPath::parse(p).expect(p))
                    .collect(),
                from: Some("-1y".into()),
                to: Some("2026-12-01".into()),
                bucket: ChartBucket::Fixed(Bucket::Week),
                agg: Agg::Last,
                title: Some("EUR#1 rates".into()),
                area: true,
                ..ChartSpec::default()
            }
        );
        let min = parse("series: a").expect("minimal");
        assert_eq!(
            (min.bucket, min.agg, min.area, min.title),
            (ChartBucket::Auto, Agg::Avg, false, None)
        );
    }

    #[test]
    fn refuses_bad_blocks() {
        let err = |body: &str| parse(body).expect_err(body);
        assert_eq!(err(""), "`series` is required");
        assert_eq!(err("title: x"), "`series` is required");
        assert_eq!(err("series: a\nseries: b"), "line 2: `series` given twice");
        assert_eq!(err("series: a\ncolor: red"), "line 2: unknown key `color`");
        assert_eq!(err("series a"), "line 1: expected `key: value`");
        assert_eq!(err("series: A_B"), "line 1: invalid series slug");
        assert_eq!(err("series: a,,b"), "line 1: invalid series slug");
        assert_eq!(err("series: a.vol"), "line 1: invalid series field");
        assert_eq!(err("series: .open"), "line 1: invalid series slug");
        assert_eq!(err("series: a\nfrom: yesterday"), "line 2: invalid from");
        assert_eq!(err("series: a\nto: -1q"), "line 2: invalid to");
        assert_eq!(err("series: a\nbucket: hour"), "line 2: invalid bucket");
        assert_eq!(err("series: a\nfn: median"), "line 2: invalid fn");
        assert_eq!(err("series: a\narea: maybe"), "line 2: invalid area");
        assert_eq!(
            err("series: a\nfrom: 2026-02-01\nto: 2026-01-01"),
            "`to` is before `from`"
        );
        assert_eq!(
            err("series: a,b,c,d,e,f,g,h,i"),
            "at most 8 series per chart"
        );
        assert!(parse("series: a,b,c,d,e,f,g,h").is_ok());
        assert_eq!(
            err(&format!("series: a\ntitle: {}", "t".repeat(201))),
            "line 2: invalid title (too long)"
        );
    }

    #[test]
    fn reads_styles_rebase_and_bars() {
        let s =
            parse("series: a, b\nstyle: step\nrebase: yes\nbars: a.volume, a.gap_pct, a.volume")
                .expect("spec");
        assert_eq!((s.style, s.rebase), (Style::Step, true));
        let bars: Vec<String> = s.bars.iter().map(ToString::to_string).collect();
        assert_eq!(bars, ["a.volume", "a.gap_pct"]);
        assert_eq!(parse("series: a").expect("default").style, Style::Line);
        assert!(parse("series: a.close, b\nstyle: candle\nbars: a.volume").is_ok());
        let err = |body: &str| parse(body).expect_err(body);
        assert_eq!(err("series: a\nstyle: area"), "line 2: invalid style");
        assert_eq!(err("series: a\nrebase: 1"), "line 2: invalid rebase");
        assert_eq!(
            err("series: a\nbars: a.vol"),
            "line 2: invalid series field"
        );
        assert_eq!(err("bars: a"), "`series` is required");
        assert_eq!(
            err("series: a, b.volume\nbars: b.volume"),
            "`b.volume` is in both `series` and `bars`"
        );
        assert_eq!(
            err("series: a,b,c,d,e\nbars: f,g,h,i"),
            "at most 8 series per chart"
        );
        assert_eq!(
            err("series: a\nstyle: candle\nrebase: true"),
            "`rebase` does not go with `style: candle`"
        );
        assert_eq!(
            err("series: a.high, b\nstyle: candle"),
            "`style: candle` draws the first series' OHLC: name it by its slug"
        );
    }
}
