//! `m20261230_000001_markdown_only` over the data it finds (a binary of its
//! own: `migration.rs` is at the size cap): an `ok` PDF loses its file, a
//! pending one fails with its news, legacy files and images keep theirs;
//! `news.article_attempts` comes and goes.

#[path = "common/mod.rs"]
mod common;

use analysis::migration::{Migrator, MigratorTrait};
use common::TestDb;
use sea_orm::{ConnectionTrait, Statement};

fn sha(c: char) -> String {
    c.to_string().repeat(64)
}

async fn row(db: &TestDb, sql: &str) -> sea_orm::QueryResult {
    db.conn
        .query_one(Statement::from_string(db.conn.get_database_backend(), sql))
        .await
        .expect(sql)
        .expect("a row")
}

/// One attachment (`title` as its id's key) with its blob stored.
fn attachment(space: uuid::Uuid, title: &str, sha: &str, ct: &str, status: &str) -> String {
    format!(
        "INSERT INTO blobs (space_id, sha256, size, content_type) VALUES ('{space}', '{sha}', 1, '{ct}'); \
         INSERT INTO attachments (id, space_id, title, filename, content_type, size, sha256, \
           blob_sha256, source, extract_status, markdown, created_by_label) \
         VALUES (gen_random_uuid(), '{space}', '{title}', 'f', '{ct}', 1, '{sha}', '{sha}', \
           'upload', '{status}', {md}, 'seed');",
        md = if status == "ok" { "'# Text'" } else { "NULL" },
    )
}

#[tokio::test]
async fn documents_keep_only_markdown() {
    let db = TestDb::new().await;
    let space = common::seed::Fixture::new(&db.conn, "mig-md")
        .await
        .space
        .id;
    // The OHLCV, connector, pinned, skill-version and polarity migrations come after it.
    Migrator::down(&db.conn, Some(6)).await.expect("down");
    let mut sql = String::new();
    for (title, sha, ct, status) in [
        ("ok", sha('a'), "application/pdf", "ok"),
        ("pending", sha('b'), "application/pdf", "pending"),
        ("failed", sha('c'), "application/pdf", "failed"),
        ("zip", sha('d'), "application/zip", "none"),
        ("image", sha('e'), "image/png", "none"),
    ] {
        sql += &attachment(space, title, &sha, ct, status);
    }
    sql += &format!(
        "UPDATE attachments SET extract_lease_until = now(), extract_attempts = 1 \
           WHERE title = 'pending'; \
         INSERT INTO news (id, space_id, url, canonical_url, domain, title, status, \
           article_status, article_source, article_attachment) \
         SELECT gen_random_uuid(), '{space}', 'https://a.cz/x.pdf', 'https://a.cz/x.pdf', \
           'a.cz', 'X', 'new', 'pending', 'pdf', id FROM attachments WHERE title = 'pending'"
    );
    db.conn.execute_unprepared(&sql).await.expect("legacy rows");
    Migrator::up(&db.conn, None).await.expect("up");

    let files = row(
        &db,
        "SELECT string_agg(title || ':' || (blob_sha256 IS NOT NULL)::text \
           || ':' || (file_deleted_at IS NOT NULL)::text || ':' || extract_status, ',' \
           ORDER BY title) AS files FROM attachments",
    )
    .await;
    assert_eq!(
        files.try_get::<String>("", "files").expect("files"),
        "failed:true:false:failed,image:true:false:none,ok:false:true:ok,\
         pending:true:false:failed,zip:true:false:none"
    );
    let r = row(
        &db,
        "SELECT (SELECT markdown FROM attachments WHERE title = 'ok') AS md, \
           (SELECT extract_error FROM attachments WHERE title = 'pending') AS error, \
           (SELECT article_status || ':' || article_error FROM news) AS news, \
           (SELECT article_attempts FROM news) AS attempts, \
           (SELECT count(*) FROM information_schema.columns WHERE table_schema = current_schema() \
             AND table_name = 'attachments' AND column_name LIKE 'extract_%') AS columns",
    )
    .await;
    assert_eq!(r.try_get::<String>("", "md").expect("md"), "# Text");
    assert_eq!(
        r.try_get::<String>("", "error").expect("error"),
        "processing interrupted"
    );
    assert_eq!(
        r.try_get::<String>("", "news").expect("news"),
        "failed:processing interrupted"
    );
    assert_eq!(r.try_get::<i16>("", "attempts").expect("attempts"), 0);
    // `extract_status` and `extract_error` stay; the queue's columns are gone.
    assert_eq!(r.try_get::<i64>("", "columns").expect("columns"), 2);
    let pending = "UPDATE attachments SET extract_status = 'pending' WHERE title = 'zip'";
    assert!(db.conn.execute_unprepared(pending).await.is_err());

    // Rolled back: the queue's schema again (the files stay dropped).
    Migrator::down(&db.conn, Some(6)).await.expect("down again");
    db.conn
        .execute_unprepared(
            "UPDATE attachments SET extract_status = 'pending', extract_attempts = 0 \
             WHERE title = 'zip'",
        )
        .await
        .expect("pending allowed");
    let gone = row(
        &db,
        "SELECT count(*) AS n FROM information_schema.columns \
         WHERE table_schema = current_schema() AND table_name = 'news' \
           AND column_name = 'article_attempts'",
    )
    .await;
    assert_eq!(gone.try_get::<i64>("", "n").expect("n"), 0);
    db.conn
        .execute_unprepared("UPDATE attachments SET extract_status = 'none' WHERE title = 'zip'")
        .await
        .expect("back");
    Migrator::up(&db.conn, None).await.expect("up again");
}
