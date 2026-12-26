//! `get_attachment`: the REST view (metadata, markdown, backlinks), no bytes,
//! the markdown in windows; the only attachment tool. Rows are seeded
//! directly: reading needs no storage.

use sea_orm::ConnectionTrait;
use serde_json::json;

use crate::Ctx;

/// An extracted PDF attachment of `markdown`; its id.
async fn seed(c: &Ctx, markdown: &str) -> uuid::Uuid {
    let (space, id) = (c.f.space.id, uuid::Uuid::new_v4());
    let sha = "a".repeat(64);
    c.db.conn
        .execute_unprepared(&format!(
            "INSERT INTO blobs (space_id, sha256, size, content_type) \
               VALUES ('{space}', '{sha}', 3, 'application/pdf'); \
             INSERT INTO attachments (id, space_id, title, filename, content_type, size, \
               sha256, blob_sha256, source, extract_status, markdown, created_by_label) \
             VALUES ('{id}', '{space}', 'Report', 'r.pdf', 'application/pdf', 3, '{sha}', \
               '{sha}', 'upload', 'ok', '{markdown}', 'seed')"
        ))
        .await
        .expect("an attachment");
    id
}

#[tokio::test]
async fn get_attachment_is_the_rest_view() {
    let c = Ctx::new("mcp-att").await;
    let id = seed(&c, "# Report").await;
    let e = c.viewer();
    let got = e.ok("get_attachment", json!({"id": id})).await;
    assert_eq!(got, c.json(&format!("/api/attachments/{id}")).await);
    assert_eq!(got["markdown"], "# Report");
    let missing = e
        .err("get_attachment", json!({"id": uuid::Uuid::new_v4()}))
        .await;
    assert_eq!(missing["code"], "not_found");
    let names = e.tool_names().await;
    let attachment_tools: Vec<&String> =
        names.iter().filter(|n| n.contains("attachment")).collect();
    assert_eq!(attachment_tools, ["get_attachment"]);
}

#[tokio::test]
async fn get_attachment_pages_the_markdown() {
    let c = Ctx::new("mcp-att-page").await;
    let text = format!("{}é{}", "a".repeat(39_999), "b".repeat(10_000));
    let id = seed(&c, &text).await;
    let e = c.viewer();
    let first = e.ok("get_attachment", json!({"id": id})).await;
    let md = first["markdown"].as_str().expect("markdown");
    assert_eq!(md.chars().count(), 40_000);
    assert!(md.ends_with('é'));
    assert_eq!(first["markdown_total"], 50_000);
    assert_eq!(first["next_offset"], 40_000);
    let rest = e
        .ok("get_attachment", json!({"id": id, "offset": 40_000}))
        .await;
    assert_eq!(rest["markdown"], "b".repeat(10_000));
    assert!(rest["next_offset"].is_null());
    let small = e
        .ok("get_attachment", json!({"id": id, "offset": 2, "limit": 3}))
        .await;
    assert_eq!(
        (&small["markdown"], &small["next_offset"]),
        (&json!("aaa"), &json!(5))
    );
    let bad = e
        .err("get_attachment", json!({"id": id, "limit": 100_001}))
        .await;
    assert_eq!(bad["fields"]["limit"], "out_of_range");
    // REST answers the whole text unless asked for a window.
    let whole = c.json(&format!("/api/attachments/{id}")).await;
    assert_eq!(whole["markdown"], text.as_str());
    assert_eq!(whole["markdown_total"], 50_000);
    assert!(whole["next_offset"].is_null());
    let window = c.json(&format!("/api/attachments/{id}?limit=3")).await;
    assert_eq!(
        (&window["markdown"], &window["next_offset"]),
        (&json!("aaa"), &json!(3))
    );
}
