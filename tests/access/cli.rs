//! `analysis space …`, called as library functions.

use axum::http::{Method, StatusCode};
use sea_orm::EntityTrait;

use crate::common::mail::Captured;
use crate::common::request::req;
use crate::common::seed;
use crate::common::{BASE_HOST, PUBLIC_URL, TestDb};
use analysis::entity::{invitation, space};
use analysis::host::Hosts;
use analysis::space::cli;
use analysis::space::role::Role;

fn hosts() -> Hosts {
    Hosts::new(&url::Url::parse(PUBLIC_URL).expect("url"))
}

fn link(out: &str) -> String {
    out.split_whitespace()
        .find(|w| w.starts_with("http://analysis.test/invite/"))
        .unwrap_or_else(|| panic!("no link in {out}"))
        .to_string()
}

#[tokio::test]
async fn create_makes_space_and_owner_invitation() {
    let db = TestDb::new().await;
    let mail = Captured::new();
    let out = cli::create(
        &db.conn,
        &hosts(),
        Some(mail.as_ref()),
        "acme",
        "Acme",
        "boss@acme.cz",
    )
    .await
    .expect("create");
    assert!(out.contains("http://acme.analysis.test"), "{out}");
    assert!(out.contains("e-mailed to boss@acme.cz"), "{out}");
    let url = link(&out);
    let sent = mail.sent();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].body.contains(&url));

    let inv = invitation::Entity::find().all(&db.conn).await.expect("inv");
    assert_eq!(inv.len(), 1);
    assert_eq!(inv[0].role, Role::Owner);
    assert_eq!(inv[0].created_by, None);

    // Accepting the link makes the acceptor the owner.
    let app = db.app();
    let u = seed::user(&db.conn, "boss@acme.cz").await;
    let s = seed::session(&db.conn, u.id).await;
    let token = url.rsplit('/').next().expect("token");
    let res = req(
        Method::POST,
        BASE_HOST,
        &format!("/api/invitations/{token}/accept"),
    )
    .session(&s)
    .send(&app)
    .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json()["role"], "owner");
}

#[tokio::test]
async fn create_without_smtp_prints_the_link_only() {
    let db = TestDb::new().await;
    let out = cli::create(&db.conn, &hosts(), None, "acme", "Acme", "boss@acme.cz")
        .await
        .expect("create");
    link(&out);
    assert!(out.contains("SMTP not configured"), "{out}");
}

#[tokio::test]
async fn create_rejects_bad_input_and_duplicates() {
    let db = TestDb::new().await;
    for (slug, name, email, msg) in [
        ("ab", "A", "a@x.cz", "too_short"),
        ("www", "A", "a@x.cz", "reserved"),
        ("Acme", "A", "a@x.cz", "invalid_chars"),
        ("acme", " ", "a@x.cz", "--name"),
        ("acme", "A", "nope", "--owner-email"),
    ] {
        let e = cli::create(&db.conn, &hosts(), None, slug, name, email)
            .await
            .expect_err("rejected");
        assert!(format!("{e:#}").contains(msg), "{slug}: {e:#}");
    }
    cli::create(&db.conn, &hosts(), None, "acme", "Acme", "a@x.cz")
        .await
        .expect("first");
    let e = cli::create(&db.conn, &hosts(), None, "acme", "Again", "a@x.cz")
        .await
        .expect_err("duplicate");
    assert!(format!("{e:#}").contains("already exists"), "{e:#}");
}

#[tokio::test]
async fn list_and_delete() {
    let db = TestDb::new().await;
    assert_eq!(cli::list(&db.conn).await.expect("list"), "no spaces\n");
    cli::create(&db.conn, &hosts(), None, "bravo", "Bravo", "b@x.cz")
        .await
        .expect("b");
    cli::create(&db.conn, &hosts(), None, "alpha", "Alpha", "a@x.cz")
        .await
        .expect("a");
    assert_eq!(
        cli::list(&db.conn).await.expect("list"),
        "alpha\t0 members\tAlpha\nbravo\t0 members\tBravo\n"
    );

    let e = cli::delete(&db.conn, "alpha", false)
        .await
        .expect_err("needs --yes");
    assert!(format!("{e:#}").contains("--yes"));
    assert!(cli::delete(&db.conn, "nope", true).await.is_err());
    cli::delete(&db.conn, "alpha", true).await.expect("delete");
    let left = space::Entity::find().all(&db.conn).await.expect("spaces");
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].slug, "bravo");
    // Its invitation went with it.
    assert_eq!(
        invitation::Entity::find()
            .all(&db.conn)
            .await
            .expect("inv")
            .len(),
        1
    );
}
