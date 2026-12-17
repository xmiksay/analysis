//! Login (OIDC), logout, the current user and the SPA's boot context.

use anyhow::Context as _;
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{AppendHeaders, IntoResponse, Redirect, Response};
use chrono::{TimeDelta, Utc};
use sea_orm::sea_query::OnConflict;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, Set};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::app::AppState;
use crate::auth::{Actor, Auth, BaseHost, CurrentUser, session};
use crate::entity::{login_state, user};
use crate::error::{AppError, ErrorBody};
use crate::host::Site;
use crate::space::role::Role;
use crate::space::{SpaceInfo, scope};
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

impl From<&user::Model> for UserInfo {
    fn from(u: &user::Model) -> Self {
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

/// What the SPA needs to boot: which host it runs on, who is logged in and,
/// on a space host, the space and the caller's role (only for members).
#[derive(Debug, Serialize, ToSchema)]
pub struct Context {
    pub kind: SiteKind,
    /// The base host's URL (login, "my spaces").
    pub base_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<UserInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
}

#[utoipa::path(
    get, path = "/api/context", tag = "auth",
    responses((status = 200, description = "Boot context of the SPA", body = Context))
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
    let found = scope::find(&state.db, &site, actor.as_ref()).await?;
    Ok(Json(Context {
        kind: match site {
            Site::Base => SiteKind::Base,
            Site::Space(_) => SiteKind::Space,
        },
        base_url: state.hosts.base_url(),
        user,
        role: found.as_ref().map(|(s, _)| s.role),
        space: found.map(|(_, s)| SpaceInfo::from(&s)),
    }))
}

#[utoipa::path(
    get, path = "/api/me", tag = "auth",
    responses(
        (status = 200, description = "The logged-in user", body = UserInfo),
        (status = 401, description = "`unauthenticated`", body = ErrorBody),
    )
)]
pub async fn me(CurrentUser(user): CurrentUser) -> Json<UserInfo> {
    Json(UserInfo::from(&user))
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct LoginQuery {
    /// Where to go after login: a URL on the base host or a space host (default: base host).
    pub return_to: Option<String>,
}

#[utoipa::path(
    get, path = "/api/auth/login", tag = "auth", params(LoginQuery),
    responses(
        (status = 303, description = "Redirect to the OpenID provider; sets the host-only \
            `analysis_login` cookie binding the login to this browser"),
        (status = 422, description = "`return_to` is not one of our hosts", body = ErrorBody),
        (status = 503, description = "The provider's discovery failed", body = ErrorBody),
    )
)]
pub async fn login(
    _: BaseHost,
    State(state): State<AppState>,
    Query(q): Query<LoginQuery>,
) -> Result<Response, AppError> {
    let raw = q.return_to.as_deref().unwrap_or("/");
    let return_to = state
        .hosts
        .return_to(raw)
        .ok_or_else(|| AppError::field("return_to", "invalid"))?;
    let (state_value, nonce, verifier) = (token::random()?, token::random()?, token::random()?);
    let url = state
        .oidc
        .authorize_url(&state_value, &nonce, &token::pkce_challenge(&verifier))
        .await
        .map_err(AppError::Unavailable)?;
    let cookie = session::set_login_cookie(&state.hosts, &state_value, LOGIN_TTL);
    login_state::Entity::insert(login_state::ActiveModel {
        state: Set(state_value),
        nonce: Set(nonce),
        pkce_verifier: Set(verifier),
        return_to: Set(return_to),
        expires_at: Set(Utc::now() + LOGIN_TTL),
    })
    .exec(&state.db)
    .await?;
    Ok(([(header::SET_COOKIE, cookie)], Redirect::to(&url)).into_response())
}

#[derive(Debug, Deserialize, IntoParams)]
pub struct CallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    /// Set by the provider when the user cancelled or the request was refused.
    pub error: Option<String>,
}

#[utoipa::path(
    get, path = "/api/auth/callback", tag = "auth", params(CallbackQuery),
    responses((status = 303, description = "Logged in → `return_to` with the session cookie; \
        any failure (also a missing or different `analysis_login` cookie) → the base host with \
        `?login=failed`"))
)]
pub async fn callback(
    _: BaseHost,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CallbackQuery>,
) -> Response {
    let bound = session::cookie_value(&headers, session::LOGIN_COOKIE);
    let clear = (
        header::SET_COOKIE,
        session::clear_login_cookie(&state.hosts),
    );
    match finish_login(&state, bound, q).await {
        Ok((return_to, token)) => (
            AppendHeaders([
                clear,
                (
                    header::SET_COOKIE,
                    session::set_cookie(&state.hosts, &token),
                ),
            ]),
            Redirect::to(&return_to),
        )
            .into_response(),
        Err(e) => {
            tracing::warn!(error = %format!("{e:#}"), "login failed");
            let failed = format!("{}/?login=failed", state.hosts.base_url());
            (AppendHeaders([clear]), Redirect::to(&failed)).into_response()
        }
    }
}

/// `(return_to, session token)`. `bound` is the `analysis_login` cookie.
async fn finish_login(
    state: &AppState,
    bound: Option<&str>,
    q: CallbackQuery,
) -> anyhow::Result<(String, String)> {
    let state_value = q.state.context("callback without state")?;
    // Checked before the row is consumed, so a callback from another browser (login
    // CSRF) cannot use up a pending login either.
    let bound = bound.context("callback without the login cookie")?;
    anyhow::ensure!(
        token::eq_ct(bound.as_bytes(), state_value.as_bytes()),
        "login cookie does not match the state"
    );
    // Consumed whatever happens next: a state is single-use.
    let pending = login_state::Entity::delete_many()
        .filter(login_state::Column::State.eq(&state_value))
        .exec_with_returning(&state.db)
        .await
        .context("consume login state")?
        .into_iter()
        .next()
        .context("unknown or used login state")?;
    anyhow::ensure!(pending.expires_at > Utc::now(), "login state expired");
    if let Some(error) = q.error {
        let error: String = error.chars().take(PROVIDER_ERROR_MAX).collect();
        anyhow::bail!("provider refused the login: {error:?}");
    }
    let code = q.code.context("callback without code")?;
    let claims = state
        .oidc
        .finish(&code, &pending.pkce_verifier, &pending.nonce)
        .await?;

    let now = Utc::now();
    let user = user::Entity::insert(user::ActiveModel {
        id: Set(Uuid::new_v4()),
        issuer: Set(state.oidc.issuer().to_string()),
        subject: Set(claims.sub),
        email: Set(claims.email),
        email_verified: Set(claims.email_verified),
        name: Set(claims.name),
        created_at: Set(now),
        updated_at: Set(now),
    })
    .on_conflict(
        OnConflict::columns([user::Column::Issuer, user::Column::Subject])
            .update_columns([
                user::Column::Email,
                user::Column::EmailVerified,
                user::Column::Name,
                user::Column::UpdatedAt,
            ])
            .to_owned(),
    )
    .exec_with_returning(&state.db)
    .await
    .context("upsert user")?;
    let token = session::create(&state.db, user.id).await?;
    tracing::info!(user = %user.id, "logged in");
    Ok((pending.return_to, token))
}

#[utoipa::path(
    post, path = "/api/auth/logout", tag = "auth",
    responses((status = 204, description = "Session ended, cookie cleared"))
)]
pub async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    if let Some(token) = session::from_headers(&headers) {
        session::delete(&state.db, token).await?;
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, session::clear_cookie(&state.hosts))],
    )
        .into_response())
}
