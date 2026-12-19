//! The news items whose article is an attachment (a fetched PDF): finished
//! when its extraction ends, failed when it is deleted while awaited. Rows
//! locked in id order first, like every multi-row news update.

use sea_orm::{ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use crate::repo_util::Sql;

#[derive(FromQueryResult)]
struct Id {
    id: Uuid,
}

/// The items awaiting the extraction of `attachment`: `ok` with `markdown`,
/// or `failed` with `error` (the previous article kept); their ids.
pub async fn finish_pdf_articles(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    attachment: Uuid,
    result: Result<&str, &str>,
) -> anyhow::Result<Vec<Uuid>> {
    let mut q = Sql::new("");
    let (status, markdown, error) = match result {
        Ok(md) => ("ok", Some(md.to_string()), None),
        Err(e) => ("failed", None, Some(e.to_string())),
    };
    let (s, a) = (q.bind(space_id), q.bind(attachment));
    let (status, markdown, error) = (q.bind(status), q.bind(markdown), q.bind(error));
    q.push(&format!(
        "WITH locked AS (SELECT id FROM news WHERE space_id = {s} AND article_attachment = {a} \
           AND article_status = 'pending' ORDER BY id FOR NO KEY UPDATE) \
         UPDATE news SET article_status = {status}, \
           article_markdown = coalesce({markdown}, article_markdown), article_error = {error}, \
           article_source = 'pdf', updated_at = now() \
         WHERE id IN (SELECT id FROM locked) RETURNING id"
    ));
    let rows: Vec<Id> = q.all(db).await?;
    Ok(rows.into_iter().map(|r| r.id).collect())
}

/// Before `attachment` is deleted: locks the items referencing it (the
/// delete's `SET NULL` then finds them held) and fails those awaiting it.
pub async fn attachment_deleted(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    attachment: Uuid,
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let (s, a) = (q.bind(space_id), q.bind(attachment));
    q.push(&format!(
        "WITH locked AS MATERIALIZED (SELECT id, article_status FROM news \
           WHERE space_id = {s} AND article_attachment = {a} ORDER BY id FOR NO KEY UPDATE) \
         UPDATE news SET article_status = 'failed', article_error = 'attachment deleted', \
           updated_at = now() \
         WHERE id IN (SELECT id FROM locked WHERE article_status = 'pending')"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}
