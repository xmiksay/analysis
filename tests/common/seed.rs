//! Rows for tests: spaces (with OIDC settings), users (members or not),
//! sessions, API tokens, and a [`Fixture`] space with one session per role.

use analysis::auth::oidc::OidcConfig;
use analysis::auth::service::create_session;
use analysis::config::Secret;
use analysis::crypto::Field;
use analysis::entity::{api_token, space, user};
use analysis::space::access::AccessMode;
use analysis::space::role::Role;
use analysis::token;
use chrono::Utc;
use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, Set, Unchanged};
use uuid::Uuid;

/// OIDC settings for spaces that never log in (nothing listens on port 1).
pub fn unused_oidc() -> OidcConfig {
    OidcConfig {
        issuer: "http://127.0.0.1:1".into(),
        client_id: "unused".into(),
        client_secret: Secret::new("unused-secret"),
    }
}

/// A space (invite only) logging in through `oidc`.
pub async fn space_with(db: &DatabaseConnection, slug: &str, oidc: &OidcConfig) -> space::Model {
    let id = Uuid::new_v4();
    let key = super::key();
    space::ActiveModel {
        id: Set(id),
        slug: Set(slug.into()),
        name: Set(format!("Space {slug}")),
        oidc_issuer: Set(oidc.issuer.clone()),
        oidc_client_id: Set(oidc.client_id.clone()),
        oidc_client_secret: Set(key
            .encrypt(id, Field::OidcClientSecret, oidc.client_secret.expose())
            .expect("encrypt")),
        smtp_url: Set(None),
        smtp_from: Set(None),
        access_mode: Set(AccessMode::InviteOnly),
        default_role: Set(Role::Viewer),
        allowed_email_domains: Set(Vec::new()),
        created_at: Set(Utc::now()),
        mcp_remove_tools: Set(false),
        mcp_output_schemas: Set(false),
        visibility: Set(analysis::space::visibility::Visibility::Private),
        indexable: Set(false),
        description: Set(String::new()),
        share_news: Set(false),
    }
    .insert(db)
    .await
    .expect("insert space")
}

pub async fn space(db: &DatabaseConnection, slug: &str) -> space::Model {
    space_with(db, slug, &unused_oidc()).await
}

/// Changes the access policy of `space_id`.
pub async fn access(
    db: &DatabaseConnection,
    space_id: Uuid,
    mode: AccessMode,
    default_role: Role,
    domains: &[&str],
) {
    space::ActiveModel {
        id: Unchanged(space_id),
        access_mode: Set(mode),
        default_role: Set(default_role),
        allowed_email_domains: Set(domains.iter().map(|d| d.to_string()).collect()),
        ..Default::default()
    }
    .update(db)
    .await
    .expect("set access policy");
}

/// A user of `space_id` from its current issuer, with `role` (`None`: logged
/// in, no access), who logged in just now.
pub async fn user(
    db: &DatabaseConnection,
    space_id: Uuid,
    email: &str,
    role: Option<Role>,
) -> user::Model {
    let now = Utc::now();
    let space = space::Entity::find_by_id(space_id)
        .one(db)
        .await
        .expect("query space")
        .expect("space");
    user::ActiveModel {
        id: Set(Uuid::new_v4()),
        space_id: Set(space_id),
        issuer: Set(space.oidc_issuer),
        subject: Set(Uuid::new_v4().to_string()),
        email: Set(Some(email.into())),
        email_verified: Set(true),
        name: Set(Some(email.split('@').next().unwrap_or_default().into())),
        role: Set(role),
        created_at: Set(now),
        updated_at: Set(now),
        last_login_at: Set(Some(now)),
    }
    .insert(db)
    .await
    .expect("insert user")
}

/// A member of `space_id` with `role`.
pub async fn member(
    db: &DatabaseConnection,
    space_id: Uuid,
    email: &str,
    role: Role,
) -> user::Model {
    user(db, space_id, email, Some(role)).await
}

pub async fn role_of(db: &DatabaseConnection, user_id: Uuid) -> Option<Role> {
    user::Entity::find_by_id(user_id)
        .one(db)
        .await
        .expect("user")
        .and_then(|u| u.role)
}

/// A session cookie value for `user_id` (30 days).
pub async fn session(db: &DatabaseConnection, user_id: Uuid) -> String {
    create_session(db, user_id, AccessMode::InviteOnly)
        .await
        .expect("session")
        .0
}

/// A Bearer token of `space_id` with `role` (no creator: a CLI-era or orphaned token).
pub async fn api_token(db: &DatabaseConnection, space_id: Uuid, role: Role) -> String {
    api_token_by(db, space_id, role, None).await
}

/// A Bearer token of `space_id` with `role`, created by `created_by`.
pub async fn api_token_by(
    db: &DatabaseConnection,
    space_id: Uuid,
    role: Role,
    created_by: Option<Uuid>,
) -> String {
    let (prefix, secret) = token::new_api_token().expect("token");
    api_token::ActiveModel {
        id: Set(Uuid::new_v4()),
        space_id: Set(space_id),
        name: Set(format!("{role:?} token")),
        role: Set(role),
        prefix: Set(prefix),
        token_digest: Set(token::digest(&secret)),
        created_by: Set(created_by),
        created_at: Set(Utc::now()),
        last_used_at: Set(None),
    }
    .insert(db)
    .await
    .expect("insert api token");
    secret
}

pub struct Person {
    pub user: user::Model,
    pub session: String,
}

/// A user of `space_id` with `role` and a live session.
pub async fn person(
    db: &DatabaseConnection,
    space_id: Uuid,
    email: &str,
    role: Option<Role>,
) -> Person {
    let user = user(db, space_id, email, role).await;
    let session = session(db, user.id).await;
    Person { user, session }
}

/// A space with one member per role, an outsider (logged in to the space, no
/// role) and API tokens per non-owner role; every person has a live session.
pub struct Fixture {
    pub space: space::Model,
    pub owner: Person,
    pub admin: Person,
    pub editor: Person,
    pub viewer: Person,
    pub outsider: Person,
    pub viewer_token: String,
    pub editor_token: String,
    pub admin_token: String,
}

impl Fixture {
    pub async fn new(db: &DatabaseConnection, slug: &str) -> Self {
        let space = space(db, slug).await;
        let p = |name: &str, role| {
            let email = format!("{name}@{slug}.example");
            async move { person(db, space.id, &email, role).await }
        };
        Self {
            owner: p("owner", Some(Role::Owner)).await,
            admin: p("admin", Some(Role::Admin)).await,
            editor: p("editor", Some(Role::Editor)).await,
            viewer: p("viewer", Some(Role::Viewer)).await,
            outsider: p("outsider", None).await,
            viewer_token: api_token(db, space.id, Role::Viewer).await,
            editor_token: api_token(db, space.id, Role::Editor).await,
            admin_token: api_token(db, space.id, Role::Admin).await,
            space,
        }
    }

    pub fn host(&self) -> String {
        super::space_host(&self.space.slug)
    }

    pub fn origin(&self) -> String {
        super::space_origin(&self.space.slug)
    }

    /// The member session of `role`.
    pub fn of(&self, role: Role) -> &Person {
        match role {
            Role::Owner => &self.owner,
            Role::Admin => &self.admin,
            Role::Editor => &self.editor,
            Role::Viewer => &self.viewer,
        }
    }
}

/// Gives `space_id` SMTP settings (delivered to the app's mail override in tests).
pub async fn smtp(db: &DatabaseConnection, space_id: Uuid) {
    let sealed = super::key()
        .encrypt(space_id, Field::SmtpUrl, "smtp://u:p@mail.example.com:25")
        .expect("encrypt");
    space::ActiveModel {
        id: Unchanged(space_id),
        smtp_url: Set(Some(sealed)),
        smtp_from: Set(Some("Analysis <noreply@example.com>".into())),
        ..Default::default()
    }
    .update(db)
    .await
    .expect("set smtp");
}

pub async fn set_role(db: &DatabaseConnection, user_id: Uuid, role: Option<Role>) {
    user::ActiveModel {
        id: Unchanged(user_id),
        role: Set(role),
        ..Default::default()
    }
    .update(db)
    .await
    .expect("set role");
}
