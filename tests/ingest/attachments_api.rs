//! Attachments in the rest of the API: links and backlinks, the list and
//! search, downloads from a URL (and the egress rule).

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::Ctx;
use crate::attachments::{call, codes, created, upload};

#[tokio::test]
async fn attachments_link_and_are_linked() {
    let c = Ctx::new("att-links").await;
    let app = c.app_stored();
    let a = created(&c, &app, "notes.txt", b"notes").await;
    let id = a["id"].as_str().expect("id");
    let topic = call(
        &c,
        &app,
        Method::PUT,
        "/api/topics/t",
        Some(json!({"title": "T"})),
    )
    .await;
    assert_eq!(topic.status, StatusCode::CREATED);
    let analysis = json!({"title": "A", "relevance": "low", "impact": "mixed",
        "confidence": "low", "topics": ["t"],
        "body": format!("See [the notes](/attachments/{id}) and [gone](/attachments/{}).", uuid::Uuid::nil())});
    let res = call(&c, &app, Method::PUT, "/api/analyses/a", Some(analysis)).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    assert_eq!(
        codes(&res.json()),
        [(
            "link_unknown".to_string(),
            format!("/attachments/{}", uuid::Uuid::nil())
        )]
    );
    let path = format!("/api/attachments/{id}");
    let v = call(&c, &app, Method::GET, &path, None).await.json();
    assert_eq!(
        v["backlinks"],
        json!([{"kind": "analysis", "key": "a", "title": "A"}])
    );
    assert_eq!(v["backlinks_total"], 1);
    // Its description links too.
    let res = call(
        &c,
        &app,
        Method::PUT,
        &path,
        Some(json!({"description": "[a](/analyses/a)"})),
    )
    .await;
    assert!(codes(&res.json()).is_empty());
    let analysis = call(&c, &app, Method::GET, "/api/analyses/a", None)
        .await
        .json();
    assert_eq!(
        analysis["backlinks"],
        json!([{"kind": "attachment", "key": id, "title": "notes.txt"}])
    );
    call(&c, &app, Method::DELETE, &path, None).await;
    let analysis = call(&c, &app, Method::GET, "/api/analyses/a", None)
        .await
        .json();
    assert_eq!(analysis["backlinks_total"], 0);
}

#[tokio::test]
async fn attachments_are_listed_and_searched() {
    let c = Ctx::new("att-search").await;
    let app = c.app_stored();
    call(
        &c,
        &app,
        Method::PUT,
        "/api/tags/x",
        Some(json!({"name": "X"})),
    )
    .await;
    call(
        &c,
        &app,
        Method::PUT,
        "/api/topics/t",
        Some(json!({"title": "T"})),
    )
    .await;
    let parts = [
        ("title", "Zadluženost obcí"),
        ("description", "Tabulka dluhů"),
        ("tags", "x"),
    ];
    let res = upload(&c, &app, "dluh.txt", b"data", &parts).await;
    let id = res.json()["id"].as_str().expect("id").to_string();
    created(&c, &app, "pic.png", crate::media_pages::PNG).await;

    let list = call(&c, &app, Method::GET, "/api/attachments", None)
        .await
        .json();
    assert_eq!(list["total"], 2);
    assert!(list["items"][0].get("description").is_none());
    for (query, want) in [
        ("content_type=image/", "pic.png"),
        ("tag=x", "Zadluženost obcí"),
        ("q=zadluzenost", "Zadluženost obcí"),
    ] {
        let l = call(
            &c,
            &app,
            Method::GET,
            &format!("/api/attachments?{query}"),
            None,
        )
        .await
        .json();
        assert_eq!(l["total"], 1, "{query}: {l}");
        assert_eq!(l["items"][0]["title"], want, "{query}");
    }
    let res = call(&c, &app, Method::GET, "/api/attachments?tag=nope", None).await;
    assert_eq!(res.json()["fields"]["tag"], "unknown");

    let hits = call(&c, &app, Method::GET, "/api/search?q=dluhu", None)
        .await
        .json();
    assert_eq!(hits["total"], 1, "{hits}");
    assert_eq!(hits["items"][0]["kind"], "attachment");
    assert_eq!(hits["items"][0]["key"], id);
    assert!(
        hits["items"][0]["snippet"]
            .as_str()
            .expect("snippet")
            .contains("<b>")
    );
    for filtered in ["kind=attachment&tag=x", "kind=attachment"] {
        let h = call(
            &c,
            &app,
            Method::GET,
            &format!("/api/search?q=dluhu&{filtered}"),
            None,
        )
        .await
        .json();
        assert_eq!(h["total"], 1, "{filtered}");
    }
    for excluded in ["status=new", "topic=t", "kind=news"] {
        let h = call(
            &c,
            &app,
            Method::GET,
            &format!("/api/search?q=dluhu&{excluded}"),
            None,
        )
        .await
        .json();
        assert_eq!(h["total"], 0, "{excluded}");
    }
}

#[tokio::test]
async fn files_are_downloaded_from_a_url() {
    let c = Ctx::new("att-url").await;
    let app = c.app_stored();
    let url = format!("{}/files/report.pdf", c.srv.local);
    let from = |body: Value| {
        call(
            &c,
            &app,
            Method::POST,
            "/api/attachments/from-url",
            Some(body),
        )
    };
    let res = from(json!({"url": url, "tags": []})).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let a = res.json();
    assert_eq!(a["source"], "url");
    assert_eq!(a["origin_url"], url);
    assert_eq!(
        (a["filename"].as_str(), a["title"].as_str()),
        (Some("report.pdf"), Some("report.pdf"))
    );
    assert_eq!(a["content_type"], "application/pdf");
    assert_eq!(a["extract_status"], "ok");
    let copy = from(json!({"url": format!("{}/files/copy", c.srv.local), "title": "C"})).await;
    assert_eq!(copy.status, StatusCode::OK);
    assert_eq!(copy.json()["id"], a["id"]);
    // An HTML page: its relative links resolve against the URL.
    let page = from(json!({"url": format!("{}/files/docs/page", c.srv.local)})).await;
    assert_eq!(page.status, StatusCode::CREATED, "{}", page.text());
    let page = page.json();
    assert_eq!(page["content_type"], "text/html; charset=utf-8");
    let other = format!("[other]({}/files/other)", c.srv.local);
    assert!(
        page["markdown"]
            .as_str()
            .is_some_and(|m| m.contains(&other)),
        "{page}"
    );
    // Behind a redirect: against the URL answered; `origin_url` the one asked.
    let moved = format!("{}/files/moved", c.srv.local);
    let page = from(json!({"url": moved})).await.json();
    assert_eq!(page["origin_url"], moved);
    let other = format!("[other]({}/files/deep/other)", c.srv.local);
    let md = page["markdown"].as_str().unwrap_or_default();
    assert!(md.contains(&other), "{page}");
    // No HTML start: the server's `text/html` tells it from text.
    let page = from(json!({"url": format!("{}/files/fragment", c.srv.local)})).await;
    assert_eq!(page.status, StatusCode::CREATED, "{}", page.text());
    let page = page.json();
    assert_eq!(page["content_type"], "text/html; charset=utf-8");
    let link = format!("[fragment]({}/files/x)", c.srv.local);
    let md = page["markdown"].as_str().unwrap_or_default();
    assert!(md.contains(&link), "{page}");
    // A failed extraction is refused with its reason.
    let bad = from(json!({"url": format!("{}/files/corrupt.pdf", c.srv.local)})).await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad.json()["fields"]["file"], "not a readable PDF");
    for (url, field) in [
        (format!("{}/files/huge.pdf", c.srv.local), "too_large"),
        ("ftp://x.cz/a".to_string(), "invalid"),
    ] {
        let res = from(json!({"url": url})).await;
        assert_eq!(res.json()["fields"]["url"], field, "{url}");
    }
    let res = from(json!({"url": format!("{}/missing", c.srv.local)})).await;
    assert_eq!(res.status, StatusCode::BAD_GATEWAY);
    assert_eq!(res.json()["code"], "download_failed");
    let res = from(json!({"url": url, "nope": 1})).await;
    assert_eq!(res.json()["fields"]["nope"], "unknown");

    // The egress rule as in production: a loopback address is refused.
    let mut state = crate::common::state(c.db.conn.clone(), crate::common::PUBLIC_URL, None);
    state.allow_private_endpoints = false;
    state.fetcher = analysis::ingest::Fetcher::new(false).expect("fetcher");
    state.storage = Some(c.storage.clone());
    let strict = analysis::app::router(state);
    let res = call(
        &c,
        &strict,
        Method::POST,
        "/api/attachments/from-url",
        Some(json!({"url": format!("{}/files/report.pdf", c.srv.base)})),
    )
    .await;
    assert_eq!(res.json()["fields"]["url"], "not_allowed", "{}", res.text());
}
