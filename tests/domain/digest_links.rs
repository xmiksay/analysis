//! Phase 14 A: a digest's structured links (pages with the version written,
//! analyses, series) and its body's links — resolved on read, backlinks on
//! their targets, gone with the digest — its own backlinks, search and
//! isolation.

use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::{Ctx, field, keys};

const RUN: &str = "/api/digests/2026-12-25T06:00:00Z";
const KEY: &str = "2026-12-25T06:00:00Z";

/// Topic `t` with page `p` (and `q`), its review, analysis `a`, series `s`.
async fn records(c: &Ctx) -> (Value, Value) {
    c.topic("t", None).await;
    let p = c
        .ok(
            "/api/topics/t/overview/p",
            json!({"title": "P", "body": "One"}),
        )
        .await;
    c.ok(
        "/api/topics/t/overview/q",
        json!({"title": "Q", "body": "Q"}),
    )
    .await;
    let review = c
        .ok("/api/topics/t/review", json!({"body": "Review"}))
        .await;
    c.analysis("a", &["t"], json!({})).await;
    c.ok("/api/series/s", json!({"name": "Series S"})).await;
    (p, review)
}

/// The `kind` + `key` of each backlink of `v`.
fn backlinks(v: &Value) -> Vec<(String, String)> {
    v["backlinks"]
        .as_array()
        .expect("backlinks")
        .iter()
        .map(|b| {
            (
                b["kind"].as_str().unwrap_or_default().to_string(),
                b["key"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

fn digest_backlink() -> (String, String) {
    ("digest".into(), KEY.into())
}

#[tokio::test]
async fn links_resolve_and_count_as_backlinks() {
    let c = Ctx::new("digest-links").await;
    let (p, review) = records(&c).await;
    let v1 = p["version_id"].as_str().expect("version").to_string();
    let body = json!({
        "title": "Run", "body": "See [q](/topics/t/overview/q) and [gone](/analyses/nope).",
        "pages": [{"topic": "t", "page": "p", "version_id": v1}, {"topic": "t"}],
        "analyses": ["a"], "series": ["s"],
    });
    let res = c.put(RUN, body).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let d = res.json();
    assert_eq!(
        d["warnings"],
        json!([{"field": "body", "code": "link_unknown", "value": "/analyses/nope"}])
    );
    assert_eq!(d["pages"][0]["title"], "P");
    assert_eq!(d["pages"][0]["current"], true);
    assert_eq!(d["pages"][1]["kind"], "review");
    assert_eq!(d["pages"][1]["title"], "T", "a review: its topic's title");
    assert_eq!(
        d["pages"][1]["version_id"], review["version_id"],
        "omitted: current"
    );
    assert_eq!(
        d["analyses"],
        json!([{"slug": "a", "title": "Analysis a", "status": "active"}])
    );
    assert_eq!(d["series"], json!([{"slug": "s", "name": "Series S"}]));

    // Every target (structured or in the body) lists the digest.
    for path in [
        "/api/topics/t/overview/p",
        "/api/topics/t/overview/q",
        "/api/topics/t/review",
        "/api/analyses/a",
        "/api/series/s",
    ] {
        let v = c.json(path).await;
        assert!(backlinks(&v).contains(&digest_backlink()), "{path}: {v}");
    }
    assert_eq!(
        c.json("/api/series/s").await["backlinks"][0]["title"],
        "Run"
    );

    // A newer version of the page: the digest still names the one written.
    let p2 = c
        .ok("/api/topics/t/overview/p", json!({"body": "Two"}))
        .await;
    assert_ne!(p2["version_id"], p["version_id"]);
    let d = c.json(RUN).await;
    assert_eq!(d["pages"][0]["version_id"], v1);
    assert_eq!(d["pages"][0]["current"], false);
    assert!(d["pages"][0]["version_at"].is_string());

    // A merge keeps omitted link lists; `[]` / `null` empties them.
    let kept = c.ok(RUN, json!({"series": []})).await;
    assert_eq!(kept["analyses"][0]["slug"], "a");
    assert_eq!(kept["series"], json!([]));
    let s = c.json("/api/series/s").await;
    assert_eq!(s["backlinks_total"], 0, "unlinked: {s}");

    // Gone targets keep their key, without a title.
    assert_eq!(
        c.delete("/api/analyses/a").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        c.delete("/api/topics/t/overview/p").await.status,
        StatusCode::NO_CONTENT
    );
    let d = c.json(RUN).await;
    assert_eq!(
        d["analyses"],
        json!([{"slug": "a", "title": null, "status": null}])
    );
    assert_eq!(
        (&d["pages"][0]["title"], &d["pages"][0]["version_at"]),
        (&Value::Null, &Value::Null)
    );

    // Deleting the digest removes its links.
    assert_eq!(c.delete(RUN).await.status, StatusCode::NO_CONTENT);
    for path in ["/api/topics/t/overview/q", "/api/topics/t/review"] {
        let v = c.json(path).await;
        assert!(!backlinks(&v).contains(&digest_backlink()), "{path}: {v}");
    }
}

#[tokio::test]
async fn page_versions_are_checked() {
    let c = Ctx::new("digest-versions").await;
    let (p, review) = records(&c).await;
    let q = c.json("/api/topics/t/overview/q").await;
    let base = |pages: Value| json!({"title": "T", "body": "B", "pages": pages});
    let other = q["version_id"].clone();
    for (pages, name) in [
        (
            json!([{"topic": "t", "page": "p", "version_id": other}]),
            "pages[0].version_id",
        ),
        (
            json!([{"topic": "t", "page": "p"}, {"topic": "t", "version_id": p["version_id"]}]),
            "pages[1].version_id",
        ),
        (
            json!([{"topic": "t", "page": "p", "version_id": "6f9619ff-8b86-d011-b42d-00c04fc964ff"}]),
            "pages[0].version_id",
        ),
        (json!([{"topic": "t", "page": "nope"}]), "pages[0]"),
        (json!([{"topic": "nope"}]), "pages[0]"),
    ] {
        let res = c.put(RUN, base(pages)).await;
        assert_eq!(field(&res, name), "unknown", "{name}");
    }
    // Two versions of one page: refused; the current one twice: one page.
    let p2 = c
        .ok("/api/topics/t/overview/p", json!({"body": "Two"}))
        .await;
    let twice = json!([{"topic": "t", "page": "p", "version_id": p["version_id"]}, {"topic": "t", "page": "p"}]);
    assert_eq!(field(&c.put(RUN, base(twice)).await, "pages[1]"), "invalid");
    let same = json!([{"topic": "t", "page": "p"}, {"topic": "t", "page": "p", "version_id": p2["version_id"]}]);
    assert_eq!(
        c.ok(RUN, base(same)).await["pages"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    let ok = c
        .ok(
            RUN,
            base(json!([{"topic": "t", "version_id": review["version_id"]}])),
        )
        .await;
    assert_eq!(ok["pages"][0]["current"], true);
}

#[tokio::test]
async fn digests_are_link_targets_and_searchable() {
    let c = Ctx::new("digest-target").await;
    c.topic("t", None).await;
    c.ok(
        RUN,
        json!({"title": "Inflace v prosinci", "summary": "Sazby", "body": "Zadluženost roste."}),
    )
    .await;
    // Any RFC 3339 form of the run links the digest.
    let a = c
        .analysis(
            "a",
            &["t"],
            json!({"body": "See [run](/digests/2026-12-25T07:00:00+01:00) and [x](/digests/2026-01-01T00:00:00Z)."}),
        )
        .await;
    assert_eq!(
        a["warnings"],
        json!([{"field": "body", "code": "link_unknown", "value": "/digests/2026-01-01T00:00:00Z"}])
    );
    let d = c.json(RUN).await;
    assert_eq!(backlinks(&d), [("analysis".to_string(), "a".to_string())]);

    let hits = c.json("/api/search?q=zadluzenost").await;
    assert_eq!(keys(&hits, "kind"), ["digest"]);
    assert_eq!(keys(&hits, "key"), [KEY]);
    assert!(
        hits["items"][0]["snippet"]
            .as_str()
            .unwrap_or_default()
            .contains("<b>")
    );
    for q in ["inflace", "sazby"] {
        let hits = c.json(&format!("/api/search?q={q}&kind=digest")).await;
        assert_eq!(hits["total"], 1, "{q}");
    }
    // Digests have no topic or tag: those filters rule them out.
    let hits = c.json("/api/search?q=inflace&topic=t").await;
    assert_eq!(hits["total"], 0);
    let hits = c
        .json("/api/search?q=inflace&since=2026-12-26T00:00:00Z")
        .await;
    assert_eq!(hits["total"], 0, "since: by run");
}

#[tokio::test]
async fn another_spaces_records_are_unknown() {
    let c = Ctx::new("digest-iso").await;
    c.foreign_put("digest-iso-x", "/api/series/s", json!({"name": "S"}))
        .await;
    c.foreign_put(
        "digest-iso-y",
        "/api/digests/2026-12-25T06:00:00Z",
        json!({"title": "Theirs", "body": "B"}),
    )
    .await;
    let res = c
        .put(RUN, json!({"title": "T", "body": "B", "series": ["s"]}))
        .await;
    assert_eq!(field(&res, "series[0]"), "unknown");
    assert_eq!(c.get(RUN).await.status, StatusCode::NOT_FOUND);
    assert_eq!(c.json("/api/digests").await["total"], 0);
    // The same run in this space is its own digest.
    let res = c.put(RUN, json!({"title": "Mine", "body": "B"})).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
}
