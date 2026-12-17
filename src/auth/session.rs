//! Browser sessions: an opaque random cookie, only its SHA-256 stored.
//!
//! The cookie is host-only (no `Domain`): a session belongs to one space's
//! user and is sent only to that space's host. Lifetime slides: a request
//! after [`TOUCH_EVERY`] pushes the expiry [`LIFETIME`] ahead (in the DB and in
//! the cookie's `Max-Age`). In a space whose roles come from the IdP
//! (`idp` mode) a session ends [`IDP_MAX_AGE`] after its login whatever its
//! use, so a role change at the IdP reaches the app within that time.

use anyhow::{Context, Result};
use axum::http::{HeaderMap, HeaderValue, header};
use chrono::{DateTime, TimeDelta, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    Set,
};
use uuid::Uuid;

use crate::entity::{session, space, user};
use crate::host::Hosts;
use crate::space::access::AccessMode;
use crate::token;

pub const COOKIE: &str = "analysis_session";
/// Binds a started login to the browser that started it (login CSRF): host-only,
/// sent back only to the callback.
pub const LOGIN_COOKIE: &str = "analysis_login";
const LOGIN_COOKIE_PATH: &str = "/api/auth/callback";
pub const LIFETIME: TimeDelta = TimeDelta::days(30);
/// Absolute session age in `idp` mode (no sliding beyond it).
pub const IDP_MAX_AGE: TimeDelta = TimeDelta::hours(24);
/// `last_seen_at` / expiry are written at most this often per session.
pub const TOUCH_EVERY: TimeDelta = TimeDelta::minutes(5);

/// The session cookie's value, if the request carries one.
pub fn from_headers(headers: &HeaderMap) -> Option<&str> {
    cookie_value(headers, COOKIE)
}

/// The value of the cookie `name`, if the request carries a non-empty one.
pub fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(n, _)| *n == name)
        .map(|(_, value)| value)
        .filter(|v| !v.is_empty())
}

/// A host-only cookie (no `Domain`) for `path`.
fn cookie(hosts: &Hosts, name: &str, value: &str, path: &str, max_age: i64) -> HeaderValue {
    let secure = if hosts.is_https() { "; Secure" } else { "" };
    let raw =
        format!("{name}={value}; Path={path}; Max-Age={max_age}; HttpOnly; SameSite=Lax{secure}");
    HeaderValue::from_str(&raw).expect("valid header bytes: values are base64url tokens")
}

fn session_cookie(hosts: &Hosts, value: &str, max_age: i64) -> HeaderValue {
    cookie(hosts, COOKIE, value, "/", max_age)
}

/// The session cookie, living until `expires_at`.
pub fn set_cookie(hosts: &Hosts, token: &str, expires_at: DateTime<Utc>) -> HeaderValue {
    let max_age = (expires_at - Utc::now()).num_seconds().max(0);
    session_cookie(hosts, token, max_age)
}

/// When a session of a `mode` space, created at `created_at`, expires if used `now`.
pub fn expiry(mode: AccessMode, created_at: DateTime<Utc>, now: DateTime<Utc>) -> DateTime<Utc> {
    match mode {
        AccessMode::Idp => (created_at + IDP_MAX_AGE).min(now + LIFETIME),
        AccessMode::InviteOnly | AccessMode::Open => now + LIFETIME,
    }
}

pub fn clear_cookie(hosts: &Hosts) -> HeaderValue {
    session_cookie(hosts, "", 0)
}

/// The login-binding cookie carrying the OIDC `state`, for `ttl`.
pub fn set_login_cookie(hosts: &Hosts, state: &str, ttl: TimeDelta) -> HeaderValue {
    cookie(
        hosts,
        LOGIN_COOKIE,
        state,
        LOGIN_COOKIE_PATH,
        ttl.num_seconds(),
    )
}

pub fn clear_login_cookie(hosts: &Hosts) -> HeaderValue {
    cookie(hosts, LOGIN_COOKIE, "", LOGIN_COOKIE_PATH, 0)
}

pub fn needs_touch(last_seen: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    now - last_seen >= TOUCH_EVERY
}

/// A new session for `user_id` in a `mode` space; returns the cookie value and its expiry.
pub async fn create(
    db: &impl ConnectionTrait,
    user_id: Uuid,
    mode: AccessMode,
) -> Result<(String, DateTime<Utc>)> {
    let token = token::random()?;
    let now = Utc::now();
    let expires_at = expiry(mode, now, now);
    session::ActiveModel {
        id: Set(Uuid::new_v4()),
        user_id: Set(user_id),
        token_digest: Set(token::digest(&token)),
        created_at: Set(now),
        last_seen_at: Set(now),
        expires_at: Set(expires_at),
    }
    .insert(db)
    .await
    .context("insert session")?;
    Ok((token, expires_at))
}

pub struct Found {
    pub user: user::Model,
    /// `Some(new expiry)`: it moved, the response re-sets the cookie.
    pub touched: Option<DateTime<Utc>>,
}

/// The live session of `token` of a user of `space`, sliding its expiry when
/// due. A session of another space is no session here; in `idp` mode neither
/// is one older than [`IDP_MAX_AGE`] (also one created before the switch).
pub async fn lookup(
    db: &DatabaseConnection,
    token: &str,
    space: &space::Model,
) -> Result<Option<Found>> {
    let now = Utc::now();
    let found = session::Entity::find()
        .filter(session::Column::TokenDigest.eq(token::digest(token)))
        .filter(session::Column::ExpiresAt.gt(now))
        .find_also_related(user::Entity)
        .filter(user::Column::SpaceId.eq(space.id))
        .one(db)
        .await
        .context("look up session")?;
    let Some((s, Some(user))) = found else {
        return Ok(None);
    };
    let limit = expiry(space.access_mode, s.created_at, now);
    if limit <= now {
        return Ok(None);
    }
    let mut touched = None;
    if needs_touch(s.last_seen_at, now) || limit < s.expires_at {
        let mut active: session::ActiveModel = s.into();
        active.last_seen_at = Set(now);
        active.expires_at = Set(limit);
        active.update(db).await.context("touch session")?;
        touched = Some(limit);
    }
    Ok(Some(Found { user, touched }))
}

/// Ends every session of `user_id` (access revoked by the IdP).
pub async fn delete_all(db: &impl ConnectionTrait, user_id: Uuid) -> Result<()> {
    session::Entity::delete_many()
        .filter(session::Column::UserId.eq(user_id))
        .exec(db)
        .await
        .context("delete sessions")?;
    Ok(())
}

pub async fn delete(db: &DatabaseConnection, token: &str) -> Result<()> {
    session::Entity::delete_many()
        .filter(session::Column::TokenDigest.eq(token::digest(token)))
        .exec(db)
        .await
        .context("delete session")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hosts(url: &str) -> Hosts {
        Hosts::new(&url::Url::parse(url).expect("url"))
    }

    #[test]
    fn cookie_attributes() {
        let in_30_days = Utc::now() + LIFETIME + TimeDelta::seconds(1);
        let c = set_cookie(&hosts("https://analysis.example.com"), "tok", in_30_days);
        assert_eq!(
            c.to_str().expect("ascii"),
            "analysis_session=tok; Path=/; Max-Age=2592000; HttpOnly; SameSite=Lax; Secure"
        );
        let dev = set_cookie(&hosts("http://analysis.localhost:5173"), "tok", in_30_days);
        let dev = dev.to_str().expect("ascii");
        assert!(!dev.contains("Domain"), "host-only: {dev}");
        assert!(!dev.contains("Secure"), "{dev}");
        let cleared = clear_cookie(&hosts("https://analysis.example.com"));
        assert!(cleared.to_str().expect("ascii").contains("Max-Age=0"));
    }

    #[test]
    fn login_cookie_is_host_only_and_scoped_to_the_callback() {
        let c = set_login_cookie(
            &hosts("https://analysis.example.com"),
            "st",
            TimeDelta::minutes(10),
        );
        assert_eq!(
            c.to_str().expect("ascii"),
            "analysis_login=st; Path=/api/auth/callback; Max-Age=600; HttpOnly; SameSite=Lax; \
             Secure"
        );
        let cleared = clear_login_cookie(&hosts("http://analysis.localhost:5173"));
        let cleared = cleared.to_str().expect("ascii");
        assert!(cleared.starts_with("analysis_login=;"), "{cleared}");
        assert!(
            cleared.contains("Max-Age=0") && !cleared.contains("Domain"),
            "{cleared}"
        );
    }

    #[test]
    fn reads_the_cookie_among_others() {
        let mut h = HeaderMap::new();
        h.append(
            header::COOKIE,
            HeaderValue::from_static("a=1; analysis_session=abc; b=2"),
        );
        assert_eq!(from_headers(&h), Some("abc"));
        assert_eq!(cookie_value(&h, "b"), Some("2"));
        assert_eq!(cookie_value(&h, "c"), None);
        let mut empty = HeaderMap::new();
        empty.append(
            header::COOKIE,
            HeaderValue::from_static("analysis_session="),
        );
        assert_eq!(from_headers(&empty), None);
        assert_eq!(from_headers(&HeaderMap::new()), None);
    }

    #[test]
    fn idp_sessions_end_24_hours_after_login() {
        let now = Utc::now();
        let created = now - TimeDelta::hours(23);
        assert_eq!(expiry(AccessMode::Idp, created, now), created + IDP_MAX_AGE);
        assert_eq!(expiry(AccessMode::Idp, now, now), now + IDP_MAX_AGE);
        for mode in [AccessMode::Open, AccessMode::InviteOnly] {
            assert_eq!(expiry(mode, created, now), now + LIFETIME);
        }
    }

    #[test]
    fn touch_is_throttled() {
        let now = Utc::now();
        assert!(!needs_touch(now - TimeDelta::minutes(4), now));
        assert!(needs_touch(now - TimeDelta::minutes(5), now));
    }
}
