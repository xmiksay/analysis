//! `/s/{token}…` on the base host: the escaped page, its headers and labels,
//! unknown / expired / revoked links, the images' caching, last use, and no
//! answer (nor the SPA) on space hosts nor on unmatched paths under `/s`.

use axum::http::{Method, StatusCode};

use crate::common::request::req;
use crate::{Ctx, page_path};

#[tokio::test]
async fn the_page_is_escaped_and_locked_down() {
    let c = Ctx::new("page").await;
    c.analysis("x", "x").await;
    c.write(
        Method::PUT,
        "/api/analyses/x",
        serde_json::json!({
            "title": "<script>alert(1)</script> & co",
            "summary": "Sum",
            "body": "<img src=x onerror=alert(1)>\n\n[js](javascript:alert(1)) **bold**",
            "relevance": "normal", "impact": "neutral", "confidence": "medium",
        }),
    )
    .await;
    let created = c.share("analysis", "x").await;
    let res = c.public(&page_path(&created)).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.header("content-type"), "text/html; charset=utf-8");
    assert_eq!(res.header("cache-control"), "no-store");
    assert_eq!(res.header("x-robots-tag"), "noindex, nofollow");
    let csp = res.header("content-security-policy");
    assert!(
        csp.contains("default-src 'none'") && csp.contains("frame-ancestors 'none'"),
        "{csp}"
    );
    let html = res.text();
    assert!(!html.contains("<script>alert"), "{html}");
    assert!(!html.contains("<img src=x"), "{html}");
    assert!(!html.contains("javascript:"), "{html}");
    assert!(
        html.contains("&lt;script&gt;alert(1)&lt;/script&gt; &amp; co"),
        "{html}"
    );
    assert!(html.contains("<meta name=\"robots\" content=\"noindex, nofollow\">"));
    assert!(html.contains("<meta property=\"og:title\""));
    assert!(html.contains("<strong>bold</strong>"));
    assert!(html.contains("Download PDF"));

    let cs = req(Method::GET, crate::common::BASE_HOST, &page_path(&created))
        .header("accept-language", "cs-CZ,cs;q=0.9")
        .send(&c.app)
        .await
        .text();
    assert!(
        cs.contains("Stáhnout PDF") && cs.contains("lang=\"cs\""),
        "{cs}"
    );
}

#[tokio::test]
async fn unknown_and_expired_links_are_not_found() {
    let c = Ctx::new("gone").await;
    c.analysis("a", "Text").await;
    let created = c.share("analysis", "a").await;
    let path = page_path(&created);
    let token = created["share"]["token"].as_str().expect("token");
    for p in [
        "/s/short".to_string(),
        format!("/s/{}", "A".repeat(43)),
        format!("{path}/img/{}", "a".repeat(64)),
    ] {
        let res = c.public(&p).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{p}");
    }
    assert!(c.public("/s/short").await.text().contains("Link not found"));
    c.sql(&format!(
        "UPDATE shares SET expires_at = now() - interval '1 minute' WHERE token = '{token}'"
    ))
    .await;
    for p in [path.clone(), format!("{path}/pdf")] {
        assert_eq!(c.public(&p).await.status, StatusCode::NOT_FOUND, "{p}");
    }
    assert_eq!(c.stub.renders(), 0);
}

#[tokio::test]
async fn share_routes_exist_on_the_base_host_only() {
    let c = Ctx::new("hosts").await;
    c.analysis("a", "Text").await;
    let created = c.share("analysis", "a").await;
    let path = page_path(&created);
    for host in [c.f.host(), "elsewhere.test".to_string()] {
        for p in [path.clone(), format!("{path}/pdf")] {
            let res = req(Method::GET, &host, &p)
                .session(&c.f.viewer.session)
                .send(&c.app)
                .await;
            assert_eq!(res.status, StatusCode::NOT_FOUND, "{host}{p}");
            // A JSON 404, never the SPA's index.html.
            assert_eq!(res.json()["code"], "not_found", "{host}{p}");
        }
    }
    let post = req(Method::POST, crate::common::BASE_HOST, &path)
        .send(&c.app)
        .await;
    assert_eq!(post.status, StatusCode::METHOD_NOT_ALLOWED);

    // Unmatched paths under `/s`: a JSON 404 on every host, never the SPA.
    for host in [crate::common::BASE_HOST.to_string(), c.f.host()] {
        for p in ["/s", "/s/", "/s/x/", "/s/x/y/z", &format!("{path}/img/")] {
            let res = req(Method::GET, &host, p).send(&c.app).await;
            assert_eq!(res.status, StatusCode::NOT_FOUND, "{host}{p}");
            assert_eq!(res.json()["code"], "not_found", "{host}{p}");
            assert_eq!(res.header("x-robots-tag"), "noindex, nofollow");
        }
    }
}

#[tokio::test]
async fn no_pdf_link_without_a_pdf_service() {
    let c = Ctx::new("nolink").await;
    c.analysis("a", "Text").await;
    let created = c.share("analysis", "a").await;
    assert!(
        c.public(&page_path(&created))
            .await
            .text()
            .contains("/pdf\"")
    );
    let mut state = crate::common::state(c.db.conn.clone(), crate::common::PUBLIC_URL, None);
    state.storage = Some(c.scratch.storage());
    let app = analysis::app::router(state);
    let html = req(Method::GET, crate::common::BASE_HOST, &page_path(&created))
        .send(&app)
        .await
        .text();
    assert!(html.contains("Analysis a"), "{html}");
    assert!(
        !html.contains("/pdf") && !html.contains("Download PDF"),
        "{html}"
    );
}

#[tokio::test]
async fn images_are_cached_for_good_and_use_is_recorded() {
    let c = Ctx::new("imgs").await;
    let n = c
        .write(
            Method::PUT,
            "/api/news",
            serde_json::json!({"url": "https://news.example/i", "title": "I",
                "article_markdown": format!("![g]({})", c.stub.url("/img.gif"))}),
        )
        .await;
    let created = c.share("news", n["id"].as_str().expect("id")).await;
    let md = created["share"]["markdown"].as_str().expect("md");
    let sha = md
        .split("](img/")
        .nth(1)
        .expect("img")
        .split('.')
        .next()
        .expect("sha");
    let res = c
        .public(&format!("{}/img/{sha}", page_path(&created)))
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.header("content-type"), "image/gif");
    // Browsers only: a shared cache would outlive a revoke.
    assert_eq!(res.header("cache-control"), "private, max-age=86400");
    assert_eq!(res.header("x-content-type-options"), "nosniff");
    // The page shows it at its share-local path.
    let html = c.public(&page_path(&created)).await.text();
    assert!(
        html.contains(&format!("src=\"{}/img/{sha}\"", page_path(&created))),
        "{html}"
    );

    // The page view recorded a use; within a minute it is not moved again.
    let first =
        c.db.scalar::<i64>("SELECT count(*) AS n FROM shares WHERE last_used_at IS NOT NULL")
            .await;
    assert_eq!(first, 1);
    c.sql("UPDATE shares SET last_used_at = '2020-01-01T00:00:00Z'")
        .await;
    c.public(&page_path(&created)).await;
    let moved =
        c.db.scalar::<i64>(
            "SELECT count(*) AS n FROM shares WHERE last_used_at > now() - interval '1 minute'",
        )
        .await;
    assert_eq!(moved, 1);
    c.public(&page_path(&created)).await;
    let id = created["share"]["id"].as_str().expect("id");
    let view = c
        .call(Method::GET, &format!("/api/shares/{id}"), None)
        .await
        .json();
    assert!(view["last_used_at"].is_string());
}
