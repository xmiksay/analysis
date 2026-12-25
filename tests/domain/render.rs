//! `POST /api/render`: charts of the space's series and mermaid diagrams as
//! sanitized SVG, error boxes (never an error status), the cache; the
//! default CSP.

use axum::http::{Method, StatusCode};
use serde_json::json;

use crate::Ctx;
use crate::common::TestResponse;
use crate::common::request::req;

async fn render(c: &Ctx, kind: &str, source: &str) -> TestResponse {
    render_body(c, json!({"kind": kind, "source": source})).await
}

async fn render_body(c: &Ctx, body: serde_json::Value) -> TestResponse {
    let res = req(Method::POST, &c.f.host(), "/api/render")
        .session(&c.f.viewer.session)
        .json(body)
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.header("content-type"), "image/svg+xml");
    assert_eq!(res.header("cache-control"), "no-store");
    assert!(
        res.text()
            .starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""),
        "{}",
        res.text()
    );
    res
}

#[tokio::test]
async fn charts_draw_the_space_series() {
    let c = Ctx::new("render-chart").await;
    for (slug, unit) in [
        ("buy", "CZK"),
        ("sell", "CZK"),
        ("cpi", "%"),
        ("gdp", "USD"),
    ] {
        c.ok(
            &format!("/api/series/{slug}"),
            json!({"name": slug.to_uppercase(), "unit": unit}),
        )
        .await;
    }
    let pts: Vec<_> = (1..=20)
        .map(|d| json!({"ts": format!("2026-01-{d:02}"), "value": d}))
        .collect();
    for slug in ["buy", "sell", "cpi"] {
        let res = c
            .call(
                Method::POST,
                &format!("/api/series/{slug}/points"),
                Some(json!({"points": pts})),
            )
            .await;
        assert_eq!(res.status, StatusCode::OK);
    }
    let src = "series: buy, sell, cpi\nfrom: 2026-01-01\nto: 2026-01-31\ntitle: Rates <&>\n";
    let res = render(&c, "chart", src).await;
    assert_eq!(res.header("x-render-status"), "ok");
    let svg = res.text();
    assert!(svg.contains(">Rates &lt;&amp;&gt;</text>"), "{svg}");
    for l in ["BUY (CZK)", "SELL (CZK)", "CPI (%)"] {
        assert!(svg.contains(l), "{l}: {svg}");
    }
    assert_eq!(svg.matches("<path d=\"M").count(), 3);
    assert!(svg.contains("viewBox=\"0 0 800 400\""), "{svg}");

    // The narrow drawing for phones: half as wide, larger labels; cached
    // apart from the wide one (the same source answers both).
    let body = json!({"kind": "chart", "source": src, "layout": "narrow"});
    let narrow = render_body(&c, body).await.text();
    assert!(narrow.contains("viewBox=\"0 0 400 340\""), "{narrow}");
    assert!(narrow.contains("font-size=\"14\""), "{narrow}");
    assert_eq!(narrow.matches("<path d=\"M").count(), 3);
    let body = json!({"kind": "chart", "source": src, "layout": "wide"});
    assert_eq!(render_body(&c, body).await.text(), svg);

    // Errors are boxes, not statuses.
    for (source, msg) in [
        ("series: nope", "unknown series `nope`"),
        ("series: buy, cpi, gdp", "at most 2 units per chart"),
        ("colour: red", "unknown key"),
        ("series: buy\nfrom: soon", "invalid from"),
    ] {
        let res = render(&c, "chart", source).await;
        assert_eq!(res.header("x-render-status"), "error", "{source}");
        assert!(res.text().contains(msg), "{source}: {}", res.text());
    }
    let big = format!("series: buy\n{}", "#".repeat(70 * 1024));
    assert!(
        render(&c, "chart", &big)
            .await
            .text()
            .contains("over 64 KiB")
    );

    // Charts are cached per space and source, until a series of the space
    // is written: new points show at once.
    let one = "series: gdp";
    assert!(render(&c, "chart", one).await.text().contains("No data"));
    let res = c
        .call(
            Method::POST,
            "/api/series/gdp/points",
            Some(json!({"points": [{"ts": "2026-01-01", "value": 1}]})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(
        !render(&c, "chart", one).await.text().contains("No data"),
        "redrawn after the write"
    );
    let res = c
        .call(
            Method::DELETE,
            "/api/series/gdp/points?from=2000-01-01",
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert!(
        render(&c, "chart", one).await.text().contains("No data"),
        "redrawn after the delete"
    );
    c.ok("/api/series/gdp", json!({"name": "Gross"})).await;
    assert!(render(&c, "chart", one).await.text().contains("Gross"));
    // Another space's series of the same slug is not drawn from the cache.
    let other = crate::common::seed::Fixture::new(&c.db.conn, "render-other").await;
    let res = req(Method::POST, &other.host(), "/api/render")
        .session(&other.viewer.session)
        .json(json!({"kind": "chart", "source": one}))
        .send(&c.app)
        .await;
    assert!(
        res.text().contains("unknown series `gdp`"),
        "{}",
        res.text()
    );
}

#[tokio::test]
async fn diagrams_are_sanitized() {
    let c = Ctx::new("render-mermaid").await;
    let src = "flowchart LR\n  A[\"<img src=x onerror=alert(1)>\"] --> B\n  click B \"javascript:alert(1)\"\n  click A \"https://example.com/a\"\n";
    let res = render(&c, "mermaid", src).await;
    assert_eq!(res.header("x-render-status"), "ok");
    let svg = res.text();
    assert!(!svg.contains("javascript:"), "{svg}");
    assert!(!svg.contains("<img"), "{svg}");
    assert!(!svg.contains("onclick"), "{svg}");
    assert!(svg.contains("<marker"), "{svg}");
    let res = render(&c, "mermaid", "not a diagram").await;
    assert_eq!(res.header("x-render-status"), "error");
    assert!(
        res.text().contains("Diagram: diagram error"),
        "{}",
        res.text()
    );
    // A bad body is a 400, an unknown field a 422; anonymous callers a 401.
    let bad = req(Method::POST, &c.f.host(), "/api/render")
        .session(&c.f.viewer.session)
        .json(json!({"kind": "plot", "source": ""}))
        .send(&c.app)
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    let anon = req(Method::POST, &c.f.host(), "/api/render")
        .json(json!({"kind": "mermaid", "source": "pie"}))
        .send(&c.app)
        .await;
    assert_eq!(anon.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_spa_gets_the_strict_policy() {
    let c = Ctx::new("render-csp").await;
    for path in ["/", "/topics/x", "/api/series"] {
        let res = req(Method::GET, &c.f.host(), path)
            .session(&c.f.viewer.session)
            .send(&c.app)
            .await;
        let csp = res.header("content-security-policy");
        for d in [
            "script-src 'self'",
            "object-src 'none'",
            "base-uri 'self'",
            "frame-ancestors 'none'",
            "img-src 'self' data:",
        ] {
            assert!(csp.contains(d), "{path}: {csp}");
        }
    }
}
