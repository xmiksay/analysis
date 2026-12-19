//! The phase 3 rows of the role table: content routes, `viewer` to read and
//! `editor` to write, API tokens allowed. Every cell gets a tag `x`, a topic
//! `t` (with a page `p` and a review), a source record for `hn.cz`, an
//! analysis `a`, an untriaged news item, a feed, a skill `s` and a series `v`
//! with one point (phase 10, with `POST /api/render`).

use axum::http::{Method, StatusCode};
use sea_orm::DatabaseConnection;
use serde_json::{Value, json};

use super::Route;
use crate::common::seed::Fixture;
use analysis::domain::kinds::{AnalysisRelevance, Confidence, Impact, SourceRelevance};
use analysis::domain::pages::{self, Target, Write};
use analysis::domain::{analyses, feeds, news, series, skills, sources, tags, topics};
use analysis::patch::Patch;
use analysis::space::role::Role;
use analysis::space::scope::{ActorId, SpaceScope};

pub struct Targets {
    pub news: String,
    /// A registered image whose host refuses connections (502 when allowed).
    pub media: String,
    pub feed: String,
    pub version: String,
    pub review_version: String,
}

/// Nothing listens on port 1: the proxy answers 502 at once.
const IMAGE: &str = "http://127.0.0.1:1/i.png";

pub async fn targets(db: &DatabaseConnection, f: &Fixture) -> Targets {
    let space = f.space.id;
    let input = |title: &str| topics::TopicInput {
        title: Patch::Value(title.into()),
        ..topics::TopicInput::default()
    };
    let tag = tags::TagInput {
        name: Patch::Value("X".into()),
        ..tags::TagInput::default()
    };
    tags::service::upsert(db, space, "x", tag)
        .await
        .expect("tag");
    let skill = skills::SkillInput {
        name: Patch::Value("S".into()),
        description: Patch::Value("When".into()),
        body: Patch::Value("Do".into()),
    };
    skills::service::upsert(db, space, "s", skill)
        .await
        .expect("skill");
    let v = series::SeriesInput {
        name: Patch::Value("V".into()),
        ..series::SeriesInput::default()
    };
    series::service::upsert(db, space, "v", v)
        .await
        .expect("series");
    let point = series::PointsInput {
        points: vec![series::PointInput {
            ts: "2026-01-01".into(),
            value: 1.0,
        }],
    };
    series::service::points::write(db, space, "v", &point)
        .await
        .expect("point");
    topics::service::upsert(db, space, "t", input("T"))
        .await
        .expect("topic");
    let source = sources::SourceInput {
        relevance: Patch::Value(SourceRelevance::High),
        exclude: Patch::Value(vec!["nav".into()]),
        ..sources::SourceInput::default()
    };
    sources::service::put(db, space, "hn.cz", source)
        .await
        .expect("source");
    let scope = SpaceScope {
        space_id: space,
        role: Role::Editor,
        actor: ActorId::User(f.editor.user.id),
    };
    let write = || Write {
        title: Patch::Value("P".into()),
        body: Patch::Value("Body".into()),
        ..Write::default()
    };
    let (page, _, _) = pages::service::write(db, &scope, "t", Target::Page("p".into()), write())
        .await
        .expect("page");
    let (review, _, _) = pages::service::write(db, &scope, "t", Target::Review, write())
        .await
        .expect("review");
    let (n, _, _) = news::service::upsert(
        db,
        space,
        news::NewsInput {
            url: "https://hn.cz/1".into(),
            title: Patch::Value("N".into()),
            article_markdown: Patch::Value(format!("![i]({IMAGE})")),
            ..news::NewsInput::default()
        },
    )
    .await
    .expect("news");
    // Nothing listens on port 1: a poll fails at once (and answers 200 with `error`).
    let feed = feeds::FeedInput {
        url: "http://127.0.0.1:1/rss".into(),
        ..feeds::FeedInput::default()
    };
    let (feed, _) = feeds::service::upsert(db, space, feed, true)
        .await
        .expect("feed");
    analyses::service::upsert(
        db,
        space,
        "a",
        analyses::AnalysisInput {
            title: Patch::Value("A".into()),
            body: Patch::Value("Body".into()),
            relevance: Patch::Value(AnalysisRelevance::Normal),
            impact: Patch::Value(Impact::Neutral),
            confidence: Patch::Value(Confidence::Low),
            topics: Patch::Value(vec!["t".into()]),
            ..analyses::AnalysisInput::default()
        },
    )
    .await
    .expect("analysis");
    Targets {
        news: n.id.to_string(),
        media: analysis::media::key(&url::Url::parse(IMAGE).expect("url")),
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
        read("/api/sources", |_| "/api/sources".into()),
        read("/api/sources/{domain}", |_| "/api/sources/hn.cz".into()),
        write(
            M::PUT,
            "/api/sources/{domain}",
            |_| "/api/sources/x.cz".into(),
            Some(json!({"relevance": "low", "include": ["article"]})),
            S::CREATED,
        ),
        write(
            M::DELETE,
            "/api/sources/{domain}",
            |_| "/api/sources/hn.cz".into(),
            None,
            S::NO_CONTENT,
        ),
        write(
            M::POST,
            "/api/sources/{domain}/refetch",
            |_| "/api/sources/hn.cz/refetch".into(),
            None,
            S::OK,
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
        read("/api/skills", |_| "/api/skills".into()),
        read("/api/skills/{slug}", |_| "/api/skills/s".into()),
        write(
            M::PUT,
            "/api/skills/{slug}",
            |_| "/api/skills/new".into(),
            Some(json!({"name": "N", "description": "D", "body": "B"})),
            S::CREATED,
        ),
        write(
            M::DELETE,
            "/api/skills/{slug}",
            |_| "/api/skills/s".into(),
            None,
            S::NO_CONTENT,
        ),
        read("/api/series", |_| "/api/series".into()),
        read("/api/series/{slug}", |_| "/api/series/v".into()),
        write(
            M::PUT,
            "/api/series/{slug}",
            |_| "/api/series/new".into(),
            Some(json!({"name": "New"})),
            S::CREATED,
        ),
        write(
            M::DELETE,
            "/api/series/{slug}",
            |_| "/api/series/v".into(),
            None,
            S::NO_CONTENT,
        ),
        read("/api/series/{slug}/points", |_| {
            "/api/series/v/points".into()
        }),
        write(
            M::POST,
            "/api/series/{slug}/points",
            |_| "/api/series/v/points".into(),
            Some(json!({"points": [{"ts": "2026-01-02", "value": 2}]})),
            S::OK,
        ),
        write(
            M::DELETE,
            "/api/series/{slug}/points",
            |_| "/api/series/v/points?from=2026-01-01".into(),
            None,
            S::OK,
        ),
        read("/api/series/{slug}/query", |_| {
            "/api/series/v/query?fn=last".into()
        }),
        Route {
            method: M::POST,
            body: Some(json!({"kind": "chart", "source": "series: v"})),
            ..read("/api/render", |_| "/api/render".into())
        },
        read("/api/work-queue", |_| "/api/work-queue".into()),
        read("/api/search", |_| "/api/search?q=body".into()),
        Route {
            allowed: S::BAD_GATEWAY,
            ..read("/api/media/{key}", |t| {
                format!("/api/media/{}", t.domain.media)
            })
        },
    ]
}
