//! The series rows of the role table (phase 10): `viewer` reads, `editor`
//! writes, API tokens allowed. Every cell gets a series `v` with a point and a
//! topic `t` (seeded by `roles_domain`).

use axum::http::{Method, StatusCode};
use serde_json::json;

use super::Route;
use analysis::space::role::Role;

pub fn routes() -> Vec<Route> {
    use Method as M;
    use StatusCode as S;
    let r = |method, template, path: fn(&super::Targets) -> String, body, min, allowed| Route {
        method,
        template,
        path,
        body,
        min,
        tokens: true,
        allowed,
    };
    let read = |template, path: fn(&super::Targets) -> String| {
        r(M::GET, template, path, None, Role::Viewer, S::OK)
    };
    let write = |method, template, path: fn(&super::Targets) -> String, body, allowed| {
        r(method, template, path, body, Role::Editor, allowed)
    };
    vec![
        read("/api/series", |_| "/api/series".into()),
        write(
            M::POST,
            "/api/series",
            |_| "/api/series".into(),
            Some(json!({"slug": "new", "name": "New"})),
            S::CREATED,
        ),
        read("/api/series/{slug}", |_| "/api/series/v".into()),
        write(
            M::PUT,
            "/api/series/{slug}",
            |_| "/api/series/new".into(),
            Some(json!({"name": "New"})),
            S::CREATED,
        ),
        write(
            M::DELETE,
            "/api/series/{slug}",
            |_| "/api/series/v".into(),
            None,
            S::NO_CONTENT,
        ),
        write(
            M::PUT,
            "/api/series/{slug}/topics/{topic}",
            |_| "/api/series/v/topics/t".into(),
            None,
            S::NO_CONTENT,
        ),
        write(
            M::DELETE,
            "/api/series/{slug}/topics/{topic}",
            |_| "/api/series/v/topics/t".into(),
            None,
            S::NO_CONTENT,
        ),
        read("/api/series/{slug}/points", |_| {
            "/api/series/v/points".into()
        }),
        write(
            M::POST,
            "/api/series/{slug}/points",
            |_| "/api/series/v/points".into(),
            Some(json!({"points": [{"ts": "2026-01-02", "value": 2}]})),
            S::OK,
        ),
        write(
            M::DELETE,
            "/api/series/{slug}/points",
            |_| "/api/series/v/points?from=2026-01-01".into(),
            None,
            S::OK,
        ),
        read("/api/series/{slug}/query", |_| {
            "/api/series/v/query?fn=last".into()
        }),
        read("/api/series/snapshot", |_| "/api/series/snapshot".into()),
        // `v` has no connector: the editor's sync is refused after the role check.
        write(
            M::POST,
            "/api/series/{slug}/sync",
            |_| "/api/series/v/sync".into(),
            Some(json!({})),
            S::UNPROCESSABLE_ENTITY,
        ),
    ]
}
