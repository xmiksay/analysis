//! `analysis space …`, called as library functions: create (with discovery
//! check), the recovery commands (OIDC settings, owner grant, access mode),
//! list, delete.

use analysis::auth::oidc::OidcConfig;
use analysis::crypto::Field;
use analysis::entity::{owner_grant, space, user};
use analysis::host::Hosts;
use analysis::space::access::AccessMode;
use analysis::space::cli::{self, NewSpace};
use analysis::space::role::Role;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};

use crate::common::oidc::OidcMock;
use crate::common::seed::{self, unused_oidc};
use crate::common::{PUBLIC_URL, TestDb, key};
use crate::{login, login_with};

fn hosts() -> Hosts {
    Hosts::new(&url::Url::parse(PUBLIC_URL).expect("url"))
}

async fn create(
    db: &DatabaseConnection,
    slug: &str,
    name: &str,
    oidc: &OidcConfig,
    owner: &str,
    skip: bool,
) -> anyhow::Result<String> {
    let new = NewSpace {
        slug,
        name,
        oidc,
        owner_email: owner,
        skip_oidc_check: skip,
    };
    cli::create(db, &hosts(), &key(), new).await
}

async fn space_of(db: &DatabaseConnection, slug: &str) -> space::Model {
    space::Entity::find()
        .filter(space::Column::Slug.eq(slug))
        .one(db)
        .await
        .expect("query")
        .expect("space")
}

#[tokio::test]
async fn create_checks_discovery_and_grants_the_owner_to_a_verified_login() {
    let db = TestDb::new().await;
    let mock = OidcMock::start("acme").await;
    let out = create(
        &db.conn,
        "acme",
        "Acme",
        &mock.config(),
        "Boss@Acme.cz",
        false,
    )
    .await
    .expect("create");
    assert!(
        out.contains("http://acme.analysis.test/api/auth/callback"),
        "{out}"
    );
    assert!(out.contains("pending owner: boss@acme.cz"), "{out}");

    let s = space_of(&db.conn, "acme").await;
    assert_eq!(s.access_mode, AccessMode::InviteOnly);
    assert_eq!(s.oidc_issuer, mock.issuer);
    // Stored encrypted, bound to this space.
    assert!(
        !s.oidc_client_secret
            .windows(mock.client_secret.len())
            .any(|w| w == mock.client_secret.as_bytes())
    );
    assert_eq!(
        key()
            .decrypt(s.id, Field::OidcClientSecret, &s.oidc_client_secret)
            .expect("decrypt"),
        mock.client_secret
    );

    // An unverified login with the owner's e-mail gets nothing.
    let app = db.app();
    login_with(&app, &mock, "acme", |n| {
        let mut c = mock.claims("impostor", n);
        c["email"] = "boss@acme.cz".into();
        c["email_verified"] = false.into();
        c
    })
    .await;
    // A verified one becomes owner and consumes the grant.
    let token = login_with(&app, &mock, "acme", |n| {
        let mut c = mock.claims("boss", n);
        c["email"] = "BOSS@acme.cz".into();
        c
    })
    .await;
    let ctx = crate::common::request::req(
        axum::http::Method::GET,
        "acme.analysis.test",
        "/api/context",
    )
    .session(&token)
    .send(&app)
    .await
    .json();
    assert_eq!(ctx["role"], "owner");
    let roles = user::Entity::find().all(&db.conn).await.expect("users");
    let impostor = roles.iter().find(|u| u.subject == "impostor").expect("row");
    assert_eq!(impostor.role, None);
    assert!(
        owner_grant::Entity::find()
            .all(&db.conn)
            .await
            .expect("grants")
            .is_empty()
    );
}

#[tokio::test]
async fn create_refuses_an_unreachable_provider_unless_skipped() {
    let db = TestDb::new().await;
    let e = create(&db.conn, "acme", "Acme", &unused_oidc(), "a@x.cz", false)
        .await
        .expect_err("discovery fails");
    assert!(format!("{e:#}").contains("discovery"), "{e:#}");
    assert!(
        space::Entity::find()
            .all(&db.conn)
            .await
            .expect("q")
            .is_empty()
    );
    create(&db.conn, "acme", "Acme", &unused_oidc(), "a@x.cz", true)
        .await
        .expect("skipped check");
}

#[tokio::test]
async fn create_rejects_bad_input_and_duplicates() {
    let db = TestDb::new().await;
    let mut bad_issuer = unused_oidc();
    bad_issuer.issuer = "http://id.example.com".into();
    let o = unused_oidc();
    for (slug, name, oidc, email, msg) in [
        ("ab", "A", &o, "a@x.cz", "too_short"),
        ("www", "A", &o, "a@x.cz", "reserved"),
        ("Acme", "A", &o, "a@x.cz", "invalid_chars"),
        ("acme", " ", &o, "a@x.cz", "--name"),
        ("acme", "A", &o, "nope", "--owner-email"),
        ("acme", "A", &bad_issuer, "a@x.cz", "--oidc-issuer"),
    ] {
        let e = create(&db.conn, slug, name, oidc, email, true)
            .await
            .expect_err("rejected");
        assert!(format!("{e:#}").contains(msg), "{slug}: {e:#}");
    }
    create(&db.conn, "acme", "Acme", &o, "a@x.cz", true)
        .await
        .expect("first");
    let e = create(&db.conn, "acme", "Again", &o, "a@x.cz", true)
        .await
        .expect_err("duplicate");
    assert!(format!("{e:#}").contains("already exists"), "{e:#}");
}

/// Recovery: a space whose provider is broken gets a working one, and a new owner.
#[tokio::test]
async fn oidc_set_and_owner_add_recover_a_space() {
    let db = TestDb::new().await;
    create(&db.conn, "acme", "Acme", &unused_oidc(), "gone@x.cz", true)
        .await
        .expect("create");
    let mock = OidcMock::start("acme").await;
    let out = cli::set_oidc(&db.conn, &hosts(), &key(), "acme", &mock.config(), false)
        .await
        .expect("oidc set");
    assert!(out.contains("issuer changed"), "{out}");
    let out = cli::add_owner(&db.conn, "acme", "rescuer@example.com")
        .await
        .expect("owner add");
    assert!(out.contains("rescuer@example.com"), "{out}");
    assert!(cli::add_owner(&db.conn, "nope", "a@x.cz").await.is_err());

    let app = db.app();
    login(&app, &mock, "acme", "rescuer").await;
    let s = space_of(&db.conn, "acme").await;
    let rescuer = user::Entity::find()
        .filter(user::Column::SpaceId.eq(s.id))
        .one(&db.conn)
        .await
        .expect("q")
        .expect("user");
    assert_eq!(rescuer.role, Some(Role::Owner));
}

#[tokio::test]
async fn mode_set_switches_the_access_policy() {
    let db = TestDb::new().await;
    seed::space(&db.conn, "acme").await;
    let out = cli::set_mode(
        &db.conn,
        "acme",
        AccessMode::Open,
        Some(Role::Editor),
        Some(vec!["Acme.cz".into()]),
    )
    .await
    .expect("mode set");
    assert_eq!(
        out,
        "acme: mode open, default role editor, allowed domains [acme.cz]\n"
    );
    // Only the mode: the rest stays.
    cli::set_mode(&db.conn, "acme", AccessMode::Idp, None, None)
        .await
        .expect("mode set");
    let s = space_of(&db.conn, "acme").await;
    assert_eq!(s.access_mode, AccessMode::Idp);
    assert_eq!(s.default_role, Role::Editor);
    assert_eq!(s.allowed_email_domains, ["acme.cz"]);
    for (role, domains) in [
        (Some(Role::Admin), None),
        (None, Some(vec!["not a domain".to_string()])),
    ] {
        assert!(
            cli::set_mode(&db.conn, "acme", AccessMode::Open, role, domains)
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn list_and_delete() {
    let db = TestDb::new().await;
    assert_eq!(cli::list(&db.conn).await.expect("list"), "no spaces\n");
    for (slug, name) in [("bravo", "Bravo"), ("alpha", "Alpha")] {
        create(&db.conn, slug, name, &unused_oidc(), "a@x.cz", true)
            .await
            .expect("create");
    }
    assert_eq!(
        cli::list(&db.conn).await.expect("list"),
        "alpha\t0 members\tinvite_only\tAlpha\nbravo\t0 members\tinvite_only\tBravo\n"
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
    // Its owner grant went with it.
    assert_eq!(
        owner_grant::Entity::find()
            .all(&db.conn)
            .await
            .expect("grants")
            .len(),
        1
    );
}
