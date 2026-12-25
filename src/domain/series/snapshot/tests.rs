use chrono::{DateTime, Utc};

use super::markdown::value;
use super::*;

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s)
        .expect(s)
        .with_timezone(&Utc)
}

#[test]
fn changes_are_pct_or_pp() {
    let pct = ChangeUnit::Pct;
    assert_eq!(change(Some(110.0), Some(100.0), pct), Some(10.0));
    assert_eq!(change(Some(90.0), Some(-100.0), pct), Some(190.0));
    assert_eq!(change(Some(1.0), Some(3.0), pct), Some(-66.67));
    assert_eq!(change(Some(1.0), Some(0.0), pct), None);
    assert_eq!(change(None, Some(1.0), pct), None);
    assert_eq!(change(Some(1e300), Some(1e-300), pct), None);
    assert_eq!(change(Some(4.25), Some(3.5), ChangeUnit::Pp), Some(0.75));
    assert_eq!(change(Some(3.5), Some(3.5), ChangeUnit::Pp), Some(0.0));
    assert_eq!(change(Some(3.5), Some(0.0), ChangeUnit::Pp), Some(3.5));
    assert_eq!(format_change(Some(1.5), pct), "+1.50 %");
    assert_eq!(format_change(Some(-0.25), ChangeUnit::Pp), "-0.25 pb");
    assert_eq!(format_change(Some(0.0), ChangeUnit::Pp), "+0.00 pb");
    assert_eq!(format_change(None, pct), "—");
}

#[test]
fn rows_follow_the_unit() {
    let last = Point {
        volume: Some(300.0),
        ..Point::new(at("2026-12-20T00:00:00Z"), 4.0)
    };
    let facts = Facts {
        slug: "repo".into(),
        name: "Repo".into(),
        unit: "%".into(),
        last: Some(last),
        prev: Some(4.25),
        base_1y: Some(5.0),
        avg_volume_3m: Some(200.0),
        max_gap: Some((at("2026-12-10T00:00:00Z"), Some(-2.345))),
        last_change: Some(at("2026-11-05T00:00:00Z")),
        polarity: SeriesPolarity::UpBad,
        ..Facts::default()
    };
    let r = facts.clone().row();
    assert_eq!(r.change_unit, ChangeUnit::Pp);
    assert_eq!(
        (r.change_1d, r.change_1m, r.change_1y),
        (Some(-0.25), None, Some(-1.0))
    );
    assert_eq!(r.last_change, Some(at("2026-11-05T00:00:00Z")));
    assert_eq!((r.volume_ratio, r.max_gap_pct), (Some(1.5), Some(-2.35)));
    assert_eq!(r.polarity, SeriesPolarity::UpBad);
    let stock = Facts {
        unit: "USD".into(),
        polarity: SeriesPolarity::UpGood,
        ..facts
    }
    .row();
    assert_eq!(stock.change_unit, ChangeUnit::Pct);
    assert_eq!(stock.change_1d, Some(-5.88));
    // Only a `%` series shows when it last changed.
    assert_eq!(stock.last_change, None);
    let table = markdown(&SeriesSnapshot {
        as_of: at("2026-12-24T10:00:00Z"),
        rows: vec![r, stock],
        total: 2,
        truncated: false,
    });
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(lines[0], "Series snapshot as of 2026-12-24 10:00 (UTC)");
    assert_eq!(
        lines[4],
        "| repo | % | 4 | 2026-12-20 | -0.25 pb | — | -1.00 pb | — | — | 2026-11-05 | 1.50× | -2.35 % (2026-12-10) | bad |"
    );
    assert!(
        lines[5].starts_with("| repo | USD | 4 | 2026-12-20 | -5.88 % |"),
        "{table}"
    );
    assert!(lines[5].ends_with(" | good |"), "{table}");
    assert!(lines[2].ends_with("| Max gap 1m | Rise |"), "{table}");
}

#[test]
fn values_are_rounded_for_reading() {
    assert_eq!(round_value(2.3928215353938187), 2.3928);
    assert_eq!(round_value(1.4084507042253502), 1.4085);
    assert_eq!(round_value(22.915), 22.915);
    assert_eq!(round_value(-0.00001), 0.0);
    assert_eq!(round_value(1e305), 1e305);
    assert_eq!(value(22.915), "22.915");
    assert_eq!(value(4.0), "4");
    assert_eq!(value(2.69192422), "2.6919");
    let p = |v| Point::new(at("2026-11-01T00:00:00Z"), v);
    let r = Facts {
        slug: "cz-cpi-yoy".into(),
        unit: "%".into(),
        last: Some(Point {
            open: Some(2.123456),
            close: Some(2.3928215353938187),
            volume: Some(1.23456789),
            ..p(2.3928215353938187)
        }),
        // Changes count from the unrounded values.
        base_1y: Some(2.38781),
        min_52w: Some(p(1.4084507042253502)),
        max_52w: Some(p(2.6919242273180544)),
        ..Facts::default()
    }
    .row();
    let last = r.last.expect("last");
    assert_eq!(
        (last.value, last.open, last.close),
        (2.3928, Some(2.1235), Some(2.3928))
    );
    assert_eq!(last.volume, Some(1.23456789));
    assert_eq!(r.change_1y, Some(0.01));
    let table = markdown(&SeriesSnapshot {
        as_of: at("2026-12-24T10:00:00Z"),
        rows: vec![r],
        total: 1,
        truncated: false,
    });
    assert!(
        table.contains(
            "| cz-cpi-yoy | % | 2.3928 | 2026-11-01 | — | — | +0.01 pb | — | 1.4085–2.6919 |"
        ),
        "{table}"
    );
    // Neutral by default: neither good nor bad.
    assert!(table.ends_with(" | neutral |\n"), "{table}");
}

#[test]
fn horizons_count_back_from_now() {
    let h = Horizons::at(at("2026-03-31T12:00:00Z"));
    assert_eq!(h.month, at("2026-02-28T12:00:00Z"));
    assert_eq!(h.year, at("2025-03-31T12:00:00Z"));
    assert_eq!(h.five_years, at("2021-03-31T12:00:00Z"));
    assert_eq!(h.weeks_52, at("2025-04-01T12:00:00Z"));
    assert_eq!(h.months_3, at("2025-12-31T12:00:00Z"));
}
