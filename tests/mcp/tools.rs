//! Every tool through the endpoint; results equal the REST DTOs; errors,
//! unknown fields and merge semantics.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::{Client, Cred, Ctx};

/// Fields that move between two reads of the same record.
fn without(mut v: Value, keys: &[&str]) -> Value {
    if let Some(o) = v.as_object_mut() {
        for k in keys {
            o.remove(*k);
        }
    }
    v
}

#[tokio::test]
async fn every_tool_happy_path() {
    let c = Ctx::new("mcp-all").await;
    let res = c
        .rest(Method::PUT, "/api/skills/triage")
        .json(json!({"name": "Triage", "description": "When triaging", "body": "1. Read"}))
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let e = c.editor();

    // Writes first, so the reads have something to show.
    let tag = e
        .ok("upsert_tag", json!({"slug": "ai", "name": "AI"}))
        .await;
    assert_eq!(tag["slug"], "ai");
    let topic = e
        .ok(
            "upsert_topic",
            json!({"slug": "chips", "title": "Chips", "tags": ["ai", "nope"]}),
        )
        .await;
    assert_eq!(topic["warnings"][0]["value"], "nope", "warnings like REST");
    let feed = e
        .ok(
            "upsert_feed",
            json!({"url": "http://127.0.0.1:9/feed.xml", "title": "F"}),
        )
        .await;
    assert_eq!(feed["title"], "F");
    let news = e
        .ok(
            "upsert_news",
            json!({"url": "https://news.example/a", "title": "A"}),
        )
        .await;
    let id = news["id"].as_str().expect("id").to_string();
    let triaged = e
        .ok("triage_news", json!({"id": id, "topics": ["chips"]}))
        .await;
    assert_eq!(triaged["status"], "triaged");
    e.ok("refetch_article", json!({"id": id})).await;
    let analysis = e
        .ok(
            "upsert_analysis",
            json!({"slug": "a1", "title": "A1", "body": "B", "relevance": "high",
                   "impact": "positive", "confidence": "medium", "topics": ["chips"],
                   "news": [id]}),
        )
        .await;
    assert_eq!(analysis["slug"], "a1");
    e.ok(
        "upsert_overview_page",
        json!({"topic": "chips", "slug": "market", "title": "Market", "body": "M"}),
    )
    .await;
    e.ok("upsert_review", json!({"topic": "chips", "body": "R"}))
        .await;
    let source = e
        .ok(
            "set_source",
            json!({"domain": "news.example", "relevance": "high"}),
        )
        .await;
    assert_eq!(source["relevance"], "high");
    let queued = e
        .ok("refetch_source_articles", json!({"domain": "news.example"}))
        .await;
    assert!(queued["count"].is_number(), "{queued}");

    // Reads, a representative few compared with REST.
    let parity = [
        ("list_topics", json!({}), "/api/topics".to_string()),
        (
            "get_topic",
            json!({"slug": "chips"}),
            "/api/topics/chips".into(),
        ),
        (
            "get_analysis",
            json!({"slug": "a1"}),
            "/api/analyses/a1".into(),
        ),
        (
            "list_news",
            json!({"topic": "chips"}),
            "/api/news?topic=chips".into(),
        ),
        (
            "list_news",
            json!({"domain": "WWW.News.example", "status": "triaged"}),
            "/api/news?domain=news.example&status=triaged".into(),
        ),
        (
            "list_news",
            json!({"feed": feed["id"]}),
            format!("/api/news?feed={}", feed["id"].as_str().expect("feed id")),
        ),
        (
            "get_skill",
            json!({"slug": "triage"}),
            "/api/skills/triage".into(),
        ),
        (
            "get_source",
            json!({"domain": "news.example"}),
            "/api/sources/news.example".into(),
        ),
    ];
    for (tool, args, path) in parity {
        assert_eq!(
            e.ok(tool, args).await,
            c.json(&path).await,
            "{tool} = GET {path}"
        );
    }
    let news_rest = c.json(&format!("/api/news/{id}")).await;
    let news_mcp = e.ok("get_news", json!({"id": id})).await;
    assert_eq!(
        without(news_mcp, &["updated_at"]),
        without(news_rest, &["updated_at"])
    );
    let page = e
        .ok(
            "get_overview_page",
            json!({"topic": "chips", "slug": "market"}),
        )
        .await;
    assert_eq!(page["title"], "Market");
    let skills = e.ok("list_skills", json!({"limit": 10})).await;
    assert_eq!(skills["items"][0]["slug"], "triage");
    assert!(skills["items"][0].get("body").is_none(), "no bodies");
    assert_eq!(e.ok("list_tags", json!({})).await["total"], 1);
    let analyses = e.ok("list_analyses", json!({"status": "any"})).await;
    assert_eq!(analyses["total"], 1);
    e.ok("search", json!({"q": "Market"})).await;
    e.ok("work_queue", json!({})).await;
    assert_eq!(e.ok("list_feeds", json!({})).await["total"], 1);
    assert_eq!(
        e.ok("list_sources", json!({"relevance": "high"})).await["total"],
        1
    );

    // Removes, once the admin switched them on.
    c.remove_tools(true).await;
    let removed = json!({"removed": true});
    let calls = [
        (
            "remove_overview_page",
            json!({"topic": "chips", "slug": "market"}),
        ),
        ("remove_analysis", json!({"slug": "a1"})),
        ("remove_feed", json!({"url": "http://127.0.0.1:9/feed.xml"})),
        ("remove_source", json!({"domain": "news.example"})),
        ("remove_tag", json!({"slug": "ai"})),
        ("remove_topic", json!({"slug": "chips"})),
    ];
    for (tool, args) in calls {
        assert_eq!(e.ok(tool, args).await, removed, "{tool}");
    }
    assert_eq!(e.ok("list_topics", json!({})).await["total"], 0);
    assert_eq!(e.ok("list_feeds", json!({})).await["total"], 0);
    let gone = e
        .err("remove_feed", json!({"url": "http://127.0.0.1:9/feed.xml"}))
        .await;
    assert_eq!(gone, json!({"code": "not_found"}));
}

#[tokio::test]
async fn domain_errors_are_tool_errors() {
    let c = Ctx::new("mcp-errors").await;
    let e = c.editor();
    let missing = e.err("upsert_topic", json!({"slug": "t"})).await;
    assert_eq!(
        missing,
        json!({"code": "validation", "fields": {"title": "required"}})
    );
    let r = e.call("get_topic", json!({"slug": "nope"})).await;
    assert_eq!(r["isError"], true);
    assert_eq!(r["structuredContent"], json!({"code": "not_found"}));
    assert_eq!(r["content"][0]["text"], r#"{"code":"not_found"}"#);
    e.ok("upsert_topic", json!({"slug": "a", "title": "A"}))
        .await;
    e.ok(
        "upsert_topic",
        json!({"slug": "b", "title": "B", "parent": "a"}),
    )
    .await;
    let cycle = e
        .err("upsert_topic", json!({"slug": "a", "parent": "b"}))
        .await;
    assert_eq!(cycle, json!({"code": "topic_cycle"}));
    let feed = e
        .err("list_news", json!({"feed": uuid::Uuid::new_v4()}))
        .await;
    assert_eq!(
        feed,
        json!({"code": "validation", "fields": {"feed": "unknown"}})
    );
    let domain = e.err("list_news", json!({"domain": "a b"})).await;
    assert_eq!(
        domain,
        json!({"code": "validation", "fields": {"domain": "invalid"}})
    );
    let limit = e.err("list_news", json!({"limit": 500})).await;
    assert_eq!(limit["fields"]["limit"], "out_of_range");

    // Bad arguments are protocol errors.
    let bad = e
        .rpc_error(
            "tools/call",
            json!({"name": "list_news", "arguments": {"limit": "x"}}),
        )
        .await;
    assert_eq!(bad["code"], -32602, "{bad}");
    let no_key = e
        .rpc_error("tools/call", json!({"name": "get_topic", "arguments": {}}))
        .await;
    assert_eq!(no_key["code"], -32602, "{no_key}");
}

#[tokio::test]
async fn unknown_fields_are_refused() {
    let c = Ctx::new("mcp-unknown").await;
    let rest = c
        .rest(Method::PUT, "/api/topics/t")
        .json(json!({"title": "T", "nope": 1}))
        .send(&c.app)
        .await;
    assert_eq!(rest.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        rest.json(),
        json!({"code": "validation", "fields": {"nope": "unknown"}})
    );
    let e = c.editor();
    let unknown = json!({"code": "validation", "fields": {"nope": "unknown"}});
    let write = e
        .err(
            "upsert_topic",
            json!({"slug": "t", "title": "T", "nope": 1}),
        )
        .await;
    assert_eq!(write, unknown);
    assert_eq!(e.err("list_topics", json!({"nope": 1})).await, unknown);
    let nested = e
        .err(
            "upsert_analysis",
            json!({"slug": "a", "sources": [{"url": "https://x.cz/", "nope": 1}]}),
        )
        .await;
    assert_eq!(
        nested,
        json!({"code": "validation", "fields": {"sources[0].nope": "unknown"}}),
        "inside a cited source: its path"
    );
    assert_eq!(
        e.ok("list_topics", json!({})).await["total"],
        0,
        "nothing written"
    );
}

#[tokio::test]
async fn writes_merge() {
    let c = Ctx::new("mcp-merge").await;
    let e = c.editor();
    e.ok("upsert_tag", json!({"slug": "ai", "name": "AI"}))
        .await;
    let full = e
        .ok(
            "upsert_topic",
            json!({"slug": "t", "title": "T", "description": "D", "position": 3, "tags": ["ai"]}),
        )
        .await;
    let kept = e
        .ok("upsert_topic", json!({"slug": "t", "title": "T2"}))
        .await;
    assert_eq!(kept["title"], "T2");
    for k in ["description", "position", "tags"] {
        assert_eq!(kept[k], full[k], "{k}: omitted keeps");
    }
    let cleared = e
        .ok(
            "upsert_topic",
            json!({"slug": "t", "description": null, "tags": []}),
        )
        .await;
    assert_eq!(cleared["description"], "", "null clears");
    assert_eq!(cleared["tags"], json!([]), "[] empties");
    assert_eq!(cleared["position"], 3);
    let rest = c.json("/api/topics/t").await;
    assert_eq!(rest["topic"]["title"], "T2");
}

#[tokio::test]
async fn remove_feed_finds_a_feed_the_egress_rule_now_refuses() {
    let c = Ctx::new("mcp-feed-egress").await;
    c.remove_tools(true).await;
    let url = "http://127.0.0.1:9/private.xml";
    c.editor().ok("upsert_feed", json!({"url": url})).await;
    // The same database, served with private endpoints refused.
    let strict = c.db.app_strict();
    let e = Client {
        app: &strict,
        host: c.f.host(),
        cred: Cred::Bearer(c.f.editor_token.clone()),
    };
    let upsert = e.err("upsert_feed", json!({"url": url})).await;
    assert_eq!(
        upsert["fields"]["url"], "not_allowed",
        "writes keep the rule"
    );
    let removed = e.ok("remove_feed", json!({"url": url})).await;
    assert_eq!(removed, json!({"removed": true}));
    assert_eq!(e.ok("list_feeds", json!({})).await["total"], 0);
}
