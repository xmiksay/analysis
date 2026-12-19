//! The share rows of the role table: any member (`viewer`) creates, lists,
//! refreshes, changes and revokes shares and exports PDFs; API tokens
//! allowed. Every cell gets a share of the analysis `a` (seeded by
//! `roles_domain`). No PDF service here: an allowed export answers 503.

use axum::http::{Method, StatusCode};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serde_json::json;

use super::Route;
use crate::common::seed::Fixture;
use analysis::space::role::Role;

pub struct Targets {
    pub id: String,
}

pub async fn targets(db: &DatabaseConnection, f: &Fixture) -> Targets {
    let id = uuid::Uuid::new_v4();
    db.execute_unprepared(&format!(
        "INSERT INTO shares (id, space_id, token, kind, origin, title, markdown, created_by_label) \
         VALUES ('{id}', '{}', rpad(md5('{id}'), 43, 'x'), 'analysis', 'a', 'A', 'x', 'seed')",
        f.space.id
    ))
    .await
    .expect("share");
    Targets { id: id.to_string() }
}

pub fn routes() -> Vec<Route> {
    use Method as M;
    use StatusCode as S;
    let r = |method, template, path: fn(&super::Targets) -> String, allowed| Route {
        method,
        template,
        path,
        body: None,
        min: Role::Viewer,
        tokens: true,
        allowed,
    };
    vec![
        r(M::GET, "/api/shares", |_| "/api/shares".into(), S::OK),
        Route {
            body: Some(json!({"kind": "analysis", "key": "a"})),
            ..r(M::POST, "/api/shares", |_| "/api/shares".into(), S::CREATED)
        },
        r(
            M::GET,
            "/api/shares/{id}",
            |t| format!("/api/shares/{}", t.shares.id),
            S::OK,
        ),
        Route {
            body: Some(json!({})),
            ..r(
                M::PUT,
                "/api/shares/{id}",
                |t| format!("/api/shares/{}", t.shares.id),
                S::OK,
            )
        },
        r(
            M::DELETE,
            "/api/shares/{id}",
            |t| format!("/api/shares/{}", t.shares.id),
            S::NO_CONTENT,
        ),
        r(
            M::POST,
            "/api/shares/{id}/refresh",
            |t| format!("/api/shares/{}/refresh", t.shares.id),
            S::OK,
        ),
        r(
            M::GET,
            "/api/export/pdf",
            |_| "/api/export/pdf?kind=analysis&key=a".into(),
            S::SERVICE_UNAVAILABLE,
        ),
    ]
}
