//! `m20270103_000001_skill_versions`: every existing skill gets one version of
//! its current text with an unknown author; rolled back and forth.

#[path = "common/mod.rs"]
mod common;

use analysis::migration::{Migrator, MigratorTrait};
use common::TestDb;
use sea_orm::{ConnectionTrait, Statement};

#[tokio::test]
async fn existing_skills_get_one_unknown_version() {
    let db = TestDb::new().await;
    let space = common::seed::space(&db.conn, "mig-skills").await.id;
    // The polarity migration comes after it.
    Migrator::down(&db.conn, Some(2)).await.expect("down");
    db.conn
        .execute_unprepared(&format!(
            "INSERT INTO skills (space_id, slug, name, description, body, updated_at) VALUES \
               ('{space}', 'a', 'A', 'When a', 'Body a', '2026-01-02T03:04:05Z'), \
               ('{space}', 'b', 'B', 'When b', 'Body b', '2026-02-03T04:05:06Z')"
        ))
        .await
        .expect("skills");
    Migrator::up(&db.conn, None).await.expect("up");
    let row = db
        .conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT count(*) AS versions, \
               bool_and(v.name = s.name AND v.description = s.description AND v.body = s.body \
                 AND v.created_at = s.updated_at AND v.author_user_id IS NULL \
                 AND v.author_token_id IS NULL AND v.author_label = 'unknown') AS seeded, \
               count(DISTINCT v.id) AS ids \
             FROM skills s JOIN skill_versions v \
               ON v.id = s.version_id AND v.space_id = s.space_id AND v.skill_slug = s.slug",
        ))
        .await
        .expect("query")
        .expect("row");
    assert_eq!(row.try_get::<i64>("", "versions").expect("versions"), 2);
    assert_eq!(row.try_get::<i64>("", "ids").expect("ids"), 2);
    assert!(row.try_get::<bool>("", "seeded").expect("seeded"));
    let total = db
        .conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT count(*) AS n FROM skill_versions",
        ))
        .await
        .expect("query")
        .expect("row");
    assert_eq!(total.try_get::<i64>("", "n").expect("n"), 2);

    // A version's name and description follow the skills' rules.
    let long = "n".repeat(201);
    let insert = |name: &str, description: &str| {
        format!(
            "INSERT INTO skill_versions (id, space_id, skill_slug, name, description, body, \
               author_label) VALUES ('{}', '{space}', 'a', '{name}', E'{}', 'B', 'x')",
            uuid::Uuid::new_v4(),
            description.replace('\n', "\\n"),
        )
    };
    let ok = insert("N", "D");
    db.conn
        .execute_unprepared(&ok)
        .await
        .expect("a valid version");
    for (name, description) in [("", "D"), (long.as_str(), "D"), ("N", "a\nb"), ("N", "")] {
        let bad = insert(name, description);
        assert!(db.conn.execute_unprepared(&bad).await.is_err(), "{bad}");
    }

    // A skill cannot point at a version that does not exist (checked at commit).
    let dangling = format!(
        "UPDATE skills SET version_id = '{}' WHERE slug = 'a'",
        uuid::Uuid::new_v4()
    );
    assert!(db.conn.execute_unprepared(&dangling).await.is_err());

    Migrator::down(&db.conn, Some(2)).await.expect("down again");
    let row = db
        .conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT to_regclass('skill_versions') IS NULL AS gone, count(*) AS skills FROM skills",
        ))
        .await
        .expect("query")
        .expect("row");
    assert!(row.try_get::<bool>("", "gone").expect("gone"));
    assert_eq!(row.try_get::<i64>("", "skills").expect("skills"), 2);
    Migrator::up(&db.conn, None).await.expect("up again");
}
