//! Series connectors (phase 12 A): the `connector` merge field, the manual
//! sync (`202`, `409 sync_in_progress`, `422 connector_required`), the
//! worker's run per provider against a local stub of the providers, keys,
//! `rate_limited`, failures in the work queue.

use std::time::Duration;

use analysis::app::{self, AppState};
use analysis::connectors::{Bases, Provider};
use analysis::domain::series::service::sync as service;
use analysis::domain::series::sync::http::Pauses;
use analysis::domain::series::sync::{SeriesSync, run_due};
use analysis::space::service::connector_keys;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::Ctx;
use crate::common::seed::Fixture;
use crate::common::{PUBLIC_URL, TestDb, key, state};
use crate::series_stub::Stub;

/// A space whose app syncs from the stub, and that app's state (the worker's).
struct Sync {
    c: Ctx,
    state: AppState,
    stub: Stub,
}

/// Stores `secret` as the key of `provider` (as the CLI does); how many series became due.
async fn set_key(c: &Ctx, provider: Provider, secret: &str) -> u64 {
    let by = analysis::domain::authors::Author::cli();
    let set = connector_keys::set(&c.db.conn, &key(), c.f.space.id, provider, secret, by).await;
    set.expect("key").1
}

async fn setup(slug: &str) -> Sync {
    let db = TestDb::new().await;
    let stub = Stub::start().await;
    let mut st = state(db.conn.clone(), PUBLIC_URL, None);
    st.series_sync = SeriesSync::new(st.fetcher.clone(), Bases::all(&stub.base), Pauses::none());
    let app = app::router(st.clone());
    let f = Fixture::new(&db.conn, slug).await;
    Sync {
        c: Ctx { db, app, f },
        state: st,
        stub,
    }
}

impl Sync {
    async fn sync(&self, slug: &str, body: Value) -> (StatusCode, Value) {
        let res = self
            .c
            .call(
                Method::POST,
                &format!("/api/series/{slug}/sync"),
                Some(body),
            )
            .await;
        (res.status, res.json())
    }

    /// The series once its last run is recorded (a manual sync runs in the background).
    async fn synced(&self, slug: &str) -> Value {
        for _ in 0..100 {
            let s = self.c.json(&format!("/api/series/{slug}")).await;
            if !s["sync"]["synced_at"].is_null() && s["sync"]["in_progress"] == false {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("{slug} was not synced");
    }
}

#[tokio::test]
async fn the_connector_is_a_merge_field() {
    let s = setup("conn-merge").await;
    let c = &s.c;
    let created = c
        .ok(
            "/api/series/repo",
            json!({"name": "Repo", "unit": "%", "connector": {"kind": "cnb_repo"}}),
        )
        .await;
    assert_eq!(
        created["connector"],
        json!({"kind": "cnb_repo", "params": {}, "transform": "none"})
    );
    assert_eq!(
        created["attribution"],
        json!({"text": "Zdroj: ČNB", "url": null})
    );
    let sync = &created["sync"];
    assert_eq!(sync["backfill"], true);
    assert_eq!(sync["in_progress"], false);
    assert!(
        !sync["due_at"].is_null() && sync["synced_at"].is_null(),
        "{sync}"
    );

    // Omitted: kept, still due the same; the same connector again: no change.
    let kept = c.ok("/api/series/repo", json!({"description": "2T"})).await;
    assert_eq!(kept["connector"], created["connector"]);
    assert_eq!(kept["sync"], created["sync"]);
    let same = c
        .ok(
            "/api/series/repo",
            json!({"connector": {"kind": "cnb_repo", "params": {}}}),
        )
        .await;
    assert_eq!(same["sync"], created["sync"]);

    // Changed: normalized params, due again with a backfill; the list shows it.
    let fx = c
        .ok(
            "/api/series/repo",
            json!({"connector": {"kind": "cnb_fx", "params": {"currency": "usd"},
                   "transform": "yoy_pct"}}),
        )
        .await;
    assert_eq!(
        fx["connector"],
        json!({"kind": "cnb_fx", "params": {"currency": "USD"}, "transform": "yoy_pct"})
    );
    let list = c.json("/api/series").await;
    assert_eq!(list["items"][0]["connector"]["kind"], "cnb_fx");
    assert_eq!(list["items"][0]["sync"]["backfill"], true);

    // Refused: a bad or unknown param (with its path), an unknown kind or field.
    for (body, field, reason) in [
        (
            json!({"kind": "cnb_fx", "params": {"currency": "CZK"}}),
            "connector.params.currency",
            "invalid",
        ),
        (
            json!({"kind": "cnb_fx"}),
            "connector.params.currency",
            "required",
        ),
        (
            json!({"kind": "ecb", "params": {"key": "EST.B", "url": "x"}}),
            "connector.params.url",
            "unknown",
        ),
        (
            json!({"kind": "fred", "url": "http://x"}),
            "connector.url",
            "unknown",
        ),
    ] {
        let res = c.put("/api/series/repo", json!({"connector": body})).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(res.json()["fields"][field], reason, "{body}");
    }
    let res = c
        .put("/api/series/repo", json!({"connector": {"kind": "stooq"}}))
        .await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);

    // `null`: no connector, no sync state; the points stay.
    c.call(
        Method::POST,
        "/api/series/repo/points",
        Some(json!({"points": [{"ts": "2026-01-01", "value": 1.0}]})),
    )
    .await;
    let removed = c.ok("/api/series/repo", json!({"connector": null})).await;
    assert!(removed["connector"].is_null() && removed["sync"].is_null());
    assert!(removed["attribution"].is_null());
    assert_eq!(removed["point_count"], 1);
}

#[tokio::test]
async fn a_manual_sync_writes_the_points() {
    let s = setup("conn-manual").await;
    let c = &s.c;
    let (status, body) = s.sync("nope", json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    c.ok("/api/series/repo", json!({"name": "Repo", "unit": "%"}))
        .await;
    let (status, body) = s.sync("repo", json!({})).await;
    assert_eq!(
        (status, &body["code"]),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!("connector_required")
        )
    );

    c.ok(
        "/api/series/repo",
        json!({"connector": {"kind": "cnb_repo"}}),
    )
    .await;
    let (status, body) = s.sync("repo", json!({})).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    // The pending backfill of the new connector is taken.
    assert_eq!(body, json!({"series": "repo", "backfill": true}));
    let done = s.synced("repo").await;
    let sync = &done["sync"];
    assert!(sync["error"].is_null(), "{sync}");
    assert_eq!(sync["backfill"], false);
    let written = sync["points"].as_u64().expect("points");
    assert!(written > 5, "{sync}");
    assert_eq!(done["point_count"], written);
    // The step series starts the 10 years with the rate then in force.
    assert_eq!(done["last"]["ts"], "2026-11-06T00:00:00Z");
    assert_eq!(done["last"]["value"], 4.0);
    // Next: the coming 23:30 in Prague (21:30 or 22:30 UTC).
    let due = done["sync"]["due_at"].as_str().expect("due");
    assert!(
        due.ends_with("T21:30:00Z") || due.ends_with("T22:30:00Z"),
        "{due}"
    );

    // FX per unit; a manual backfill asked explicitly.
    c.ok(
        "/api/series/eur",
        json!({"name": "EUR", "connector": {"kind": "cnb_fx", "params": {"currency": "EUR"}}}),
    )
    .await;
    assert_eq!(run_due(&s.state, Provider::Cnb).await.expect("run"), 1);
    let eur = c
        .json("/api/series/eur/points?from=2026-01-02&to=2026-01-05")
        .await;
    assert_eq!(eur["points"][0]["value"], 24.17);
    let (status, body) = s.sync("eur", json!({"backfill": true})).await;
    assert_eq!(
        (status, &body["backfill"]),
        (StatusCode::ACCEPTED, &json!(true))
    );
    s.synced("eur").await;
}

#[tokio::test]
async fn one_run_holds_a_series() {
    let s = setup("conn-lease").await;
    let c = &s.c;
    c.ok(
        "/api/series/repo",
        json!({"name": "Repo", "connector": {"kind": "cnb_repo"}}),
    )
    .await;
    let claim = service::claim(&s.state.db, c.f.space.id, "repo", false)
        .await
        .expect("claimed");
    assert!(claim.backfill);
    let (status, body) = s.sync("repo", json!({})).await;
    assert_eq!(
        (status, &body["code"]),
        (StatusCode::CONFLICT, &json!("sync_in_progress"))
    );
    assert_eq!(
        c.json("/api/series/repo").await["sync"]["in_progress"],
        true
    );
    // The worker skips it too.
    assert_eq!(run_due(&s.state, Provider::Cnb).await.expect("run"), 0);
    // Removed and added again mid-run: the lease stays, no second run starts.
    c.ok("/api/series/repo", json!({"connector": null})).await;
    let back = json!({"connector": {"kind": "cnb_repo"}});
    c.ok("/api/series/repo", back).await;
    let (status, _) = s.sync("repo", json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    // The old run writes nothing and records nothing but the lease's end.
    let st = &s.state;
    let writes = std::sync::atomic::AtomicU32::new(0);
    let counted = || {
        writes.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    };
    let out = service::run(&st.db, &st.key, &st.series_sync, &claim, false, &counted)
        .await
        .expect("run");
    assert_eq!(
        (out.points, out.error.as_deref()),
        (0, Some(service::STALE))
    );
    // Nothing committed: the caches are left alone.
    assert_eq!(writes.load(std::sync::atomic::Ordering::Relaxed), 0);
    let r = c.json("/api/series/repo").await;
    assert_eq!(r["point_count"], 0, "{r}");
    let sync = &r["sync"];
    assert!(
        sync["synced_at"].is_null() && !sync["due_at"].is_null(),
        "{sync}"
    );
    assert_eq!(
        (&sync["backfill"], &sync["in_progress"]),
        (&json!(true), &json!(false))
    );
    // The new connector's run does, and drops the space's cached snapshots.
    let before = c.json("/api/series/snapshot?series=repo").await;
    assert!(before["rows"][0]["last"].is_null(), "{before}");
    assert_eq!(run_due(&s.state, Provider::Cnb).await.expect("run"), 1);
    assert!(c.json("/api/series/repo").await["point_count"].as_u64() > Some(0));
    let after = c.json("/api/series/snapshot?series=repo").await;
    assert!(!after["rows"][0]["last"].is_null(), "{after}");
}

#[tokio::test]
async fn failures_show_in_the_work_queue_until_fixed() {
    let s = setup("conn-fail").await;
    let c = &s.c;
    c.ok(
        "/api/series/us-10y",
        json!({"name": "US 10Y", "connector": {"kind": "fred", "params": {"id": "DGS10"}}}),
    )
    .await;
    assert_eq!(run_due(&s.state, Provider::Fred).await.expect("run"), 1);
    let failed = c.json("/api/series/us-10y").await;
    assert_eq!(failed["sync"]["error"], "key_missing");
    assert_eq!(
        Stub::count(&s.stub.hits.fred),
        0,
        "no request without a key"
    );
    let q = c.json("/api/work-queue").await;
    assert_eq!(q["failed_series"][0]["slug"], "us-10y");
    assert_eq!(q["failed_series"][0]["error"], "key_missing");
    assert_eq!(
        q["failed_series"][0]["synced_at"],
        failed["sync"]["synced_at"]
    );
    // The failed backfill stays pending; not due again before the next daily run.
    assert_eq!(failed["sync"]["backfill"], true);
    assert_eq!(run_due(&s.state, Provider::Fred).await.expect("run"), 0);

    // A key set: due at once (a wrong one: the provider's refusal, still pending).
    assert_eq!(set_key(c, Provider::Fred, "wrong").await, 1);
    assert_eq!(run_due(&s.state, Provider::Fred).await.expect("run"), 1);
    let refused = c.json("/api/series/us-10y").await;
    assert_eq!(refused["sync"]["error"], "HTTP 400");
    assert_eq!(refused["sync"]["backfill"], true);
    // Another error than the key's: setting a key does not make it due.
    assert_eq!(set_key(c, Provider::Fred, "x").await, 0);

    set_key(c, Provider::Fred, "fred-key").await;
    s.sync("us-10y", json!({})).await;
    let ok = s.synced("us-10y").await;
    assert!(ok["sync"]["error"].is_null(), "{ok}");
    assert_eq!(ok["sync"]["points"], 4);
    // The backfill succeeded: settled.
    assert_eq!(ok["sync"]["backfill"], false);
    assert_eq!(
        ok["attribution"]["text"],
        "Source: FRED, Federal Reserve Bank of St. Louis"
    );
    let q = c.json("/api/work-queue").await;
    assert_eq!(q["failed_series"], json!([]));
}

#[tokio::test]
async fn a_rate_limit_stops_the_providers_round() {
    let s = setup("conn-429").await;
    let c = &s.c;
    set_key(c, Provider::Tiingo, "t").await;
    for sym in ["nvda", "msft"] {
        c.ok(
            &format!("/api/series/{sym}"),
            json!({"name": sym, "connector": {"kind": "tiingo", "params": {"symbol": sym}}}),
        )
        .await;
    }
    assert_eq!(run_due(&s.state, Provider::Tiingo).await.expect("run"), 2);
    assert_eq!(
        Stub::count(&s.stub.hits.tiingo),
        1,
        "the second series is not asked"
    );
    for sym in ["nvda", "msft"] {
        let v = c.json(&format!("/api/series/{sym}")).await;
        assert_eq!(v["sync"]["error"], "rate_limited", "{sym}");
        assert_eq!(
            v["sync"]["backfill"], true,
            "a failed backfill stays pending"
        );
    }
    let q = c.json("/api/work-queue").await;
    assert_eq!(q["failed_series"].as_array().map(Vec::len), Some(2));
    // Other providers are not held back.
    c.ok(
        "/api/series/repo",
        json!({"name": "Repo", "connector": {"kind": "cnb_repo"}}),
    )
    .await;
    assert_eq!(run_due(&s.state, Provider::Cnb).await.expect("run"), 1);
}
