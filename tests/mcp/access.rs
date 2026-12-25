//! Who reaches the endpoint and which tools each caller sees and may call.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::request::req;
use crate::common::seed::Fixture;
use crate::{Cred, Ctx};

const READ: &[&str] = &[
    "get_analysis",
    "get_attachment",
    "get_digest",
    "get_news",
    "get_overview_page",
    "get_points",
    "get_series",
    "get_skill",
    "get_source",
    "get_topic",
    "list_analyses",
    "list_digests",
    "list_feeds",
    "list_followed_spaces",
    "list_news",
    "list_series",
    "list_skills",
    "list_sources",
    "list_tags",
    "list_topics",
    "query_series",
    "search",
    "series_snapshot",
    "work_queue",
];
const WRITE: &[&str] = &[
    "refetch_article",
    "refetch_source_articles",
    "set_source",
    "sync_series",
    "triage_news",
    "upsert_analysis",
    "upsert_digest",
    "upsert_feed",
    "upsert_news",
    "upsert_overview_page",
    "upsert_review",
    "upsert_series",
    "upsert_skill",
    "upsert_tag",
    "upsert_topic",
    "write_points",
];
const REMOVE: &[&str] = &[
    "delete_points",
    "remove_analysis",
    "remove_feed",
    "remove_overview_page",
    "remove_series",
    "remove_source",
    "remove_tag",
    "remove_topic",
];

fn sorted(parts: &[&[&str]]) -> Vec<String> {
    let mut v: Vec<String> = parts.concat().iter().map(|s| s.to_string()).collect();
    v.sort();
    v
}

#[tokio::test]
async fn initialize_names_the_server_and_points_to_skills() {
    let c = Ctx::new("mcp-init").await;
    let r = c
        .viewer()
        .result(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "test", "version": "1"}}),
        )
        .await;
    assert_eq!(r["serverInfo"]["name"], "analysis");
    assert!(r["capabilities"]["tools"].is_object(), "{r}");
    let instructions = r["instructions"].as_str().expect("instructions");
    assert!(instructions.contains("list_skills"), "{instructions}");
    assert!(instructions.contains("never runs an LLM"), "{instructions}");
}

#[tokio::test]
async fn tools_list_follows_role_and_switch() {
    let c = Ctx::new("mcp-list").await;
    let viewer = sorted(&[READ]);
    let editor = sorted(&[READ, WRITE]);
    let all = sorted(&[READ, WRITE, REMOVE]);
    assert_eq!(c.viewer().tool_names().await, viewer, "viewer token");
    let viewer_session = c.mcp(Cred::Session(c.f.viewer.session.clone()));
    assert_eq!(viewer_session.tool_names().await, viewer, "viewer session");
    assert_eq!(c.editor().tool_names().await, editor, "editor token");
    let admin = c.mcp(Cred::Bearer(c.f.admin_token.clone()));
    assert_eq!(admin.tool_names().await, editor, "switch off");

    c.remove_tools(true).await;
    assert_eq!(
        c.editor().tool_names().await,
        all,
        "switch on, read per request"
    );
    assert_eq!(
        c.viewer().tool_names().await,
        viewer,
        "a viewer never removes"
    );
    let owner = c.mcp(Cred::Session(c.f.owner.session.clone()));
    assert_eq!(owner.tool_names().await, all);
    c.remove_tools(false).await;
    assert_eq!(c.editor().tool_names().await, editor);

    let tools = c.editor().tools().await;
    for t in &tools {
        let d = t["description"].as_str().unwrap_or_default();
        assert!(!d.is_empty() && d.len() <= 200, "{t}");
        assert_eq!(t["inputSchema"]["type"], "object", "{t}");
    }
    let read_only = |name: &str| -> Value {
        tools.iter().find(|t| t["name"] == name).expect(name)["annotations"]["readOnlyHint"].clone()
    };
    assert_eq!(read_only("get_topic"), true);
    assert_eq!(read_only("upsert_topic"), false);
    let upsert = tools.iter().find(|t| t["name"] == "upsert_topic");
    let hints = &upsert.expect("upsert_topic")["annotations"];
    assert_eq!(
        (&hints["destructiveHint"], &hints["idempotentHint"]),
        (&json!(true), &json!(true)),
        "a merge clears with null"
    );
}

#[tokio::test]
async fn output_schemas_follow_the_switch() {
    let c = Ctx::new("mcp-schemas").await;
    c.remove_tools(true).await;
    let size = |tools: &[Value]| serde_json::to_string(tools).expect("json").len();
    let without = c.editor().tools().await;
    assert!(
        without.iter().all(|t| t.get("outputSchema").is_none()),
        "off by default"
    );
    // Results stay structured.
    let listed = c.editor().ok("list_topics", json!({})).await;
    assert_eq!(listed["total"], 0);

    c.switch("mcp_output_schemas", true).await;
    let with = c.editor().tools().await;
    assert_eq!(with.len(), without.len());
    for t in &with {
        let name = t["name"].as_str().expect("name");
        let built = analysis::mcp::output_schema(name).map(|s| Value::Object((*s).clone()));
        assert_eq!(t.get("outputSchema").cloned(), built, "{name}");
        assert_eq!(
            name.starts_with("remove_"),
            built.is_none(),
            "{name}: only removes lack one"
        );
    }
    let viewer = c.viewer().tools().await;
    assert!(viewer.iter().all(|t| t.get("outputSchema").is_some()));
    eprintln!(
        "tools/list (editor, removes on): {} B with output schemas, {} B without",
        size(&with),
        size(&without)
    );
    assert!(size(&without) < size(&with));

    c.switch("mcp_output_schemas", false).await;
    let off = c.editor().tools().await;
    assert!(
        off.iter().all(|t| t.get("outputSchema").is_none()),
        "read per request"
    );
}

#[tokio::test]
async fn hidden_tools_are_unknown_tools() {
    let c = Ctx::new("mcp-hidden").await;
    let unknown = c
        .editor()
        .rpc_error("tools/call", json!({"name": "nope"}))
        .await;
    let args = json!({"slug": "x", "title": "X"});
    let write = c
        .viewer()
        .rpc_error(
            "tools/call",
            json!({"name": "upsert_topic", "arguments": args}),
        )
        .await;
    assert_eq!(write, unknown, "a viewer's write tool");
    let remove = c
        .editor()
        .rpc_error(
            "tools/call",
            json!({"name": "remove_tag", "arguments": {"slug": "x"}}),
        )
        .await;
    assert_eq!(remove, unknown, "remove tools while the switch is off");
    assert_eq!(unknown["code"], -32602, "{unknown}");
}

#[tokio::test]
async fn authentication_like_rest() {
    let c = Ctx::new("mcp-auth").await;
    let none = c.mcp(Cred::None).rpc("tools/list", json!({})).await;
    assert_eq!(none.status, StatusCode::UNAUTHORIZED);
    assert_eq!(none.header("www-authenticate"), "Bearer");
    assert_eq!(none.json()["code"], "unauthenticated");
    let bad = c
        .mcp(Cred::Bearer("an_nope".into()))
        .rpc("tools/list", json!({}))
        .await;
    assert_eq!(bad.status, StatusCode::UNAUTHORIZED);
    assert_eq!(bad.header("www-authenticate"), "Bearer");

    // A token of another space is no token here.
    let other = Fixture::new(&c.db.conn, "mcp-other").await;
    let foreign = c.mcp(Cred::Bearer(other.editor_token.clone()));
    assert_eq!(
        foreign.rpc("tools/list", json!({})).await.status,
        StatusCode::UNAUTHORIZED
    );
    // A logged-in non-member: 404, as REST.
    let outsider = c.mcp(Cred::Session(c.f.outsider.session.clone()));
    assert_eq!(
        outsider.rpc("tools/list", json!({})).await.status,
        StatusCode::NOT_FOUND
    );
    // The base host has no MCP endpoint.
    let base = req(Method::POST, crate::common::BASE_HOST, "/api/mcp")
        .bearer(&c.f.editor_token)
        .json(json!({}))
        .send(&c.app)
        .await;
    assert_eq!(base.status, StatusCode::NOT_FOUND);
    // A cookie-authenticated POST from a foreign origin fails the CSRF check.
    let csrf = req(Method::POST, &c.f.host(), "/api/mcp")
        .session(&c.f.editor.session)
        .origin("http://evil.example")
        .header("accept", "application/json, text/event-stream")
        .json(json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}))
        .send(&c.app)
        .await;
    assert_eq!(csrf.status, StatusCode::FORBIDDEN);
    // No sessions: GET (SSE stream) is not offered.
    let get = req(Method::GET, &c.f.host(), "/api/mcp")
        .bearer(&c.f.editor_token)
        .header("accept", "text/event-stream")
        .send(&c.app)
        .await;
    assert_eq!(get.status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn spaces_are_isolated() {
    let c = Ctx::new("mcp-iso").await;
    let other = Fixture::new(&c.db.conn, "mcp-iso-b").await;
    let res = req(Method::PUT, &other.host(), "/api/topics/secret")
        .session(&other.editor.session)
        .json(json!({"title": "Secret"}))
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::CREATED);
    let e = c.editor().err("get_topic", json!({"slug": "secret"})).await;
    assert_eq!(e, json!({"code": "not_found"}));
    let list = c.editor().ok("list_topics", json!({})).await;
    assert_eq!(list["total"], 0);
    c.editor()
        .ok("upsert_topic", json!({"slug": "secret", "title": "Mine"}))
        .await;
    let theirs = req(Method::GET, &other.host(), "/api/topics/secret")
        .session(&other.editor.session)
        .send(&c.app)
        .await;
    assert_eq!(
        theirs.json()["topic"]["title"],
        "Secret",
        "theirs untouched"
    );
}
