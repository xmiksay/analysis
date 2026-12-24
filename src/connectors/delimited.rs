//! The text tables the CSV / pipe sources publish (ČNB, ČSÚ, ECB, ARAD):
//! lines, fields (quoted or not), numbers with a decimal comma or point, and
//! their date forms.

use chrono::NaiveDate;

/// The non-empty lines of `body`, without a BOM or `\r`.
pub fn lines(body: &str) -> impl Iterator<Item = &str> {
    body.trim_start_matches('\u{feff}')
        .lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim().is_empty())
}

/// The fields of one line split at `sep`; a field in double quotes may hold
/// `sep`, and `""` inside it is one quote.
pub fn fields(line: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == sep && !quoted => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// A number with a decimal comma or point (spaces as thousands separators
/// ignored); empty, `.`, `-` or not finite: `None`.
pub fn number(s: &str) -> Option<f64> {
    let s: String = s
        .trim()
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| if c == ',' { '.' } else { c })
        .collect();
    if s.is_empty() || s == "." || s == "-" {
        return None;
    }
    s.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// `DD.MM.YYYY`, `YYYYMMDD`, `YYYY-MM-DD`, `YYYY-MM` (its first day),
/// `YYYY-Qn` (the quarter's first day), `YYYY` (1 January).
pub fn date(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    let ymd = |y: &str, m: &str, d: &str| {
        NaiveDate::from_ymd_opt(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)
    };
    let digits = |p: &str, n: usize| p.len() == n && p.bytes().all(|b| b.is_ascii_digit());
    if let [d, m, y] = s.split('.').collect::<Vec<_>>()[..] {
        return (digits(d, 2) && digits(m, 2) && digits(y, 4))
            .then(|| ymd(y, m, d))
            .flatten();
    }
    if digits(s, 8) {
        return ymd(&s[..4], &s[4..6], &s[6..]);
    }
    if digits(s, 4) {
        return ymd(s, "1", "1");
    }
    match s.split('-').collect::<Vec<_>>()[..] {
        [y, m, d] if digits(y, 4) && digits(m, 2) && digits(d, 2) => ymd(y, m, d),
        [y, m] if digits(y, 4) && digits(m, 2) => ymd(y, m, "1"),
        [y, q] if digits(y, 4) && q.len() == 2 && q.starts_with('Q') => {
            let n: u32 = q[1..].parse().ok().filter(|n| (1..=4).contains(n))?;
            NaiveDate::from_ymd_opt(y.parse().ok()?, (n - 1) * 3 + 1, 1)
        }
        _ => None,
    }
}

/// A table with a header line: its rows and the column of a header name.
#[derive(Debug, Default)]
pub struct Table {
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    /// The first line is the header.
    pub fn parse(body: &str, sep: char) -> Self {
        let mut lines = lines(body);
        let header = lines
            .next()
            .map(|h| {
                fields(h, sep)
                    .into_iter()
                    .map(|f| f.trim().to_string())
                    .collect()
            })
            .unwrap_or_default();
        let rows = lines.map(|l| fields(l, sep)).collect();
        Self { header, rows }
    }

    /// The index of column `name`.
    pub fn col(&self, name: &str) -> Option<usize> {
        self.header.iter().position(|h| h == name)
    }
}

/// The field `i` of `row` (missing: empty).
pub fn at(row: &[String], i: usize) -> &str {
    row.get(i).map_or("", String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).expect("date")
    }

    #[test]
    fn splits_quoted_fields() {
        assert_eq!(fields("a|b||c", '|'), ["a", "b", "", "c"]);
        assert_eq!(
            fields(r#""x, y",2,"say ""hi""","""#, ','),
            ["x, y", "2", r#"say "hi""#, ""]
        );
        assert_eq!(fields("", ';'), [""]);
    }

    #[test]
    fn numbers_take_either_decimal_mark() {
        assert_eq!(number("24,470"), Some(24.47));
        assert_eq!(number(" 4.62 "), Some(4.62));
        assert_eq!(number("1 234,5"), Some(1234.5));
        assert_eq!(number("-0,25"), Some(-0.25));
        for none in ["", " ", ".", "-", "n/a", "NaN", "inf"] {
            assert_eq!(number(none), None, "{none}");
        }
    }

    #[test]
    fn dates_of_every_source() {
        assert_eq!(date("02.01.2026"), Some(d(2026, 1, 2)));
        assert_eq!(date("20261106"), Some(d(2026, 11, 6)));
        assert_eq!(date("2026-12-23"), Some(d(2026, 12, 23)));
        assert_eq!(date("2026-11"), Some(d(2026, 11, 1)));
        assert_eq!(date("2026-Q3"), Some(d(2026, 7, 1)));
        assert_eq!(date("2026"), Some(d(2026, 1, 1)));
        for bad in [
            "2026-11K",
            "2026-12M12",
            "2026-Q5",
            "31.02.2026",
            "2.1.2026",
            "Datum",
            "",
            "202611",
        ] {
            assert_eq!(date(bad), None, "{bad}");
        }
    }

    #[test]
    fn lines_drop_bom_and_crlf() {
        let got: Vec<&str> = lines("\u{feff}a|b\r\n\r\n1|2\r\n").collect();
        assert_eq!(got, ["a|b", "1|2"]);
        let t = Table::parse("x;y\r\n1;2\r\n", ';');
        assert_eq!(t.col("y"), Some(1));
        assert_eq!(at(&t.rows[0], 1), "2");
        assert_eq!(at(&t.rows[0], 5), "");
    }
}
