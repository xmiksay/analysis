//! Who is asking, and from which host.
//!
//! [`layer`] runs for every `/api` route except the probes: it classifies the
//! host (unknown → 404), authenticates the request (Bearer API token, else the
//! session cookie), enforces the CSRF `Origin` check for cookie-authenticated
//! mutations and stores [`Site`] + [`Auth`] in the request extensions.
//! Handlers read them through extractors, never from headers.

pub mod oidc;
pub mod routes;
pub mod session;

use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use uuid::Uuid;

use crate::app::AppState;
use crate::entity::user;
use crate::error::AppError;
use crate::host::Site;
use crate::space::role::Role;
use crate::space::tokens;

#[derive(Clone, Debug)]
pub enum Actor {
    /// A browser session.
    User(user::Model),
    /// An API token; only ever valid on its own space's host.
    Token {
        id: Uuid,
        space_id: Uuid,
        role: Role,
    },
}

/// The authenticated caller of this request, if any.
#[derive(Clone, Debug)]
pub struct Auth(pub Option<Actor>);

pub async fn layer(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let touched = match authenticate(&state, &mut req).await {
        Ok(touched) => touched,
        Err(e) => return e.into_response(),
    };
    let mut res = next.run(req).await;
    // A handler that sets the cookie itself (logout) wins over the refresh.
    if let Some(token) = touched
        && !res.headers().contains_key(header::SET_COOKIE)
    {
        res.headers_mut().append(
            header::SET_COOKIE,
            session::set_cookie(&state.hosts, &token),
        );
    }
    res
}

/// `Ok(Some(token))`: the session's expiry slid, re-set its cookie.
async fn authenticate(state: &AppState, req: &mut Request) -> Result<Option<String>, AppError> {
    let site = request_authority(req)
        .and_then(|a| state.hosts.classify(&a))
        .ok_or(AppError::NotFound)?;
    let headers = req.headers();
    let mut touched = None;
    let actor = if let Some(value) = headers.get(header::AUTHORIZATION) {
        // A Bearer token is valid only on its own space host, never on the base host.
        let token = bearer(value.to_str().unwrap_or_default()).ok_or(AppError::Unauthenticated)?;
        let Site::Space(slug) = &site else {
            return Err(AppError::Unauthenticated);
        };
        let actor = tokens::authenticate(&state.db, token, slug).await?;
        Some(actor.ok_or(AppError::Unauthenticated)?)
    } else if let Some(cookie) = session::from_headers(headers) {
        match session::lookup(&state.db, cookie).await? {
            Some(found) => {
                if is_mutating(req.method()) && !state.hosts.origin_allowed(origin(headers), &site)
                {
                    return Err(AppError::Forbidden);
                }
                if found.touched {
                    touched = Some(cookie.to_string());
                }
                Some(Actor::User(found.user))
            }
            None => None,
        }
    } else {
        None
    };
    req.extensions_mut().insert(site);
    req.extensions_mut().insert(Auth(actor));
    Ok(touched)
}

/// HTTP/2 carries the host in the URI, HTTP/1.1 in `Host`.
fn request_authority(req: &Request) -> Option<String> {
    req.uri()
        .authority()
        .map(|a| a.as_str().to_string())
        .or_else(|| {
            req.headers()
                .get(header::HOST)
                .and_then(|h| h.to_str().ok())
                .map(str::to_string)
        })
}

fn bearer(value: &str) -> Option<&str> {
    let (scheme, token) = value.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| token.trim())
        .filter(|t| !t.is_empty())
}

fn origin(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::ORIGIN).and_then(|v| v.to_str().ok())
}

fn is_mutating(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// The host classification of this request (set by [`layer`]).
pub fn site(parts: &Parts) -> Result<&Site, AppError> {
    parts.extensions.get::<Site>().ok_or(AppError::NotFound)
}

pub fn auth(parts: &Parts) -> Option<&Actor> {
    parts.extensions.get::<Auth>().and_then(|a| a.0.as_ref())
}

/// A logged-in person (session). API tokens are not users: 401.
pub struct CurrentUser(pub user::Model);

impl<S: Send + Sync> FromRequestParts<S> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, AppError> {
        match auth(parts) {
            Some(Actor::User(u)) => Ok(Self(u.clone())),
            _ => Err(AppError::Unauthenticated),
        }
    }
}

/// Routes of the base host only; on a space host they do not exist.
pub struct BaseHost;

impl<S: Send + Sync> FromRequestParts<S> for BaseHost {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, AppError> {
        match site(parts)? {
            Site::Base => Ok(Self),
            Site::Space(_) => Err(AppError::NotFound),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bearer_scheme_case_insensitively() {
        assert_eq!(bearer("Bearer abc"), Some("abc"));
        assert_eq!(bearer("bearer abc "), Some("abc"));
        assert_eq!(bearer("Basic abc"), None);
        assert_eq!(bearer("Bearer "), None);
        assert_eq!(bearer("Bearer"), None);
    }

    #[test]
    fn safe_methods_are_not_mutating() {
        assert!(!is_mutating(&Method::GET));
        assert!(!is_mutating(&Method::HEAD));
        for m in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            assert!(is_mutating(&m), "{m}");
        }
    }
}
