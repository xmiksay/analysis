//! Phase 14 A: `upsert_digest`, `get_digest`, `list_digests` — the REST
//! handlers over MCP; the reads also of a followed space.

use serde_json::json;

use crate::Ctx;
use crate::common::sharing;

#[tokio::test]
async fn digest_tools_are_the_rest_routes() {
    let c = Ctx::new("mcp-digests").await;
    let e = c.editor();
    e.ok("upsert_topic", json!({"slug": "t", "title": "T"}))
        .await;
    e.ok("upsert_review", json!({"topic": "t", "body": "Review"}))
        .await;
    let run = "2026-12-25T07:00:00+01:00";
    let created = e
        .ok(
            "upsert_digest",
            json!({"run": run, "title": "Run", "body": "[r](/topics/t/review)",
                   "pages": [{"topic": "t"}]}),
        )
        .await;
    assert_eq!(created["run"], "2026-12-25T06:00:00Z", "{created}");
    assert_eq!(created["pages"][0]["kind"], "review");
    let merged = e
        .ok("upsert_digest", json!({"run": run, "summary": "S"}))
        .await;
    assert_eq!(merged["pages"], created["pages"], "kept");

    let v = c.viewer();
    let got = v
        .ok("get_digest", json!({"run": "2026-12-25T06:00:00Z"}))
        .await;
    assert_eq!(got, c.json("/api/digests/2026-12-25T06:00:00Z").await);
    assert_eq!(got["summary"], "S");
    let list = v.ok("list_digests", json!({"limit": 5})).await;
    assert_eq!(list, c.json("/api/digests?limit=5").await);
    assert_eq!(list["total"], 1);

    let err = e
        .err(
            "upsert_digest",
            json!({"run": "2026-12-26T00:00:00Z", "title": "T"}),
        )
        .await;
    assert_eq!(err["fields"]["body"], "required", "{err}");
    let err = e
        .err("upsert_digest", json!({"run": run, "series": ["nope"]}))
        .await;
    assert_eq!(err["fields"]["series[0]"], "unknown", "{err}");
    let missing = v
        .err("get_digest", json!({"run": "2026-01-01T00:00:00Z"}))
        .await;
    assert_eq!(missing["code"], "not_found");
    // A viewer does not see the write; nothing removes a digest over MCP.
    let names = v.tool_names().await;
    assert!(names.contains(&"get_digest".to_string()));
    assert!(!names.contains(&"upsert_digest".to_string()));
    c.remove_tools(true).await;
    assert!(
        !e.tool_names()
            .await
            .iter()
            .any(|n| n.contains("remove_digest")),
        "delete is the UI's"
    );
}

#[tokio::test]
async fn digest_reads_take_a_followed_space() {
    let c = Ctx::new("mcp-digest-reader").await;
    let p = sharing::publisher(&c.db.conn, "mcp-dpub", "Body", "Page").await;
    sharing::grant(&c.db.conn, p.id, c.f.space.id).await;
    sharing::follow(&c.db.conn, c.f.space.id, p.id).await;
    let v = c.viewer();
    let empty = v.ok("list_digests", json!({"space": "mcp-dpub"})).await;
    assert_eq!(empty, c.json("/api/shared/mcp-dpub/digests").await);
    assert_eq!(empty["total"], 0);
    let e = v
        .err(
            "get_digest",
            json!({"space": "mcp-nope", "run": "2026-12-25T06:00:00Z"}),
        )
        .await;
    assert_eq!(e["code"], "not_found");
}
