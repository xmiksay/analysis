//! Login through the space's own OIDC provider, logout, the current user and
//! the SPA's boot context. Login starts and finishes on the space host.

use std::sync::Arc;

use anyhow::Context as _;
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{AppendHeaders, IntoResponse, Redirect, Response};
use chrono::{DateTime, TimeDelta, Utc};
use sea_orm::sea_query::OnConflict;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, Set, TransactionTrait};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::app::AppState;
use crate::auth::oidc::Oidc;
use crate::auth::{Actor, Auth, CurrentUser, SpaceHost, session};
use crate::entity::{login_state, space, user};
use crate::error::{AppError, ErrorBody};
use crate::host::Site;
use crate::space::role::Role;
use crate::space::{SpaceInfo, access, scope};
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

/// What the SPA needs to boot: which host it runs on and, on a space host,
/// who is logged in there and the space + their role (only for members).
#[derive(Debug, Serialize, ToSchema)]
pub struct Context {
    pub kind: SiteKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<UserInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
}

#[utoipa::path(
    get, path = "/api/context", tag = "auth",
    responses((status = 200, description = "Boot context of the SPA; `{kind: \"base\"}` on the \
        base host", body = Context))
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
async fn space_by_slug(state: &AppState, slug: &str) -> Result<space::Model, AppError> {
    let found = space::Entity::find()
        .filter(space::Column::Slug.eq(slug))
        .one(&state.db)
        .await?;
    found.ok_or_else(|| {
        state.oidc.forget_slug(slug);
        AppError::NotFound
    })
}

fn oidc_of(state: &AppState, space: &space::Model) -> Result<Arc<Oidc>, AppError> {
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
    login_state::Entity::insert(login_state::ActiveModel {
        state: Set(state_value),
        space_id: Set(space.id),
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
    // Consumed whatever happens next: a state is single-use, and only its own space finishes it.
    let pending = login_state::Entity::delete_many()
        .filter(login_state::Column::State.eq(&state_value))
        .filter(login_state::Column::SpaceId.eq(space.id))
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
    let oidc = oidc_of(state, &space)?;
    let claims = oidc
        .finish(&code, &pending.pkce_verifier, &pending.nonce)
        .await?;

    let now = Utc::now();
    let txn = state.db.begin().await.context("begin")?;
    let user = user::Entity::insert(user::ActiveModel {
        id: Set(Uuid::new_v4()),
        space_id: Set(space.id),
        issuer: Set(oidc.issuer().to_string()),
        subject: Set(claims.sub),
        email: Set(claims.email),
        email_verified: Set(claims.email_verified),
        name: Set(claims.name),
        role: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        last_login_at: Set(Some(now)),
    })
    .on_conflict(
        OnConflict::columns([
            user::Column::SpaceId,
            user::Column::Issuer,
            user::Column::Subject,
        ])
        .update_columns([
            user::Column::Email,
            user::Column::EmailVerified,
            user::Column::Name,
            user::Column::UpdatedAt,
            user::Column::LastLoginAt,
        ])
        .to_owned(),
    )
    .exec_with_returning(&txn)
    .await
    .context("upsert user")?;
    let user = access::on_login(&txn, &space, user, &claims.roles).await?;
    let (token, expires_at) = session::create(&txn, user.id, space.access_mode).await?;
    txn.commit().await.context("commit login")?;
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
        session::delete(&state.db, token).await?;
    }
    Ok((
        StatusCode::NO_CONTENT,
        [(header::SET_COOKIE, session::clear_cookie(&state.hosts))],
    )
        .into_response())
}
