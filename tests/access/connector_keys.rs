//! `/api/space/connector-keys…`: an admin sets, replaces and deletes a
//! space's connector API keys in the UI; the key is never returned, editors
//! see only which providers have one; a set key makes the series that failed
//! for it due, in that space only.

use axum::Router;
use axum::http::{Method, StatusCode};
use sea_orm::{ConnectionTrait, Statement};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::common::request::req;
use crate::common::seed::{Fixture, Person};
use crate::common::{TestDb, TestResponse, key};
use analysis::connectors::Provider;
use analysis::space::service::connector_keys::{self, StoredKey};

const URI: &str = "/api/space/connector-keys";

async fn call(
    app: &Router,
    f: &Fixture,
    who: &Person,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> TestResponse {
    let mut r = req(method, &f.host(), uri).session(&who.session);
    if let Some(b) = body {
        r = r.json(b);
    }
    r.send(app).await
}

/// The list entry of `provider`.
fn entry(list: &Value, provider: &str) -> Value {
    list.as_array()
        .expect("a list")
        .iter()
        .find(|e| e["provider"] == provider)
        .cloned()
        .unwrap_or_else(|| panic!("no {provider} in {list}"))
}

#[tokio::test]
async fn an_admin_sets_replaces_and_deletes_a_key_never_returned() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "keys-ui").await;
    let fred = format!("{URI}/fred");

    let empty = call(&app, &f, &f.admin, Method::GET, URI, None).await;
    assert_eq!(empty.status, StatusCode::OK);
    let providers: Vec<_> = empty
        .json()
        .as_array()
        .expect("list")
        .iter()
        .map(|e| e["provider"].clone())
        .collect();
    assert_eq!(providers, ["fred", "arad", "tiingo", "twelvedata"]);
    assert_eq!(
        entry(&empty.json(), "fred"),
        json!({"provider": "fred", "set": false, "last4": null, "set_at": null, "set_by": null})
    );

    let res = call(
        &app,
        &f,
        &f.admin,
        Method::PUT,
        &fred,
        Some(json!({"key": " FRED-secret-0001\n"})),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert!(!res.text().contains("FRED-secret"), "{}", res.text());
    let saved = res.json();
    assert_eq!(saved["series_due"], 0);
    assert_eq!(saved["key"]["set"], true);
    assert_eq!(saved["key"]["last4"], "0001");
    assert!(saved["key"]["set_at"].is_string());
    let by = &saved["key"]["set_by"];
    assert_eq!(by["user_id"], f.admin.user.id.to_string());
    assert!(by["token_id"].is_null());
    assert!(!by["label"].as_str().expect("label").is_empty());
    let got = connector_keys::get(&db.conn, &key(), f.space.id, Provider::Fred).await;
    assert!(matches!(got.expect("get"), StoredKey::Readable(k) if k == "FRED-secret-0001"));

    // Admins see the details; editors only whether it is set. Never the key.
    let listed = call(&app, &f, &f.admin, Method::GET, URI, None).await;
    assert!(!listed.text().contains("FRED-secret"));
    assert_eq!(entry(&listed.json(), "fred")["last4"], "0001");
    assert_eq!(entry(&listed.json(), "tiingo")["set"], false);
    let as_editor = call(&app, &f, &f.editor, Method::GET, URI, None).await;
    assert_eq!(as_editor.status, StatusCode::OK);
    assert_eq!(
        entry(&as_editor.json(), "fred"),
        json!({"provider": "fred", "set": true, "last4": null, "set_at": null, "set_by": null})
    );
    let viewer = call(&app, &f, &f.viewer, Method::GET, URI, None).await;
    assert_eq!(viewer.status, StatusCode::FORBIDDEN);

    // Replaced, by the owner.
    let res = call(
        &app,
        &f,
        &f.owner,
        Method::PUT,
        &fred,
        Some(json!({"key": "fred-second-key-9876"})),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json()["key"]["last4"], "9876");
    assert_eq!(
        res.json()["key"]["set_by"]["user_id"],
        f.owner.user.id.to_string()
    );
    let got = connector_keys::get(&db.conn, &key(), f.space.id, Provider::Fred).await;
    assert!(matches!(got.expect("get"), StoredKey::Readable(k) if k == "fred-second-key-9876"));

    // Editors and API tokens never write.
    for method in [Method::PUT, Method::DELETE] {
        let body = (method == Method::PUT).then(|| json!({"key": "editor-key-1234"}));
        let res = call(&app, &f, &f.editor, method.clone(), &fred, body.clone()).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{method}");
        let mut r = req(method.clone(), &f.host(), &fred).bearer(&f.admin_token);
        if let Some(b) = body {
            r = r.json(b);
        }
        assert_eq!(
            r.send(&app).await.status,
            StatusCode::FORBIDDEN,
            "{method} token"
        );
    }

    let res = call(&app, &f, &f.admin, Method::DELETE, &fred, None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let gone = connector_keys::get(&db.conn, &key(), f.space.id, Provider::Fred).await;
    assert!(matches!(gone.expect("get"), StoredKey::Missing));
    let res = call(&app, &f, &f.admin, Method::DELETE, &fred, None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let listed = call(&app, &f, &f.admin, Method::GET, URI, None).await;
    assert_eq!(entry(&listed.json(), "fred")["set"], false);
}

#[tokio::test]
async fn a_bad_provider_or_key_is_refused_without_echoing_it() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "keys-bad").await;
    for provider in ["cnb", "yahoo", "FRED"] {
        let res = call(
            &app,
            &f,
            &f.admin,
            Method::PUT,
            &format!("{URI}/{provider}"),
            Some(json!({"key": "abcd1234"})),
        )
        .await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{provider}");
    }
    for (key, reason) in [
        ("", "required"),
        ("k3y-7", "too_short"),
        ("has a space-secret", "invalid"),
        ("ünicode-secret", "invalid"),
    ] {
        let res = call(
            &app,
            &f,
            &f.admin,
            Method::PUT,
            &format!("{URI}/tiingo"),
            Some(json!({"key": key})),
        )
        .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{key}");
        assert_eq!(
            res.json(),
            json!({"code": "validation", "fields": {"key": reason}}),
            "{key}"
        );
        assert!(key.is_empty() || !res.text().contains(key), "{key}");
    }
    let long = "x".repeat(501);
    let res = call(
        &app,
        &f,
        &f.admin,
        Method::PUT,
        &format!("{URI}/tiingo"),
        Some(json!({"key": long})),
    )
    .await;
    assert_eq!(res.json()["fields"]["key"], "too_long");
    let res = call(
        &app,
        &f,
        &f.admin,
        Method::PUT,
        &format!("{URI}/tiingo"),
        Some(json!({"key": "abcd1234", "extra": 1})),
    )
    .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    let got = connector_keys::get(&db.conn, &key(), f.space.id, Provider::Tiingo).await;
    assert!(matches!(got.expect("get"), StoredKey::Missing));
}

/// A series of `space` with a `kind` connector whose last run failed with
/// `error`, next due tomorrow.
async fn failed_series(
    db: &TestDb,
    space: Uuid,
    slug: &str,
    kind: &str,
    params: &str,
    error: &str,
) {
    db.conn
        .execute_unprepared(&format!(
            "INSERT INTO series (id, space_id, slug, name, point_count, connector_kind, \
               connector_params, connector_transform, sync_due_at, sync_error) \
             VALUES ('{}', '{space}', '{slug}', '{slug}', 0, '{kind}', '{params}', 'none', \
               now() + interval '1 day', '{error}')",
            Uuid::new_v4()
        ))
        .await
        .expect("a failed series");
}

/// The slugs of `space`'s series due now, sorted.
async fn due(db: &TestDb, space: Uuid) -> Vec<String> {
    let rows = db
        .conn
        .query_all(Statement::from_string(
            db.conn.get_database_backend(),
            format!(
                "SELECT slug FROM series WHERE space_id = '{space}' AND sync_due_at <= now() \
                 ORDER BY slug"
            ),
        ))
        .await
        .expect("query");
    rows.iter()
        .map(|r| r.try_get::<String>("", "slug").expect("slug"))
        .collect()
}

#[tokio::test]
async fn a_set_key_makes_the_series_failed_for_it_due_in_that_space_only() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "keys-due").await;
    let other = Fixture::new(&db.conn, "keys-other").await;
    let fred = r#"{"id": "DGS10"}"#;
    failed_series(&db, f.space.id, "missing", "fred", fred, "key_missing").await;
    failed_series(
        &db,
        f.space.id,
        "unreadable",
        "fred",
        fred,
        "key_unreadable",
    )
    .await;
    failed_series(&db, f.space.id, "limited", "fred", fred, "rate_limited").await;
    failed_series(
        &db,
        f.space.id,
        "stock",
        "tiingo",
        r#"{"symbol": "AAPL"}"#,
        "key_missing",
    )
    .await;
    failed_series(&db, other.space.id, "missing", "fred", fred, "key_missing").await;
    assert!(due(&db, f.space.id).await.is_empty());

    let res = call(
        &app,
        &f,
        &f.admin,
        Method::PUT,
        &format!("{URI}/fred"),
        Some(json!({"key": "fred-key-abcd"})),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.json()["series_due"], 2);
    assert_eq!(due(&db, f.space.id).await, ["missing", "unreadable"]);
    assert!(due(&db, other.space.id).await.is_empty());
    let theirs = connector_keys::get(&db.conn, &key(), other.space.id, Provider::Fred).await;
    assert!(matches!(theirs.expect("get"), StoredKey::Missing));
    let list = call(&app, &other, &other.admin, Method::GET, URI, None).await;
    assert_eq!(entry(&list.json(), "fred")["set"], false);
    // Another space's admin cannot touch this space's key (no such route there:
    // writes go to the caller's own space).
    let res = call(
        &app,
        &other,
        &other.admin,
        Method::DELETE,
        &format!("{URI}/fred"),
        None,
    )
    .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let ours = connector_keys::get(&db.conn, &key(), f.space.id, Provider::Fred).await;
    assert!(matches!(ours.expect("get"), StoredKey::Readable(_)));
}

#[tokio::test]
async fn the_cli_records_itself_as_the_author() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "keys-cli").await;
    analysis::space::cli::set_connector_key(&db.conn, &key(), "keys-cli", "arad", "arad-key-01")
        .await
        .expect("set");
    analysis::space::cli::set_connector_key(
        &db.conn,
        &key(),
        "keys-cli",
        "twelvedata",
        "twelve-data-key-0042",
    )
    .await
    .expect("set");
    let list = call(&app, &f, &f.admin, Method::GET, URI, None)
        .await
        .json();
    let arad = entry(&list, "arad");
    assert_eq!(arad["set"], true);
    // Too short to show any of it.
    assert!(arad["last4"].is_null());
    assert_eq!(
        arad["set_by"],
        json!({"user_id": null, "token_id": null, "label": "CLI"})
    );
    assert_eq!(entry(&list, "twelvedata")["last4"], "0042");
}
