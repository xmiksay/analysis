//! Analyses: merge upsert, links, supersede / restore, filters.

use axum::http::StatusCode;
use serde_json::json;

use crate::{Ctx, code, field, keys};

#[tokio::test]
async fn upsert_merges_the_record() {
    let c = Ctx::new("analyses").await;
    c.topic("markets", None).await;
    c.topic("nvidia", Some("markets")).await;
    let n1 = c.news("https://hn.cz/n1", "NVIDIA news").await;
    let first = c
        .analysis(
            "gpu-demand",
            &["nvidia", "markets"],
            json!({
                "summary": "Short",
                "keywords": ["AI", " ai ", "Chips"],
                "sources": [
                    {"url": "https://www.hn.cz/x?utm_source=y", "title": "HN"},
                    {"url": "https://reuters.com/y", "published_at": "2026-12-01T00:00:00Z"},
                ],
                "news": [n1],
            }),
        )
        .await;
    assert_eq!(first["status"], "active");
    assert_eq!(first["keywords"], json!(["ai", "chips"]));
    assert_eq!(first["warnings"], json!([]));
    assert_eq!(first["topics"], json!(["markets", "nvidia"]));
    assert_eq!(first["sources"][0]["domain"], "hn.cz");
    assert_eq!(first["sources"][1]["title"], "");
    assert_eq!(first["sources"][0]["relevance"], "normal");
    assert_eq!(first["news"][0]["id"], n1.as_str());
    let news = c.json(&format!("/api/news/{n1}")).await;
    assert_eq!(news["status"], "analyzed");
    assert_eq!(news["analyses"], json!(["gpu-demand"]));

    // The source's space-level relevance, of its exact domain.
    c.ok("/api/sources/hn.cz", json!({"relevance": "primary"}))
        .await;
    let got = c.json("/api/analyses/gpu-demand").await;
    assert_eq!(got["sources"][0]["relevance"], "primary");

    // Omitted fields and links are kept.
    let res = c
        .put("/api/analyses/gpu-demand", json!({"title": "Retitled"}))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let kept = res.json();
    assert_eq!(kept["title"], "Retitled");
    for k in ["body", "summary", "news", "topics", "keywords", "relevance"] {
        assert_eq!(kept[k], first[k], "{k} kept");
    }
    assert_eq!(kept["sources"], got["sources"]);

    // `null` / `[]` clear them.
    let res = c
        .put(
            "/api/analyses/gpu-demand",
            json!({"title": "Replaced", "body": "New body", "relevance": "high",
                   "impact": "positive", "confidence": "high", "topics": ["markets"],
                   "summary": null, "sources": [], "news": null, "keywords": null}),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let replaced = res.json();
    assert_eq!(replaced["created_at"], first["created_at"]);
    assert_ne!(replaced["updated_at"], first["updated_at"]);
    assert_eq!(replaced["topics"], json!(["markets"]));
    assert_eq!(replaced["sources"], json!([]));
    assert_eq!(replaced["news"], json!([]));
    assert_eq!(replaced["keywords"], json!([]));
    assert_eq!(replaced["summary"], "");
    assert_eq!(
        c.json(&format!("/api/news/{n1}")).await["status"],
        "analyzed",
        "stays"
    );

    for (extra, name, reason) in [
        (json!({"topics": []}), "topics", "required"),
        (json!({"topics": ["nope"]}), "topics", "unknown"),
        (json!({"status": "superseded"}), "status", "invalid"),
        (json!({"news": [uuid::Uuid::new_v4()]}), "news", "unknown"),
        (json!({"supersedes": "gpu-demand"}), "supersedes", "self"),
        (json!({"supersedes": "nope"}), "supersedes", "unknown"),
        (
            json!({"sources": [{"url": "not a url"}]}),
            "sources[0].url",
            "invalid",
        ),
        (
            json!({"keywords": ["x".repeat(61)]}),
            "keywords",
            "too_long",
        ),
        (json!({"keywords": [" "]}), "keywords", "invalid"),
        (json!({"body": ""}), "body", "required"),
    ] {
        let mut body = json!({"title": "T", "body": "B", "relevance": "low", "impact": "mixed",
                              "confidence": "low", "topics": ["markets"]});
        if let (Some(b), Some(e)) = (body.as_object_mut(), extra.as_object()) {
            b.extend(e.clone());
        }
        let res = c.put("/api/analyses/gpu-demand", body).await;
        assert_eq!(field(&res, name), reason, "{extra}");
    }
    let big = "x".repeat(200 * 1024 + 1);
    let res = c
        .put(
            "/api/analyses/big",
            json!({"title": "T", "body": big, "relevance": "low", "impact": "mixed",
                   "confidence": "low", "topics": ["markets"]}),
        )
        .await;
    assert_eq!(field(&res, "body"), "too_long");

    assert_eq!(
        c.delete("/api/analyses/gpu-demand").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        c.get("/api/analyses/gpu-demand").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.delete("/api/analyses/gpu-demand").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn supersede_and_restore() {
    let c = Ctx::new("supersede").await;
    c.topic("t", None).await;
    c.analysis("a1", &["t"], json!({})).await;
    let a2 = c.analysis("a2", &["t"], json!({"supersedes": "a1"})).await;
    assert_eq!(a2["supersedes"], "a1");
    let a1 = c.json("/api/analyses/a1").await;
    assert_eq!(a1["status"], "superseded");
    assert_eq!(a1["superseded_by"], json!(["a2"]));

    // Rewriting a1 as active keeps it superseded while a2 supersedes it.
    let a1 = c.analysis("a1", &["t"], json!({"status": "active"})).await;
    assert_eq!(a1["status"], "superseded");
    // A cycle: a1 superseding a2 (which supersedes a1).
    let mut body = json!({"title": "T", "body": "B", "relevance": "low", "impact": "mixed",
                          "confidence": "low", "topics": ["t"], "supersedes": "a2"});
    let res = c.put("/api/analyses/a1", body.clone()).await;
    assert_eq!(code(&res, StatusCode::CONFLICT), "supersede_cycle");
    body["supersedes"] = json!("a3");
    c.analysis("a3", &["t"], json!({"supersedes": "a2"})).await;
    let res = c.put("/api/analyses/a1", body).await;
    assert_eq!(
        code(&res, StatusCode::CONFLICT),
        "supersede_cycle",
        "a1 ← a2 ← a3 ← a1"
    );

    // Two analyses supersede a1: removing one is not enough to restore it.
    c.analysis("b", &["t"], json!({"supersedes": "a1"})).await;
    assert_eq!(
        c.delete("/api/analyses/a2").await.status,
        StatusCode::NO_CONTENT
    );
    let a1 = c.json("/api/analyses/a1").await;
    assert_eq!(a1["status"], "superseded");
    assert_eq!(a1["superseded_by"], json!(["b"]));
    assert_eq!(
        c.json("/api/analyses/a3").await["supersedes"],
        serde_json::Value::Null
    );
    // b stops superseding a1 → active again (omitted would keep the link).
    c.analysis("b", &["t"], json!({})).await;
    assert_eq!(c.json("/api/analyses/a1").await["status"], "superseded");
    c.analysis("b", &["t"], json!({"supersedes": null})).await;
    assert_eq!(c.json("/api/analyses/a1").await["status"], "active");

    // A retracted analysis is not revived by a restore, nor superseded.
    c.analysis("r", &["t"], json!({"status": "retracted"}))
        .await;
    c.analysis("s", &["t"], json!({"supersedes": "r"})).await;
    assert_eq!(c.json("/api/analyses/r").await["status"], "retracted");
    c.delete("/api/analyses/s").await;
    assert_eq!(c.json("/api/analyses/r").await["status"], "retracted");

    // Deleting the superseding analysis restores the superseded one.
    c.analysis("c", &["t"], json!({"supersedes": "a1"})).await;
    assert_eq!(c.json("/api/analyses/a1").await["status"], "superseded");
    c.delete("/api/analyses/c").await;
    assert_eq!(c.json("/api/analyses/a1").await["status"], "active");
}

async fn slugs(c: &Ctx, q: &str) -> Vec<String> {
    keys(&c.json(&format!("/api/analyses{q}")).await, "slug")
}

#[tokio::test]
async fn list_filters() {
    let c = Ctx::new("anlist").await;
    c.topic("markets", None).await;
    c.topic("nvidia", Some("markets")).await;
    c.topic("other", None).await;
    c.tag("ai").await;
    c.analysis(
        "a",
        &["nvidia"],
        json!({"tags": ["AI"], "relevance": "critical", "impact": "positive",
               "title": "Poptávka po čipech"}),
    )
    .await;
    c.analysis(
        "b",
        &["other"],
        json!({"relevance": "low", "impact": "negative"}),
    )
    .await;
    c.analysis("c", &["markets"], json!({"supersedes": "b"}))
        .await;

    assert_eq!(
        slugs(&c, "").await,
        ["c", "a"],
        "active only, newest update first"
    );
    assert_eq!(
        slugs(&c, "?status=any").await,
        ["b", "c", "a"],
        "superseding b updated it"
    );
    assert_eq!(slugs(&c, "?status=superseded").await, ["b"]);
    assert_eq!(slugs(&c, "?topic=markets").await, ["c", "a"], "descendants");
    assert_eq!(slugs(&c, "?topic=nvidia").await, ["a"]);
    assert_eq!(slugs(&c, "?tag=ai").await, ["a"]);
    assert_eq!(slugs(&c, "?tag=AI").await, ["a"]);
    assert_eq!(slugs(&c, "?relevance=high").await, ["a"]);
    assert_eq!(
        slugs(&c, "?relevance=low&status=any").await,
        ["b", "c", "a"]
    );
    assert_eq!(slugs(&c, "?impact=negative&status=any").await, ["b"]);
    assert_eq!(slugs(&c, "?q=cipech").await, ["a"]);
    assert_eq!(
        slugs(&c, "?since=2999-01-01T00:00:00Z").await,
        Vec::<String>::new()
    );
    assert_eq!(
        slugs(&c, "?until=2000-01-01T00:00:00Z").await,
        Vec::<String>::new()
    );
    let page = c.json("/api/analyses?limit=1&offset=1").await;
    assert_eq!(
        (page["total"].as_u64(), keys(&page, "slug")),
        (Some(2), vec!["a".to_string()])
    );
    assert_eq!(page["items"][0]["topics"], json!(["nvidia"]));
    assert!(page["items"][0].get("body").is_none());
    assert_eq!(
        c.get("/api/analyses?status=bogus").await.status,
        StatusCode::BAD_REQUEST,
        "a typed enum, like the other filters"
    );
}

#[tokio::test]
async fn a_retracted_analysis_does_not_hold_its_target() {
    let c = Ctx::new("retract").await;
    c.topic("t", None).await;
    c.analysis("x", &["t"], json!({})).await;
    c.analysis("a", &["t"], json!({"supersedes": "x"})).await;
    assert_eq!(c.json("/api/analyses/x").await["status"], "superseded");

    // Retracting a releases x; un-retracting takes it again.
    c.analysis(
        "a",
        &["t"],
        json!({"supersedes": "x", "status": "retracted"}),
    )
    .await;
    assert_eq!(c.json("/api/analyses/x").await["status"], "active");
    // An omitted status keeps `retracted`; `null` resets it to `active`.
    c.analysis("a", &["t"], json!({})).await;
    assert_eq!(c.json("/api/analyses/a").await["status"], "retracted");
    assert_eq!(c.json("/api/analyses/x").await["status"], "active");
    c.analysis("a", &["t"], json!({"status": null})).await;
    assert_eq!(c.json("/api/analyses/x").await["status"], "superseded");

    // Another active holder keeps x superseded; once only retracted ones are
    // left, x is active again, and rewriting x as active keeps it active.
    c.analysis("b", &["t"], json!({"supersedes": "x"})).await;
    c.analysis(
        "a",
        &["t"],
        json!({"supersedes": "x", "status": "retracted"}),
    )
    .await;
    assert_eq!(c.json("/api/analyses/x").await["status"], "superseded");
    c.analysis(
        "b",
        &["t"],
        json!({"supersedes": "x", "status": "retracted"}),
    )
    .await;
    assert_eq!(c.json("/api/analyses/x").await["status"], "active");
    c.analysis("x", &["t"], json!({})).await;
    assert_eq!(c.json("/api/analyses/x").await["status"], "active");

    // Written as retracted from the start: the target is never superseded.
    c.analysis("y", &["t"], json!({})).await;
    c.analysis(
        "r",
        &["t"],
        json!({"supersedes": "y", "status": "retracted"}),
    )
    .await;
    assert_eq!(c.json("/api/analyses/y").await["status"], "active");
    // A retracted target stays retracted.
    c.analysis("y", &["t"], json!({"status": "retracted"}))
        .await;
    c.analysis("s", &["t"], json!({"supersedes": "y"})).await;
    c.analysis(
        "s",
        &["t"],
        json!({"supersedes": "y", "status": "retracted"}),
    )
    .await;
    assert_eq!(c.json("/api/analyses/y").await["status"], "retracted");
}

#[tokio::test]
async fn input_lists_and_urls_are_capped() {
    let c = Ctx::new("caps").await;
    c.topic("t", None).await;
    let base = json!({"title": "T", "body": "B", "relevance": "low", "impact": "mixed",
                      "confidence": "low", "topics": ["t"]});
    let with = |k: &str, v: serde_json::Value| {
        let mut b = base.clone();
        b[k] = v;
        b
    };
    let src = |url: String| json!({"url": url});
    let many = |n: usize, f: &dyn Fn(usize) -> serde_json::Value| (0..n).map(f).collect::<Vec<_>>();
    for (body, name, reason) in [
        (with("tags", json!(vec!["same"; 101])), "tags", "too_many"),
        (
            with("keywords", json!(vec!["same"; 101])),
            "keywords",
            "too_many",
        ),
        (
            with("topics", json!(many(101, &|_| json!("t")))),
            "topics",
            "too_many",
        ),
        (
            with("news", json!(many(201, &|_| json!(uuid::Uuid::nil())))),
            "news",
            "too_many",
        ),
        (
            with(
                "sources",
                json!(many(201, &|i| src(format!("https://x.cz/{i}")))),
            ),
            "sources",
            "too_many",
        ),
        (
            with(
                "sources",
                json!([src(format!("https://x.cz/{}", "a".repeat(2048)))]),
            ),
            "sources[0].url",
            "too_long",
        ),
    ] {
        let res = c.put("/api/analyses/capped", body).await;
        assert_eq!(field(&res, name), reason, "{name}");
    }
    // At the limits it is accepted.
    let body = with(
        "sources",
        json!(many(200, &|i| src(format!("https://x.cz/{i}")))),
    );
    let mut body = body;
    body["tags"] = json!(vec!["same"; 100]);
    body["keywords"] = json!(vec!["same"; 100]);
    c.ok("/api/analyses/capped", body).await;
}
