//! Tags: CRUD, unknown tags dropped with warnings on every kind, soft deletes.

use axum::http::StatusCode;
use sea_orm::{ConnectionTrait, Statement};
use serde_json::{Value, json};

use crate::{Ctx, code, field, keys, tag_slugs};

#[tokio::test]
async fn tag_crud_and_validation() {
    let c = Ctx::new("tags").await;
    let res = c
        .put(
            "/api/tags/ai",
            json!({"name": "AI", "description": "Use for *machine learning*.", "color": "#AABBCC"}),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let created = res.json();
    assert_eq!(
        (&created["slug"], &created["color"], &created["description"]),
        (
            &json!("ai"),
            &json!("#aabbcc"),
            &json!("Use for *machine learning*.")
        )
    );
    // A merge: description and color omitted → kept.
    let res = c.put("/api/tags/ai", json!({"name": "Artificial"})).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let replaced = res.json();
    assert_eq!(replaced["name"], "Artificial");
    assert_eq!(replaced["description"], "Use for *machine learning*.");
    assert_eq!(replaced["color"], "#aabbcc");
    assert_eq!(replaced["created_at"], created["created_at"]);
    assert_eq!(c.tag("chips").await["color"], "#64748b", "default color");

    let list = c.json("/api/tags").await;
    assert_eq!(list["total"], 2);
    assert_eq!(keys(&list, "slug"), ["ai", "chips"]);

    for (path, body, name, reason) in [
        (
            "/api/tags/Bad",
            json!({"name": "x"}),
            "slug",
            "invalid_chars",
        ),
        ("/api/tags/-a", json!({"name": "x"}), "slug", "edge_hyphen"),
        (
            &format!("/api/tags/{}", "a".repeat(41)) as &str,
            json!({"name": "x"}),
            "slug",
            "too_long",
        ),
        ("/api/tags/x", json!({"name": " "}), "name", "required"),
        (
            "/api/tags/x",
            json!({"name": "n".repeat(81)}),
            "name",
            "too_long",
        ),
        (
            "/api/tags/x",
            json!({"name": "x", "description": "d".repeat(4097)}),
            "description",
            "too_long",
        ),
        (
            "/api/tags/x",
            json!({"name": "x", "color": "red"}),
            "color",
            "invalid",
        ),
    ] {
        assert_eq!(field(&c.put(path, body).await, name), reason, "{path}");
    }
    c.ok(
        &format!("/api/tags/{}", "a".repeat(40)),
        json!({"name": "x", "description": "d".repeat(4096)}),
    )
    .await;

    assert_eq!(
        c.delete("/api/tags/chips").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        c.delete("/api/tags/chips").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.delete("/api/tags/Bad").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(keys(&c.json("/api/tags").await, "slug").len(), 2);
}

/// The `value`s of the `unknown_tag` warnings of a write response.
fn unknown(v: &Value) -> Vec<String> {
    v["warnings"]
        .as_array()
        .unwrap_or_else(|| panic!("no warnings: {v}"))
        .iter()
        .map(|w| {
            assert_eq!(
                (&w["field"], &w["code"]),
                (&json!("tags"), &json!("unknown_tag"))
            );
            w["value"].as_str().unwrap_or_default().to_string()
        })
        .collect()
}

#[tokio::test]
async fn unknown_tags_are_dropped_with_warnings() {
    let c = Ctx::new("tagwarn").await;
    c.tag("ai").await;
    c.tag("chips").await;
    let sent = json!(["Chips", " nope ", "ai", "chips", "nope"]);

    let topic = c
        .ok("/api/topics/t", json!({"title": "T", "tags": sent}))
        .await;
    assert_eq!(tag_slugs(&topic), ["chips", "ai"], "input order");
    assert_eq!(topic["tags"][0]["name"], "CHIPS");
    assert_eq!(unknown(&topic), ["nope"]);
    let kept = c.ok("/api/topics/t", json!({"title": "T2"})).await;
    assert_eq!(tag_slugs(&kept), ["chips", "ai"], "omitted: kept");
    assert_eq!(unknown(&kept), Vec::<String>::new());

    let news = c
        .ok(
            "/api/news",
            json!({"url": "https://x.cz/1", "title": "N", "tags": sent}),
        )
        .await;
    assert_eq!(
        (tag_slugs(&news), unknown(&news)),
        (vec!["chips".into(), "ai".into()], vec!["nope".into()])
    );
    let id = news["id"].as_str().expect("id").to_string();
    let triaged = c
        .ok(
            &format!("/api/news/{id}/topics"),
            json!({"topics": ["t"], "tags": ["ai", "gone"]}),
        )
        .await;
    assert_eq!(
        (tag_slugs(&triaged), unknown(&triaged)),
        (vec!["ai".into()], vec!["gone".into()])
    );
    let untouched = c
        .ok(&format!("/api/news/{id}/topics"), json!({"topics": []}))
        .await;
    assert_eq!(tag_slugs(&untouched), ["ai"], "omitted: kept");

    let analysis = c.analysis("a", &["t"], json!({"tags": sent})).await;
    assert_eq!(
        (tag_slugs(&analysis), unknown(&analysis)),
        (vec!["chips".into(), "ai".into()], vec!["nope".into()])
    );
    let kept = c.analysis("a", &["t"], json!({})).await;
    assert_eq!(tag_slugs(&kept), ["chips", "ai"], "omitted: kept");
    let cleared = c.analysis("a", &["t"], json!({"tags": null})).await;
    assert_eq!(tag_slugs(&cleared), Vec::<String>::new(), "null: none");

    let page = c
        .ok(
            "/api/topics/t/overview/p",
            json!({"title": "P", "body": "B", "tags": sent}),
        )
        .await;
    assert_eq!(
        (tag_slugs(&page), unknown(&page)),
        (vec!["chips".into(), "ai".into()], vec!["nope".into()])
    );
    // A retag alone stores no new version.
    let retagged = c
        .ok(
            "/api/topics/t/overview/p",
            json!({"title": "P", "body": "B", "tags": ["ai"]}),
        )
        .await;
    assert_eq!(retagged["version_id"], page["version_id"]);
    assert_eq!(tag_slugs(&retagged), ["ai"]);
    let review = c
        .ok("/api/topics/t/review", json!({"body": "R", "tags": sent}))
        .await;
    assert_eq!(
        (tag_slugs(&review), unknown(&review)),
        (vec!["chips".into(), "ai".into()], vec!["nope".into()])
    );

    // Caps: > 100 sent or > 20 kept is refused; unknown ones do not count.
    let res = c
        .put(
            "/api/topics/t",
            json!({"title": "T", "tags": vec!["x"; 101]}),
        )
        .await;
    assert_eq!(field(&res, "tags"), "too_many");
    let many: Vec<String> = (0..21).map(|i| format!("t{i}")).collect();
    for t in &many {
        c.tag(t).await;
    }
    let res = c
        .put("/api/topics/t", json!({"title": "T", "tags": many}))
        .await;
    assert_eq!(field(&res, "tags"), "too_many");
    let mut fits: Vec<String> = many[..20].to_vec();
    fits.extend((0..80).map(|i| format!("unknown-{i}")));
    let ok = c
        .ok("/api/topics/t", json!({"title": "T", "tags": fits}))
        .await;
    assert_eq!((tag_slugs(&ok).len(), unknown(&ok).len()), (20, 80));
}

/// The stored `tags` array of the row of `table` matching `cond`.
async fn stored(c: &Ctx, table: &str, cond: &str) -> Vec<String> {
    let row =
        c.db.conn
            .query_one(Statement::from_string(
                c.db.conn.get_database_backend(),
                format!("SELECT tags FROM {table} WHERE {cond}"),
            ))
            .await
            .expect("query")
            .expect("row");
    row.try_get_by_index(0).expect("tags")
}

#[tokio::test]
async fn a_deleted_tag_disappears_from_reads_only() {
    let c = Ctx::new("tagdel").await;
    c.tag("ai").await;
    c.tag("chips").await;
    let both = json!(["ai", "chips"]);
    c.ok("/api/topics/t", json!({"title": "T", "tags": both}))
        .await;
    let id = c
        .ok(
            "/api/news",
            json!({"url": "https://x.cz/1", "title": "N", "tags": both}),
        )
        .await["id"]
        .as_str()
        .expect("id")
        .to_string();
    c.analysis("a", &["t"], json!({"tags": both})).await;
    c.ok(
        "/api/topics/t/overview/p",
        json!({"title": "P", "body": "B", "tags": both}),
    )
    .await;
    c.ok("/api/topics/t/review", json!({"body": "R", "tags": both}))
        .await;

    assert_eq!(
        c.delete("/api/tags/chips").await.status,
        StatusCode::NO_CONTENT
    );
    let ai = vec!["ai".to_string()];
    assert_eq!(tag_slugs(&c.json("/api/analyses/a").await), ai);
    assert_eq!(c.json("/api/analyses").await["items"][0]["tags"], json!(ai));
    assert_eq!(tag_slugs(&c.json(&format!("/api/news/{id}")).await), ai);
    assert_eq!(c.json("/api/news").await["items"][0]["tags"], json!(ai));
    assert_eq!(tag_slugs(&c.json("/api/topics").await["items"][0]), ai);
    let detail = c.json("/api/topics/t").await;
    assert_eq!(tag_slugs(&detail["topic"]), ai);
    assert_eq!(tag_slugs(&detail["pages"][0]), ai);
    assert_eq!(tag_slugs(&detail["review"]), ai);
    assert_eq!(tag_slugs(&c.json("/api/topics/t/overview/p").await), ai);
    assert_eq!(tag_slugs(&c.json("/api/topics/t/review").await), ai);
    assert_eq!(
        field(&c.get("/api/analyses?tag=chips").await, "tag"),
        "unknown"
    );

    // The arrays are untouched: re-creating the slug brings it back.
    for (table, cond) in [
        ("topics", "slug = 't'"),
        ("news", "true"),
        ("analyses", "slug = 'a'"),
        ("pages", "kind = 'page'"),
        ("pages", "kind = 'review'"),
    ] {
        assert_eq!(stored(&c, table, cond).await, ["ai", "chips"], "{table}");
    }
    c.tag("chips").await;
    assert_eq!(tag_slugs(&c.json("/api/analyses/a").await), ["ai", "chips"]);
    assert_eq!(
        code(&c.delete("/api/tags/nope").await, StatusCode::NOT_FOUND),
        "not_found"
    );
}
