//! The series tools: upsert, points written / read / queried (equal to
//! REST), OHLCV and the snapshot, the removal tools behind the switch, the
//! topic view's series.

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
            c.json(path).await,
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

#[tokio::test]
async fn ohlcv_and_snapshot_tools() {
    let c = Ctx::new("mcp-snapshot").await;
    let e = c.editor();
    e.ok("upsert_topic", json!({"slug": "cnb", "title": "CNB"}))
        .await;
    e.ok(
        "upsert_series",
        json!({"slug": "repo", "name": "Repo", "unit": "%", "topics": ["cnb"]}),
    )
    .await;
    e.ok(
        "upsert_series",
        json!({"slug": "nvda", "name": "NVDA", "unit": "USD"}),
    )
    .await;
    e.ok(
        "write_points",
        json!({"slug": "repo", "points": [
            {"ts": "2026-01-01", "value": 4.0},
            {"ts": "2026-01-30", "value": 3.8},
            {"ts": "2026-02-02", "value": 3.7512345},
        ]}),
    )
    .await;
    e.ok(
        "write_points",
        json!({"slug": "nvda", "points": [
            {"ts": "2026-01-05", "value": 104.0, "open": 100.0, "high": 105.0, "low": 99.0, "volume": 10.0},
            {"ts": "2026-01-06", "value": 111.0, "open": 110.0, "high": 112.0, "low": 108.0, "volume": 20.0},
        ]}),
    )
    .await;
    let err = e
        .err(
            "write_points",
            json!({"slug": "nvda", "points": [{"ts": "2026-01-07", "value": 1.0, "open": 1.0}]}),
        )
        .await;
    assert_eq!(
        err,
        json!({"code": "validation", "fields": {"points[0].high": "required"}})
    );
    let v = c.viewer();
    let parity = [
        (
            "get_points",
            json!({"slug": "nvda", "field": "gap_pct"}),
            "/api/series/nvda/points?field=gap_pct",
        ),
        (
            "query_series",
            json!({"slug": "nvda", "fn": "gaps", "threshold": 5}),
            "/api/series/nvda/query?fn=gaps&threshold=5",
        ),
    ];
    for (tool, args, path) in parity {
        assert_eq!(
            v.ok(tool, args).await,
            c.json(path).await,
            "{tool} = GET {path}"
        );
    }
    let snap = v.ok("series_snapshot", json!({"topic": "cnb"})).await;
    let rows = snap["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (
            &rows[0]["series"],
            &rows[0]["change_unit"],
            &rows[0]["change_1d"]
        ),
        (&json!("repo"), &json!("pp"), &json!(-0.05))
    );
    let r = v
        .call("series_snapshot", json!({"series": "nvda,repo"}))
        .await;
    let text = r["content"][0]["text"].as_str().expect("text");
    assert!(
        // Rounded to 4 decimals; Friday → Monday is a 1d change.
        text.contains("| repo | % | 3.7512 | 2026-02-02 | -0.05 pb |"),
        "{text}"
    );
    assert!(
        text.contains("| nvda | USD | 111 | 2026-01-06 | +6.73 % |"),
        "{text}"
    );
    let err = v.err("series_snapshot", json!({"topic": "nope"})).await;
    assert_eq!(
        err,
        json!({"code": "validation", "fields": {"topic": "unknown"}})
    );
}

/// `upsert_series` with a connector and `sync_series` (its result is the
/// REST `202` body); the background run reaches no real provider here.
#[tokio::test]
async fn connector_and_sync_tools() {
    use analysis::connectors::Bases;
    use analysis::domain::series::sync::SeriesSync;
    use analysis::domain::series::sync::http::Pauses;

    let db = crate::common::TestDb::new().await;
    let mut st = crate::common::state(db.conn.clone(), crate::common::PUBLIC_URL, None);
    // A port nobody listens on: the run fails at once with `connection failed`.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!(
        "http://127.0.0.1:{}",
        closed.local_addr().expect("addr").port()
    );
    drop(closed);
    st.series_sync = SeriesSync::new(st.fetcher.clone(), Bases::all(&base), Pauses::none());
    let f = crate::common::seed::Fixture::new(&db.conn, "mcp-sync").await;
    let c = Ctx {
        app: analysis::app::router(st),
        db,
        f,
    };
    let e = c.editor();
    e.ok("upsert_series", json!({"slug": "eur", "name": "EUR"}))
        .await;
    let err = e.err("sync_series", json!({"slug": "eur"})).await;
    assert_eq!(err["code"], "connector_required");
    let s = e
        .ok(
            "upsert_series",
            json!({"slug": "eur", "connector": {"kind": "cnb_fx", "params": {"currency": "eur"}}}),
        )
        .await;
    assert_eq!(s["connector"]["params"], json!({"currency": "EUR"}));
    assert_eq!(s["attribution"]["text"], "Zdroj: ČNB");
    let err = e
        .err(
            "upsert_series",
            json!({"slug": "eur", "connector": {"kind": "fred", "params": {}}}),
        )
        .await;
    assert_eq!(err["fields"]["connector.params.id"], "required");
    let started = e
        .ok("sync_series", json!({"slug": "eur", "backfill": true}))
        .await;
    assert_eq!(started, json!({"series": "eur", "backfill": true}));
    let v = c.viewer();
    for _ in 0..100 {
        let got = v.ok("get_series", json!({"slug": "eur"})).await;
        if !got["sync"]["synced_at"].is_null() {
            assert_eq!(got["sync"]["error"], "connection failed");
            let q = v.ok("work_queue", json!({})).await;
            assert_eq!(q["failed_series"][0]["slug"], "eur");
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("the sync did not finish");
}

/// `upsert_series` sets `polarity` (a merge field); `series_snapshot` carries
/// it per row and tells the agent in its `Rise` column.
#[tokio::test]
async fn polarity_reaches_the_snapshot_table() {
    let c = Ctx::new("mcp-polarity").await;
    let e = c.editor();
    let s = e
        .ok(
            "upsert_series",
            json!({"slug": "mortgage", "name": "Mortgage", "unit": "%", "polarity": "up_bad"}),
        )
        .await;
    assert_eq!(s["polarity"], "up_bad");
    e.ok(
        "upsert_series",
        json!({"slug": "gdp", "name": "GDP", "polarity": "up_good"}),
    )
    .await;
    e.ok("upsert_series", json!({"slug": "fx", "name": "FX"}))
        .await;
    let v = c.viewer();
    let snap = v.ok("series_snapshot", json!({})).await;
    let polarities: Vec<&serde_json::Value> = snap["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|r| &r["polarity"])
        .collect();
    assert_eq!(
        polarities,
        [&json!("neutral"), &json!("up_good"), &json!("up_bad")]
    );
    let r = v.call("series_snapshot", json!({})).await;
    let text = r["content"][0]["text"].as_str().expect("text");
    let line = |slug: &str| {
        text.lines()
            .find(|l| l.starts_with(&format!("| {slug} |")))
            .unwrap_or_else(|| panic!("{slug}: {text}"))
            .to_string()
    };
    assert!(text.contains("| Max gap 1m | Rise |"), "{text}");
    assert!(line("mortgage").ends_with(" | bad |"), "{text}");
    assert!(line("gdp").ends_with(" | good |"), "{text}");
    assert!(line("fx").ends_with(" | neutral |"), "{text}");
}
