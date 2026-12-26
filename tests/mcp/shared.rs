//! Phase 11: the read tools with `space` (a followed space), `search` with
//! `spaces`, `list_followed_spaces`; writes never take a space.

use axum::http::StatusCode;
use serde_json::json;

use super::Ctx;
use crate::common::sharing;

#[tokio::test]
async fn read_tools_take_a_followed_space() {
    let c = Ctx::new("mcp-reader").await;
    let p = sharing::publisher(&c.db.conn, "mcp-pub", "Shared gadgets body.", "Page").await;
    sharing::grant(&c.db.conn, p.id, c.f.space.id).await;
    sharing::follow(&c.db.conn, c.f.space.id, p.id).await;
    let hidden = sharing::publisher(&c.db.conn, "mcp-hidden", "Hidden gadgets body.", "X").await;
    let v = c.viewer();

    let follows = v.ok("list_followed_spaces", json!({})).await;
    assert_eq!(
        follows["items"][0]["publisher"]["slug"], "mcp-pub",
        "{follows}"
    );
    assert_eq!(follows["items"][0]["via"], "grant");

    for (tool, args, path) in [
        ("list_topics", json!({}), "/api/shared/mcp-pub/topics"),
        (
            "get_topic",
            json!({"slug": "t"}),
            "/api/shared/mcp-pub/topics/t",
        ),
        (
            "get_overview_page",
            json!({"topic": "t", "slug": "p"}),
            "/api/shared/mcp-pub/topics/t/overview/p",
        ),
        ("list_analyses", json!({}), "/api/shared/mcp-pub/analyses"),
        (
            "get_analysis",
            json!({"slug": "a"}),
            "/api/shared/mcp-pub/analyses/a",
        ),
    ] {
        let mut args = args;
        args["space"] = json!("mcp-pub");
        let got = v.ok(tool, args.clone()).await;
        assert_eq!(got, c.json(path).await, "{tool} = GET {path}");
        // A space it does not follow, and an unknown one: not found alike.
        for other in ["mcp-hidden", "mcp-nope"] {
            args["space"] = json!(other);
            let e = v.err(tool, args.clone()).await;
            assert_eq!(e["code"], "not_found", "{tool} {other}");
        }
    }
    // The own space's filters do not apply to a followed space: refused, not
    // silently dropped.
    for (name, value) in [("status", "active"), ("tag", "x"), ("relevance", "high")] {
        let e = v
            .err("list_analyses", json!({"space": "mcp-pub", (name): value}))
            .await;
        assert_eq!(e["fields"][name], "unknown", "{name}: {e}");
    }
    let got = v
        .ok(
            "list_analyses",
            json!({"space": "mcp-pub", "topic": "t", "q": "gadgets"}),
        )
        .await;
    assert_eq!(got["total"], 1, "{got}");

    // Without `space`: the own space, as before (it has no topic `t`).
    let own = v.err("get_topic", json!({"slug": "t"})).await;
    assert_eq!(own["code"], "not_found");

    // The search: own space by default, followed ones on request.
    let own = v.ok("search", json!({"q": "gadgets"})).await;
    assert_eq!(own["total"], 0, "{own}");
    let all = v.ok("search", json!({"q": "gadgets", "spaces": "*"})).await;
    assert_eq!(all["total"], 1, "{all}");
    assert_eq!(all["items"][0]["space"], "mcp-pub");
    assert_eq!(all["items"][0]["key"], "a");
    let e = v
        .err("search", json!({"q": "gadgets", "spaces": "mcp-hidden"}))
        .await;
    assert_eq!(e["fields"]["spaces"], "unknown", "{e}");
    let _ = hidden;

    // No write reaches another space; trust is not an MCP matter.
    let e = c
        .editor()
        .err(
            "upsert_topic",
            json!({"slug": "x", "title": "X", "space": "mcp-pub"}),
        )
        .await;
    assert_eq!(e["fields"]["space"], "unknown", "{e}");
    let names = c.editor().tool_names().await;
    assert!(
        !names
            .iter()
            .any(|n| n.contains("grant") || n.contains("follow_"))
    );
    let res = c
        .rest(axum::http::Method::GET, "/api/shared/mcp-pub/analyses/a")
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::OK);
}

/// Phase 15: `list_news` / `get_news` with `space` read a followed space's
/// shared news (the reader routes); the own filters are refused.
#[tokio::test]
async fn news_tools_take_a_followed_space() {
    let c = Ctx::new("mcp-news").await;
    let p = sharing::publisher(&c.db.conn, "mcp-npub", "Body", "Page").await;
    sharing::grant(&c.db.conn, p.id, c.f.space.id).await;
    sharing::follow(&c.db.conn, c.f.space.id, p.id).await;
    let v = c.viewer();
    let e = v.err("list_news", json!({"space": "mcp-npub"})).await;
    assert_eq!(e["code"], "not_found", "not shared: {e}");

    let id = sharing::shared_news(&c.db.conn, p.id, "Shared gadgets").await;
    let list = v.ok("list_news", json!({"space": "mcp-npub"})).await;
    assert_eq!(list, c.json("/api/shared/mcp-npub/news").await);
    assert_eq!(list["total"], 1, "{list}");
    assert!(list["items"][0].get("article_markdown").is_none(), "{list}");
    let one = v
        .ok(
            "get_news",
            json!({"space": "mcp-npub", "id": id.to_string()}),
        )
        .await;
    assert_eq!(
        one,
        c.json(&format!("/api/shared/mcp-npub/news/{id}")).await
    );
    assert_eq!(one["title"], "Shared gadgets");
    let e = v
        .err(
            "get_news",
            json!({"space": "mcp-nope", "id": id.to_string()}),
        )
        .await;
    assert_eq!(e["code"], "not_found");
    for (name, value) in [
        ("status", "triaged"),
        ("tag", "x"),
        ("domain", "news.example"),
    ] {
        let e = v
            .err("list_news", json!({"space": "mcp-npub", (name): value}))
            .await;
        assert_eq!(e["fields"][name], "unknown", "{name}: {e}");
    }
    let got = v
        .ok(
            "list_news",
            json!({"space": "mcp-npub", "q": "gadgets", "limit": 5}),
        )
        .await;
    assert_eq!(got["total"], 1, "{got}");
    // Without `space`: the own space's news (none).
    let own = v.ok("list_news", json!({})).await;
    assert_eq!(own["total"], 0, "{own}");
}
