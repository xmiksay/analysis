//! `/api/shares…` (space hosts, viewer+) and `GET /api/export/pdf`.

use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bytes::Bytes;

use super::service::{self, export, freeze::Sources};
use super::{ExportQuery, NewShare, ShareInput, ShareSaved, ShareSummary, ShareView, SharesQuery};
use crate::app::AppState;
use crate::attachments::file;
use crate::domain::paging::Paged;
use crate::error::{AppError, ErrorBody};
use crate::extract::{self, Body, Params};
use crate::space::scope::Viewer;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/shares", get(list).post(create))
        .route("/shares/{id}", get(get_one).put(put).delete(delete))
        .route("/shares/{id}/refresh", post(refresh))
        .route("/export/pdf", get(export_pdf))
}

/// What a snapshot reads its images with.
pub(crate) fn sources(state: &AppState) -> Sources<'_> {
    Sources {
        db: &state.db,
        fetcher: &state.fetcher,
        slots: &state.media_slots,
        storage: state.storage.as_ref(),
        render: &state.render,
    }
}

fn view(state: &AppState, s: super::repo::ShareModel) -> ShareView {
    ShareView::new(s, &state.hosts.base_url())
}

/// The file name of a PDF of `title`: always ending in `.pdf`.
fn pdf_name(title: &str) -> String {
    let base: String = title.replace(['/', '\\'], "-").chars().take(200).collect();
    format!("{}.pdf", file::filename(&base, "document"))
}

/// A PDF download named after `title`: sandboxed, never sniffed.
pub(crate) fn pdf_response(title: &str, pdf: Bytes, cache: &'static str) -> Response {
    let name = pdf_name(title);
    let mut res = pdf.into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/pdf"),
    );
    if let Ok(v) = HeaderValue::from_str(&file::disposition(&name)) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(crate::media::routes::CSP),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    res
}

#[utoipa::path(
    operation_id = "list_shares",
    get, path = "/api/shares", tag = "shares", params(SharesQuery),
    responses(
        (status = 200, description = "Newest first, not the expired ones (deleted by the \
            hourly cleanup) (viewer+)", body = Paged<ShareSummary>),
        (status = 422, description = "`validation` (`limit`; `kind` = `required` with `key`; \
            `key` = `invalid`)", body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    scope: Viewer,
    Params(q): Params<SharesQuery>,
) -> Result<Json<Paged<ShareSummary>>, AppError> {
    let page = service::list(&state.db, scope.space_id, &q).await?;
    let base = state.hosts.base_url();
    Ok(Json(Paged {
        items: page
            .items
            .iter()
            .map(|s| ShareSummary::new(s, &base))
            .collect(),
        total: page.total,
    }))
}

#[utoipa::path(
    operation_id = "create_share",
    post, path = "/api/shares", tag = "shares", request_body = NewShare,
    responses(
        (status = 201, description = "A snapshot of the record's current version: record links \
            as plain text, its images frozen (`warnings`: images left out) (viewer+)",
            body = ShareSaved),
        (status = 422, description = "`validation` (`key` = `unknown` / `too_large`, \
            `expires_at` = `in_past`), `too_many_shares` (1000 per space)", body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    scope: Viewer,
    Body(input): Body<NewShare>,
) -> Result<(StatusCode, Json<ShareSaved>), AppError> {
    let (s, warnings) = service::create(sources(&state), &scope, input).await?;
    let share = view(&state, s);
    Ok((StatusCode::CREATED, Json(ShareSaved { share, warnings })))
}

#[utoipa::path(
    operation_id = "get_share",
    get, path = "/api/shares/{id}", tag = "shares", params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "The share with its snapshot (viewer+)", body = ShareView),
        (status = 404, description = "No such share (or expired)", body = ErrorBody),
    )
)]
pub async fn get_one(
    State(state): State<AppState>,
    scope: Viewer,
    Path(id): Path<String>,
) -> Result<Json<ShareView>, AppError> {
    let s = service::get(&state.db, scope.space_id, extract::id(&id)?).await?;
    Ok(Json(view(&state, s)))
}

#[utoipa::path(
    operation_id = "update_share",
    put, path = "/api/shares/{id}", tag = "shares", params(("id" = Uuid, Path)),
    request_body = ShareInput,
    responses(
        (status = 200, description = "The expiry merged (omitted: kept, `null`: never) (viewer+)",
            body = ShareView),
        (status = 404, description = "No such share", body = ErrorBody),
        (status = 422, description = "`validation` (`expires_at` = `in_past`)", body = ErrorBody),
    )
)]
pub async fn put(
    State(state): State<AppState>,
    scope: Viewer,
    Path(id): Path<String>,
    Body(input): Body<ShareInput>,
) -> Result<Json<ShareView>, AppError> {
    let s = service::update(&state.db, scope.space_id, extract::id(&id)?, input).await?;
    Ok(Json(view(&state, s)))
}

#[utoipa::path(
    operation_id = "remove_share",
    delete, path = "/api/shares/{id}", tag = "shares", params(("id" = Uuid, Path)),
    responses(
        (status = 204, description = "Revoked: the link answers 404 at once (viewer+)"),
        (status = 404, description = "No such share", body = ErrorBody),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    scope: Viewer,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    service::delete(&state.db, scope.space_id, extract::id(&id)?).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    operation_id = "refresh_share",
    post, path = "/api/shares/{id}/refresh", tag = "shares", params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "A new snapshot of the record's current version under the \
            same token; the stored PDF is dropped (viewer+)", body = ShareSaved),
        (status = 404, description = "No such share", body = ErrorBody),
        (status = 409, description = "`origin_gone`: the record was deleted", body = ErrorBody),
    )
)]
pub async fn refresh(
    State(state): State<AppState>,
    scope: Viewer,
    Path(id): Path<String>,
) -> Result<Json<ShareSaved>, AppError> {
    let id = extract::id(&id)?;
    let (s, warnings) = service::refresh(sources(&state), scope.space_id, id).await?;
    let share = view(&state, s);
    Ok(Json(ShareSaved { share, warnings }))
}

#[utoipa::path(
    operation_id = "export_pdf",
    get, path = "/api/export/pdf", tag = "shares", params(ExportQuery),
    responses(
        (status = 200, description = "The record's current version as a PDF download (record \
            links as text, its images embedded; rendered now, not stored) (viewer+)",
            content_type = "application/pdf", body = String),
        (status = 404, description = "No such record", body = ErrorBody),
        (status = 503, description = "`pdf_unavailable`: no PDF service configured, or it is \
            busy or failing", body = ErrorBody),
    )
)]
pub async fn export_pdf(
    State(state): State<AppState>,
    scope: Viewer,
    Params(q): Params<ExportQuery>,
) -> Result<Response, AppError> {
    let doc = export::pdf(
        sources(&state),
        state.pdf.as_ref(),
        scope.space_id,
        q.kind,
        &q.key,
    )
    .await?;
    Ok(pdf_response(&doc.title, doc.pdf, "no-store"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pdf_is_named_safely_and_always_pdf() {
        let title = "x filename*=UTF-8''evil.html; y";
        assert_eq!(pdf_name(title), "x filename*=UTF-8''evil.html; y.pdf");
        let res = pdf_response(title, Bytes::from_static(b"%PDF-"), "no-store");
        let d = res.headers()[header::CONTENT_DISPOSITION]
            .to_str()
            .expect("ascii");
        assert_eq!(
            d,
            "attachment; filename=\"x filename__UTF-8__evil.html_ y.pdf\"; \
             filename*=UTF-8''x%20filename%2A%3DUTF-8%27%27evil.html%3B%20y.pdf"
        );
        assert_eq!(pdf_name(" / "), "-.pdf");
        assert_eq!(pdf_name(""), "document.pdf");
    }
}
