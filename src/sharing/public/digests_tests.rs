use chrono::{DateTime, TimeZone, Utc};

use super::*;
use crate::domain::digests::{DigestAnalysis, DigestPage};
use crate::domain::kinds::{AnalysisStatus, PageKind, SeriesPolarity};
use crate::domain::series::Point;
use crate::domain::series::snapshot::{ChangeUnit, SeriesSnapshot, SeriesSnapshotRow};
use crate::shares::html::Lang;
use crate::sharing::SpaceRef;

fn site() -> Site<'static> {
    Site {
        base: "https://analysis.test",
        slug: "pub",
        name: "Pub",
        indexable: false,
        lang: Lang::En,
    }
}

fn at() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 25, 6, 30, 0)
        .single()
        .expect("date")
}

fn row() -> SeriesSnapshotRow {
    SeriesSnapshotRow {
        series: "eurczk".into(),
        name: "EUR <CZK>".into(),
        unit: "CZK".into(),
        change_unit: ChangeUnit::Pct,
        last: Some(Point::new(at(), 24.915)),
        change_1d: Some(0.25),
        change_1m: None,
        change_1y: Some(-1.5),
        change_5y: None,
        min_52w: None,
        max_52w: None,
        last_change: None,
        volume_ratio: None,
        max_gap_pct: None,
        max_gap_at: None,
        pinned: true,
        polarity: SeriesPolarity::UpBad,
        topics: Vec::new(),
        spark: None,
    }
}

fn digest() -> SharedDigest {
    SharedDigest {
        space: SpaceRef {
            slug: "pub".into(),
            name: "Pub".into(),
        },
        run: at(),
        title: "Run <1>".into(),
        summary: "Sum".into(),
        body: "Body".into(),
        pages: vec![DigestPage {
            topic: "t".into(),
            kind: PageKind::Page,
            page: Some("p".into()),
            title: Some("Page P".into()),
            version_id: uuid::Uuid::nil(),
            version_at: Some(at()),
            current: true,
        }],
        analyses: vec![DigestAnalysis {
            slug: "a".into(),
            title: Some("Analysis A".into()),
            status: Some(AnalysisStatus::Active),
        }],
        markets: serde_json::to_value(SeriesSnapshot {
            as_of: at(),
            rows: vec![row()],
            total: 1,
            truncated: false,
        })
        .expect("json"),
        cross_links: Vec::new(),
        created_at: at(),
        updated_at: at(),
    }
}

#[test]
fn a_digest_page_lists_its_links_and_the_frozen_table() {
    let html = digest_html(&site(), &digest(), "<p>Body</p>");
    assert!(html.contains("<h1>Run &lt;1&gt;</h1>"), "{html}");
    assert!(html.contains("<a href=\"/p/pub/topics/t/overview/p\">Page P</a>"));
    assert!(html.contains("<a href=\"/p/pub/analyses/a\">Analysis A</a>"));
    assert!(html.contains("<a href=\"/p/pub/digests\">Run digest</a>"));
    assert!(html.contains("<td>EUR &lt;CZK&gt;</td>"), "escaped: {html}");
    assert!(html.contains("24.915 CZK"));
    assert!(
        html.contains("<td>+0.25 %</td><td>—</td><td>-1.50 %</td>"),
        "{html}"
    );
    assert!(html.contains("as of 2026-12-25 06:30 UTC"));
}

#[test]
fn the_list_links_each_run() {
    let item = SharedDigestItem {
        run: at(),
        title: "Run".into(),
        summary: "What changed".into(),
        cross_links: Vec::new(),
        updated_at: at(),
    };
    let html = list_html(&site(), &[item]);
    assert!(
        html.contains("<a href=\"/p/pub/digests/2026-12-25T06:30:00Z\">Run</a>"),
        "{html}"
    );
    assert!(html.contains("What changed"));
    assert!(list_html(&site(), &[]).contains("Nothing yet."));
}

#[test]
fn an_empty_markets_table_is_left_out() {
    let mut d = digest();
    d.markets["rows"] = serde_json::json!([]);
    assert!(!digest_html(&site(), &d, "").contains("<table>"));
    d.markets = serde_json::json!("not a table");
    assert!(!digest_html(&site(), &d, "").contains("<table>"));
}

#[test]
fn an_older_table_shape_still_reads() {
    // Frozen before fields like `polarity` or `change_unit` existed, with one
    // since dropped: only what the page shows is read.
    let mut d = digest();
    d.markets = serde_json::json!({
        "as_of": "2026-12-25T06:30:00Z",
        "rows": [{"series": "eur", "name": "EUR", "unit": "CZK", "gone": 1,
                  "last": {"ts": "2026-12-24T00:00:00Z", "value": 25.0}, "change_1d": 0.5}]
    });
    let html = digest_html(&site(), &d, "");
    assert!(html.contains("<td>EUR</td>"), "{html}");
    assert!(
        html.contains("<td>+0.50 %</td><td>—</td><td>—</td>"),
        "{html}"
    );
}
