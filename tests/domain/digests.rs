//! Phase 14 A: run digests — the merge upsert by run, validation, the list,
//! delete, the frozen markets table and concurrent writes of one run.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::series::write;
use crate::{Ctx, field, keys};

const RUN: &str = "/api/digests/2026-12-25T06:00:00Z";

fn digest(title: &str) -> Value {
    json!({"title": title, "summary": "What changed", "body": "Run body."})
}

#[tokio::test]
async fn a_digest_is_a_merge_upsert_by_run() {
    let c = Ctx::new("digests").await;
    // Any RFC 3339 form of the run: stored in UTC, whole seconds.
    let res = c
        .put("/api/digests/2026-12-25T07:00:00.25+01:00", digest("Run 1"))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let created = res.json();
    assert_eq!(created["run"], "2026-12-25T06:00:00Z");
    assert_eq!(created["warnings"], json!([]));
    assert_eq!(
        (&created["pages"], &created["analyses"], &created["series"]),
        (&json!([]), &json!([]), &json!([]))
    );
    assert_eq!(created["markets"]["rows"], json!([]));

    let res = c.put(RUN, json!({"body": "New body.\nline"})).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let updated = res.json();
    assert_eq!(
        (&updated["title"], &updated["summary"], &updated["body"]),
        (
            &json!("Run 1"),
            &json!("What changed"),
            &json!("New body.\nline")
        )
    );
    assert_eq!(updated["created_at"], created["created_at"]);
    let reset = c.ok(RUN, json!({"summary": null, "title": "a\nb"})).await;
    assert_eq!(
        (&reset["summary"], &reset["title"]),
        (&json!(""), &json!("a b"))
    );
    let got = c.json("/api/digests/2026-12-25T06:00:00%2B00:00").await;
    assert_eq!(got["title"], "a b");

    let res = c.delete(RUN).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    assert_eq!(c.get(RUN).await.status, StatusCode::NOT_FOUND);
    assert_eq!(c.delete(RUN).await.status, StatusCode::NOT_FOUND);
    for path in ["/api/digests/nope", "/api/digests/2026-12-25"] {
        assert_eq!(c.get(path).await.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(c.delete(path).await.status, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn writes_are_validated() {
    let c = Ctx::new("digest-rules").await;
    let long = "x".repeat(301);
    for (path, body, name, reason) in [
        ("/api/digests/nope", digest("T"), "run", "invalid"),
        (
            "/api/digests/1900-01-01T00:00:00Z",
            digest("T"),
            "run",
            "invalid",
        ),
        (RUN, json!({"body": "B"}), "title", "required"),
        (RUN, json!({"title": "T"}), "body", "required"),
        (RUN, json!({"title": "T", "body": " "}), "body", "required"),
        (
            RUN,
            json!({"title": "T", "body": "B", "summary": long}),
            "summary",
            "too_long",
        ),
        (
            RUN,
            json!({"title": "T", "body": "B", "nope": 1}),
            "nope",
            "unknown",
        ),
        (
            RUN,
            json!({"title": "T", "body": "B", "analyses": ["x"]}),
            "analyses[0]",
            "unknown",
        ),
        (
            RUN,
            json!({"title": "T", "body": "B", "series": ["ok", "Bad!"]}),
            "series[1]",
            "unknown",
        ),
        (
            RUN,
            json!({"title": "T", "body": "B", "pages": [{"topic": "t"}]}),
            "pages[0]",
            "unknown",
        ),
        (
            RUN,
            json!({"title": "T", "body": "B", "pages": [{"topic": "t", "x": 1}]}),
            "pages[0].x",
            "unknown",
        ),
    ] {
        let res = c.put(path, body).await;
        assert_eq!(field(&res, name), reason, "{path} {name}");
    }
    let many: Vec<String> = (0..201).map(|i| format!("a{i}")).collect();
    let res = c
        .put(RUN, json!({"title": "T", "body": "B", "analyses": many}))
        .await;
    assert_eq!(field(&res, "analyses"), "too_many");
    assert_eq!(
        c.get(RUN).await.status,
        StatusCode::NOT_FOUND,
        "nothing written"
    );
    c.ok(RUN, digest("T")).await;
    let res = c.put(RUN, json!({"title": null})).await;
    assert_eq!(field(&res, "title"), "required");
    // A viewer reads, an editor writes.
    let res = crate::common::request::req(Method::PUT, &c.f.host(), RUN)
        .session(&c.f.viewer.session)
        .json(digest("T"))
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_list_is_newest_first_without_bodies() {
    let c = Ctx::new("digest-list").await;
    for day in ["01", "03", "02"] {
        c.ok(
            &format!("/api/digests/2026-12-{day}T06:00:00Z"),
            digest(&format!("Run {day}")),
        )
        .await;
    }
    let all = c.json("/api/digests").await;
    assert_eq!(all["total"], 3);
    assert_eq!(keys(&all, "title"), ["Run 03", "Run 02", "Run 01"]);
    assert!(all["items"][0].get("body").is_none(), "no body");
    assert!(all["items"][0].get("markets").is_none(), "no markets");
    let range = c
        .json("/api/digests?from=2026-12-02T00:00:00Z&to=2026-12-03T06:00:00Z&limit=1")
        .await;
    assert_eq!(range["total"], 2);
    assert_eq!(keys(&range, "run"), ["2026-12-03T06:00:00Z"]);
    let older = c.json("/api/digests?to=2026-12-02T05:59:59Z").await;
    assert_eq!(keys(&older, "title"), ["Run 01"]);
    let res = c.get("/api/digests?limit=0").await;
    assert_eq!(field(&res, "limit"), "out_of_range");
    let res = c.get("/api/digests?from=yesterday").await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_markets_table_is_frozen_at_each_write() {
    let c = Ctx::new("digest-markets").await;
    c.ok(
        "/api/series/eur",
        json!({"name": "EUR", "pinned": true, "polarity": "up_bad"}),
    )
    .await;
    c.ok("/api/series/off", json!({"name": "Not pinned"})).await;
    write(&c, "eur", json!([{"ts": "2026-12-01", "value": 25.0}])).await;
    let first = c.ok(RUN, digest("T")).await;
    let rows = first["markets"]["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "pinned only: {rows:?}");
    assert_eq!(rows[0]["series"], "eur");
    assert_eq!(rows[0]["last"]["value"], 25.0);
    assert_eq!(rows[0]["polarity"], "up_bad");
    assert!(rows[0]["spark"].is_array(), "with the sparkline");

    // A later change of the series does not touch the stored table …
    write(&c, "eur", json!([{"ts": "2026-12-02", "value": 26.0}])).await;
    let read = c.json(RUN).await;
    assert_eq!(read["markets"], first["markets"]);
    // … a later write of the run freezes it anew (the run's end).
    let again = c.ok(RUN, json!({})).await;
    assert_eq!(again["markets"]["rows"][0]["last"]["value"], 26.0);
    assert_ne!(again["markets"]["as_of"], first["markets"]["as_of"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_writes_of_one_run_make_one_digest() {
    let c = Ctx::new("digest-race").await;
    c.topic("t", None).await;
    c.analysis("a", &["t"], json!({})).await;
    for round in 0..6 {
        let path = format!("/api/digests/2026-12-0{}T06:00:00Z", round + 1);
        let body = |i: usize| {
            json!({"title": format!("T{i}"), "body": format!("[a](/analyses/a) {i}"),
                   "analyses": ["a"]})
        };
        let (a, b, d, e) = tokio::join!(
            c.put(&path, body(0)),
            c.put(&path, body(1)),
            c.put(&path, body(2)),
            c.put(&path, body(3)),
        );
        let mut statuses: Vec<u16> = [a, b, d, e].iter().map(|r| r.status.as_u16()).collect();
        statuses.sort_unstable();
        assert_eq!(statuses, [200, 200, 200, 201], "round {round}");
    }
    assert_eq!(c.json("/api/digests").await["total"], 6);
    // One link row per digest and target: the analysis counts each digest once.
    let a = c.json("/api/analyses/a").await;
    assert_eq!(a["backlinks_total"], 6, "{a}");
}

#[tokio::test]
async fn a_stored_markets_table_is_passed_through_as_written() {
    use sea_orm::ConnectionTrait;
    let c = Ctx::new("digest-old-markets").await;
    c.ok(RUN, digest("T")).await;
    // A table frozen in another shape (fields since dropped, none added yet)
    // reads back unchanged: it is never parsed into the live snapshot type.
    let old = json!({"as_of": "2026-01-01T00:00:00Z", "rows": [{"series": "x", "gone": 1}]});
    c.db.conn
        .execute_unprepared(&format!(
            "UPDATE digests SET markets = '{old}'::jsonb WHERE space_id = '{}'",
            c.f.space.id
        ))
        .await
        .expect("an older table");
    assert_eq!(c.json(RUN).await["markets"], old);
}

#[tokio::test]
async fn a_digest_keeps_what_its_texts_show() {
    use analysis::sharing::repo::content::digest_shows;
    let c = Ctx::new("digest-refs").await;
    let image = "/api/media/0123456789abcdef.png";
    c.ok(
        RUN,
        json!({"title": "T", "summary": format!("![i]({image})"),
               "body": "```chart\nseries: v\nfrom: -1y\n```\n"}),
    )
    .await;
    let space = c.f.space.id;
    let shows = |r: &'static str| digest_shows(&c.db.conn, space, r);
    assert!(shows(image).await.expect("query"));
    assert!(shows("chart:series: v\nfrom: -1y").await.expect("query"));
    assert!(!shows("chart:series: v").await.expect("query"));
    assert!(
        !shows("/api/media/ffffffffffffffff.png")
            .await
            .expect("query")
    );
    // Another space's digest never shows it.
    assert!(
        !digest_shows(&c.db.conn, uuid::Uuid::new_v4(), image)
            .await
            .expect("query")
    );
    // A rewrite replaces them.
    c.ok(RUN, json!({"summary": null, "body": "Plain."})).await;
    assert!(!shows(image).await.expect("query"));
}
