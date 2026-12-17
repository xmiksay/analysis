//! Browser sessions: an opaque random cookie, only its SHA-256 stored.
//!
//! The cookie's `Domain` is the base host, so it reaches every space
//! subdomain. Lifetime slides: a request after [`TOUCH_EVERY`] pushes the
//! expiry [`LIFETIME`] ahead (in the DB and in the cookie's `Max-Age`).

use anyhow::{Context, Result};
use axum::http::{HeaderMap, HeaderValue, header};
use chrono::{DateTime, TimeDelta, Utc};
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use uuid::Uuid;

use crate::entity::{session, user};
use crate::host::Hosts;
use crate::token;

pub const COOKIE: &str = "analysis_session";
pub const LIFETIME: TimeDelta = TimeDelta::days(30);
/// `last_seen_at` / expiry are written at most this often per session.
pub const TOUCH_EVERY: TimeDelta = TimeDelta::minutes(5);

/// The session cookie's value, if the request carries one.
pub fn from_headers(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE)
        .map(|(_, value)| value)
        .filter(|v| !v.is_empty())
}

fn cookie(hosts: &Hosts, value: &str, max_age: i64) -> HeaderValue {
    let secure = if hosts.is_https() { "; Secure" } else { "" };
    let raw = format!(
        "{COOKIE}={value}; Domain={}; Path=/; Max-Age={max_age}; HttpOnly; SameSite=Lax{secure}",
        hosts.cookie_domain()
    );
    // Token: base64url; domain: a validated DNS name. Both are valid header bytes.
    HeaderValue::from_str(&raw).unwrap_or_else(|_| HeaderValue::from_static(""))
}

pub fn set_cookie(hosts: &Hosts, token: &str) -> HeaderValue {
    cookie(hosts, token, LIFETIME.num_seconds())
}

pub fn clear_cookie(hosts: &Hosts) -> HeaderValue {
    cookie(hosts, "", 0)
}

pub fn needs_touch(last_seen: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    now - last_seen >= TOUCH_EVERY
}

/// A new session for `user_id`; returns the cookie value.
pub async fn create(db: &DatabaseConnection, user_id: Uuid) -> Result<String> {
    let token = token::random()?;
    let now = Utc::now();
    session::ActiveModel {
        id: Set(Uuid::new_v4()),
        user_id: Set(user_id),
        token_digest: Set(token::digest(&token)),
        created_at: Set(now),
        last_seen_at: Set(now),
        expires_at: Set(now + LIFETIME),
    }
    .insert(db)
    .await
    .context("insert session")?;
    Ok(token)
}

pub struct Found {
    pub user: user::Model,
    /// The expiry moved: the response re-sets the cookie.
    pub touched: bool,
}

/// The live session of `token`, sliding its expiry when due.
pub async fn lookup(db: &DatabaseConnection, token: &str) -> Result<Option<Found>> {
    let now = Utc::now();
    let found = session::Entity::find()
        .filter(session::Column::TokenDigest.eq(token::digest(token)))
        .filter(session::Column::ExpiresAt.gt(now))
        .find_also_related(user::Entity)
        .one(db)
        .await
        .context("look up session")?;
    let Some((s, Some(user))) = found else {
        return Ok(None);
    };
    let touched = needs_touch(s.last_seen_at, now);
    if touched {
        let mut active: session::ActiveModel = s.into();
        active.last_seen_at = Set(now);
        active.expires_at = Set(now + LIFETIME);
        active.update(db).await.context("touch session")?;
    }
    Ok(Some(Found { user, touched }))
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
        let c = set_cookie(&hosts("https://analysis.example.com"), "tok");
        assert_eq!(
            c.to_str().expect("ascii"),
            "analysis_session=tok; Domain=analysis.example.com; Path=/; Max-Age=2592000; \
             HttpOnly; SameSite=Lax; Secure"
        );
        let dev = set_cookie(&hosts("http://analysis.localhost:5173"), "tok");
        let dev = dev.to_str().expect("ascii");
        assert!(dev.contains("Domain=analysis.localhost;"), "{dev}");
        assert!(!dev.contains("Secure"), "{dev}");
        let cleared = clear_cookie(&hosts("https://analysis.example.com"));
        assert!(cleared.to_str().expect("ascii").contains("Max-Age=0"));
    }

    #[test]
    fn reads_the_cookie_among_others() {
        let mut h = HeaderMap::new();
        h.append(
            header::COOKIE,
            HeaderValue::from_static("a=1; analysis_session=abc; b=2"),
        );
        assert_eq!(from_headers(&h), Some("abc"));
        let mut empty = HeaderMap::new();
        empty.append(
            header::COOKIE,
            HeaderValue::from_static("analysis_session="),
        );
        assert_eq!(from_headers(&empty), None);
        assert_eq!(from_headers(&HeaderMap::new()), None);
    }

    #[test]
    fn touch_is_throttled() {
        let now = Utc::now();
        assert!(!needs_touch(now - TimeDelta::minutes(4), now));
        assert!(needs_touch(now - TimeDelta::minutes(5), now));
    }
}
