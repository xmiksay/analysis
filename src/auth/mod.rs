//! Who is asking, and from which host.
//!
//! [`layer`] runs for every `/api` route except the probes: it classifies the
//! host (unknown → 404), authenticates the request on a space host (Bearer API
//! token, else the session cookie — both only of that space), enforces the
//! CSRF `Origin` check for cookie-authenticated mutations and stores [`Site`] +
//! [`Auth`] in the request extensions. The base host has no credentials at
//! all. Handlers read them through extractors, never from headers.

pub mod claims;
pub mod clients;
pub mod oidc;
pub mod repo;
pub mod routes;
pub mod service;
pub mod session;

use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::app::AppState;
use crate::error::AppError;
use crate::host::Site;
use crate::space::repo::UserModel;
use crate::space::role::Role;
use crate::space::service::{self as spaces, tokens};

#[derive(Clone, Debug)]
pub enum Actor {
    /// A browser session.
    User(UserModel),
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
    if let Some((token, expires_at)) = touched
        && !res.headers().contains_key(header::SET_COOKIE)
    {
        res.headers_mut().append(
            header::SET_COOKIE,
            session::set_cookie(&state.hosts, &token, expires_at),
        );
    }
    res
}

/// `(session cookie, new expiry)` of a session whose expiry moved: re-set its cookie.
type Touched = Option<(String, DateTime<Utc>)>;

async fn authenticate(state: &AppState, req: &mut Request) -> Result<Touched, AppError> {
    let site = request_authority(req)
        .and_then(|a| state.hosts.classify(&a))
        .ok_or(AppError::NotFound)?;
    let headers = req.headers();
    let mut touched = None;
    let actor = match &site {
        Site::Base => None,
        Site::Space(slug) => {
            authenticate_space(state, req.method(), headers, &site, slug, &mut touched).await?
        }
    };
    req.extensions_mut().insert(site);
    req.extensions_mut().insert(Auth(actor));
    Ok(touched)
}

/// The caller on the space host `slug`, if any; `touched` gets the session
/// cookie when its expiry slid.
async fn authenticate_space(
    state: &AppState,
    method: &Method,
    headers: &HeaderMap,
    site: &Site,
    slug: &str,
    touched: &mut Touched,
) -> Result<Option<Actor>, AppError> {
    if let Some(value) = headers.get(header::AUTHORIZATION) {
        // A Bearer token is valid only on its own space host.
        let token = bearer(value.to_str().unwrap_or_default()).ok_or(AppError::Unauthenticated)?;
        let actor = tokens::authenticate(&state.db, token, slug).await?;
        return Ok(Some(actor.ok_or(AppError::Unauthenticated)?));
    }
    let Some(cookie) = session::from_headers(&state.hosts, headers) else {
        return Ok(None);
    };
    let Some(space) = spaces::by_slug(&state.db, slug).await? else {
        state.oidc.forget_slug(slug);
        return Ok(None);
    };
    Ok(
        match service::lookup_session(&state.db, cookie, &space).await? {
            Some(found) => {
                if is_mutating(method) && !state.hosts.origin_allowed(origin(headers), site) {
                    return Err(AppError::Forbidden);
                }
                if let Some(expires_at) = found.touched {
                    *touched = Some((cookie.to_string(), expires_at));
                }
                Some(Actor::User(found.user))
            }
            None => None,
        },
    )
}

/// HTTP/2 carries the host in the URI, HTTP/1.1 in `Host`.
pub fn request_authority(req: &Request) -> Option<String> {
    authority(req.uri(), req.headers())
}

/// [`request_authority`] of an extractor's request parts.
pub fn request_authority_of(parts: &Parts) -> Option<String> {
    authority(&parts.uri, &parts.headers)
}

fn authority(uri: &axum::http::Uri, headers: &HeaderMap) -> Option<String> {
    uri.authority().map(|a| a.as_str().to_string()).or_else(|| {
        headers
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

/// A logged-in person (session) of this space host, member or not. On the
/// base host 404; API tokens are not users: 401.
pub struct CurrentUser(pub UserModel);

impl<S: Send + Sync> FromRequestParts<S> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, s: &S) -> Result<Self, AppError> {
        SpaceHost::from_request_parts(parts, s).await?;
        match auth(parts) {
            Some(Actor::User(u)) => Ok(Self(u.clone())),
            _ => Err(AppError::Unauthenticated),
        }
    }
}

/// Routes of space hosts only (the slug); on the base host they do not exist.
pub struct SpaceHost(pub String);

impl<S: Send + Sync> FromRequestParts<S> for SpaceHost {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, AppError> {
        match site(parts)? {
            Site::Space(slug) => Ok(Self(slug.clone())),
            Site::Base => Err(AppError::NotFound),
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
