//! Owner-controlled endpoints refused without `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS`
//! (SSRF), the `__Host-` session cookie on https, an undecryptable space
//! secret as 503, and the OIDC client cache (negative caching, eviction).

use axum::http::{Method, StatusCode};
use sea_orm::{ActiveModelTrait, DatabaseConnection, Set, Unchanged};
use serde_json::json;
use uuid::Uuid;

use crate::common::logs;
use crate::common::request::req;
use crate::common::seed::Fixture;
use crate::common::{PUBLIC_URL, TestDb, space_host, state};
use crate::space_with_mock;
use analysis::crypto::{Field, SecretKey};
use analysis::entity::space;
use analysis::space::cli;

async fn set_smtp_url(db: &DatabaseConnection, space_id: Uuid, url: &str, key: &SecretKey) {
    space::ActiveModel {
        id: Unchanged(space_id),
        smtp_url: Set(Some(
            key.encrypt(space_id, Field::SmtpUrl, url).expect("seal"),
        )),
        smtp_from: Set(Some("a@example.com".into())),
        ..Default::default()
    }
    .update(db)
    .await
    .expect("set smtp");
}

#[tokio::test]
async fn private_endpoints_are_refused_by_default() {
    let db = TestDb::new().await;
    let app = db.app_strict();
    let f = Fixture::new(&db.conn, "acme").await;

    // A plain-http (loopback) issuer is not even tried.
    let res = req(Method::PUT, &f.host(), "/api/space/settings/oidc")
        .session(&f.owner.session)
        .json(json!({"issuer": "http://localhost:1", "client_id": "x", "client_secret": "y"}))
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json()["fields"]["issuer"], "invalid");

    // A stored loopback issuer (saved while allowed) is refused before connecting.
    let (_, mock) = space_with_mock(&db.conn, "beta").await;
    let res = req(Method::GET, &space_host("beta"), "/api/auth/login")
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(mock.discovery_fetches(), 0);

    // SMTP to a loopback address fails before any connection.
    set_smtp_url(
        &db.conn,
        f.space.id,
        "smtp://u:p@127.0.0.1:1",
        &crate::common::key(),
    )
    .await;
    let (logs, _guard) = logs::capture();
    let res = req(Method::POST, &f.host(), "/api/space/settings/smtp/test")
        .session(&f.owner.session)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json(), json!({"code": "smtp_failed"}));
    let text = logs.text();
    assert!(text.contains("SMTP host refused"), "{text}");
    assert!(!text.contains("u:p"), "{text}");
}

#[tokio::test]
async fn https_uses_the_host_prefixed_session_cookie() {
    let db = TestDb::new().await;
    let f = Fixture::new(&db.conn, "acme").await;
    let token = &f.viewer.session;
    let host = f.host();
    let me = |app: axum::Router, cookie: String| {
        let host = host.clone();
        async move {
            req(Method::GET, &host, "/api/me")
                .cookie(&cookie)
                .send(&app)
                .await
                .status
        }
    };
    let https = db.app_on("https://analysis.test");
    assert_eq!(
        me(https.clone(), format!("__Host-analysis_session={token}")).await,
        StatusCode::OK
    );
    // The plain name could be tossed by a sibling host: not read on https.
    assert_eq!(
        me(https.clone(), format!("analysis_session={token}")).await,
        StatusCode::UNAUTHORIZED
    );
    let res = req(Method::POST, &f.host(), "/api/auth/logout")
        .cookie(&format!("__Host-analysis_session={token}"))
        .origin("https://acme.analysis.test")
        .send(&https)
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let cleared = crate::set_cookie_line(&res, "__Host-analysis_session").expect("cleared");
    assert!(
        cleared.contains("Max-Age=0") && cleared.contains("Secure"),
        "{cleared}"
    );
    assert!(!cleared.contains("Domain"), "{cleared}");

    // http (local development) keeps the plain name.
    let http = db.app_on(PUBLIC_URL);
    let token = &f.editor.session;
    assert_eq!(
        me(http.clone(), format!("analysis_session={token}")).await,
        StatusCode::OK
    );
    assert_eq!(
        me(http, format!("__Host-analysis_session={token}")).await,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn an_undecryptable_space_secret_is_503_and_logged_without_the_value() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let lost = SecretKey::new([9; 32]);
    space::ActiveModel {
        id: Unchanged(f.space.id),
        oidc_client_secret: Set(lost
            .encrypt(f.space.id, Field::OidcClientSecret, "the-old-secret")
            .expect("seal")),
        ..Default::default()
    }
    .update(&db.conn)
    .await
    .expect("rekey");
    set_smtp_url(
        &db.conn,
        f.space.id,
        "smtp://u:old-pw@mail.example.com",
        &lost,
    )
    .await;

    let (logs, _guard) = logs::capture();
    let res = req(Method::GET, &f.host(), "/api/auth/login")
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(res.json(), json!({"code": "unavailable"}));
    let res = req(Method::POST, &f.host(), "/api/space/settings/smtp/test")
        .session(&f.owner.session)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
    let text = logs.text();
    for field in ["oidc_client_secret", "smtp_url"] {
        assert!(
            text.lines()
                .any(|l| l.contains("ERROR") && l.contains("space=acme") && l.contains(field)),
            "{field}: {text}"
        );
    }
    assert!(
        !text.contains("the-old-secret") && !text.contains("old-pw"),
        "{text}"
    );
}

#[tokio::test]
async fn a_failed_discovery_is_cached_for_a_minute() {
    let db = TestDb::new().await;
    let app = db.app();
    let (_, mock) = space_with_mock(&db.conn, "acme").await;
    mock.take_discovery_down();
    for _ in 0..3 {
        let res = req(Method::GET, &space_host("acme"), "/api/auth/login")
            .send(&app)
            .await;
        assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
    }
    assert_eq!(mock.discovery_fetches(), 1);
}

#[tokio::test]
async fn the_client_of_a_deleted_space_is_evicted() {
    let db = TestDb::new().await;
    let st = state(db.conn.clone(), PUBLIC_URL, None);
    let clients = st.oidc.clone();
    let app = analysis::app::router(st);
    space_with_mock(&db.conn, "acme").await;
    let res = req(Method::GET, &space_host("acme"), "/api/auth/login")
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::SEE_OTHER);
    assert_eq!(clients.len(), 1);

    // Deleted by the CLI (another process): the next lookup of the slug evicts it.
    cli::delete(&db.conn, "acme", true).await.expect("delete");
    let res = req(Method::GET, &space_host("acme"), "/api/auth/login")
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert!(clients.is_empty());

    // A new space taking the slug replaces the old entry, never adds to it.
    space_with_mock(&db.conn, "beta").await;
    let login = || req(Method::GET, &space_host("beta"), "/api/auth/login").send(&app);
    assert_eq!(login().await.status, StatusCode::SEE_OTHER);
    cli::delete(&db.conn, "beta", true).await.expect("delete");
    space_with_mock(&db.conn, "beta").await;
    assert_eq!(login().await.status, StatusCode::SEE_OTHER);
    assert_eq!(clients.len(), 1);
}
