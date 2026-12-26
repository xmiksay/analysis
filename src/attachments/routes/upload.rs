//! `POST /api/attachments` (multipart) and the download of `from-url`.
//! A file is buffered whole (≤ 50 MiB): at most [`UPLOADS`] uploads and
//! downloads run at once per process (`AppState::uploads`); an upload's body
//! must arrive within [`READ_TIMEOUT`], so a slow client cannot keep a slot.

use std::time::Duration;

use axum::Json;
use axum::extract::multipart::{Field, MultipartError, MultipartRejection};
use axum::extract::{Multipart, State};
use axum::http::StatusCode;
use bytes::{Bytes, BytesMut};
use tokio::sync::OwnedSemaphorePermit;

use super::super::service::{self, save};
use super::super::{AttachmentView, FILE_MAX_BYTES, STORAGE_NOT_CONFIGURED, UploadForm, file};
use crate::app::AppState;
use crate::domain::kinds::AttachmentSource;
use crate::domain::tags::Saved;
use crate::domain::validate;
use crate::error::{AppError, ErrorBody};
use crate::extract::upsert_status;
use crate::ingest::Fetcher;
use crate::ingest::fetch::{Conditional, FetchError, Fetched, Headers, Target};
use crate::space::scope::Editor;
use crate::storage::Storage;

/// Uploads / downloads buffered at once per process.
pub const UPLOADS: usize = 3;
/// How long a request waits for one (then `503 busy`).
const WAIT: Duration = Duration::from_secs(30);
/// How long an upload's body may take once it holds a slot (then `408`).
pub const READ_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// The body limit of the upload route: the file and the other parts.
pub const BODY_MAX: usize = FILE_MAX_BYTES + 1024 * 1024;
/// A text part (title, description, a tag).
const TEXT_MAX: usize = 64 * 1024;

/// Where an editor's upload goes.
pub fn target<'a>(state: &'a AppState, storage: &'a Storage, scope: &Editor) -> save::Target<'a> {
    save::Target {
        db: &state.db,
        storage,
        temp_dir: &state.temp_dir,
        space_id: scope.space_id,
    }
}

/// One of the [`UPLOADS`]; `503 busy` after [`WAIT`].
pub async fn permit(state: &AppState) -> Result<OwnedSemaphorePermit, AppError> {
    let wait = state.uploads.clone().acquire_owned();
    match tokio::time::timeout(WAIT, wait).await {
        Ok(Ok(p)) => Ok(p),
        _ => Err(AppError::Busy(anyhow::anyhow!("no upload slot free"))),
    }
}

/// A download URL: http(s) with a host, ≤ 2048 bytes (trimmed); whether
/// it may be fetched is the egress rule's (`not_allowed`).
pub fn url(raw: &str) -> Result<String, AppError> {
    let raw = raw.trim();
    if raw.len() > validate::URL_MAX_BYTES {
        return Err(AppError::field("url", "too_long"));
    }
    match url::Url::parse(raw) {
        Ok(u) if matches!(u.scheme(), "http" | "https") && u.has_host() => Ok(raw.to_string()),
        _ => Err(AppError::field("url", "invalid")),
    }
}

/// A downloaded file.
pub struct Download {
    pub bytes: Bytes,
    /// The last segment of `url`.
    pub filename: String,
    /// The URL answered, after redirects (an HTML page's link base).
    pub url: url::Url,
    /// The server said `text/html` (a hint between text and HTML only).
    pub served_html: bool,
}

/// The file at `url` (through the egress rule, 60 s, 50 MiB).
pub async fn download(fetcher: &Fetcher, url: &str) -> Result<Download, AppError> {
    let fetched = fetcher
        .get(
            url,
            Target::Attachment,
            Conditional::default(),
            Headers::default(),
        )
        .await;
    match fetched {
        Ok(Fetched::Body(body)) => Ok(Download {
            filename: file::filename_of(&body.url),
            served_html: is_html_type(body.content_type.as_deref()),
            bytes: body.bytes.into(),
            url: body.url,
        }),
        Ok(Fetched::NotModified) => Err(AppError::BadGateway("download_failed")),
        Err(FetchError::Refused | FetchError::PrivateAddress) => {
            Err(AppError::field("url", "not_allowed"))
        }
        Err(FetchError::TooLarge(_)) => Err(AppError::field("url", "too_large")),
        Err(e) => {
            tracing::info!(reason = %e, "attachment download failed");
            Err(AppError::BadGateway("download_failed"))
        }
    }
}

/// A `Content-Type` of `text/html` (parameters and case aside).
fn is_html_type(content_type: Option<&str>) -> bool {
    content_type
        .and_then(|t| t.split(';').next())
        .is_some_and(|t| t.trim().eq_ignore_ascii_case("text/html"))
}

/// The parts of an upload.
#[derive(Default)]
struct Form {
    file: Option<(Bytes, String)>,
    title: Option<String>,
    description: Option<String>,
    tags: Vec<String>,
}

fn multipart_error(e: &MultipartError) -> AppError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        AppError::field("file", "too_large")
    } else {
        AppError::BadRequest
    }
}

/// A part's bytes, at most `max` (else 422 `too_large` / `too_long` on `name`).
async fn read(field: &mut Field<'_>, name: &str, max: usize) -> Result<Bytes, AppError> {
    let mut buf = BytesMut::new();
    while let Some(chunk) = field.chunk().await.map_err(|e| multipart_error(&e))? {
        if buf.len() + chunk.len() > max {
            let reason = if name == "file" {
                "too_large"
            } else {
                "too_long"
            };
            return Err(AppError::field(name, reason));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf.freeze())
}

async fn text(field: &mut Field<'_>, name: &str) -> Result<String, AppError> {
    let bytes = read(field, name, TEXT_MAX).await?;
    let s = String::from_utf8(bytes.to_vec()).map_err(|_| AppError::field(name, "invalid"))?;
    Ok(validate::stored_text(s))
}

/// The parts, read within `limit` (else `408 request_timeout`).
async fn read_form(multipart: Multipart, limit: Duration) -> Result<Form, AppError> {
    tokio::time::timeout(limit, form(multipart))
        .await
        .map_err(|_| AppError::RequestTimeout)?
}

async fn form(mut multipart: Multipart) -> Result<Form, AppError> {
    let mut f = Form::default();
    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|e| multipart_error(&e))?
    {
        let name = field.name().unwrap_or_default().to_string();
        match name.as_str() {
            "file" if f.file.is_some() => return Err(AppError::field("file", "too_many")),
            "file" => {
                let filename = field.file_name().unwrap_or_default().to_string();
                f.file = Some((read(&mut field, "file", FILE_MAX_BYTES).await?, filename));
            }
            "title" => f.title = Some(text(&mut field, "title").await?),
            "description" => f.description = Some(text(&mut field, "description").await?),
            "tags" => f.tags.push(text(&mut field, "tags").await?),
            _ => return Err(AppError::field(&name, "unknown")),
        }
    }
    Ok(f)
}

#[utoipa::path(
    operation_id = "upload_attachment",
    post, path = "/api/attachments", tag = "attachments",
    request_body(content = UploadForm, content_type = "multipart/form-data"),
    responses(
        (status = 201, description = "Created (editor+), typed by its bytes: a PDF, text / \
            markdown or HTML document is extracted now and only its markdown (+ a PDF's figures) \
            kept, never the file; a raster image is stored", body = Saved<AttachmentView>),
        (status = 200, description = "The space has these bytes: that attachment, unchanged",
            body = Saved<AttachmentView>),
        (status = 400, description = "Not a multipart body", body = ErrorBody),
        (status = 408, description = "`request_timeout`: the body was not received within \
            5 minutes", body = ErrorBody),
        (status = 409, description = "`storage_not_configured`", body = ErrorBody),
        (status = 422, description = "`validation` (`file` = `required` / `too_large` (> 50 MiB) \
            / `too_many` / `unsupported_type` (not a PDF, text, HTML or raster image) / the \
            extraction's fixed error text (`not a readable PDF`, `processing timed out` …), \
            `title`, `description`, `tags`, an unknown part = `unknown`); \
            `too_many_attachments` (1000 per space); nothing is created", body = ErrorBody),
        (status = 503, description = "`busy`: no upload slot free within 30 s, or no \
            extraction slot within 10 s", body = ErrorBody),
    )
)]
pub async fn upload(
    State(state): State<AppState>,
    scope: Editor,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<(StatusCode, Json<Saved<AttachmentView>>), AppError> {
    let storage = state
        .storage
        .clone()
        .ok_or(AppError::Conflict(STORAGE_NOT_CONFIGURED))?;
    let multipart = multipart.map_err(|_| AppError::BadRequest)?;
    let _permit = permit(&state).await?;
    let f = read_form(multipart, READ_TIMEOUT).await?;
    let (bytes, filename) = f.file.ok_or_else(|| AppError::field("file", "required"))?;
    let creator = crate::domain::authors::actor(&state.db, &scope.0).await?;
    let new = save::NewFile {
        bytes,
        filename,
        source: AttachmentSource::Upload,
        origin_url: None,
        base: None,
        served_html: false,
        title: f.title,
        description: f.description,
        tags: f.tags,
        creator,
    };
    let (a, yes, warnings) = save::save(target(&state, &storage, &scope), new).await?;
    let item = service::view(&state.db, a).await?;
    Ok((upsert_status(yes), Json(Saved { item, warnings })))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::extract::FromRequest;
    use axum::http::Request;
    use futures_util::{StreamExt, stream};

    use super::*;

    /// A multipart body that sends its first bytes, then nothing more.
    async fn stalled() -> Multipart {
        let head = Bytes::from_static(
            b"--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.pdf\"\r\n\r\n%PDF-",
        );
        let body =
            stream::once(async move { Ok::<_, std::io::Error>(head) }).chain(stream::pending());
        let req = Request::builder()
            .header("content-type", "multipart/form-data; boundary=b")
            .body(Body::from_stream(body))
            .expect("request");
        Multipart::from_request(req, &()).await.expect("multipart")
    }

    #[tokio::test]
    async fn a_stalled_body_times_out() {
        let got = read_form(stalled().await, Duration::from_millis(50)).await;
        assert!(matches!(got, Err(AppError::RequestTimeout)));
    }
}
