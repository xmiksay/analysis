//! Source relevance: one space-global value per exact domain, `normal` when
//! nothing is stored.

use axum::http::StatusCode;
use serde_json::json;

use crate::{Ctx, field, keys};

#[tokio::test]
async fn relevance_is_exact_and_space_global() {
    let c = Ctx::new("sources").await;
    let d = c
        .ok("/api/sources/WWW.HN.CZ.", json!({"relevance": "ignore"}))
        .await;
    assert_eq!(
        (&d["domain"], &d["configured"]),
        (&json!("hn.cz"), &json!(true))
    );
    assert_eq!(
        d["fetch_articles"], true,
        "a missing field takes its default"
    );
    c.ok("/api/sources/cz", json!({"relevance": "low"})).await;
    c.ok("/api/sources/zpravy.hn.cz", json!({"relevance": "primary"}))
        .await;

    let at = |domain: &'static str| {
        let c = &c;
        async move { c.json(&format!("/api/sources/{domain}")).await }
    };
    assert_eq!(at("hn.cz").await["relevance"], "ignore");
    assert_eq!(at("zpravy.hn.cz").await["relevance"], "primary");
    // No suffix inheritance: a subdomain or a sibling has the defaults.
    for domain in ["byznys.hn.cz", "seznam.cz", "a.zpravy.hn.cz"] {
        let v = at(domain).await;
        assert_eq!(
            (&v["relevance"], &v["configured"], &v["created_at"]),
            (&json!("normal"), &json!(false), &serde_json::Value::Null),
            "{domain}"
        );
        assert_eq!(v["domain"], domain);
    }

    let all = c.json("/api/sources").await;
    assert_eq!(keys(&all, "domain"), ["cz", "hn.cz", "zpravy.hn.cz"]);
    let page = c.json("/api/sources?limit=1&offset=1").await;
    assert_eq!(
        (page["total"].as_u64(), keys(&page, "domain")),
        (Some(3), vec!["hn.cz".to_string()])
    );
    let low = c.json("/api/sources?relevance=low").await;
    assert_eq!(keys(&low, "domain"), ["cz"]);

    let res = c
        .put("/api/sources/1.2.3.4", json!({"relevance": "low"}))
        .await;
    assert_eq!(field(&res, "domain"), "invalid");
    let res = c.get("/api/sources?limit=500").await;
    assert_eq!(field(&res, "limit"), "out_of_range");
    assert_eq!(
        c.get("/api/sources/1.2.3.4").await.status,
        StatusCode::NOT_FOUND
    );

    assert_eq!(
        c.delete("/api/sources/hn.cz").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        c.delete("/api/sources/hn.cz").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(at("hn.cz").await["configured"], false);
}
