//! `GET …/query`: one number over the period of one field and the points it
//! rests on; the gaps of the period (`gap_max`, `gaps`).

use chrono::Utc;
use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::find;
use crate::domain::series::period::Period;
use crate::domain::series::query::{GAP_THRESHOLD, GAP_THRESHOLD_MAX, GAPS_MAX};
use crate::domain::series::repo::gaps::{self, GapRow};
use crate::domain::series::repo::points::{self as repo, Pick};
use crate::domain::series::{
    Point, PointField, QueryFn, QueryResult, SeriesGap, SeriesQuery, compute,
};
use crate::error::AppError;

impl From<GapRow> for SeriesGap {
    fn from(g: GapRow) -> Self {
        SeriesGap {
            ts: g.ts,
            gap_pct: g.gap_pct,
            prev: Point::new(g.prev_ts, g.prev_value),
            point: g.point(),
        }
    }
}

/// The field of `q` (the gap functions read `gap_pct`: another one is 422
/// `field` = `invalid`) and the `gaps` threshold (0–1000: else 422
/// `threshold` = `out_of_range`; another function: ignored).
fn checked(q: &SeriesQuery) -> Result<(PointField, Option<f64>), AppError> {
    if !q.func.is_gap() {
        return Ok((q.field.unwrap_or_default(), None));
    }
    if q.field.is_some_and(|f| f != PointField::GapPct) {
        return Err(AppError::field("field", "invalid"));
    }
    let threshold = match q.func {
        QueryFn::Gaps => {
            let t = q.threshold.unwrap_or(GAP_THRESHOLD);
            if !(0.0..=GAP_THRESHOLD_MAX).contains(&t) {
                return Err(AppError::field("threshold", "out_of_range"));
            }
            Some(t)
        }
        _ => None,
    };
    Ok((PointField::GapPct, threshold))
}

pub async fn query(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
    q: &SeriesQuery,
) -> Result<QueryResult, AppError> {
    let (field, threshold) = checked(q)?;
    let period = Period::parse(q.from.as_deref(), q.to.as_deref(), Utc::now())?;
    let s = find(db, space_id, slug).await?;
    let mut r = QueryResult {
        series: s.slug.clone(),
        unit: field.unit(&s.unit),
        func: q.func,
        field,
        from: period.from,
        to: period.to,
        value: None,
        count: 0,
        first: None,
        last: None,
        at: None,
        threshold,
        gaps: None,
    };
    if q.func.is_gap() {
        // One statement: the lag window over the period is computed once.
        let limit = if threshold.is_some() { GAPS_MAX } else { 1 };
        let g = gaps::summary(db, space_id, s.id, period, threshold, limit).await?;
        r.count = u64::try_from(g.count).unwrap_or(0);
        r.first = g.first.as_ref().and_then(gap_point);
        r.last = g.last.as_ref().and_then(gap_point);
        match threshold {
            Some(_) => r.value = Some(g.hits.first().map_or(0, |h| h.total) as f64),
            // `value` and `at` are the largest gap's (`null` when it is beyond f64).
            None => {
                r.at = g.hits.first().and_then(gap_point);
                r.value = r.at.map(|p| p.value);
            }
        }
        r.gaps = Some(g.hits.into_iter().map(SeriesGap::from).collect());
        return Ok(r);
    }
    let span = repo::span(db, space_id, s.id, field, period).await?;
    let one = |pick| repo::one(db, space_id, s.id, field, period, pick);
    let (first, last) = (one(Pick::First).await?, one(Pick::Last).await?);
    let at = match q.func {
        QueryFn::Min => one(Pick::Min).await?,
        QueryFn::Max => one(Pick::Max).await?,
        _ => None,
    };
    let count = u64::try_from(span.count).unwrap_or(0);
    let mean = span.sum.filter(|_| count > 0).map(|sum| sum / count as f64);
    r.value = compute(q.func, first, last, at, mean);
    (r.count, r.first, r.last, r.at) = (count, first, last, at);
    Ok(r)
}

/// A gap row as the `gap_pct` field's point (`value` = the gap; `None`
/// beyond f64).
fn gap_point(g: &GapRow) -> Option<Point> {
    g.gap_pct.map(|pct| Point {
        value: pct,
        ..g.point()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(func: QueryFn, field: Option<PointField>, threshold: Option<f64>) -> SeriesQuery {
        SeriesQuery {
            func,
            from: None,
            to: None,
            field,
            threshold,
        }
    }

    fn reason(e: AppError) -> String {
        match e {
            AppError::Validation(f) => f.into_iter().map(|(k, v)| format!("{k} {v}")).collect(),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn gap_functions_read_the_gap() {
        let vol = Some(PointField::Volume);
        let ok = |q: SeriesQuery| checked(&q).expect("ok");
        assert_eq!(ok(q(QueryFn::Avg, None, None)), (PointField::Close, None));
        assert_eq!(
            ok(q(QueryFn::Max, vol, Some(5.0))),
            (PointField::Volume, None)
        );
        assert_eq!(
            ok(q(QueryFn::Gaps, None, None)),
            (PointField::GapPct, Some(GAP_THRESHOLD))
        );
        assert_eq!(
            ok(q(QueryFn::GapMax, Some(PointField::GapPct), None)),
            (PointField::GapPct, None)
        );
        let err = |q: SeriesQuery| reason(checked(&q).expect_err("bad"));
        assert_eq!(err(q(QueryFn::GapMax, vol, None)), "field invalid");
        for t in [-1.0, 1000.5, f64::NAN] {
            assert_eq!(
                err(q(QueryFn::Gaps, None, Some(t))),
                "threshold out_of_range",
                "{t}"
            );
        }
        assert!(checked(&q(QueryFn::Gaps, None, Some(0.0))).is_ok());
    }
}
