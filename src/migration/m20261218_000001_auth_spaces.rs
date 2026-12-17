//! Spaces (each with its own OIDC provider, SMTP and access policy), their
//! users, sessions, pending OIDC logins, invitations, pending owner grants and
//! API tokens.
//!
//! Every space is autonomous: a user row belongs to exactly one space and
//! carries its role there (`NULL`: logged in, no access) and its last login
//! (`idp` mode: an API token lives only while its creator keeps logging in). Credentials of ours
//! are stored as SHA-256 digests only; the space's own secrets (OIDC client
//! secret, SMTP URL) AES-256-GCM encrypted (`crypto.rs`). `created_by` of
//! invitations and API tokens references `(space_id, user)`, so a row can never
//! point at a user of another space.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261218_000001_auth_spaces"
    }
}

const UP: &str = r"
CREATE TABLE spaces (
    id uuid PRIMARY KEY,
    slug text NOT NULL UNIQUE CHECK (slug ~ '^[a-z0-9][a-z0-9-]{1,38}[a-z0-9]$'),
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    oidc_issuer text NOT NULL,
    oidc_client_id text NOT NULL,
    oidc_client_secret bytea NOT NULL,
    smtp_url bytea,
    smtp_from text,
    access_mode text NOT NULL DEFAULT 'invite_only' CHECK (access_mode IN ('invite_only', 'open', 'idp')),
    default_role text NOT NULL DEFAULT 'viewer' CHECK (default_role IN ('viewer', 'editor')),
    allowed_email_domains text[] NOT NULL DEFAULT '{}',
    created_at timestamptz NOT NULL DEFAULT now(),
    CHECK ((smtp_url IS NULL) = (smtp_from IS NULL))
);

CREATE TABLE users (
    id uuid PRIMARY KEY,
    space_id uuid NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    issuer text NOT NULL,
    subject text NOT NULL,
    email text,
    email_verified boolean NOT NULL DEFAULT false,
    name text,
    role text CHECK (role IN ('viewer', 'editor', 'admin', 'owner')),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now(),
    last_login_at timestamptz,
    UNIQUE (space_id, issuer, subject),
    UNIQUE (space_id, id)
);
CREATE INDEX users_space_role ON users (space_id, role);

CREATE TABLE sessions (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    token_digest bytea NOT NULL UNIQUE,
    created_at timestamptz NOT NULL DEFAULT now(),
    last_seen_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL
);
CREATE INDEX sessions_user_id ON sessions (user_id);
CREATE INDEX sessions_expires_at ON sessions (expires_at);

CREATE TABLE login_states (
    state text PRIMARY KEY,
    space_id uuid NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    nonce text NOT NULL,
    pkce_verifier text NOT NULL,
    return_to text NOT NULL,
    expires_at timestamptz NOT NULL
);
CREATE INDEX login_states_expires_at ON login_states (expires_at);

-- Valid 7 days from created_at (checked at login, purged hourly).
CREATE TABLE owner_grants (
    space_id uuid NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    email text NOT NULL CHECK (email = lower(email) AND char_length(email) BETWEEN 3 AND 254),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (space_id, email)
);

CREATE TABLE invitations (
    id uuid PRIMARY KEY,
    space_id uuid NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    email text NOT NULL CHECK (char_length(email) BETWEEN 3 AND 254),
    role text NOT NULL CHECK (role IN ('viewer', 'editor', 'admin', 'owner')),
    token_digest bytea NOT NULL UNIQUE,
    created_by uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL,
    FOREIGN KEY (space_id, created_by) REFERENCES users (space_id, id)
        ON DELETE SET NULL (created_by)
);
CREATE INDEX invitations_space_created_by ON invitations (space_id, created_by);
CREATE INDEX invitations_expires_at ON invitations (expires_at);

CREATE TABLE api_tokens (
    id uuid PRIMARY KEY,
    space_id uuid NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    name text NOT NULL CHECK (char_length(name) BETWEEN 1 AND 100),
    role text NOT NULL CHECK (role IN ('viewer', 'editor', 'admin')),
    prefix text NOT NULL UNIQUE,
    token_digest bytea NOT NULL UNIQUE,
    created_by uuid,
    created_at timestamptz NOT NULL DEFAULT now(),
    last_used_at timestamptz,
    FOREIGN KEY (space_id, created_by) REFERENCES users (space_id, id)
        ON DELETE SET NULL (created_by)
);
CREATE INDEX api_tokens_space_created_by ON api_tokens (space_id, created_by);
";

const DOWN: &str = r"
DROP TABLE api_tokens;
DROP TABLE invitations;
DROP TABLE owner_grants;
DROP TABLE login_states;
DROP TABLE sessions;
DROP TABLE users;
DROP TABLE spaces;
";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(UP)
            .await
            .map(drop)
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(DOWN)
            .await
            .map(drop)
    }
}
