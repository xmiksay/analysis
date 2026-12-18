//! Fetched articles that are PDFs (by their signature): stored as
//! attachments (deduplicated), the article `pending` until the extraction
//! ends, then its markdown; the PDF cap (50 MiB) apart from HTML's (5 MiB);
//! refetch and delete while one is awaited.

use axum::http::{Method, StatusCode};
use serde_json::Value;

use crate::Ctx;
use crate::attachments::call;
use crate::attachments_pdf::extract_all;
use crate::media_store::count;

async fn pdf_feed(c: &Ctx) {
    let feed = c.feed("/pdfs").await;
    c.poll(&feed).await;
    c.fetch_articles_stored().await;
}

async fn attachment(c: &Ctx, n: &Value) -> Value {
    let id = n["article_attachment"].as_str().expect("an attachment");
    c.json(&format!("/api/attachments/{id}")).await
}

#[tokio::test]
async fn pdf_articles_become_attachments() {
    let c = Ctx::new("pdf-art").await;
    pdf_feed(&c).await;
    let report = c.news_titled("Report").await;
    assert_eq!(report["article_status"], "pending");
    assert_eq!(report["article_source"], "pdf");
    let copy = c.news_titled("Copy").await;
    assert_eq!(copy["article_attachment"], report["article_attachment"]);
    let a = attachment(&c, &report).await;
    assert_eq!(a["source"], "fetch");
    // The two fetches run concurrently: either stores the bytes first.
    assert!(
        a["origin_url"] == report["url"] || a["origin_url"] == copy["url"],
        "{a}"
    );
    assert_eq!(a["created_by"]["label"], "article fetcher");
    // A PDF may be larger than an HTML page, up to its own cap.
    let big = c.news_titled("Big").await;
    assert_eq!(big["article_status"], "pending");
    let huge = c.news_titled("Huge").await;
    assert_eq!(huge["article_error"], "response larger than 50 MiB");
    let page = c.news_titled("Large page").await;
    assert_eq!(page["article_error"], "response larger than 5 MiB");
    assert_eq!(count(&c, "SELECT count(*) FROM attachments").await, 2);
    // Awaiting the extraction, they are not fetched again.
    c.expire_leases().await;
    assert_eq!(c.fetch_articles_stored().await, 0);

    assert_eq!(extract_all(&c).await, 2);
    for title in ["Report", "Copy"] {
        let n = c.news_titled(title).await;
        assert_eq!(n["article_status"], "ok", "{title}");
        let md = n["article_markdown"].as_str().expect("markdown");
        assert!(md.contains("Quarterly report"), "{md}");
        assert_eq!(n["article_source"], "pdf");
    }
    let big = c.news_titled("Big").await;
    assert_eq!(big["article_status"], "failed");
    assert_eq!(big["article_error"], "not a readable PDF");
    // The article's text is searched as any article.
    let hits = c.json("/api/search?q=twelve&kind=news").await;
    assert_eq!(hits["total"], 2, "{hits}");
}

#[tokio::test]
async fn refetching_takes_an_extracted_pdf_at_once() {
    let c = Ctx::new("pdf-refetch").await;
    pdf_feed(&c).await;
    extract_all(&c).await;
    let report = c.news_titled("Report").await;
    let id = report["id"].as_str().expect("id");
    let res = c
        .call(Method::POST, &format!("/api/news/{id}/refetch"), None)
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let pending = res.json();
    assert_eq!(pending["article_status"], "pending");
    assert!(pending["article_attachment"].is_null());
    c.fetch_articles_stored().await;
    let n = c.json(&format!("/api/news/{id}")).await;
    assert_eq!(n["article_status"], "ok");
    assert_eq!(n["article_attachment"], report["article_attachment"]);
    assert_eq!(n["article_markdown"], report["article_markdown"]);
}

#[tokio::test]
async fn deleting_an_awaited_attachment_fails_its_articles() {
    let c = Ctx::new("pdf-del").await;
    pdf_feed(&c).await;
    let report = c.news_titled("Report").await;
    let att = report["article_attachment"].as_str().expect("attachment");
    let app = c.app_stored();
    let res = call(
        &c,
        &app,
        Method::DELETE,
        &format!("/api/attachments/{att}"),
        None,
    )
    .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    for title in ["Report", "Copy"] {
        let n = c.news_titled(title).await;
        assert_eq!(n["article_status"], "failed", "{title}");
        assert_eq!(n["article_error"], "attachment deleted");
        assert!(n["article_attachment"].is_null());
    }
}
