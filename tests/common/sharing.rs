//! Phase 11 rows: a publisher space with shared records, visibility, grants
//! and follows written directly (the trust rules have their own tests).

use analysis::domain::kinds::{AnalysisRelevance, Confidence, Impact};
use analysis::domain::pages::{self, Target, Write};
use analysis::domain::{analyses, topics};
use analysis::entity::space;
use analysis::patch::Patch;
use analysis::space::role::Role;
use analysis::space::scope::{ActorId, SpaceScope};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use uuid::Uuid;

/// A space `slug` with a topic `t` (description `topic_text`), its overview
/// page `p` (body `page_text`) and an active analysis `a` (body `body`).
pub async fn publisher(
    db: &DatabaseConnection,
    slug: &str,
    body: &str,
    page_text: &str,
) -> space::Model {
    let s = super::seed::space(db, slug).await;
    let writer =
        super::seed::user(db, s.id, &format!("w@{slug}.example"), Some(Role::Editor)).await;
    let topic = topics::TopicInput {
        title: Patch::Value("T".into()),
        description: Patch::Value(format!("About [a](/analyses/a) in {slug}.")),
        ..topics::TopicInput::default()
    };
    topics::service::upsert(db, s.id, "t", topic)
        .await
        .expect("topic");
    let scope = SpaceScope {
        space_id: s.id,
        role: Role::Editor,
        actor: ActorId::User(writer.id),
    };
    let page = Write {
        title: Patch::Value("P".into()),
        summary: Patch::Value("Page summary".into()),
        body: Patch::Value(page_text.into()),
        ..Write::default()
    };
    pages::service::write(db, &scope, "t", Target::Page("p".into()), page)
        .await
        .expect("page");
    analysis(db, s.id, "a", body).await;
    s
}

/// An active analysis `slug` of topic `t`.
pub async fn analysis(db: &DatabaseConnection, space_id: Uuid, slug: &str, body: &str) {
    analyses::service::upsert(
        db,
        space_id,
        slug,
        analyses::AnalysisInput {
            title: Patch::Value(format!("Analysis {slug}")),
            summary: Patch::Value("Summary".into()),
            body: Patch::Value(body.into()),
            relevance: Patch::Value(AnalysisRelevance::Normal),
            impact: Patch::Value(Impact::Neutral),
            confidence: Patch::Value(Confidence::Low),
            topics: Patch::Value(vec!["t".into()]),
            ..analyses::AnalysisInput::default()
        },
    )
    .await
    .expect("analysis");
}

pub async fn set_public(db: &DatabaseConnection, space_id: Uuid, indexable: bool) {
    db.execute_unprepared(&format!(
        "UPDATE spaces SET visibility = 'public', indexable = {indexable} WHERE id = '{space_id}'"
    ))
    .await
    .expect("public");
}

/// `publisher` grants read to `reader`.
pub async fn grant(db: &DatabaseConnection, publisher: Uuid, reader: Uuid) {
    db.execute_unprepared(&format!(
        "INSERT INTO space_grants (publisher_space_id, reader_space_id) \
         VALUES ('{publisher}', '{reader}') ON CONFLICT DO NOTHING"
    ))
    .await
    .expect("grant");
}

/// `reader` follows `publisher` (the caller makes it valid: a grant or public).
pub async fn follow(db: &DatabaseConnection, reader: Uuid, publisher: Uuid) {
    db.execute_unprepared(&format!(
        "INSERT INTO space_follows (reader_space_id, publisher_space_id) \
         VALUES ('{reader}', '{publisher}') ON CONFLICT DO NOTHING"
    ))
    .await
    .expect("follow");
}

/// A space `slug` (created unless it exists: concurrent callers share it).
pub async fn shared_space(db: &DatabaseConnection, slug: &str, public: bool) {
    db.execute_unprepared(&format!(
        "INSERT INTO spaces (id, slug, name, oidc_issuer, oidc_client_id, oidc_client_secret, \
           access_mode, default_role, visibility) \
         VALUES ('{}', '{slug}', '{slug}', 'https://127.0.0.1:1', 'x', '\\x00', 'invite_only', \
           'viewer', '{}') ON CONFLICT (slug) DO NOTHING",
        Uuid::new_v4(),
        if public { "public" } else { "private" }
    ))
    .await
    .expect("space");
}

/// The space shares its news; a `triaged` item `title` of it (its id).
pub async fn shared_news(db: &DatabaseConnection, space_id: Uuid, title: &str) -> Uuid {
    let id = Uuid::new_v4();
    db.execute_unprepared(&format!(
        "UPDATE spaces SET share_news = true WHERE id = '{space_id}'; \
         INSERT INTO news (id, space_id, url, canonical_url, domain, title, summary, status, \
           article_status, article_markdown) \
         VALUES ('{id}', '{space_id}', 'https://news.example/{id}', \
           'https://news.example/{id}', 'news.example', '{title}', 'Summary', 'triaged', 'ok', \
           'Secret article')"
    ))
    .await
    .expect("shared news");
    id
}
