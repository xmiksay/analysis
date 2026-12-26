//! The phase 11 rows of the role table: the trust routes are owners' and
//! people's only (API tokens 403); the followed spaces' list and the reader
//! routes `/api/shared/{space}/…` are any member's, API tokens too. Every
//! cell's space follows a public publisher `{slug}-p` (topic `t`, page `p`,
//! analysis `a`, a shared triaged news item) that it also granted read;
//! `roles-reader` and `roles-public` are spaces every cell shares (a new
//! grant, a new follow).

use axum::http::{Method, StatusCode};
use sea_orm::DatabaseConnection;
use serde_json::json;

use super::Route;
use crate::common::seed::Fixture;
use crate::common::sharing;
use analysis::space::role::Role;

pub struct Targets {
    pub publisher: String,
    /// A triaged item the publisher shares.
    pub news: String,
}

pub async fn targets(db: &DatabaseConnection, f: &Fixture) -> Targets {
    let slug = format!("{}-p", f.space.slug);
    let p = sharing::publisher(db, &slug, "Body", "Page").await;
    sharing::set_public(db, p.id, false).await;
    sharing::follow(db, f.space.id, p.id).await;
    sharing::grant(db, f.space.id, p.id).await;
    let news = sharing::shared_news(db, p.id, "N").await.to_string();
    sharing::shared_space(db, "roles-reader", false).await;
    sharing::shared_space(db, "roles-public", true).await;
    Targets {
        publisher: slug,
        news,
    }
}

pub fn routes() -> Vec<Route> {
    use Method as M;
    use StatusCode as S;
    let owner = |method, template, path: fn(&super::Targets) -> String, allowed| Route {
        method,
        template,
        path,
        body: None,
        min: Role::Owner,
        tokens: false,
        allowed,
    };
    let reader = |template, path: fn(&super::Targets) -> String, allowed| Route {
        method: M::GET,
        template,
        path,
        body: None,
        min: Role::Viewer,
        tokens: true,
        allowed,
    };
    vec![
        Route {
            body: Some(json!({"description": "x", "share_news": true})),
            ..owner(M::PUT, "/api/sharing", |_| "/api/sharing".into(), S::OK)
        },
        owner(
            M::GET,
            "/api/sharing/grants",
            |_| "/api/sharing/grants".into(),
            S::OK,
        ),
        Route {
            body: Some(json!({"reader": "roles-reader"})),
            ..owner(
                M::POST,
                "/api/sharing/grants",
                |_| "/api/sharing/grants".into(),
                S::CREATED,
            )
        },
        owner(
            M::DELETE,
            "/api/sharing/grants/{reader}",
            |t| format!("/api/sharing/grants/{}", t.sharing.publisher),
            S::NO_CONTENT,
        ),
        owner(
            M::GET,
            "/api/sharing/offers",
            |_| "/api/sharing/offers".into(),
            S::OK,
        ),
        owner(
            M::GET,
            "/api/sharing/directory",
            |_| "/api/sharing/directory".into(),
            S::OK,
        ),
        owner(
            M::GET,
            "/api/sharing/followers",
            |_| "/api/sharing/followers".into(),
            S::OK,
        ),
        owner(
            M::PUT,
            "/api/sharing/follows/{publisher}",
            |_| "/api/sharing/follows/roles-public".into(),
            S::CREATED,
        ),
        owner(
            M::DELETE,
            "/api/sharing/follows/{publisher}",
            |t| format!("/api/sharing/follows/{}", t.sharing.publisher),
            S::NO_CONTENT,
        ),
        reader(
            "/api/sharing/follows",
            |_| "/api/sharing/follows".into(),
            S::OK,
        ),
        reader(
            "/api/shared/{space}/topics",
            |t| format!("/api/shared/{}/topics", t.sharing.publisher),
            S::OK,
        ),
        reader(
            "/api/shared/{space}/topics/{slug}",
            |t| format!("/api/shared/{}/topics/t", t.sharing.publisher),
            S::OK,
        ),
        reader(
            "/api/shared/{space}/topics/{slug}/overview/{page}",
            |t| format!("/api/shared/{}/topics/t/overview/p", t.sharing.publisher),
            S::OK,
        ),
        reader(
            "/api/shared/{space}/analyses",
            |t| format!("/api/shared/{}/analyses", t.sharing.publisher),
            S::OK,
        ),
        reader(
            "/api/shared/{space}/analyses/{slug}",
            |t| format!("/api/shared/{}/analyses/a", t.sharing.publisher),
            S::OK,
        ),
        reader(
            "/api/shared/{space}/news",
            |t| format!("/api/shared/{}/news", t.sharing.publisher),
            S::OK,
        ),
        reader(
            "/api/shared/{space}/news/{id}",
            |t| {
                format!(
                    "/api/shared/{}/news/{}",
                    t.sharing.publisher, t.sharing.news
                )
            },
            S::OK,
        ),
        // No shared text shows an image: an allowed caller gets 404 as well.
        reader(
            "/api/shared/{space}/figures/{id}/{sha256}",
            |t| {
                format!(
                    "/api/shared/{}/figures/6f9619ff-8b86-d011-b42d-00c04fc964ff/{}",
                    t.sharing.publisher,
                    "a".repeat(64)
                )
            },
            S::NOT_FOUND,
        ),
        reader(
            "/api/shared/{space}/media/{key}",
            |t| {
                format!(
                    "/api/shared/{}/media/0123456789abcdef.png",
                    t.sharing.publisher
                )
            },
            S::NOT_FOUND,
        ),
    ]
}
