//! Chart and mermaid blocks in snapshots (phase 10): drawn, sanitized and
//! frozen as SVG images of the share (served as `image/svg+xml`, counted with
//! the images), a block that cannot be drawn as text with a warning; the PDF
//! (share and export) gets them as assets.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use analysis::render::mermaid::Mermaid;

use crate::{Ctx, page_path};

const BODY: &str = "Rates:\n\n```chart\nseries: eur\ntitle: EUR\n```\n\n\
                    ```mermaid\nflowchart LR\n  A --> B\n```\n\n\
                    ```chart\nseries: nope\n```\n";

async fn seed(c: &Ctx) {
    c.write(
        Method::PUT,
        "/api/series/eur",
        json!({"name": "EUR", "unit": "CZK"}),
    )
    .await;
    c.write(
        Method::POST,
        "/api/series/eur/points",
        json!({"points": [{"ts": "2026-01-01", "value": 25}, {"ts": "2026-02-01", "value": 24.5}]}),
    )
    .await;
    c.analysis("a", BODY).await;
}

/// The `img/{sha}.svg` destinations of a markdown text.
fn svgs(md: &str) -> Vec<String> {
    md.split("](img/")
        .skip(1)
        .filter_map(|r| r.split(')').next())
        .filter(|d| d.ends_with(".svg"))
        .map(str::to_string)
        .collect()
}

#[tokio::test]
async fn blocks_are_frozen_as_svg_images() {
    let c = Ctx::new("blocks").await;
    seed(&c).await;
    let created = c.share("analysis", "a").await;
    let md = created["share"]["markdown"]
        .as_str()
        .expect("md")
        .to_string();
    let frozen = svgs(&md);
    assert_eq!(frozen.len(), 2, "{md}");
    assert!(md.contains("![Chart](img/"), "{md}");
    assert!(md.contains("![Diagram](img/"), "{md}");
    assert!(
        !md.contains("```chart") && !md.contains("```mermaid"),
        "{md}"
    );
    assert!(
        md.contains("\\[Chart unavailable\\: unknown series \\`nope\\`\\]"),
        "{md}"
    );
    assert_eq!(
        created["warnings"],
        json!([{"code": "render_failed", "value": "Chart: unknown series `nope`"}])
    );
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) AS n FROM share_images")
            .await,
        2
    );

    // Served from the base host as SVG, the CSP of images unchanged.
    for f in &frozen {
        let sha = f.trim_end_matches(".svg");
        let res = c
            .public(&format!("{}/img/{sha}", page_path(&created)))
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text());
        assert_eq!(res.header("content-type"), "image/svg+xml");
        assert!(res.header("content-security-policy").starts_with("sandbox"));
        assert!(
            res.text()
                .starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\"")
        );
        assert!(!res.text().contains("<script"));
    }
    let page = c.public(&page_path(&created)).await.text();
    assert_eq!(page.matches("<img").count(), 2, "{page}");

    // The share's PDF carries them as assets.
    let res = c.public(&format!("{}/pdf", page_path(&created))).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let r = c.stub.last_render();
    let mut keys: Vec<String> = r.assets.entries().map(|(k, _)| k.to_string()).collect();
    keys.sort();
    let mut want: Vec<String> = frozen.iter().map(|f| format!("img/{f}")).collect();
    want.sort();
    assert_eq!(keys, want);
}

#[tokio::test]
async fn the_export_renders_blocks_too() {
    let c = Ctx::new("blocks-export").await;
    seed(&c).await;
    let res = c
        .call(Method::GET, "/api/export/pdf?kind=analysis&key=a", None)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let r = c.stub.last_render();
    assert_eq!(r.assets.len(), 2);
    assert!(r.markdown.contains("Chart unavailable"), "{}", r.markdown);
    assert!(r.assets.entries().all(|(k, _)| k.ends_with(".svg")));
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) AS n FROM blobs").await,
        0
    );
}

#[tokio::test]
async fn a_hand_written_render_path_is_not_an_image() {
    let c = Ctx::new("blocks-fake").await;
    let fake = format!("![x](/api/render/{}.svg)", "a".repeat(64));
    c.analysis("a", &fake).await;
    let created: Value = c.share("analysis", "a").await;
    let md = created["share"]["markdown"].as_str().expect("md");
    assert!(!md.contains("img/"), "{md}");
    assert_eq!(created["warnings"][0]["code"], "image_unavailable");
}

#[tokio::test]
async fn a_block_that_fails_for_a_moment_is_not_frozen() {
    // A renderer that cannot start: a temporary failure, like a busy one.
    let broken = Mermaid::new(
        "/nonexistent/analysis".into(),
        analysis::render::mermaid::Limits::default(),
    );
    let c = Ctx::with_mermaid("blocks-busy", Some(broken)).await;
    c.analysis("a", "```mermaid\nflowchart LR\n  A --> B\n```\n")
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
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        res.text()
    );
    assert_eq!(res.json()["code"], "render_busy");
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) AS n FROM shares").await,
        0
    );
    let res = c
        .call(Method::GET, "/api/export/pdf?kind=analysis&key=a", None)
        .await;
    assert_eq!(
        res.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        res.text()
    );
    assert_eq!(res.json()["code"], "render_busy");

    // A diagram that is wrong for good is frozen as its message.
    let ok = Ctx::new("blocks-perm").await;
    ok.analysis("b", "```mermaid\nnot a diagram\n```\n").await;
    let created = ok.share("analysis", "b").await;
    assert_eq!(created["warnings"][0]["code"], "render_failed");
    let md = created["share"]["markdown"].as_str().expect("md");
    assert!(md.contains("Diagram unavailable"), "{md}");
}
