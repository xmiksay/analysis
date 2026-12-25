//! `m20270108_000001_article_skipped`: the pending articles of ignored items
//! become `skipped` (others stay), the checks, rolled back and forth.

#[path = "common/mod.rs"]
mod common;

use analysis::migration::{Migrator, MigratorTrait};
use common::TestDb;
use sea_orm::{ConnectionTrait, Statement};

/// `title:status:article_status` of every item, by title.
async fn articles(db: &TestDb) -> String {
    db.conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT string_agg(title || ':' || status || ':' || article_status \
               || ':' || article_attempts, ',' ORDER BY title) AS a FROM news",
        ))
        .await
        .expect("query")
        .expect("row")
        .try_get::<String>("", "a")
        .expect("a")
}

#[tokio::test]
async fn ignored_items_articles_are_skipped() {
    let db = TestDb::new().await;
    let space = common::seed::space(&db.conn, "mig-skip").await.id;
    db.roll_back_through("m20270108_000001_article_skipped")
        .await;
    let mut sql = String::new();
    for (title, status, article) in [
        ("a", "ignored", "pending"),
        ("b", "ignored", "ok"),
        ("c", "new", "pending"),
    ] {
        sql += &format!(
            "INSERT INTO news (id, space_id, url, canonical_url, domain, title, status, \
               article_status, article_attempts) \
             VALUES (gen_random_uuid(), '{space}', 'https://a.cz/{title}', \
               'https://a.cz/{title}', 'a.cz', '{title}', '{status}', '{article}', 1);"
        );
    }
    db.conn.execute_unprepared(&sql).await.expect("rows");
    Migrator::up(&db.conn, None).await.expect("up");
    assert_eq!(
        articles(&db).await,
        "a:ignored:skipped:1,b:ignored:ok:1,c:new:pending:1"
    );
    for bad in [
        "UPDATE news SET status = 'ignored' WHERE title = 'c'",
        "UPDATE news SET article_status = 'pending' WHERE title = 'a'",
        "UPDATE news SET article_status = 'gone' WHERE title = 'b'",
    ] {
        assert!(db.conn.execute_unprepared(bad).await.is_err(), "{bad}");
    }

    db.roll_back_through("m20270108_000001_article_skipped")
        .await;
    assert_eq!(
        articles(&db).await,
        "a:ignored:pending:1,b:ignored:ok:1,c:new:pending:1"
    );
    db.conn
        .execute_unprepared("UPDATE news SET status = 'ignored' WHERE title = 'c'")
        .await
        .expect("no pairing check before");
    assert!(
        db.conn
            .execute_unprepared("UPDATE news SET article_status = 'skipped'")
            .await
            .is_err(),
        "no skipped before"
    );
    db.conn
        .execute_unprepared("UPDATE news SET status = 'new' WHERE title = 'c'")
        .await
        .expect("restore");
    Migrator::up(&db.conn, None).await.expect("up again");
    assert_eq!(
        articles(&db).await,
        "a:ignored:skipped:1,b:ignored:ok:1,c:new:pending:1"
    );
}
