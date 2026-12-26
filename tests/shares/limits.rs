//! What a share may not do: outlive its expiry for members (an expired one
//! not purged yet is gone: no get, list, update nor refresh reviving it),
//! exceed 2 MiB of markdown or 50 MiB of images, or reach a blob of the
//! space that is not one of its own images.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::{Ctx, page_path, stub};

#[tokio::test]
async fn an_expired_share_is_gone_for_members_too() {
    let c = Ctx::new("expired").await;
    c.analysis("a", "Text").await;
    let created = c.share("analysis", "a").await;
    let id = created["share"]["id"].as_str().expect("id");
    let path = format!("/api/shares/{id}");
    c.sql("UPDATE shares SET expires_at = now() - interval '1 second'")
        .await;
    for (method, p, body) in [
        (Method::GET, path.clone(), None),
        (
            Method::PUT,
            path.clone(),
            Some(json!({"expires_at": "2999-01-01T00:00:00Z"})),
        ),
        (Method::PUT, path.clone(), Some(json!({"expires_at": null}))),
        (Method::POST, format!("{path}/refresh"), None),
    ] {
        let res = c.call(method.clone(), &p, body).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{method} {p}");
    }
    let list = c.call(Method::GET, "/api/shares", None).await.json();
    assert_eq!(list["total"], 0);
    assert_eq!(list["items"], json!([]));
    // Not revived: still expired, still 404 in public.
    let live =
        c.db.scalar::<i64>(
            "SELECT count(*) AS n FROM shares WHERE expires_at IS NULL OR expires_at > now()",
        )
        .await;
    assert_eq!(live, 0);
    assert_eq!(
        c.public(&page_path(&created)).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_snapshot_over_2_mib_is_refused() {
    let c = Ctx::new("large").await;
    let n = c
        .write(
            Method::PUT,
            "/api/news",
            json!({"url": "https://news.example/l", "title": "L", "article_markdown": "Short"}),
        )
        .await;
    let id = n["id"].as_str().expect("id");
    // Beyond what the API accepts: only a snapshot's own check stops it.
    c.sql(&format!(
        "UPDATE news SET article_markdown = repeat('x', 2 * 1024 * 1024 + 1) WHERE id = '{id}'"
    ))
    .await;
    let res = c
        .call(
            Method::POST,
            "/api/shares",
            Some(json!({"kind": "news", "key": id})),
        )
        .await;
    assert_eq!(
        res.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        res.text()
    );
    assert_eq!(res.json()["fields"]["key"], "too_large");
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) AS n FROM shares").await,
        0
    );
}

#[tokio::test]
async fn images_beyond_50_mib_are_left_out() {
    let c = Ctx::new("bytes").await;
    let article: Vec<String> = (0..11)
        .map(|i| format!("![b{i}]({})", c.stub.url(&format!("/big/{i}"))))
        .collect();
    let n = c
        .write(
            Method::PUT,
            "/api/news",
            json!({"url": "https://news.example/b", "title": "B",
                "article_markdown": article.join("\n\n")}),
        )
        .await;
    let created = c.share("news", n["id"].as_str().expect("id")).await;
    // 10 × 5 MB fit in 50 MiB, the 11th does not.
    let warnings: Vec<&Value> = created["warnings"].as_array().expect("w").iter().collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0]["code"], "too_many_images");
    let md = created["share"]["markdown"].as_str().expect("md");
    assert_eq!(md.matches("](img/").count(), 10, "{md}");
    assert!(md.ends_with("b10"), "{md}");
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) AS n FROM share_images")
            .await,
        10
    );
    const { assert!(stub::BIG * 10 <= analysis::shares::MAX_IMAGE_BYTES) };
}

#[tokio::test]
async fn a_share_reaches_no_other_blob_of_the_space() {
    let c = Ctx::new("blobs").await;
    let n = c
        .write(
            Method::PUT,
            "/api/news",
            json!({"url": "https://news.example/i", "title": "I",
                "article_markdown": format!("![g]({})", c.stub.url("/img.png"))}),
        )
        .await;
    let first = c.share("news", n["id"].as_str().expect("id")).await;
    let md = first["share"]["markdown"].as_str().expect("md");
    let sha = md
        .split("](img/")
        .nth(1)
        .and_then(|r| r.split('.').next())
        .expect("sha");

    // An autolink whose text would be an image of that blob once de-linked.
    c.analysis("a", &format!("<ab:![x](img/{sha}.png)>")).await;
    let other = c.share("analysis", "a").await;
    let md = other["share"]["markdown"].as_str().expect("md");
    assert!(!md.contains("](img/"), "{md}");
    let pdf = format!("{}/pdf", page_path(&other));
    assert_eq!(c.public(&pdf).await.status, StatusCode::OK);
    assert_eq!(c.stub.last_render().assets.len(), 0);

    // Even a snapshot naming it (as if written past the checks) does not get
    // its bytes: the PDF reads only the share's own images.
    let id = other["share"]["id"].as_str().expect("id");
    c.sql(&format!(
        "DELETE FROM share_documents; \
         UPDATE shares SET markdown = '![x](img/{sha}.png)', snapshot_at = now() WHERE id = '{id}'"
    ))
    .await;
    assert_eq!(c.public(&pdf).await.status, StatusCode::OK);
    let r = c.stub.last_render();
    assert_eq!(r.assets.len(), 0);
    assert!(!r.markdown.contains("](img/"), "{}", r.markdown);
    let img = c.public(&format!("{}/img/{sha}", page_path(&other))).await;
    assert_eq!(img.status, StatusCode::NOT_FOUND);
}
