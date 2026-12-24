//! Skills: CRUD (merge upsert), validation, the list without bodies, the
//! per-space cap and isolation.

use axum::http::StatusCode;
use serde_json::json;

use analysis::domain::skills::{self, MAX_SKILLS, SkillInput};
use analysis::patch::Patch;
use analysis::space::role::Role;
use analysis::space::scope::{ActorId, SpaceScope};

use crate::{Ctx, code, field, keys};

#[tokio::test]
async fn skill_crud_and_merge() {
    let c = Ctx::new("skills").await;
    let res = c
        .put(
            "/api/skills/triage",
            json!({"name": "Triage", "description": "When new news\nwait", "body": "1. Read"}),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let created = res.json();
    assert_eq!(created["description"], "When new news wait", "one line");

    let res = c
        .put("/api/skills/triage", json!({"body": "2. Write"}))
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let updated = res.json();
    assert_eq!(
        (&updated["name"], &updated["body"]),
        (&json!("Triage"), &json!("2. Write"))
    );
    assert_eq!(updated["created_at"], created["created_at"]);

    c.ok(
        "/api/skills/analyze",
        json!({"name": "Analyze", "description": "D", "body": "B"}),
    )
    .await;
    let list = c.json("/api/skills?limit=1").await;
    assert_eq!(list["total"], 2);
    assert_eq!(keys(&list, "slug"), ["analyze"]);
    assert!(
        list["items"][0].get("body").is_none(),
        "no body in the list"
    );
    let got = c.json("/api/skills/triage").await;
    assert_eq!(got["body"], "2. Write");

    for (path, body, name, reason) in [
        (
            "/api/skills/new",
            json!({"name": "N", "description": "D"}),
            "body",
            "required",
        ),
        (
            "/api/skills/new",
            json!({"name": "N", "body": "B"}),
            "description",
            "required",
        ),
        (
            "/api/skills/new",
            json!({"description": "D", "body": "B"}),
            "name",
            "required",
        ),
        (
            "/api/skills/triage",
            json!({"name": null}),
            "name",
            "required",
        ),
        (
            "/api/skills/triage",
            json!({"body": " "}),
            "body",
            "required",
        ),
        (
            "/api/skills/triage",
            json!({"description": "d".repeat(301)}),
            "description",
            "too_long",
        ),
        (
            "/api/skills/triage",
            json!({"name": "n".repeat(201)}),
            "name",
            "too_long",
        ),
        (
            "/api/skills/triage",
            json!({"body": "b".repeat(200 * 1024 + 1)}),
            "body",
            "too_long",
        ),
        (
            "/api/skills/Bad",
            json!({"name": "N"}),
            "slug",
            "invalid_chars",
        ),
    ] {
        assert_eq!(field(&c.put(path, body).await, name), reason, "{path}");
    }

    assert_eq!(
        c.delete("/api/skills/triage").await.status,
        StatusCode::NO_CONTENT
    );
    for path in ["/api/skills/triage", "/api/skills/BAD"] {
        assert_eq!(c.get(path).await.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(c.delete(path).await.status, StatusCode::NOT_FOUND, "{path}");
    }

    // Another space's skill of the same slug is invisible here.
    c.foreign_put(
        "skills-other",
        "/api/skills/foreign",
        json!({"name": "F", "description": "D", "body": "B"}),
    )
    .await;
    assert_eq!(
        c.get("/api/skills/foreign").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(c.json("/api/skills").await["total"], 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_space_has_at_most_200_skills() {
    let c = Ctx::new("skill-cap").await;
    let scope = SpaceScope {
        space_id: c.f.space.id,
        role: Role::Editor,
        actor: ActorId::User(c.f.editor.user.id),
    };
    for i in 0..MAX_SKILLS {
        let input = SkillInput {
            name: Patch::Value(format!("S{i}")),
            description: Patch::Value("D".into()),
            body: Patch::Value("B".into()),
        };
        skills::service::upsert(&c.db.conn, &scope, &format!("s{i}"), input)
            .await
            .expect("skill");
    }
    let body = json!({"name": "N", "description": "D", "body": "B"});
    let res = c.put("/api/skills/one-more", body.clone()).await;
    assert_eq!(
        code(&res, StatusCode::UNPROCESSABLE_ENTITY),
        "too_many_skills"
    );
    // Parallel creates at the cap: exactly one fits (counted under the space row's lock).
    c.delete("/api/skills/s0").await;
    let paths: Vec<String> = (0..6).map(|i| format!("/api/skills/n{i}")).collect();
    let all = futures::future::join_all(paths.iter().map(|p| c.put(p, body.clone()))).await;
    let created = all
        .iter()
        .filter(|r| r.status == StatusCode::CREATED)
        .count();
    assert_eq!(
        created,
        1,
        "{:?}",
        all.iter().map(|r| r.text()).collect::<Vec<_>>()
    );
    for res in all.iter().filter(|r| r.status != StatusCode::CREATED) {
        assert_eq!(
            code(res, StatusCode::UNPROCESSABLE_ENTITY),
            "too_many_skills"
        );
    }
    // Updating an existing one is still fine.
    let res = c.put("/api/skills/s1", json!({"body": "New"})).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
}
