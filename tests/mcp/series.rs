//! The series tools: upsert, points written / read / queried (equal to
//! REST), the removal tools behind the switch, the topic view's series.

use serde_json::json;

use crate::Ctx;

#[tokio::test]
async fn series_tools() {
    let c = Ctx::new("mcp-series").await;
    let e = c.editor();
    e.ok("upsert_topic", json!({"slug": "fx", "title": "FX"}))
        .await;
    let s = e
        .ok(
            "upsert_series",
            json!({"slug": "eur", "name": "EUR", "unit": "CZK", "topics": ["fx"]}),
        )
        .await;
    assert_eq!((&s["slug"], &s["topics"]), (&json!("eur"), &json!(["fx"])));
    let w = e
        .ok(
            "write_points",
            json!({"slug": "eur", "points": [
                {"ts": "2026-01-01", "value": 25.0},
                {"ts": "2026-02-01", "value": 24.0},
                {"ts": "2026-03-01", "value": 26.0},
            ]}),
        )
        .await;
    assert_eq!(w["created"], 3);
    let v = c.viewer();
    let parity = [
        (
            "list_series",
            json!({"topic": "fx"}),
            "/api/series?topic=fx",
        ),
        ("get_series", json!({"slug": "eur"}), "/api/series/eur"),
        (
            "get_points",
            json!({"slug": "eur", "bucket": "month", "fn": "max", "from": "2026-01-01"}),
            "/api/series/eur/points?bucket=month&fn=max&from=2026-01-01",
        ),
        (
            "query_series",
            json!({"slug": "eur", "fn": "change_pct", "from": "2026-01-01", "to": "2026-03-01"}),
            "/api/series/eur/query?fn=change_pct&from=2026-01-01&to=2026-03-01",
        ),
    ];
    for (tool, args, path) in parity {
        assert_eq!(
            v.ok(tool, args).await,
            c.get(path).await,
            "{tool} = GET {path}"
        );
    }
    let q = v
        .ok("query_series", json!({"slug": "eur", "fn": "min"}))
        .await;
    assert_eq!(
        (&q["value"], &q["at"]["ts"]),
        (&json!(24.0), &json!("2026-02-01T00:00:00Z"))
    );
    let topic = v.ok("get_topic", json!({"slug": "fx"})).await;
    assert_eq!(topic["series"][0]["slug"], "eur");
    // Errors as REST's.
    let err = e
        .err(
            "write_points",
            json!({"slug": "eur", "points": [{"ts": "x", "value": 1}]}),
        )
        .await;
    assert_eq!(
        err,
        json!({"code": "validation", "fields": {"points[0].ts": "invalid"}})
    );
    let err = v
        .err("query_series", json!({"slug": "nope", "fn": "avg"}))
        .await;
    assert_eq!(err, json!({"code": "not_found"}));

    // Deleting points and series needs the remove switch.
    c.remove_tools(true).await;
    let d = e
        .ok("delete_points", json!({"slug": "eur", "to": "2026-01-31"}))
        .await;
    assert_eq!(d, json!({"deleted": 1, "point_count": 2}));
    assert_eq!(
        e.ok("remove_series", json!({"slug": "eur"})).await,
        json!({"removed": true})
    );
    assert_eq!(e.ok("list_series", json!({})).await["total"], 0);
}
