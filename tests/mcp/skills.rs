//! `upsert_skill`: the REST merge write of a skill over MCP (editors), a
//! version per changed text authored by the token.

use serde_json::json;

use crate::Ctx;

#[tokio::test]
async fn upsert_skill_creates_and_merges() {
    let c = Ctx::new("mcp-skills").await;
    let e = c.editor();
    let created = e
        .ok(
            "upsert_skill",
            json!({"slug": "triage", "name": "Triage", "description": "When\nnew", "body": "1. Read"}),
        )
        .await;
    assert_eq!(created["description"], "When new");
    assert_eq!(created["author"]["label"], "API token Editor token");

    // A merge: the omitted fields are kept, a changed body is a new version.
    let merged = e
        .ok(
            "upsert_skill",
            json!({"slug": "triage", "body": "2. Write"}),
        )
        .await;
    assert_eq!(
        (&merged["name"], &merged["body"]),
        (&json!("Triage"), &json!("2. Write"))
    );
    assert_ne!(merged["version_id"], created["version_id"]);
    let same = e
        .ok("upsert_skill", json!({"slug": "triage", "name": "Triage"}))
        .await;
    assert_eq!(same["version_id"], merged["version_id"]);
    assert_eq!(c.json("/api/skills/triage").await, same);
    assert_eq!(c.json("/api/skills/triage/versions").await["total"], 2);

    // Validation as REST; a viewer does not see the tool.
    let err = e
        .err("upsert_skill", json!({"slug": "new", "name": "N"}))
        .await;
    assert_eq!(err["fields"]["description"], "required", "{err}");
    let unknown = e
        .err("upsert_skill", json!({"slug": "triage", "nope": 1}))
        .await;
    assert_eq!(unknown["fields"]["nope"], "unknown", "{unknown}");
    let hidden = c
        .viewer()
        .rpc_error(
            "tools/call",
            json!({"name": "upsert_skill", "arguments": {"slug": "x", "body": "B"}}),
        )
        .await;
    assert_eq!(hidden["code"], -32602, "{hidden}");
}
