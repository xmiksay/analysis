//! Rows for tests: users, spaces, members, sessions, API tokens, and a
//! [`Fixture`] space with one session per role.

use analysis::auth::session;
use analysis::entity::{api_token, member, space, user};
use analysis::space::role::Role;
use analysis::token;
use chrono::Utc;
use sea_orm::{ActiveModelTrait, DatabaseConnection, EntityTrait, Set};
use uuid::Uuid;

pub async fn user(db: &DatabaseConnection, email: &str) -> user::Model {
    let now = Utc::now();
    user::ActiveModel {
        id: Set(Uuid::new_v4()),
        issuer: Set("https://seed.example".into()),
        subject: Set(Uuid::new_v4().to_string()),
        email: Set(Some(email.into())),
        email_verified: Set(true),
        name: Set(Some(email.split('@').next().unwrap_or_default().into())),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await
    .expect("insert user")
}

pub async fn space(db: &DatabaseConnection, slug: &str) -> space::Model {
    space::ActiveModel {
        id: Set(Uuid::new_v4()),
        slug: Set(slug.into()),
        name: Set(format!("Space {slug}")),
        created_at: Set(Utc::now()),
    }
    .insert(db)
    .await
    .expect("insert space")
}

pub async fn member(db: &DatabaseConnection, space_id: Uuid, user_id: Uuid, role: Role) {
    member::ActiveModel {
        space_id: Set(space_id),
        user_id: Set(user_id),
        role: Set(role),
        created_at: Set(Utc::now()),
    }
    .insert(db)
    .await
    .expect("insert member");
}

pub async fn role_of(db: &DatabaseConnection, space_id: Uuid, user_id: Uuid) -> Option<Role> {
    member::Entity::find_by_id((space_id, user_id))
        .one(db)
        .await
        .expect("member")
        .map(|m| m.role)
}

/// A session cookie value for `user_id`.
pub async fn session(db: &DatabaseConnection, user_id: Uuid) -> String {
    session::create(db, user_id).await.expect("session")
}

/// A Bearer token of `space_id` with `role`.
pub async fn api_token(db: &DatabaseConnection, space_id: Uuid, role: Role) -> String {
    let (prefix, secret) = token::new_api_token().expect("token");
    api_token::ActiveModel {
        id: Set(Uuid::new_v4()),
        space_id: Set(space_id),
        name: Set(format!("{role:?} token")),
        role: Set(role),
        prefix: Set(prefix),
        token_digest: Set(token::digest(&secret)),
        created_by: Set(None),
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

async fn person(db: &DatabaseConnection, email: &str) -> Person {
    let user = user(db, email).await;
    let session = session(db, user.id).await;
    Person { user, session }
}

/// A space with one member per role, an outsider (member of no space) and
/// API tokens per non-owner role; every person has a live session.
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
        let owner = person(db, &format!("owner@{slug}.example")).await;
        let admin = person(db, &format!("admin@{slug}.example")).await;
        let editor = person(db, &format!("editor@{slug}.example")).await;
        let viewer = person(db, &format!("viewer@{slug}.example")).await;
        let outsider = person(db, &format!("outsider@{slug}.example")).await;
        for (p, role) in [
            (&owner, Role::Owner),
            (&admin, Role::Admin),
            (&editor, Role::Editor),
            (&viewer, Role::Viewer),
        ] {
            member(db, space.id, p.user.id, role).await;
        }
        Self {
            viewer_token: api_token(db, space.id, Role::Viewer).await,
            editor_token: api_token(db, space.id, Role::Editor).await,
            admin_token: api_token(db, space.id, Role::Admin).await,
            space,
            owner,
            admin,
            editor,
            viewer,
            outsider,
        }
    }

    pub fn host(&self) -> String {
        super::space_host(&self.space.slug)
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
