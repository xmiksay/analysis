//! `get_attachment`: the REST view (metadata, markdown, backlinks), no bytes;
//! the only attachment tool. Rows are seeded directly: reading needs no
//! storage.

use sea_orm::ConnectionTrait;
use serde_json::json;

use crate::Ctx;

#[tokio::test]
async fn get_attachment_is_the_rest_view() {
    let c = Ctx::new("mcp-att").await;
    let (space, id) = (c.f.space.id, uuid::Uuid::new_v4());
    let sha = "a".repeat(64);
    c.db.conn
        .execute_unprepared(&format!(
            "INSERT INTO blobs (space_id, sha256, size, content_type) \
               VALUES ('{space}', '{sha}', 3, 'application/pdf'); \
             INSERT INTO attachments (id, space_id, title, filename, content_type, size, \
               sha256, blob_sha256, source, extract_status, markdown, created_by_label) \
             VALUES ('{id}', '{space}', 'Report', 'r.pdf', 'application/pdf', 3, '{sha}', \
               '{sha}', 'upload', 'ok', '# Report', 'seed')"
        ))
        .await
        .expect("an attachment");
    let e = c.viewer();
    let got = e.ok("get_attachment", json!({"id": id})).await;
    assert_eq!(got, c.get(&format!("/api/attachments/{id}")).await);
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
