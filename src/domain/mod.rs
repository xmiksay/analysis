//! The content of a space: tags, topics, sources, feeds, news, analyses,
//! overview pages and reviews, the links between them, skills, time series,
//! run digests, staleness and search. Each module has a `repo` (the only data access), a `service`
//! (rules, transactions, locks: functions over a connection and a space id, so
//! the MCP tools of phase 5 call the same code) and thin `routes`. Reads need
//! `viewer`, writes `editor`; API tokens act with their role.

pub mod analyses;
pub mod authors;
pub mod digests;
pub mod feeds;
pub mod kinds;
pub mod links;
pub mod news;
pub mod pages;
pub mod paging;
pub mod search;
pub mod series;
pub mod skills;
pub mod sources;
pub mod staleness;
pub mod tags;
pub mod topics;
pub mod urls;
pub mod validate;

use axum::Router;
use axum::routing::{get, post, put};

use crate::app::AppState;

/// Rounds of an upsert by natural key: `INSERT … ON CONFLICT DO NOTHING`, else
/// update the row locked by key. Another round only when a concurrent delete
/// removed the row between the two; after the last, `409 conflict`.
pub(crate) const UPSERT_ATTEMPTS: usize = 3;

/// The domain routes (under `/api`, behind the auth layer).
pub fn router() -> Router<AppState> {
    use pages::routes as p;
    use sources::routes as s;
    Router::new()
        .route("/topics", get(topics::routes::list))
        .route(
            "/topics/{slug}",
            get(topics::routes::get)
                .put(topics::routes::put)
                .delete(topics::routes::delete),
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
            "/topics/{slug}/overview/{page}/versions/{id}/restore",
            post(p::restore_page_version),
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
        .route(
            "/topics/{slug}/review/versions/{id}/restore",
            post(p::restore_review_version),
        )
        .route("/sources", get(s::list))
        .route(
            "/sources/{domain}",
            get(s::get).put(s::put).delete(s::delete),
        )
        .route("/sources/{domain}/refetch", post(s::refetch))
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
        .route("/skills", get(skills::routes::list))
        .route(
            "/skills/{slug}",
            get(skills::routes::get)
                .put(skills::routes::put)
                .delete(skills::routes::delete),
        )
        .route("/skills/{slug}/versions", get(skills::routes::versions))
        .route("/skills/{slug}/versions/{id}", get(skills::routes::version))
        .route(
            "/skills/{slug}/versions/{id}/restore",
            post(skills::routes::restore),
        )
        .route(
            "/series",
            get(series::routes::list).post(series::routes::create),
        )
        .route("/series/snapshot", get(series::routes::snapshot))
        .route(
            "/series/{slug}",
            get(series::routes::get)
                .put(series::routes::put)
                .delete(series::routes::delete),
        )
        .route(
            "/series/{slug}/points",
            get(series::routes::get_points)
                .post(series::routes::write_points)
                .delete(series::routes::delete_points),
        )
        .route("/series/{slug}/query", get(series::routes::query))
        .route("/series/{slug}/sync", post(series::routes::sync))
        .route(
            "/series/{slug}/topics/{topic}",
            put(series::routes::link_topic).delete(series::routes::unlink_topic),
        )
        .route("/digests", get(digests::routes::list))
        .route(
            "/digests/{run}",
            get(digests::routes::get)
                .put(digests::routes::put)
                .delete(digests::routes::delete),
        )
        .route("/work-queue", get(staleness::routes::get_work_queue))
        .route("/search", get(search::routes::get_search))
}
