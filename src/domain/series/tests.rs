use chrono::{DateTime, Utc};

use super::*;
use crate::domain::kinds::SeriesPolarity;
use crate::error::AppError;
use repo::SeriesModel;

fn reason(e: AppError) -> String {
    match e {
        AppError::Validation(f) => f.into_iter().map(|(k, v)| format!("{k} {v}")).collect(),
        other => format!("{other:?}"),
    }
}

fn parse(json: &str) -> SeriesInput {
    serde_json::from_str(json).expect(json)
}

fn stored() -> SeriesModel {
    let now = Utc::now();
    SeriesModel {
        id: uuid::Uuid::nil(),
        space_id: uuid::Uuid::nil(),
        slug: "eur".into(),
        name: "EUR".into(),
        unit: "CZK".into(),
        description: "Rate".into(),
        point_count: 0,
        created_at: now,
        updated_at: now,
        connector_kind: None,
        connector_params: None,
        connector_transform: None,
        connector_version: 0,
        sync_due_at: None,
        sync_backfill: false,
        sync_lease_until: None,
        synced_at: None,
        sync_error: None,
        synced_points: None,
        pinned: false,
        polarity: SeriesPolarity::Neutral,
    }
}

#[test]
fn the_stored_connector_reads_back_with_its_sync_state() {
    let now = Utc::now();
    let mut s = stored();
    assert_eq!(super::connector::view(&s, now), (None, None, None));
    s.connector_kind = Some("cnb_fx".into());
    s.connector_params = Some(serde_json::json!({"currency": "EUR"}));
    s.connector_transform = Some("none".into());
    s.sync_lease_until = Some(now + chrono::Duration::minutes(1));
    s.sync_error = Some("HTTP 500".into());
    s.synced_points = Some(3);
    let (c, a, state) = super::connector::view(&s, now);
    let c = c.expect("connector");
    assert_eq!(c.param("currency"), "EUR");
    assert_eq!(a.expect("attribution").text, "Zdroj: ČNB");
    let state = state.expect("state");
    assert!(state.in_progress);
    assert_eq!(
        (state.error.as_deref(), state.points),
        (Some("HTTP 500"), Some(3))
    );
    // A stored kind this build does not know reads as none.
    s.connector_kind = Some("gone".into());
    assert_eq!(super::connector::of(&s), None);
}

#[test]
fn a_connector_is_a_merge_field() {
    assert!(parse("{}").connector.is_missing());
    assert!(matches!(
        parse(r#"{"connector": null}"#).connector,
        crate::patch::Patch::Null
    ));
    let set = parse(r#"{"connector": {"kind": "fred", "params": {"id": "DGS10"}}}"#);
    assert!(matches!(set.connector, crate::patch::Patch::Value(_)));
    assert!(serde_json::from_str::<SeriesInput>(r#"{"connector": {"kind": "nope"}}"#).is_err());
    assert!(
        serde_json::from_str::<SeriesInput>(r#"{"connector": {"kind": "ecb", "url": "x"}}"#)
            .is_err()
    );
}

#[test]
fn merge_validates_the_merged_series() {
    let s = stored();
    let kept = parse(r#"{"description": "New"}"#)
        .merge(Some(&s))
        .expect("kept");
    assert_eq!((kept.name.as_str(), kept.unit.as_str()), ("EUR", "CZK"));
    let cleared = parse(r#"{"unit": null, "description": null}"#)
        .merge(Some(&s))
        .expect("cleared");
    assert_eq!(
        (cleared.unit.as_str(), cleared.description.as_str()),
        ("", "")
    );
    let new = parse(r#"{"name": " N\nx ", "unit": " % "}"#)
        .merge(None)
        .expect("new");
    assert_eq!((new.name.as_str(), new.unit.as_str()), ("N x", "%"));
    assert_eq!(
        reason(parse("{}").merge(None).expect_err("new")),
        "name required"
    );
    assert_eq!(
        reason(
            parse(r#"{"name": null}"#)
                .merge(Some(&s))
                .expect_err("null")
        ),
        "name required"
    );
    let long = format!(r#"{{"unit": "{}"}}"#, "u".repeat(UNIT_MAX + 1));
    assert_eq!(
        reason(parse(&long).merge(Some(&s)).expect_err("unit")),
        "unit too_long"
    );
    let long = format!(
        r#"{{"description": "{}"}}"#,
        "d".repeat(DESCRIPTION_MAX + 1)
    );
    assert_eq!(
        reason(parse(&long).merge(Some(&s)).expect_err("description")),
        "description too_long"
    );
    assert!(serde_json::from_str::<SeriesInput>(r#"{"nope": 1}"#).is_err());
}

fn point(ts: &str, value: f64) -> Point {
    Point::new(
        DateTime::parse_from_rfc3339(ts)
            .expect(ts)
            .with_timezone(&Utc),
        value,
    )
}

#[test]
fn query_values_rest_on_their_points() {
    let (f, l) = (
        Some(point("2026-01-01T00:00:00Z", 20.0)),
        Some(point("2026-02-01T00:00:00Z", 25.0)),
    );
    let ext = Some(point("2026-01-15T00:00:00Z", 18.0));
    let c = |func| compute(func, f, l, ext, Some(21.5));
    assert_eq!(c(QueryFn::Avg), Some(21.5));
    assert_eq!(c(QueryFn::Min), Some(18.0));
    assert_eq!(c(QueryFn::Max), Some(18.0));
    assert_eq!(c(QueryFn::First), Some(20.0));
    assert_eq!(c(QueryFn::Last), Some(25.0));
    assert_eq!(c(QueryFn::Change), Some(5.0));
    assert_eq!(c(QueryFn::ChangePct), Some(25.0));
    // From a negative value: relative to its magnitude.
    let neg = Some(point("2026-01-01T00:00:00Z", -10.0));
    assert_eq!(compute(QueryFn::ChangePct, neg, l, None, None), Some(350.0));
    let zero = Some(point("2026-01-01T00:00:00Z", 0.0));
    assert_eq!(compute(QueryFn::ChangePct, zero, l, None, None), None);
    // A ratio past f64 is no number, not infinity (JSON has none).
    let tiny = Some(point("2026-01-01T00:00:00Z", 1e-300));
    let huge = Some(point("2026-02-01T00:00:00Z", 1e300));
    assert_eq!(compute(QueryFn::ChangePct, tiny, huge, None, None), None);
    assert_eq!(
        compute(QueryFn::Change, tiny, huge, None, None),
        Some(1e300)
    );
    for func in [QueryFn::Avg, QueryFn::Change, QueryFn::Min, QueryFn::Last] {
        assert_eq!(compute(func, None, None, None, None), None, "{func:?}");
    }
}

#[test]
fn wire_names_are_snake_case() {
    let j = |v: &dyn erased::Ser| v.json();
    assert_eq!(j(&QueryFn::ChangePct), "\"change_pct\"");
    assert_eq!(j(&Bucket::None), "\"none\"");
    assert_eq!(j(&Agg::First), "\"first\"");
    let q: PointsQuery = serde_json::from_str(r#"{"fn": "max", "bucket": "week"}"#).expect("q");
    assert_eq!((q.agg, q.bucket), (Some(Agg::Max), Some(Bucket::Week)));
    let q: SeriesQuery = serde_json::from_str(r#"{"fn": "change_pct"}"#).expect("q");
    assert_eq!(q.func, QueryFn::ChangePct);
}

mod erased {
    pub trait Ser {
        fn json(&self) -> String;
    }
    impl<T: serde::Serialize> Ser for T {
        fn json(&self) -> String {
            serde_json::to_string(self).expect("json")
        }
    }
}

#[test]
fn pinned_is_a_merge_field() {
    let mut s = stored();
    assert!(!parse("{}").merge(Some(&s)).expect("kept").pinned);
    assert!(
        parse(r#"{"pinned": true}"#)
            .merge(Some(&s))
            .expect("set")
            .pinned
    );
    s.pinned = true;
    assert!(parse("{}").merge(Some(&s)).expect("kept").pinned);
    assert!(
        !parse(r#"{"pinned": null}"#)
            .merge(Some(&s))
            .expect("reset")
            .pinned
    );
    assert!(!parse(r#"{"name": "N"}"#).merge(None).expect("new").pinned);
}

#[test]
fn polarity_is_a_merge_field_defaulting_to_neutral() {
    use SeriesPolarity::{Neutral, UpBad, UpGood};
    let merged = |json: &str, s: Option<&SeriesModel>| parse(json).merge(s).expect(json).polarity;
    let mut s = stored();
    assert_eq!(merged(r#"{"name": "N"}"#, None), Neutral);
    assert_eq!(merged(r#"{"polarity": "up_bad"}"#, Some(&s)), UpBad);
    s.polarity = UpGood;
    assert_eq!(merged("{}", Some(&s)), UpGood);
    assert_eq!(merged(r#"{"polarity": null}"#, Some(&s)), Neutral);
    assert!(serde_json::from_str::<SeriesInput>(r#"{"polarity": "up"}"#).is_err());
}
