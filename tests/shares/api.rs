//! `/api/shares…`: snapshots (record links as text, images frozen or left
//! out with warnings), list, refresh, expiry, revoke, the cap, the GC and
//! the cleanup, space isolation.

use analysis::attachments::service::save::{self, NewFile};
use analysis::domain::kinds::AttachmentSource;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::request::req;
use crate::common::seed::Fixture;
use crate::stub::PNG;
use crate::{Ctx, page_path};

/// A news item whose article has a reachable image and one nobody serves;
/// `(id, article markdown with /api/media paths)`.
async fn news_with_images(c: &Ctx) -> (String, String) {
    let article = format!(
        "Story ![pic]({}) ![dead](http://127.0.0.1:1/x.png)",
        c.stub.url("/img.png")
    );
    let n = c
        .write(
            Method::PUT,
            "/api/news",
            json!({"url": "https://news.example/a", "title": "A <story>", "article_markdown": article}),
        )
        .await;
    let md = n["article_markdown"].as_str().expect("article").to_string();
    assert_eq!(md.matches("/api/media/").count(), 2, "{md}");
    (n["id"].as_str().expect("id").to_string(), md)
}

fn codes(created: &Value) -> Vec<String> {
    let mut c: Vec<String> = created["warnings"]
        .as_array()
        .expect("warnings")
        .iter()
        .map(|w| w["code"].as_str().unwrap_or_default().to_string())
        .collect();
    c.sort();
    c
}

#[tokio::test]
async fn a_snapshot_freezes_images_and_unlinks_records() {
    let c = Ctx::new("snap").await;
    let (news, article) = news_with_images(&c).await;
    let body = format!(
        "See [the news](/news/{news}), [web](https://example.com/x) and [a page](/topics/t/review).\n\n\
         {article}\n\n![ext](https://example.com/a.png)"
    );
    c.analysis("a", &body).await;
    let created = c.share("analysis", "a").await;
    let s = &created["share"];
    assert_eq!(
        codes(&created),
        ["image_external", "image_unavailable"],
        "{created}"
    );
    let md = s["markdown"].as_str().expect("markdown");
    assert!(
        md.contains("See the news, [web](https://example.com/x) and a page."),
        "{md}"
    );
    assert!(
        !md.contains("/api/media/") && !md.contains("/news/"),
        "{md}"
    );
    assert_eq!(md.matches("](img/").count(), 1, "{md}");
    assert!(md.contains("dead") && md.contains("ext"), "{md}");
    let token = s["token"].as_str().expect("token");
    assert_eq!(token.len(), 43);
    assert_eq!(s["url"], format!("http://analysis.test/s/{token}"));
    assert_eq!(s["kind"], "analysis");
    assert_eq!(s["key"], "a");
    assert_eq!(s["origin_path"], "/analyses/a");
    assert_eq!(s["title"], "Analysis a");
    assert_eq!(s["expires_at"], Value::Null);
    assert_eq!(s["created_by"]["user_id"], c.f.viewer.user.id.to_string());
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) AS n FROM share_images")
            .await,
        1
    );

    // The frozen image is served on the base host from the storage.
    let sha = md
        .split("](img/")
        .nth(1)
        .expect("img")
        .split('.')
        .next()
        .expect("sha");
    let img = c
        .public(&format!("{}/img/{sha}", page_path(&created)))
        .await;
    assert_eq!(img.status, StatusCode::OK);
    assert_eq!(img.body, PNG);

    // Listed, also by its record.
    let id = s["id"].as_str().expect("id");
    let list = c.call(Method::GET, "/api/shares", None).await.json();
    assert_eq!(list["total"], 1);
    assert_eq!(list["items"][0]["id"], id);
    assert!(list["items"][0].get("markdown").is_none());
    let by = c
        .call(Method::GET, "/api/shares?kind=analysis&key=a", None)
        .await
        .json();
    assert_eq!(by["total"], 1);
    let none = c
        .call(Method::GET, "/api/shares?kind=analysis&key=b", None)
        .await
        .json();
    assert_eq!(none["total"], 0);
    let bad = c.call(Method::GET, "/api/shares?key=a", None).await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn every_kind_can_be_shared() {
    let c = Ctx::new("kinds").await;
    let (news, _) = news_with_images(&c).await;
    c.write(Method::PUT, "/api/topics/t", json!({"title": "Topic T"}))
        .await;
    c.write(
        Method::PUT,
        "/api/topics/t/overview/p",
        json!({"title": "Page P", "summary": "S", "body": "Page body"}),
    )
    .await;
    c.write(
        Method::PUT,
        "/api/topics/t/review",
        json!({"summary": "S", "body": "Review body"}),
    )
    .await;
    let n = c.share("news", &news.to_uppercase()).await;
    assert_eq!(n["share"]["key"], news.as_str());
    assert_eq!(n["share"]["title"], "A <story>");
    assert_eq!(n["share"]["source_url"], "https://news.example/a");
    let p = c.share("overview_page", "t/p").await;
    assert_eq!(p["share"]["title"], "Page P");
    assert_eq!(p["share"]["origin_path"], "/topics/t/overview/p");
    assert!(
        p["share"]["markdown"]
            .as_str()
            .expect("md")
            .contains("Page body")
    );
    let r = c.share("review", "t").await;
    assert_eq!(r["share"]["title"], "Topic T");
    assert_eq!(r["share"]["origin_path"], "/topics/t/review");

    for (kind, key) in [
        ("analysis", "nope"),
        ("news", "not-a-uuid"),
        ("overview_page", "t"),
        ("review", "missing"),
    ] {
        let res = c
            .call(
                Method::POST,
                "/api/shares",
                Some(json!({"kind": kind, "key": key})),
            )
            .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{kind} {key}");
        assert_eq!(res.json()["fields"]["key"], "unknown");
    }
}

#[tokio::test]
async fn a_figure_is_frozen_from_its_blob() {
    let c = Ctx::new("figs").await;
    let storage = c.scratch.storage();
    let space = c.f.space.id;
    let file = NewFile {
        bytes: "notes".into(),
        filename: "n.txt".into(),
        source: AttachmentSource::Upload,
        origin_url: None,
        base: None,
        served_html: false,
        title: None,
        description: None,
        tags: Vec::new(),
        creator: save::fetcher(),
    };
    let target = save::Target {
        db: &c.db.conn,
        storage: &storage,
        temp_dir: &c.scratch.0,
        space_id: space,
    };
    let (a, _, _) = save::save(target, file).await.expect("attachment");
    let sha = analysis::blobs::service::put(&c.db.conn, &storage, space, PNG.into(), "image/png")
        .await
        .expect("blob");
    c.sql(&format!(
        "INSERT INTO attachment_figures (space_id, attachment_id, sha256) VALUES ('{space}', '{}', '{sha}')",
        a.id
    ))
    .await;
    let body = format!(
        "![fig](/api/attachments/{}/figures/{sha}) ![none](/api/attachments/{}/figures/{})",
        a.id,
        a.id,
        "c".repeat(64)
    );
    c.analysis("a", &body).await;
    let created = c.share("analysis", "a").await;
    assert_eq!(codes(&created), ["image_unavailable"]);
    let md = created["share"]["markdown"].as_str().expect("md");
    assert_eq!(md, format!("Summary.\n\n![fig](img/{sha}.png) none"));
}

#[tokio::test]
async fn refresh_takes_a_new_snapshot_under_the_same_token() {
    let c = Ctx::new("refresh").await;
    c.analysis("a", "First").await;
    let created = c.share("analysis", "a").await;
    let id = created["share"]["id"].as_str().expect("id").to_string();
    let token = created["share"]["token"].clone();
    c.analysis("a", "Second [x](/analyses/a)").await;
    // The snapshot is frozen meanwhile.
    let get = c
        .call(Method::GET, &format!("/api/shares/{id}"), None)
        .await
        .json();
    assert!(get["markdown"].as_str().expect("md").contains("First"));
    let res = c
        .call(Method::POST, &format!("/api/shares/{id}/refresh"), None)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let r = res.json();
    assert_eq!(r["share"]["token"], token);
    assert_eq!(r["warnings"], json!([]));
    let md = r["share"]["markdown"].as_str().expect("md");
    assert!(md.contains("Second x") && !md.contains("First"), "{md}");
    assert!(r["share"]["snapshot_at"].as_str() > created["share"]["snapshot_at"].as_str());

    // The record deleted: the share stays, a refresh cannot.
    let del = req(Method::DELETE, &c.f.host(), "/api/analyses/a")
        .session(&c.f.editor.session)
        .send(&c.app)
        .await;
    assert_eq!(del.status, StatusCode::NO_CONTENT);
    let res = c
        .call(Method::POST, &format!("/api/shares/{id}/refresh"), None)
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.json()["code"], "origin_gone");
    assert_eq!(c.public(&page_path(&created)).await.status, StatusCode::OK);
}

#[tokio::test]
async fn expiry_is_set_changed_cleared_and_purged() {
    let c = Ctx::new("expiry").await;
    c.analysis("a", "Text").await;
    let past = c
        .call(
            Method::POST,
            "/api/shares",
            Some(json!({"kind": "analysis", "key": "a", "expires_at": "2020-01-01T00:00:00Z"})),
        )
        .await;
    assert_eq!(past.json()["fields"]["expires_at"], "in_past");
    let created = c.share("analysis", "a").await;
    let path = format!(
        "/api/shares/{}",
        created["share"]["id"].as_str().expect("id")
    );
    let put = |body: Value| c.call(Method::PUT, &path, Some(body));
    let res = put(json!({"expires_at": "2999-01-01T00:00:00Z"})).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.json()["expires_at"], "2999-01-01T00:00:00Z");
    // Omitted: kept.
    assert_eq!(
        put(json!({})).await.json()["expires_at"],
        "2999-01-01T00:00:00Z"
    );
    let res = put(json!({"expires_at": "2001-01-01T00:00:00Z"})).await;
    assert_eq!(res.json()["fields"]["expires_at"], "in_past");
    assert_eq!(
        put(json!({"expires_at": null})).await.json()["expires_at"],
        Value::Null
    );
    let res = put(json!({"token": "x"})).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Expired: 404 in public, then purged by the cleanup.
    c.sql("UPDATE shares SET expires_at = now() - interval '1 second'")
        .await;
    assert_eq!(
        c.public(&page_path(&created)).await.status,
        StatusCode::NOT_FOUND
    );
    let purged = analysis::cleanup::purge(&c.db.conn).await.expect("purge");
    assert_eq!(purged.shares, 1);
    assert_eq!(
        c.call(Method::GET, &path, None).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn revoke_is_immediate_and_the_gc_then_collects_the_images() {
    let c = Ctx::new("revoke").await;
    let (_, article) = news_with_images(&c).await;
    c.analysis("a", &article).await;
    let created = c.share("analysis", "a").await;
    let path = format!(
        "/api/shares/{}",
        created["share"]["id"].as_str().expect("id")
    );
    let storage = c.scratch.storage();
    // Old enough for the GC, but referenced by the share: kept.
    c.sql("UPDATE blobs SET created_at = now() - interval '2 days'")
        .await;
    let gc = analysis::blobs::gc::collect(&c.db.conn, &storage, false)
        .await
        .expect("gc");
    assert_eq!(gc.rows, 0);
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) AS n FROM blobs").await,
        1
    );

    let res = c.call(Method::DELETE, &path, None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    assert_eq!(
        c.public(&page_path(&created)).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.call(Method::DELETE, &path, None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) AS n FROM share_images")
            .await,
        0
    );
    let gc = analysis::blobs::gc::collect(&c.db.conn, &storage, false)
        .await
        .expect("gc");
    assert_eq!(gc.rows, 1);
}

#[tokio::test]
async fn a_space_has_at_most_1000_shares() {
    let c = Ctx::new("cap").await;
    c.analysis("a", "Text").await;
    c.sql(&format!(
        "INSERT INTO shares (id, space_id, token, kind, origin, title, markdown, created_by_label) \
         SELECT gen_random_uuid(), '{}', rpad(md5(i::text), 43, 'x'), 'analysis', 'a', 'A', '', 'x' \
         FROM generate_series(1, 1000) i",
        c.f.space.id
    ))
    .await;
    let res = c
        .call(
            Method::POST,
            "/api/shares",
            Some(json!({"kind": "analysis", "key": "a"})),
        )
        .await;
    assert_eq!(
        res.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        res.text()
    );
    assert_eq!(res.json()["code"], "too_many_shares");
    // An expired share the purge has not deleted yet makes room: deleted.
    c.sql("UPDATE shares SET expires_at = now() - interval '1 second' WHERE id = (SELECT min(id::text)::uuid FROM shares)")
        .await;
    let res = c
        .call(
            Method::POST,
            "/api/shares",
            Some(json!({"kind": "analysis", "key": "a"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) AS n FROM shares").await,
        1000
    );
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) AS n FROM shares WHERE expires_at <= now()")
            .await,
        0
    );
}

#[tokio::test]
async fn shares_are_scoped_to_their_space() {
    let c = Ctx::new("iso").await;
    c.analysis("a", "Text").await;
    let created = c.share("analysis", "a").await;
    let id = created["share"]["id"].as_str().expect("id");
    let other = Fixture::new(&c.db.conn, "other").await;
    for (method, path) in [
        (Method::GET, format!("/api/shares/{id}")),
        (Method::DELETE, format!("/api/shares/{id}")),
        (Method::POST, format!("/api/shares/{id}/refresh")),
    ] {
        let res = req(method.clone(), &other.host(), &path)
            .session(&other.owner.session)
            .send(&c.app)
            .await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{method} {path}");
    }
    let list = req(Method::GET, &other.host(), "/api/shares")
        .session(&other.owner.session)
        .send(&c.app)
        .await
        .json();
    assert_eq!(list["total"], 0);
    // The other space has no analysis `a`.
    let res = req(Method::POST, &other.host(), "/api/shares")
        .session(&other.owner.session)
        .json(json!({"kind": "analysis", "key": "a"}))
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
}
