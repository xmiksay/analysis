//! The phase 14 rows of the role table: digests, `viewer` to read and
//! `editor` to write or delete, API tokens allowed; a followed space's
//! digests any member's; feed tokens any member's, never an API token's. Every
//! cell's space has the digest of [`RUN`], and so
//! has its publisher `{slug}-p` (seeded after the phase 11 targets).

use axum::http::{Method, StatusCode};
use sea_orm::DatabaseConnection;
use serde_json::json;

use super::Route;
use crate::common::seed::Fixture;
use analysis::domain::digests::{self, DigestInput};
use analysis::domain::series::snapshot_cache::SnapshotCache;
use analysis::patch::Patch;
use analysis::space::role::Role;

const RUN: &str = "2026-12-25T06:00:00Z";

async fn digest(db: &DatabaseConnection, space_id: uuid::Uuid) {
    let input = DigestInput {
        title: Patch::Value("Run".into()),
        body: Patch::Value("Body".into()),
        ..DigestInput::default()
    };
    digests::service::upsert(db, &SnapshotCache::default(), space_id, RUN, input)
        .await
        .expect("digest");
}

/// The digests of the cell's space and of its publisher.
pub async fn seed(db: &DatabaseConnection, f: &Fixture) {
    digest(db, f.space.id).await;
    let publisher = analysis::space::service::by_slug(db, &format!("{}-p", f.space.slug))
        .await
        .expect("query")
        .expect("publisher");
    digest(db, publisher.id).await;
}

pub fn routes() -> Vec<Route> {
    use Method as M;
    use StatusCode as S;
    let route = |method, template, path: fn(&super::Targets) -> String, min, allowed| Route {
        method,
        template,
        path,
        body: None,
        min,
        tokens: true,
        allowed,
    };
    vec![
        route(
            M::GET,
            "/api/digests",
            |_| "/api/digests".into(),
            Role::Viewer,
            S::OK,
        ),
        route(
            M::GET,
            "/api/digests/{run}",
            |_| format!("/api/digests/{RUN}"),
            Role::Viewer,
            S::OK,
        ),
        Route {
            body: Some(json!({"title": "New", "body": "B"})),
            ..route(
                M::PUT,
                "/api/digests/{run}",
                |_| "/api/digests/2026-12-26T06:00:00Z".into(),
                Role::Editor,
                S::CREATED,
            )
        },
        route(
            M::DELETE,
            "/api/digests/{run}",
            |_| format!("/api/digests/{RUN}"),
            Role::Editor,
            S::NO_CONTENT,
        ),
        route(
            M::GET,
            "/api/shared/{space}/digests",
            |t| format!("/api/shared/{}/digests", t.sharing.publisher),
            Role::Viewer,
            S::OK,
        ),
        route(
            M::GET,
            "/api/shared/{space}/digests/{run}",
            |t| format!("/api/shared/{}/digests/{RUN}", t.sharing.publisher),
            Role::Viewer,
            S::OK,
        ),
        // Feed tokens (phase 14 B): every member, people only.
        Route {
            tokens: false,
            ..route(
                M::GET,
                "/api/feed-tokens",
                |_| "/api/feed-tokens".into(),
                Role::Viewer,
                S::OK,
            )
        },
        Route {
            tokens: false,
            body: Some(json!({"name": "reader"})),
            ..route(
                M::POST,
                "/api/feed-tokens",
                |_| "/api/feed-tokens".into(),
                Role::Viewer,
                S::CREATED,
            )
        },
        // Whose token a member may revoke: `tests/feeds/tokens.rs`; here an unknown one.
        Route {
            tokens: false,
            ..route(
                M::DELETE,
                "/api/feed-tokens/{id}",
                |_| format!("/api/feed-tokens/{}", uuid::Uuid::nil()),
                Role::Viewer,
                S::NOT_FOUND,
            )
        },
    ]
}
