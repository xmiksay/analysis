//! `/api/source-relevance…` and `/api/topics/{slug}/source-relevance…`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::{Origin, Resolver};
use crate::app::AppState;
use crate::domain::kinds::SourceRelevance;
use crate::domain::sql::{Page, Paged};
use crate::domain::topics;
use crate::entity::{source_relevance, topic_source_relevance};
use crate::error::{AppError, ErrorBody};
use crate::extract::{Body, Params};
use crate::space::scope::{Editor, Viewer};

#[derive(Debug, Serialize, ToSchema)]
pub struct DomainRelevance {
    pub domain: String,
    pub relevance: SourceRelevance,
    pub updated_at: DateTime<Utc>,
}

impl From<source_relevance::Model> for DomainRelevance {
    fn from(r: source_relevance::Model) -> Self {
        Self {
            domain: r.domain,
            relevance: r.relevance,
            updated_at: r.updated_at,
        }
    }
}

impl From<topic_source_relevance::Model> for DomainRelevance {
    fn from(r: topic_source_relevance::Model) -> Self {
        Self {
            domain: r.domain,
            relevance: r.relevance,
            updated_at: r.updated_at,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetRelevance {
    pub relevance: SourceRelevance,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// 1–200, default 50.
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EffectiveQuery {
    /// A host name (normalized like the stored domains).
    pub domain: String,
    /// Topic slug; omitted: the space default only.
    pub topic: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OriginKind {
    Topic,
    Space,
    Default,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct EffectiveRelevance {
    /// The normalized domain.
    pub domain: String,
    pub relevance: SourceRelevance,
    /// `topic`: an override of `topic` (the asked one or an ancestor); `space`:
    /// the space default; `default`: nothing configured (`normal`).
    pub origin: OriginKind,
    pub topic: Option<String>,
    /// The configured domain that matched (a suffix of `domain`).
    pub matched: Option<String>,
}

#[utoipa::path(
    operation_id = "list_source_relevance",
    get, path = "/api/source-relevance", tag = "source relevance", params(ListQuery),
    responses((status = 200, description = "Space defaults by domain (viewer+)",
        body = Paged<DomainRelevance>))
)]
pub async fn list_defaults(
    State(state): State<AppState>,
    scope: Viewer,
    Params(q): Params<ListQuery>,
) -> Result<Json<Paged<DomainRelevance>>, AppError> {
    let page = Page::new(q.limit, q.offset)?;
    let base = source_relevance::Entity::find()
        .filter(source_relevance::Column::SpaceId.eq(scope.space_id));
    let total = base.clone().count(&state.db).await?;
    let items = base
        .order_by_asc(source_relevance::Column::Domain)
        .limit(page.limit)
        .offset(page.offset)
        .all(&state.db)
        .await?
        .into_iter()
        .map(DomainRelevance::from)
        .collect();
    Ok(Json(Paged { items, total }))
}

#[utoipa::path(
    operation_id = "set_source_relevance",
    put, path = "/api/source-relevance/{domain}", tag = "source relevance",
    params(("domain" = String, Path)), request_body = SetRelevance,
    responses(
        (status = 200, description = "Space default set (editor+)", body = DomainRelevance),
        (status = 422, description = "`validation` (`domain`)", body = ErrorBody),
    )
)]
pub async fn set_default(
    State(state): State<AppState>,
    scope: Editor,
    Path(raw): Path<String>,
    Body(body): Body<SetRelevance>,
) -> Result<Json<DomainRelevance>, AppError> {
    let domain = super::domain(&raw)?;
    let r = super::set_default(&state.db, scope.space_id, &domain, body.relevance).await?;
    Ok(Json(DomainRelevance::from(r)))
}

#[utoipa::path(
    operation_id = "remove_source_relevance",
    delete, path = "/api/source-relevance/{domain}", tag = "source relevance",
    params(("domain" = String, Path)),
    responses((status = 204, description = "Space default removed (editor+)"))
)]
pub async fn remove_default(
    State(state): State<AppState>,
    scope: Editor,
    Path(raw): Path<String>,
) -> Result<StatusCode, AppError> {
    let domain = super::domain(&raw).map_err(|_| AppError::NotFound)?;
    let res = source_relevance::Entity::delete_by_id((scope.space_id, domain))
        .exec(&state.db)
        .await?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    operation_id = "list_topic_source_relevance",
    get, path = "/api/topics/{slug}/source-relevance", tag = "source relevance",
    params(("slug" = String, Path), ListQuery),
    responses((status = 200, description = "Overrides of this topic only (viewer+)",
        body = Paged<DomainRelevance>))
)]
pub async fn list_overrides(
    State(state): State<AppState>,
    scope: Viewer,
    Path(slug): Path<String>,
    Params(q): Params<ListQuery>,
) -> Result<Json<Paged<DomainRelevance>>, AppError> {
    let page = Page::new(q.limit, q.offset)?;
    let t = topics::find(&state.db, scope.space_id, &slug).await?;
    let base = topic_source_relevance::Entity::find()
        .filter(topic_source_relevance::Column::SpaceId.eq(scope.space_id))
        .filter(topic_source_relevance::Column::TopicId.eq(t.id));
    let total = base.clone().count(&state.db).await?;
    let items = base
        .order_by_asc(topic_source_relevance::Column::Domain)
        .limit(page.limit)
        .offset(page.offset)
        .all(&state.db)
        .await?
        .into_iter()
        .map(DomainRelevance::from)
        .collect();
    Ok(Json(Paged { items, total }))
}

#[utoipa::path(
    operation_id = "set_topic_source_relevance",
    put, path = "/api/topics/{slug}/source-relevance/{domain}", tag = "source relevance",
    params(("slug" = String, Path), ("domain" = String, Path)), request_body = SetRelevance,
    responses(
        (status = 200, description = "Topic override set (editor+)", body = DomainRelevance),
        (status = 422, description = "`validation` (`domain`)", body = ErrorBody),
    )
)]
pub async fn set_override(
    State(state): State<AppState>,
    scope: Editor,
    Path((slug, raw)): Path<(String, String)>,
    Body(body): Body<SetRelevance>,
) -> Result<Json<DomainRelevance>, AppError> {
    let domain = super::domain(&raw)?;
    let r = super::set_override(&state.db, scope.space_id, &slug, &domain, body.relevance).await?;
    Ok(Json(DomainRelevance::from(r)))
}

#[utoipa::path(
    operation_id = "remove_topic_source_relevance",
    delete, path = "/api/topics/{slug}/source-relevance/{domain}", tag = "source relevance",
    params(("slug" = String, Path), ("domain" = String, Path)),
    responses((status = 204, description = "Topic override removed (editor+)"))
)]
pub async fn remove_override(
    State(state): State<AppState>,
    scope: Editor,
    Path((slug, raw)): Path<(String, String)>,
) -> Result<StatusCode, AppError> {
    let t = topics::find(&state.db, scope.space_id, &slug).await?;
    let domain = super::domain(&raw).map_err(|_| AppError::NotFound)?;
    let res = topic_source_relevance::Entity::delete_many()
        .filter(topic_source_relevance::Column::SpaceId.eq(scope.space_id))
        .filter(topic_source_relevance::Column::TopicId.eq(t.id))
        .filter(topic_source_relevance::Column::Domain.eq(domain))
        .exec(&state.db)
        .await?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    operation_id = "effective_source_relevance",
    get, path = "/api/source-relevance/effective", tag = "source relevance",
    params(EffectiveQuery),
    responses(
        (status = 200, description = "Effective relevance of a domain (viewer+)",
            body = EffectiveRelevance),
        (status = 422, description = "`validation` (`domain`)", body = ErrorBody),
    )
)]
pub async fn effective(
    State(state): State<AppState>,
    scope: Viewer,
    Params(q): Params<EffectiveQuery>,
) -> Result<Json<EffectiveRelevance>, AppError> {
    let domain = super::domain(&q.domain)?;
    let topic = match q.topic.as_deref() {
        Some(slug) => Some(topics::find(&state.db, scope.space_id, slug).await?),
        None => None,
    };
    let resolver = Resolver::load(&state.db, scope.space_id).await?;
    let e = resolver.resolve(&domain, topic.as_ref().map(|t| t.id));
    let (origin, topic) = match e.origin {
        Origin::Topic(id) => {
            let all = topics::all(&state.db, scope.space_id).await?;
            let slug = all.into_iter().find(|t| t.id == id).map(|t| t.slug);
            (OriginKind::Topic, slug)
        }
        Origin::Space => (OriginKind::Space, None),
        Origin::Default => (OriginKind::Default, None),
    };
    Ok(Json(EffectiveRelevance {
        domain,
        relevance: e.relevance,
        origin,
        topic,
        matched: e.matched,
    }))
}
