//! Login through the space's own OIDC provider, logout, the current user and
//! the SPA's boot context. Login starts and finishes on the space host.

use std::sync::Arc;

use anyhow::Context as _;
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{AppendHeaders, IntoResponse, Redirect, Response};
use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::app::AppState;
use crate::auth::oidc::Oidc;
use crate::auth::service::{self, PendingLogin};
use crate::auth::{Actor, Auth, CurrentUser, SpaceHost, session};
use crate::build_info::{self, BuildInfo};
use crate::error::{AppError, ErrorBody};
use crate::host::Site;
use crate::space::SpaceInfo;
use crate::space::repo::{SpaceModel, UserModel};
use crate::space::role::Role;
use crate::space::service as spaces;
use crate::token;

/// How long a started login may take at the provider.
const LOGIN_TTL: TimeDelta = TimeDelta::minutes(10);
/// A provider's `error` is attacker-controlled text: logged escaped and cut to this many chars.
const PROVIDER_ERROR_MAX: usize = 100;

#[derive(Debug, Serialize, ToSchema)]
pub struct UserInfo {
    pub id: Uuid,
    pub email: Option<String>,
    pub name: Option<String>,
}

impl From<&UserModel> for UserInfo {
    fn from(u: &UserModel) -> Self {
        Self {
            id: u.id,
            email: u.email.clone(),
            name: u.name.clone(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum SiteKind {
    Base,
    Space,
}

/// What the SPA needs to boot: which host it runs on and, on a space host,
/// who is logged in there and the space + their role (only for members);
/// on every host the deployed build (the footer).
#[derive(Debug, Serialize, ToSchema)]
pub struct Context {
    pub kind: SiteKind,
    pub build: BuildInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<UserInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
}

#[utoipa::path(
    get, path = "/api/context", tag = "auth",
    responses((status = 200, description = "Boot context of the SPA; `{kind: \"base\", build}` \
        on the base host", body = Context))
)]
pub async fn context(
    State(state): State<AppState>,
    axum::Extension(site): axum::Extension<Site>,
    axum::Extension(Auth(actor)): axum::Extension<Auth>,
) -> Result<Json<Context>, AppError> {
    let user = match &actor {
        Some(Actor::User(u)) => Some(UserInfo::from(u)),
        _ => None,
    };
    let found = spaces::find_scope(&state.db, &site, actor.as_ref()).await?;
    Ok(Json(Context {
        kind: match site {
            Site::Base => SiteKind::Base,
            Site::Space(_) => SiteKind::Space,
        },
        build: build_info::current(),
        user,
        role: found.as_ref().map(|(s, _)| s.role),
        space: found.map(|(_, s)| SpaceInfo::from(&s)),
    }))
}

#[utoipa::path(
    get, path = "/api/me", tag = "auth",
    responses(
        (status = 200, description = "The logged-in user of this space host", body = UserInfo),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
    )
)]
pub async fn me(CurrentUser(user): CurrentUser) -> Json<UserInfo> {
    Json(UserInfo::from(&user))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LoginQuery {
    /// Where to go after login: a path on this space host (default `/`).
    pub return_to: Option<String>,
}

/// The space of `slug`; when there is none, its cached OIDC client (if any) goes too.
async fn space_by_slug(state: &AppState, slug: &str) -> Result<SpaceModel, AppError> {
    let found = spaces::by_slug(&state.db, slug).await?;
    found.ok_or_else(|| {
        state.oidc.forget_slug(slug);
        AppError::NotFound
    })
}

fn oidc_of(state: &AppState, space: &SpaceModel) -> Result<Arc<Oidc>, AppError> {
    state.oidc.get(
        space,
        &state.key,
        &state.hosts,
        state.allow_private_endpoints,
    )
}

#[utoipa::path(
    get, path = "/api/auth/login", tag = "auth", params(LoginQuery),
    responses(
        (status = 303, description = "Redirect to the space's OpenID provider; sets the host-only \
            `analysis_login` cookie binding the login to this browser"),
        (status = 404, description = "Base host, or no such space", body = ErrorBody),
        (status = 422, description = "`return_to` is not a path", body = ErrorBody),
        (status = 503, description = "`unavailable`: the provider's discovery failed (also an \
            endpoint refused by the egress rule), or the stored client secret cannot be decrypted", body = ErrorBody),
    )
)]
pub async fn login(
    SpaceHost(slug): SpaceHost,
    State(state): State<AppState>,
    Query(q): Query<LoginQuery>,
) -> Result<Response, AppError> {
    let space = space_by_slug(&state, &slug).await?;
    let return_to = state
        .hosts
        .return_to(&slug, q.return_to.as_deref().unwrap_or("/"))
        .ok_or_else(|| AppError::field("return_to", "invalid"))?;
    let (state_value, nonce, verifier) = (token::random()?, token::random()?, token::random()?);
    let oidc = oidc_of(&state, &space)?;
    let url = oidc
        .authorize_url(&state_value, &nonce, &token::pkce_challenge(&verifier))
        .await
        .map_err(AppError::Unavailable)?;
    let cookie = session::set_login_cookie(&state.hosts, &state_value, LOGIN_TTL);
    let pending = PendingLogin {
        state: state_value,
        nonce,
        pkce_verifier: verifier,
        return_to,
    };
    service::start_login(&state.db, space.id, pending, LOGIN_TTL).await?;
    Ok(([(header::SET_COOKIE, cookie)], Redirect::to(&url)).into_response())
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    /// Set by the provider when the user cancelled or the request was refused.
    pub error: Option<String>,
}

#[utoipa::path(
    get, path = "/api/auth/callback", tag = "auth", params(CallbackQuery),
    responses(
        (status = 303, description = "Logged in → `return_to` with the session cookie; any \
            failure (also a missing or different `analysis_login` cookie, or a login started on \
            another host) → `/?login=failed` on this space host"),
        (status = 404, description = "Base host", body = ErrorBody),
    )
)]
pub async fn callback(
    SpaceHost(slug): SpaceHost,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CallbackQuery>,
) -> Response {
    let bound = session::cookie_value(&headers, session::LOGIN_COOKIE);
    let clear = (
        header::SET_COOKIE,
        session::clear_login_cookie(&state.hosts),
    );
    match finish_login(&state, &slug, bound, q).await {
        Ok((return_to, token, expires_at)) => (
            AppendHeaders([
                clear,
                (
                    header::SET_COOKIE,
                    session::set_cookie(&state.hosts, &token, expires_at),
                ),
            ]),
            Redirect::to(&return_to),
        )
            .into_response(),
        Err(e) => {
            tracing::warn!(space = %slug, error = %format!("{e:#}"), "login failed");
            let failed = format!("{}/?login=failed", state.hosts.space_url(&slug));
            (AppendHeaders([clear]), Redirect::to(&failed)).into_response()
        }
    }
}

/// `(return_to, session token, its expiry)`. `bound` is the `analysis_login` cookie.
async fn finish_login(
    state: &AppState,
    slug: &str,
    bound: Option<&str>,
    q: CallbackQuery,
) -> anyhow::Result<(String, String, DateTime<Utc>)> {
    let state_value = q.state.context("callback without state")?;
    // Checked before the row is consumed, so a callback from another browser (login
    // CSRF) cannot use up a pending login either.
    let bound = bound.context("callback without the login cookie")?;
    anyhow::ensure!(
        token::eq_ct(bound.as_bytes(), state_value.as_bytes()),
        "login cookie does not match the state"
    );
    let space = space_by_slug(state, slug).await?;
    let pending = service::consume_login(&state.db, space.id, &state_value).await?;
    if let Some(error) = q.error {
        let error: String = error.chars().take(PROVIDER_ERROR_MAX).collect();
        anyhow::bail!("provider refused the login: {error:?}");
    }
    let code = q.code.context("callback without code")?;
    let oidc = oidc_of(state, &space)?;
    let claims = oidc
        .finish(&code, &pending.pkce_verifier, &pending.nonce)
        .await?;

    let (user, token, expires_at) =
        service::complete_login(&state.db, &space, oidc.issuer(), claims).await?;
    tracing::info!(space = %space.slug, user = %user.id, "logged in");
    Ok((pending.return_to, token, expires_at))
}

#[utoipa::path(
    post, path = "/api/auth/logout", tag = "auth",
    responses(
        (status = 204, description = "Session ended, cookie cleared"),
        (status = 404, description = "Base host", body = ErrorBody),
    )
)]
pub async fn logout(
    _: SpaceHost,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    if let Some(token) = session::from_headers(&state.hosts, &headers) {
        service::end_session(&state.db, token).await?;
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, session::clear_cookie(&state.hosts))],
    )
        .into_response())
}
