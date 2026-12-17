//! The content of a space: tags, topics, source relevance, feeds, news, analyses,
//! overview pages and reviews, staleness and search. Each module has a `repo` (the only
//! data access), a `service` (rules, transactions, locks: functions over a
//! connection and a space id, so the MCP tools of phase 5 call the same code)
//! and thin `routes`. Reads need `viewer`, writes `editor`; API tokens act with
//! their role.

pub mod analyses;
pub mod feeds;
pub mod kinds;
pub mod news;
pub mod pages;
pub mod paging;
pub mod relevance;
pub mod repo;
pub mod search;
pub mod staleness;
pub mod tags;
pub mod topics;
pub mod urls;
pub mod validate;

use axum::Router;
use axum::routing::{get, post, put};

use crate::app::AppState;

/// The domain routes (under `/api`, behind the auth layer).
pub fn router() -> Router<AppState> {
    use pages::routes as p;
    use relevance::routes as r;
    Router::new()
        .route("/topics", get(topics::routes::list))
        .route(
            "/topics/{slug}",
            get(topics::routes::get)
                .put(topics::routes::put)
                .delete(topics::routes::delete),
        )
        .route("/topics/{slug}/source-relevance", get(r::list_overrides))
        .route(
            "/topics/{slug}/source-relevance/{domain}",
            put(r::set_override).delete(r::remove_override),
        )
        .route(
            "/topics/{slug}/overview/{page}",
            get(p::get_page).put(p::put_page).delete(p::delete_page),
        )
        .route(
            "/topics/{slug}/overview/{page}/versions",
            get(p::page_versions),
        )
        .route(
            "/topics/{slug}/overview/{page}/versions/{id}",
            get(p::page_version),
        )
        .route(
            "/topics/{slug}/review",
            get(p::get_review).put(p::put_review),
        )
        .route("/topics/{slug}/review/versions", get(p::review_versions))
        .route(
            "/topics/{slug}/review/versions/{id}",
            get(p::review_version),
        )
        .route("/source-relevance", get(r::list_defaults))
        .route("/source-relevance/effective", get(r::effective))
        .route(
            "/source-relevance/{domain}",
            put(r::set_default).delete(r::remove_default),
        )
        .route("/news", get(news::routes::list).put(news::routes::put))
        .route(
            "/news/{id}",
            get(news::routes::get).delete(news::routes::delete),
        )
        .route("/news/{id}/topics", put(news::routes::set_topics))
        .route("/news/{id}/status", put(news::routes::set_status))
        .route("/news/{id}/refetch", post(news::routes::refetch))
        .route("/feeds", get(feeds::routes::list).put(feeds::routes::put))
        .route("/feeds/{id}", axum::routing::delete(feeds::routes::delete))
        .route("/feeds/{id}/poll", post(feeds::routes::poll_now))
        .route("/analyses", get(analyses::routes::list))
        .route(
            "/analyses/{slug}",
            get(analyses::routes::get)
                .put(analyses::routes::put)
                .delete(analyses::routes::delete),
        )
        .route("/tags", get(tags::routes::list))
        .route(
            "/tags/{slug}",
            put(tags::routes::put).delete(tags::routes::delete),
        )
        .route("/work-queue", get(staleness::routes::get_work_queue))
        .route("/search", get(search::routes::get_search))
}
