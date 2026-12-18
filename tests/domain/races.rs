//! Concurrent writers: the row locks and unique keys keep the status rules and
//! the links consistent, and a lost race is a 4xx, never a 500.

use axum::http::StatusCode;
use serde_json::json;

use crate::{Ctx, field};

const ROUNDS: usize = 8;

fn analysis_body(topics: &[&str], news: &[&str]) -> serde_json::Value {
    json!({"title": "A", "body": "B", "relevance": "low", "impact": "mixed",
           "confidence": "low", "topics": topics, "news": news})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ignoring_or_triaging_news_never_undoes_analyzed() {
    let c = Ctx::new("race-news").await;
    c.topic("t", None).await;
    for i in 0..ROUNDS {
        let id = c.news(&format!("https://x.cz/{i}"), "N").await;
        let (status, topics, analysis) = (
            format!("/api/news/{id}/status"),
            format!("/api/news/{id}/topics"),
            format!("/api/analyses/a{i}"),
        );
        let (ignore, triage, link) = tokio::join!(
            c.put(&status, json!({"status": "ignored"})),
            c.put(&topics, json!({"topics": ["t"]})),
            c.put(&analysis, analysis_body(&["t"], &[&id])),
        );
        assert_eq!(link.status, StatusCode::CREATED, "{}", link.text());
        assert_eq!(triage.status, StatusCode::OK, "{}", triage.text());
        match ignore.status {
            StatusCode::OK => {}
            StatusCode::CONFLICT => assert_eq!(ignore.json()["code"], "news_analyzed"),
            other => panic!("ignore: {other} {}", ignore.text()),
        }
        let n = c.json(&format!("/api/news/{id}")).await;
        assert_eq!(n["status"], "analyzed", "round {i}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deleting_a_topic_races_its_referencing_writers_cleanly() {
    let c = Ctx::new("race-topic").await;
    c.topic("keep", None).await;
    for i in 0..ROUNDS {
        let slug = format!("t{i}");
        c.topic(&slug, None).await;
        let news = c.news(&format!("https://x.cz/{i}"), "N").await;
        let paths = [
            format!("/api/topics/{slug}"),
            format!("/api/analyses/a{i}"),
            format!("/api/topics/{slug}/overview/p"),
            format!("/api/news/{news}/topics"),
            format!("/api/topics/{slug}/overview/q"),
        ];
        let q = c.put(&paths[4], json!({"title": "Q", "body": "B"})).await;
        assert_eq!(q.status, StatusCode::CREATED, "{}", q.text());
        let (delete, analysis, page, triage, read) = tokio::join!(
            c.delete(&paths[0]),
            c.put(&paths[1], analysis_body(&["keep", &slug], &[])),
            c.put(&paths[2], json!({"title": "P", "body": "B"})),
            c.put(&paths[3], json!({"topics": [&slug]})),
            c.get(&paths[4]),
        );
        assert_eq!(delete.status, StatusCode::NO_CONTENT, "{}", delete.text());
        // Each writer either ran before the delete or saw the topic gone.
        if analysis.status != StatusCode::CREATED {
            assert_eq!(field(&analysis, "topics"), "unknown");
        }
        if triage.status != StatusCode::OK {
            assert_eq!(field(&triage, "topics"), "unknown");
        }
        assert!(
            [StatusCode::OK, StatusCode::CREATED, StatusCode::NOT_FOUND].contains(&page.status),
            "{} {}",
            page.status,
            page.text()
        );
        // A read finds the page with its version or neither.
        assert!(
            [StatusCode::OK, StatusCode::NOT_FOUND].contains(&read.status),
            "{} {}",
            read.status,
            read.text()
        );
        assert_eq!(
            c.get(&format!("/api/topics/{slug}")).await.status,
            StatusCode::NOT_FOUND
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deleting_news_races_an_analysis_linking_it_cleanly() {
    let c = Ctx::new("race-unlink").await;
    c.topic("t", None).await;
    for i in 0..ROUNDS {
        let id = c.news(&format!("https://x.cz/{i}"), "N").await;
        let (news, analysis) = (format!("/api/news/{id}"), format!("/api/analyses/a{i}"));
        let (delete, link) = tokio::join!(
            c.delete(&news),
            c.put(&analysis, analysis_body(&["t"], &[&id])),
        );
        assert_eq!(delete.status, StatusCode::NO_CONTENT, "{}", delete.text());
        if link.status != StatusCode::CREATED {
            assert_eq!(field(&link, "news"), "unknown");
        }
        let a = c.get(&format!("/api/analyses/a{i}")).await;
        if a.status == StatusCode::OK {
            assert_eq!(a.json()["news"], json!([]), "the link went with the news");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn upserting_and_deleting_a_tag_race_cleanly() {
    let c = Ctx::new("race-tag").await;
    for i in 0..ROUNDS * 2 {
        let path = format!("/api/tags/t{i}");
        c.tag(&format!("t{i}")).await;
        let (update, delete, again) = tokio::join!(
            c.put(&path, json!({"name": "First"})),
            c.delete(&path),
            c.put(&path, json!({"name": "Second"})),
        );
        // The row lock orders them: an upsert updates the tag before the delete
        // or creates it again after; the row never vanishes under an update.
        assert_eq!(delete.status, StatusCode::NO_CONTENT, "{}", delete.text());
        for res in [&update, &again] {
            assert!(
                [StatusCode::OK, StatusCode::CREATED].contains(&res.status),
                "{} {}",
                res.status,
                res.text()
            );
        }
    }
}

/// A domain-wide refetch and analyses marking the same news `analyzed` update
/// many news rows each; both lock them in id order, so they never deadlock
/// (Postgres would abort one: a 500).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn refetching_a_domain_races_analyses_of_its_news_cleanly() {
    let c = Ctx::new("race-refetch").await;
    c.topic("t", None).await;
    let mut ids = Vec::new();
    for i in 0..20 {
        ids.push(c.news(&format!("https://x.cz/{i}"), "N").await);
    }
    let forward: Vec<&str> = ids.iter().map(String::as_str).collect();
    let backward: Vec<&str> = forward.iter().rev().copied().collect();
    let refetch = "/api/sources/x.cz/refetch";
    for i in 0..ROUNDS {
        let (f, b) = (format!("/api/analyses/f{i}"), format!("/api/analyses/b{i}"));
        let (a, b, r1, r2) = tokio::join!(
            c.put(&f, analysis_body(&["t"], &forward)),
            c.put(&b, analysis_body(&["t"], &backward)),
            c.call(axum::http::Method::POST, refetch, None),
            c.call(axum::http::Method::POST, refetch, None),
        );
        for res in [&a, &b] {
            assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
        }
        for res in [&r1, &r2] {
            assert_eq!(res.status, StatusCode::OK, "{}", res.text());
        }
    }
}
