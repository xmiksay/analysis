//! `GET /feeds/{space}/widget.json`: the latest digest and the pinned series
//! (from the snapshot cache), for a phone widget. Pure: [`widget`].

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::domain::digests::repo::DigestModel;
use crate::domain::digests::run_key;
use crate::domain::kinds::SeriesPolarity;
use crate::domain::series::snapshot::{ChangeUnit, SeriesSnapshot};

#[derive(Debug, PartialEq, Serialize)]
pub struct Widget {
    pub space: WidgetSpace,
    /// The latest digest (`null`: none yet).
    pub digest: Option<WidgetDigest>,
    /// When the series' values were read.
    pub as_of: DateTime<Utc>,
    /// The pinned series, by slug.
    pub series: Vec<WidgetSeries>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct WidgetSpace {
    pub slug: String,
    pub name: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct WidgetDigest {
    /// The run's key (`YYYY-MM-DDTHH:MM:SSZ`).
    pub run: String,
    pub title: String,
    pub summary: String,
    /// The digest in the app.
    pub url: String,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct WidgetSeries {
    pub slug: String,
    pub name: String,
    pub unit: String,
    /// `pct`: `change_1d` in percent; `pp`: in percentage points.
    pub change_unit: ChangeUnit,
    pub last: Option<WidgetPoint>,
    pub change_1d: Option<f64>,
    pub polarity: SeriesPolarity,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct WidgetPoint {
    pub ts: DateTime<Utc>,
    pub value: f64,
}

/// The widget of the space `space` (served on `origin`).
pub fn widget(
    space: WidgetSpace,
    origin: &str,
    latest: Option<&DigestModel>,
    snap: &SeriesSnapshot,
) -> Widget {
    Widget {
        space,
        digest: latest.map(|d| WidgetDigest {
            run: run_key(d.run),
            title: d.title.clone(),
            summary: d.summary.clone(),
            url: format!("{origin}/digests/{}", run_key(d.run)),
        }),
        as_of: snap.as_of,
        series: snap
            .rows
            .iter()
            .map(|r| WidgetSeries {
                slug: r.series.clone(),
                name: r.name.clone(),
                unit: r.unit.clone(),
                change_unit: r.change_unit,
                last: r.last.as_ref().map(|p| WidgetPoint {
                    ts: p.ts,
                    value: p.value,
                }),
                change_1d: r.change_1d,
                polarity: r.polarity,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use serde_json::json;

    use super::*;
    use crate::domain::series::Point;
    use crate::domain::series::snapshot::Facts;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).expect(s).to_utc()
    }

    fn acme() -> WidgetSpace {
        WidgetSpace {
            slug: "acme".into(),
            name: "Acme".into(),
        }
    }

    #[test]
    fn the_latest_digest_and_the_pinned_rows() {
        let run = at("2026-12-25T06:00:00Z");
        let digest = DigestModel {
            id: uuid::Uuid::new_v4(),
            space_id: uuid::Uuid::new_v4(),
            run,
            title: "Run".into(),
            summary: "What changed".into(),
            body: "B".into(),
            pages: json!([]),
            analyses: vec![],
            series: vec![],
            markets: json!({}),
            refs: vec![],
            created_at: run,
            updated_at: run + TimeDelta::minutes(5),
        };
        let row = Facts {
            slug: "repo".into(),
            name: "Repo".into(),
            unit: "%".into(),
            last: Some(Point::new(at("2026-12-24T00:00:00Z"), 4.0)),
            prev: Some(4.25),
            polarity: SeriesPolarity::UpBad,
            pinned: true,
            ..Facts::default()
        }
        .row();
        let snap = SeriesSnapshot {
            as_of: run,
            rows: vec![row],
            total: 1,
            truncated: false,
        };
        let w = widget(acme(), "https://acme.x.cz", Some(&digest), &snap);
        assert_eq!(
            serde_json::to_value(&w).expect("json"),
            json!({
                "space": {"slug": "acme", "name": "Acme"},
                "digest": {
                    "run": "2026-12-25T06:00:00Z",
                    "title": "Run",
                    "summary": "What changed",
                    "url": "https://acme.x.cz/digests/2026-12-25T06:00:00Z",
                },
                "as_of": "2026-12-25T06:00:00Z",
                "series": [{
                    "slug": "repo", "name": "Repo", "unit": "%", "change_unit": "pp",
                    "last": {"ts": "2026-12-24T00:00:00Z", "value": 4.0},
                    "change_1d": -0.25, "polarity": "up_bad",
                }],
            })
        );
        let empty = SeriesSnapshot {
            rows: vec![],
            ..snap
        };
        let w = widget(acme(), "https://acme.x.cz", None, &empty);
        assert_eq!((w.digest, w.series.len()), (None, 0));
    }
}
