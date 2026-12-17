//! The phase 3 rows of the role table: content routes, `viewer` to read and
//! `editor` to write, API tokens allowed. Every cell gets a tag `x`, a topic
//! `t` (with a page `p`, a review, an override and a space default for
//! `hn.cz`), an analysis `a`, an untriaged news item and a feed.

use axum::http::{Method, StatusCode};
use sea_orm::DatabaseConnection;
use serde_json::{Value, json};

use super::Route;
use crate::common::seed::Fixture;
use analysis::domain::kinds::{AnalysisRelevance, Confidence, Impact, SourceRelevance};
use analysis::domain::pages::{self, Target, Write};
use analysis::domain::{analyses, feeds, news, relevance, tags, topics};
use analysis::space::role::Role;
use analysis::space::scope::{ActorId, SpaceScope};

pub struct Targets {
    pub news: String,
    pub feed: String,
    pub version: String,
    pub review_version: String,
}

pub async fn targets(db: &DatabaseConnection, f: &Fixture) -> Targets {
    let space = f.space.id;
    let input = |title: &str| topics::TopicInput {
        title: title.into(),
        description: None,
        parent: None,
        position: None,
        tags: None,
    };
    let tag = tags::TagInput {
        name: "X".into(),
        description: None,
        color: None,
    };
    tags::service::upsert(db, space, "x", tag)
        .await
        .expect("tag");
    topics::service::upsert(db, space, "t", input("T"))
        .await
        .expect("topic");
    relevance::service::set_default(db, space, "hn.cz", SourceRelevance::High)
        .await
        .expect("default");
    relevance::service::set_override(db, space, "t", "hn.cz", SourceRelevance::Low)
        .await
        .expect("override");
    let scope = SpaceScope {
        space_id: space,
        role: Role::Editor,
        actor: ActorId::User(f.editor.user.id),
    };
    let write = || Write {
        title: Some("P".into()),
        position: None,
        summary: String::new(),
        body: "Body".into(),
        tags: None,
    };
    let (_, page, _, _) = pages::service::write(db, &scope, "t", Target::Page("p".into()), write())
        .await
        .expect("page");
    let (_, review, _, _) = pages::service::write(db, &scope, "t", Target::Review, write())
        .await
        .expect("review");
    let (n, _, _) = news::service::upsert(
        db,
        space,
        news::NewsInput {
            url: "https://hn.cz/1".into(),
            title: "N".into(),
            summary: None,
            published_at: None,
            guid: None,
            article_markdown: None,
            tags: None,
        },
    )
    .await
    .expect("news");
    // Nothing listens on port 1: a poll fails at once (and answers 200 with `error`).
    let feed = feeds::FeedInput {
        url: "http://127.0.0.1:1/rss".into(),
        title: None,
        poll_interval_minutes: None,
        enabled: None,
        articles: None,
    };
    let (feed, _) = feeds::service::upsert(db, space, feed, true)
        .await
        .expect("feed");
    analyses::service::upsert(
        db,
        space,
        "a",
        analyses::AnalysisInput {
            title: "A".into(),
            summary: None,
            body: "Body".into(),
            status: None,
            supersedes: None,
            relevance: AnalysisRelevance::Normal,
            impact: Impact::Neutral,
            confidence: Confidence::Low,
            tags: Vec::new(),
            keywords: Vec::new(),
            topics: vec!["t".into()],
            sources: Vec::new(),
            news: Vec::new(),
        },
    )
    .await
    .expect("analysis");
    Targets {
        news: n.id.to_string(),
        feed: feed.id.to_string(),
        version: page.version_id.to_string(),
        review_version: review.version_id.to_string(),
    }
}

pub fn routes() -> Vec<Route> {
    use Method as M;
    use StatusCode as S;
    let r =
        |method, template, path: fn(&super::Targets) -> String, body: Option<Value>, min| Route {
            method,
            template,
            path,
            body,
            min,
            tokens: true,
            allowed: S::OK,
        };
    let read = |template, path: fn(&super::Targets) -> String| {
        r(M::GET, template, path, None, Role::Viewer)
    };
    let write = |method, template, path: fn(&super::Targets) -> String, body, allowed| Route {
        allowed,
        ..r(method, template, path, body, Role::Editor)
    };
    let analysis = json!({"title": "N", "body": "B", "relevance": "low", "impact": "mixed",
                          "confidence": "low", "topics": ["t"]});
    vec![
        read("/api/topics", |_| "/api/topics".into()),
        read("/api/topics/{slug}", |_| "/api/topics/t".into()),
        write(
            M::PUT,
            "/api/topics/{slug}",
            |_| "/api/topics/new".into(),
            Some(json!({"title": "New"})),
            S::CREATED,
        ),
        write(
            M::DELETE,
            "/api/topics/{slug}",
            |_| "/api/topics/t".into(),
            None,
            S::NO_CONTENT,
        ),
        read("/api/topics/{slug}/source-relevance", |_| {
            "/api/topics/t/source-relevance".into()
        }),
        write(
            M::PUT,
            "/api/topics/{slug}/source-relevance/{domain}",
            |_| "/api/topics/t/source-relevance/x.cz".into(),
            Some(json!({"relevance": "high"})),
            S::OK,
        ),
        write(
            M::DELETE,
            "/api/topics/{slug}/source-relevance/{domain}",
            |_| "/api/topics/t/source-relevance/hn.cz".into(),
            None,
            S::NO_CONTENT,
        ),
        read("/api/topics/{slug}/overview/{page}", |_| {
            "/api/topics/t/overview/p".into()
        }),
        write(
            M::PUT,
            "/api/topics/{slug}/overview/{page}",
            |_| "/api/topics/t/overview/q".into(),
            Some(json!({"title": "Q", "body": "B"})),
            S::CREATED,
        ),
        write(
            M::DELETE,
            "/api/topics/{slug}/overview/{page}",
            |_| "/api/topics/t/overview/p".into(),
            None,
            S::NO_CONTENT,
        ),
        read("/api/topics/{slug}/overview/{page}/versions", |_| {
            "/api/topics/t/overview/p/versions".into()
        }),
        read("/api/topics/{slug}/overview/{page}/versions/{id}", |t| {
            format!("/api/topics/t/overview/p/versions/{}", t.domain.version)
        }),
        read("/api/topics/{slug}/review", |_| {
            "/api/topics/t/review".into()
        }),
        write(
            M::PUT,
            "/api/topics/{slug}/review",
            |_| "/api/topics/t/review".into(),
            Some(json!({"body": "New"})),
            S::OK,
        ),
        read("/api/topics/{slug}/review/versions", |_| {
            "/api/topics/t/review/versions".into()
        }),
        read("/api/topics/{slug}/review/versions/{id}", |t| {
            format!("/api/topics/t/review/versions/{}", t.domain.review_version)
        }),
        read("/api/source-relevance", |_| "/api/source-relevance".into()),
        read("/api/source-relevance/effective", |_| {
            "/api/source-relevance/effective?domain=hn.cz&topic=t".into()
        }),
        write(
            M::PUT,
            "/api/source-relevance/{domain}",
            |_| "/api/source-relevance/x.cz".into(),
            Some(json!({"relevance": "low"})),
            S::OK,
        ),
        write(
            M::DELETE,
            "/api/source-relevance/{domain}",
            |_| "/api/source-relevance/hn.cz".into(),
            None,
            S::NO_CONTENT,
        ),
        read("/api/news", |_| "/api/news".into()),
        write(
            M::PUT,
            "/api/news",
            |_| "/api/news".into(),
            Some(json!({"url": "https://x.cz/new", "title": "New"})),
            S::CREATED,
        ),
        read("/api/news/{id}", |t| format!("/api/news/{}", t.domain.news)),
        write(
            M::DELETE,
            "/api/news/{id}",
            |t| format!("/api/news/{}", t.domain.news),
            None,
            S::NO_CONTENT,
        ),
        write(
            M::PUT,
            "/api/news/{id}/topics",
            |t| format!("/api/news/{}/topics", t.domain.news),
            Some(json!({"topics": ["t"]})),
            S::OK,
        ),
        write(
            M::PUT,
            "/api/news/{id}/status",
            |t| format!("/api/news/{}/status", t.domain.news),
            Some(json!({"status": "ignored"})),
            S::OK,
        ),
        write(
            M::POST,
            "/api/news/{id}/refetch",
            |t| format!("/api/news/{}/refetch", t.domain.news),
            None,
            S::OK,
        ),
        read("/api/feeds", |_| "/api/feeds".into()),
        write(
            M::PUT,
            "/api/feeds",
            |_| "/api/feeds".into(),
            Some(json!({"url": "https://x.cz/rss"})),
            S::CREATED,
        ),
        write(
            M::DELETE,
            "/api/feeds/{id}",
            |t| format!("/api/feeds/{}", t.domain.feed),
            None,
            S::NO_CONTENT,
        ),
        write(
            M::POST,
            "/api/feeds/{id}/poll",
            |t| format!("/api/feeds/{}/poll", t.domain.feed),
            None,
            S::OK,
        ),
        read("/api/analyses", |_| "/api/analyses".into()),
        read("/api/analyses/{slug}", |_| "/api/analyses/a".into()),
        write(
            M::PUT,
            "/api/analyses/{slug}",
            |_| "/api/analyses/new".into(),
            Some(analysis),
            S::CREATED,
        ),
        write(
            M::DELETE,
            "/api/analyses/{slug}",
            |_| "/api/analyses/a".into(),
            None,
            S::NO_CONTENT,
        ),
        read("/api/tags", |_| "/api/tags".into()),
        write(
            M::PUT,
            "/api/tags/{slug}",
            |_| "/api/tags/new".into(),
            Some(json!({"name": "New"})),
            S::CREATED,
        ),
        write(
            M::DELETE,
            "/api/tags/{slug}",
            |_| "/api/tags/x".into(),
            None,
            S::NO_CONTENT,
        ),
        read("/api/work-queue", |_| "/api/work-queue".into()),
        read("/api/search", |_| "/api/search?q=body".into()),
    ]
}
