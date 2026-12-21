//! The news items whose article is an attachment (a fetched PDF).

use sea_orm::ConnectionTrait;
use uuid::Uuid;

use crate::repo_util::Sql;

/// Before `attachment` is deleted: locks the items referencing it in id
/// order (like every multi-row news update), so the delete's `SET NULL`
/// finds them held.
pub async fn attachment_deleted(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    attachment: Uuid,
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let (s, a) = (q.bind(space_id), q.bind(attachment));
    q.push(&format!(
        "SELECT id FROM news WHERE space_id = {s} AND article_attachment = {a} \
         ORDER BY id FOR NO KEY UPDATE"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}
