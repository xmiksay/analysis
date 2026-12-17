//! The access decision of every route, for every kind of caller, in one table.
//! Each cell runs against a fresh space, so allowed mutations do not leak
//! into the next cell. Every `/api` operation of the OpenAPI document must be in
//! the table or in [`NOT_SPACE_ROUTES`], so a new route cannot skip it.

use axum::http::{Method, StatusCode};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{Value, json};

use crate::common::request::{Req, req};
use crate::common::seed::{self, Fixture};
use crate::common::{BASE_HOST, TestDb};
use analysis::entity::api_token;
use analysis::space::invitations;
use analysis::space::role::Role;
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

/// Ids a route's path or body refers to, created per cell.
struct Targets {
    member: String,
    invitation: String,
    token: String,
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

/// Base-host and host-independent routes: covered by `base_host_routes_need_a_logged_in_user`,
/// `login.rs`, `hosts.rs` and the probe tests.
const NOT_SPACE_ROUTES: &[(&str, &str)] = &[
    ("GET", "/api/live"),
    ("GET", "/api/health"),
    ("GET", "/api/context"),
    ("GET", "/api/me"),
    ("GET", "/api/auth/login"),
    ("GET", "/api/auth/callback"),
    ("POST", "/api/auth/logout"),
    ("GET", "/api/spaces"),
    ("POST", "/api/invitations/{token}/accept"),
];

fn routes() -> Vec<Route> {
    use Method as M;
    use StatusCode as S;
    let r = |method, template, path: fn(&Targets) -> String, body, min, allowed| Route {
        method,
        template,
        path,
        body,
        min,
        tokens: false,
        allowed,
    };
    vec![
        Route {
            tokens: true,
            ..r(
                M::GET,
                "/api/members",
                |_| "/api/members".into(),
                None,
                Role::Viewer,
                S::OK,
            )
        },
        r(
            M::PUT,
            "/api/members/{user_id}",
            |t| format!("/api/members/{}", t.member),
            Some(json!({"role": "editor"})),
            Role::Admin,
            S::OK,
        ),
        r(
            M::DELETE,
            "/api/members/{user_id}",
            |t| format!("/api/members/{}", t.member),
            None,
            Role::Admin,
            S::NO_CONTENT,
        ),
        r(
            M::PUT,
            "/api/space",
            |_| "/api/space".into(),
            Some(json!({"name": "New"})),
            Role::Admin,
            S::OK,
        ),
        // A wrong confirmation slug: allowed callers get past the role check to the 422.
        r(
            M::DELETE,
            "/api/space",
            |_| "/api/space".into(),
            Some(json!({"slug": "wrong"})),
            Role::Owner,
            S::UNPROCESSABLE_ENTITY,
        ),
        r(
            M::GET,
            "/api/invitations",
            |_| "/api/invitations".into(),
            None,
            Role::Admin,
            S::OK,
        ),
        r(
            M::POST,
            "/api/invitations",
            |_| "/api/invitations".into(),
            Some(json!({"email": "n@x.cz", "role": "viewer"})),
            Role::Admin,
            S::CREATED,
        ),
        r(
            M::DELETE,
            "/api/invitations/{id}",
            |t| format!("/api/invitations/{}", t.invitation),
            None,
            Role::Admin,
            S::NO_CONTENT,
        ),
        r(
            M::GET,
            "/api/tokens",
            |_| "/api/tokens".into(),
            None,
            Role::Admin,
            S::OK,
        ),
        r(
            M::POST,
            "/api/tokens",
            |_| "/api/tokens".into(),
            Some(json!({"name": "t", "role": "viewer"})),
            Role::Admin,
            S::CREATED,
        ),
        r(
            M::DELETE,
            "/api/tokens/{id}",
            |t| format!("/api/tokens/{}", t.token),
            None,
            Role::Admin,
            S::NO_CONTENT,
        ),
    ]
}

async fn targets(db: &sea_orm::DatabaseConnection, f: &Fixture) -> Targets {
    let extra = seed::user(db, &format!("extra@{}.example", f.space.slug)).await;
    seed::member(db, f.space.id, extra.id, Role::Viewer).await;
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
    Targets {
        member: extra.id.to_string(),
        invitation: inv.id.to_string(),
        token: t.id.to_string(),
    }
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

#[tokio::test]
async fn every_space_route_enforces_its_minimum_role() {
    let db = TestDb::new().await;
    let app = db.app();
    let mut failures = Vec::new();
    for (i, route) in routes().iter().enumerate() {
        for (j, caller) in CALLERS.iter().enumerate() {
            let f = Fixture::new(&db.conn, &format!("r{i:02}-{j:02}")).await;
            let t = targets(&db.conn, &f).await;
            let path = (route.path)(&t);
            let mut r = req(route.method.clone(), &f.host(), &path);
            if let Some(b) = &route.body {
                r = r.json(b.clone());
            }
            let got = as_caller(r, &f, *caller).send(&app).await.status;
            let want = expected(route, *caller);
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
            let got = base.send(&app).await.status;
            if got != StatusCode::NOT_FOUND {
                failures.push(format!(
                    "{} {path} on the base host: got {got}",
                    route.method
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[tokio::test]
async fn base_host_routes_need_a_logged_in_user() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    for (method, uri) in [
        (Method::GET, "/api/me"),
        (Method::GET, "/api/spaces"),
        (Method::POST, "/api/invitations/whatever/accept"),
    ] {
        let anon = req(method.clone(), BASE_HOST, uri).send(&app).await;
        assert_eq!(anon.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        let user = req(method.clone(), BASE_HOST, uri)
            .session(&f.viewer.session)
            .send(&app)
            .await;
        assert_ne!(user.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }
    for (method, uri) in [
        (Method::GET, "/api/spaces"),
        (Method::POST, "/api/invitations/x/accept"),
    ] {
        let res = req(method.clone(), &f.host(), uri)
            .session(&f.viewer.session)
            .send(&app)
            .await;
        assert_eq!(
            res.status,
            StatusCode::NOT_FOUND,
            "{method} {uri} on a space host"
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
