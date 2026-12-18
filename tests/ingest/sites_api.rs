//! `/api/sources…` (the fetch settings): the records, validation, the
//! per-space cap, the domain-wide refetch (exact domain) and space isolation.

use axum::http::{Method, StatusCode};
use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use crate::Ctx;
use crate::common::request::req;
use crate::common::seed::Fixture;
use crate::sites::settings;

#[tokio::test]
async fn entries_are_merged() {
    let c = Ctx::new("settings").await;
    let res = c
        .call(
            Method::PUT,
            "/api/sources/WWW.Example.COM",
            Some(json!({"include": [" article "], "user_agent": "UA/1", "try_md_variant": true})),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let v = res.json();
    assert_eq!(v["domain"], "example.com");
    assert_eq!(v["include"], json!(["article"]));
    assert_eq!(v["exclude"], json!([]));
    assert_eq!(v["fetch_articles"], true);
    assert_eq!(v["try_md_variant"], true);
    // A PUT changes the fields sent; `null` resets one to its default, `[]` empties a list.
    let v = settings(&c, "example.com", json!({"exclude": ["nav"]})).await;
    assert_eq!(v["include"], json!(["article"]));
    assert_eq!(v["user_agent"], "UA/1");
    assert_eq!(v["try_md_variant"], true);
    let v = settings(
        &c,
        "example.com",
        json!({"include": [], "user_agent": null, "try_md_variant": null}),
    )
    .await;
    assert_eq!(v["include"], json!([]));
    assert!(v["user_agent"].is_null());
    assert_eq!(v["try_md_variant"], false);
    assert_eq!(v["exclude"], json!(["nav"]));
    let got = c.json("/api/sources/example.com").await;
    assert_eq!(got["exclude"], json!(["nav"]));
    settings(&c, "a.org", json!({})).await;
    let list = c.json("/api/sources?limit=1").await;
    assert_eq!(list["total"], 2);
    assert_eq!(list["items"][0]["domain"], "a.org");

    let res = c
        .call(Method::DELETE, "/api/sources/example.com", None)
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    // Removed: the defaults again.
    let got = c.json("/api/sources/example.com").await;
    assert_eq!(
        (&got["configured"], &got["exclude"]),
        (&json!(false), &json!([]))
    );
    let res = c
        .call(Method::DELETE, "/api/sources/example.com", None)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    for method in [Method::GET, Method::DELETE] {
        let res = c.call(method.clone(), "/api/sources/1.2.3.4", None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{method}");
    }
    let res = c
        .call(Method::POST, "/api/sources/1.2.3.4/refetch", None)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    // A domain without a record is fetched (the defaults): nothing to queue.
    let res = c
        .call(Method::POST, "/api/sources/nope.org/refetch", None)
        .await;
    assert_eq!(res.json(), json!({"count": 0}));
}

#[tokio::test]
async fn at_most_500_records_per_space() {
    let c = Ctx::new("settings").await;
    // 499 stored directly (500 requests would be slow), the 500th over the API.
    c.db.conn
        .execute_unprepared(&format!(
            "INSERT INTO sources (space_id, domain, relevance, updated_at) \
             SELECT '{}', 'd' || i || '.example', 'normal', now() \
             FROM generate_series(1, 499) AS i",
            c.f.space.id
        ))
        .await
        .expect("seed sources");
    settings(&c, "last.example", json!({})).await;
    let res = c
        .call(Method::PUT, "/api/sources/over.example", Some(json!({})))
        .await;
    assert_eq!(
        res.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        res.text()
    );
    assert_eq!(res.json()["code"], "too_many_sources");
    // Replacing a stored record is not a new one.
    let v = settings(&c, "last.example", json!({"relevance": "high"})).await;
    assert_eq!(v["relevance"], "high");
    assert_eq!(c.json("/api/sources").await["total"], 500);
}

async fn refused(c: &Ctx, domain: &str, body: Value) -> Value {
    let res = c
        .call(Method::PUT, &format!("/api/sources/{domain}"), Some(body))
        .await;
    assert_eq!(
        res.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        res.text()
    );
    let v = res.json();
    assert_eq!(v["code"], "validation", "{v}");
    v["fields"].clone()
}

#[tokio::test]
async fn invalid_input_is_refused() {
    let c = Ctx::new("settings").await;
    let body = json!({"include": ["article", "p, div", "a:hover"], "exclude": ["nav >"],
        "user_agent": "a\nb", "accept_language": "en;q=7"});
    let fields = refused(&c, "example.com", body).await;
    assert_eq!(
        fields,
        json!({"include[1]": "invalid_selector", "include[2]": "invalid_selector",
            "exclude[0]": "invalid_selector", "user_agent": "invalid",
            "accept_language": "invalid"})
    );
    let fields = refused(&c, "example.com", json!({"include": vec!["p"; 21]})).await;
    assert_eq!(fields, json!({"include": "too_many"}));
    let fields = refused(&c, "example.com", json!({"exclude": ["a".repeat(201)]})).await;
    assert_eq!(fields, json!({"exclude[0]": "too_long"}));
    let fields = refused(&c, "1.2.3.4", json!({})).await;
    assert_eq!(fields, json!({"domain": "invalid"}));
    assert_eq!(c.json("/api/sources").await["total"], 0);
}

/// Manual news of `urls` (no fetch: the hosts do not exist); their ids.
async fn news(c: &Ctx, urls: &[&str]) -> Vec<String> {
    let mut ids = Vec::new();
    for (i, url) in urls.iter().enumerate() {
        let body = json!({"url": url, "title": format!("N{i}")});
        let res = c.call(Method::PUT, "/api/news", Some(body)).await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
        ids.push(res.json()["id"].as_str().expect("id").to_string());
    }
    ids
}

async fn article_status(c: &Ctx, id: &str) -> Value {
    c.json(&format!("/api/news/{id}")).await["article_status"].clone()
}

#[tokio::test]
async fn domain_wide_refetch_takes_the_exact_domain() {
    let c = Ctx::new("settings").await;
    let ids = news(
        &c,
        &[
            "https://example.com/1",
            "https://www.example.com/2",
            "https://news.example.com/3",
            "https://myexample.com/4",
            "https://example.com/5",
            "https://ignored.example/6",
        ],
    )
    .await;
    let res = c
        .call(
            Method::PUT,
            &format!("/api/news/{}/status", ids[4]),
            Some(json!({"status": "ignored"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    settings(&c, "example.com", json!({"exclude": ["nav"]})).await;

    let refetch = |d: &'static str| {
        let c = &c;
        async move {
            let path = format!("/api/sources/{d}/refetch");
            c.call(Method::POST, &path, None).await
        }
    };
    let res = refetch("example.com").await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.json(), json!({"count": 2}));
    for (i, want) in ["pending", "pending", "none", "none", "none", "none"]
        .iter()
        .enumerate()
    {
        assert_eq!(article_status(&c, &ids[i]).await, *want, "news {i}");
    }
    // A parent's `fetch_articles = false` does not reach a subdomain.
    settings(&c, "example.com", json!({"fetch_articles": false})).await;
    assert_eq!(refetch("example.com").await.status, StatusCode::CONFLICT);
    assert_eq!(
        refetch("news.example.com").await.json(),
        json!({"count": 1})
    );
    // An `ignore` source disables fetching too.
    settings(&c, "ignored.example", json!({"relevance": "ignore"})).await;
    for res in [
        refetch("ignored.example").await,
        c.call(Method::POST, &format!("/api/news/{}/refetch", ids[5]), None)
            .await,
    ] {
        assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text());
        assert_eq!(res.json()["code"], "fetch_disabled");
    }
}

#[tokio::test]
async fn entries_stay_in_their_space() {
    let c = Ctx::new("settings").await;
    settings(&c, "example.com", json!({"fetch_articles": false})).await;
    let other = Fixture::new(&c.db.conn, "other").await;
    let call = |method: Method, path: &str, body: Option<Value>| {
        let mut r = req(method, &other.host(), path).session(&other.editor.session);
        if let Some(b) = body {
            r = r.json(b);
        }
        r.send(&c.app)
    };
    let res = call(Method::GET, "/api/sources", None).await;
    assert_eq!(res.json()["total"], 0);
    let res = call(Method::GET, "/api/sources/example.com", None).await;
    assert_eq!(res.json()["configured"], false);
    // The other space's news of the domain are still fetched.
    let body = json!({"url": "https://example.com/x", "title": "X"});
    let res = call(Method::PUT, "/api/news", Some(body)).await;
    let id = res.json()["id"].as_str().expect("id").to_string();
    let res = call(Method::POST, &format!("/api/news/{id}/refetch"), None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let res = call(Method::DELETE, "/api/sources/example.com", None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert_eq!(c.json("/api/sources").await["total"], 1);
}
