//! The access decision of every route, for every kind of caller, in one table.
//! Each allowed write runs against a fresh space, so mutations do not leak into
//! another cell; the other cells of a route (reads, refusals) share one space.
//! Cells run concurrently. Every `/api` operation of the OpenAPI document must be in
//! the table or in [`NOT_SPACE_ROUTES`], so a new route cannot skip it.

use axum::http::{Method, StatusCode};
use futures::stream::{self, StreamExt};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::Value;

use crate::common::request::{Req, req};
use crate::common::scratch::Scratch;
use crate::common::seed::{self, Fixture};
use crate::common::{BASE_HOST, PUBLIC_URL, TestDb};
use analysis::entity::api_token;
use analysis::space::role::Role;
use analysis::space::service::invitations;
use analysis::token;
use utoipa::OpenApi as _;

#[derive(Clone, Copy, Debug)]
enum Caller {
    Anonymous,
    Outsider,
    Member(Role),
    Token(Role),
}

const CALLERS: [Caller; 9] = [
    Caller::Anonymous,
    Caller::Outsider,
    Caller::Member(Role::Viewer),
    Caller::Member(Role::Editor),
    Caller::Member(Role::Admin),
    Caller::Member(Role::Owner),
    Caller::Token(Role::Viewer),
    Caller::Token(Role::Editor),
    Caller::Token(Role::Admin),
];

/// The space routes of phase 2 (members, invitations, tokens, settings).
#[path = "roles_space.rs"]
mod space;

/// The domain routes of phase 3 (topics, news, analyses, pages, …).
#[path = "roles_domain.rs"]
mod domain;

/// The version restores and skill versions of phase 13.
#[path = "roles_versions.rs"]
mod versions;

/// The attachment routes of phase 8.
#[path = "roles_attachments.rs"]
mod attachments;

/// The share routes of phase 9.
#[path = "roles_shares.rs"]
mod shares;

/// The series routes of phase 10.
#[path = "roles_series.rs"]
mod series;

/// The trust and reader routes of phase 11.
#[path = "roles_sharing.rs"]
mod sharing;

/// The digest routes of phase 14.
#[path = "roles_digests.rs"]
mod digests;

/// Ids a route's path or body refers to, created per cell.
struct Targets {
    member: String,
    invitation: String,
    token: String,
    domain: domain::Targets,
    attachments: attachments::Targets,
    shares: shares::Targets,
    sharing: sharing::Targets,
}

struct Route {
    method: Method,
    /// As in the OpenAPI document.
    template: &'static str,
    path: fn(&Targets) -> String,
    body: Option<Value>,
    min: Role,
    /// API tokens may call it (with their role); else they get 403 whatever their role.
    tokens: bool,
    /// The answer when the caller's role suffices.
    allowed: StatusCode,
}

/// Routes without a minimum role: covered by `user_routes_need_a_session_of_the_space`,
/// `login.rs`, `hosts.rs`, `invitations.rs` and the probe tests.
const NOT_SPACE_ROUTES: &[(&str, &str)] = &[
    ("GET", "/api/live"),
    ("GET", "/api/health"),
    ("GET", "/api/context"),
    ("GET", "/api/me"),
    ("GET", "/api/auth/login"),
    ("GET", "/api/auth/callback"),
    ("POST", "/api/auth/logout"),
    ("POST", "/api/invitations/{token}/accept"),
    // The base host's public directory (`tests/sharing/public.rs`).
    ("GET", "/api/directory"),
];

fn routes() -> Vec<Route> {
    let mut table = space::routes();
    table.extend(domain::routes());
    table.extend(versions::routes());
    table.extend(series::routes());
    table.extend(attachments::routes());
    table.extend(shares::routes());
    table.extend(sharing::routes());
    table.extend(digests::routes());
    table
}

async fn targets(
    db: &sea_orm::DatabaseConnection,
    storage: &analysis::storage::Storage,
    f: &Fixture,
) -> Targets {
    let extra = seed::member(
        db,
        f.space.id,
        &format!("extra@{}.example", f.space.slug),
        Role::Viewer,
    )
    .await;
    let (inv, _) = invitations::insert(db, f.space.id, "i@x.cz".into(), Role::Viewer, None)
        .await
        .expect("invitation");
    let secret = seed::api_token(db, f.space.id, Role::Viewer).await;
    let t = api_token::Entity::find()
        .filter(api_token::Column::TokenDigest.eq(token::digest(&secret)))
        .one(db)
        .await
        .expect("query")
        .expect("token");
    let targets = Targets {
        member: extra.id.to_string(),
        invitation: inv.id.to_string(),
        token: t.id.to_string(),
        domain: domain::targets(db, f).await,
        attachments: attachments::targets(db, storage, f).await,
        shares: shares::targets(db, f).await,
        sharing: sharing::targets(db, f).await,
    };
    digests::seed(db, f).await;
    targets
}

fn as_caller(r: Req, f: &Fixture, caller: Caller) -> Req {
    match caller {
        Caller::Anonymous => r,
        Caller::Outsider => r.session(&f.outsider.session),
        Caller::Member(role) => r.session(&f.of(role).session),
        Caller::Token(Role::Viewer) => r.bearer(&f.viewer_token),
        Caller::Token(Role::Editor) => r.bearer(&f.editor_token),
        Caller::Token(_) => r.bearer(&f.admin_token),
    }
}

fn expected(route: &Route, caller: Caller) -> StatusCode {
    match caller {
        Caller::Anonymous => StatusCode::UNAUTHORIZED,
        Caller::Outsider => StatusCode::NOT_FOUND,
        Caller::Token(_) if !route.tokens => StatusCode::FORBIDDEN,
        Caller::Member(role) | Caller::Token(role) if role >= route.min => route.allowed,
        _ => StatusCode::FORBIDDEN,
    }
}

/// The cell changes state: an allowed write. Every other cell (reads, refusals)
/// leaves its space as it was, so the cells of one route can share one space.
fn mutates(route: &Route, caller: Caller) -> bool {
    route.method != Method::GET && expected(route, caller) == route.allowed
}

/// One cell; the failures it found.
async fn check(
    app: &axum::Router,
    route: &Route,
    caller: Caller,
    f: &Fixture,
    t: &Targets,
) -> Vec<String> {
    let mut failures = Vec::new();
    let path = (route.path)(t);
    let mut r = req(route.method.clone(), &f.host(), &path);
    if let Some(b) = &route.body {
        r = r.json(b.clone());
    }
    let got = as_caller(r, f, caller).send(app).await.status;
    let want = expected(route, caller);
    if got != want {
        failures.push(format!(
            "{} {path} as {caller:?}: got {got}, want {want}",
            route.method
        ));
    }
    // Space routes do not exist on the base host, whoever asks.
    let mut base = req(route.method.clone(), BASE_HOST, &path).session(&f.owner.session);
    if let Some(b) = &route.body {
        base = base.json(b.clone());
    }
    let got = base.send(app).await.status;
    if got != StatusCode::NOT_FOUND {
        failures.push(format!(
            "{} {path} on the base host: got {got}",
            route.method
        ));
    }
    failures
}

/// Cells in flight at once (the pool below has room for them).
const PARALLEL: usize = 8;

#[tokio::test]
async fn every_space_route_enforces_its_minimum_role() {
    let db = TestDb::new().await;
    let mut opts = db.connect_options();
    opts.max_connections(2 * PARALLEL as u32);
    let conn = sea_orm::Database::connect(opts).await.expect("pool");
    let scratch = Scratch::new("roles");
    let storage = scratch.storage();
    let mut state = crate::common::state(conn.clone(), PUBLIC_URL, None);
    state.storage = Some(storage.clone());
    let app = analysis::app::router(state);
    let (conn, storage) = (&conn, &storage);
    let routes = routes();
    let space = |slug: String| async move {
        let f = Fixture::new(conn, &slug).await;
        let t = targets(conn, storage, &f).await;
        (f, t)
    };
    // One space per route for its non-mutating cells, a fresh one per allowed write.
    let shared: Vec<(Fixture, Targets)> = stream::iter(0..routes.len())
        .map(|i| space(format!("r{i:02}-sh")))
        .buffered(PARALLEL)
        .collect()
        .await;
    let cells = routes.iter().enumerate().flat_map(|(i, route)| {
        CALLERS
            .iter()
            .enumerate()
            .map(move |(j, caller)| (i, j, route, *caller))
    });
    let (app, shared) = (&app, &shared);
    let failures: Vec<Vec<String>> = stream::iter(cells)
        .map(|(i, j, route, caller)| async move {
            if mutates(route, caller) {
                let (f, t) = space(format!("r{i:02}-{j:02}")).await;
                check(app, route, caller, &f, &t).await
            } else {
                let (f, t) = &shared[i];
                check(app, route, caller, f, t).await
            }
        })
        .buffer_unordered(PARALLEL)
        .collect()
        .await;
    let mut failures = failures.concat();
    failures.sort();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[tokio::test]
async fn user_routes_need_a_session_of_the_space() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let other = Fixture::new(&db.conn, "other").await;
    for (method, uri) in [
        (Method::GET, "/api/me"),
        (Method::POST, "/api/invitations/whatever/accept"),
    ] {
        let anon = req(method.clone(), &f.host(), uri).send(&app).await;
        assert_eq!(anon.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        let foreign = req(method.clone(), &f.host(), uri)
            .session(&other.owner.session)
            .send(&app)
            .await;
        assert_eq!(foreign.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        let token = req(method.clone(), &f.host(), uri)
            .bearer(&f.admin_token)
            .send(&app)
            .await;
        assert_eq!(token.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        let user = req(method.clone(), &f.host(), uri)
            .session(&f.outsider.session)
            .send(&app)
            .await;
        assert_ne!(user.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        let base = req(method.clone(), BASE_HOST, uri)
            .session(&f.outsider.session)
            .send(&app)
            .await;
        assert_eq!(
            base.status,
            StatusCode::NOT_FOUND,
            "{method} {uri} on the base host"
        );
    }
}

#[test]
fn every_api_operation_is_classified() {
    let doc = analysis::openapi::ApiDoc::openapi();
    let table: Vec<(String, &str)> = routes()
        .iter()
        .map(|r| (r.method.to_string(), r.template))
        .collect();
    let mut missing = Vec::new();
    for (path, item) in &doc.paths.paths {
        let ops = [
            ("GET", &item.get),
            ("PUT", &item.put),
            ("POST", &item.post),
            ("DELETE", &item.delete),
            ("PATCH", &item.patch),
            ("HEAD", &item.head),
            ("OPTIONS", &item.options),
            ("TRACE", &item.trace),
        ];
        for (method, _) in ops.into_iter().filter(|(_, op)| op.is_some()) {
            let in_table = table.iter().any(|(m, t)| m == method && t == path);
            if !in_table && !NOT_SPACE_ROUTES.contains(&(method, path.as_str())) {
                missing.push(format!("{method} {path}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "add to the role table or NOT_SPACE_ROUTES: {missing:?}"
    );
}
