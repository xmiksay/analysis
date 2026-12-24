//! The version rows of the role table (phase 13): the skill versions
//! (`viewer`) and the restores of a page, review or skill version (`editor`),
//! API tokens allowed. The targets are `roles_domain`'s page `p`, the review of
//! `t` and the skill `s`, each with its first version.

use axum::http::{Method, StatusCode};

use super::Route;
use analysis::space::role::Role;

pub fn routes() -> Vec<Route> {
    use Method as M;
    use StatusCode as S;
    let r = |method, template, path: fn(&super::Targets) -> String, min| Route {
        method,
        template,
        path,
        body: None,
        min,
        tokens: true,
        allowed: S::OK,
    };
    vec![
        r(
            M::POST,
            "/api/topics/{slug}/overview/{page}/versions/{id}/restore",
            |t| {
                format!(
                    "/api/topics/t/overview/p/versions/{}/restore",
                    t.domain.version
                )
            },
            Role::Editor,
        ),
        r(
            M::POST,
            "/api/topics/{slug}/review/versions/{id}/restore",
            |t| {
                format!(
                    "/api/topics/t/review/versions/{}/restore",
                    t.domain.review_version
                )
            },
            Role::Editor,
        ),
        r(
            M::GET,
            "/api/skills/{slug}/versions",
            |_| "/api/skills/s/versions".into(),
            Role::Viewer,
        ),
        r(
            M::GET,
            "/api/skills/{slug}/versions/{id}",
            |t| format!("/api/skills/s/versions/{}", t.domain.skill_version),
            Role::Viewer,
        ),
        r(
            M::POST,
            "/api/skills/{slug}/versions/{id}/restore",
            |t| format!("/api/skills/s/versions/{}/restore", t.domain.skill_version),
            Role::Editor,
        ),
    ]
}
