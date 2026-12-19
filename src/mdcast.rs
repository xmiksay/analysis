//! PDF documents through an mdcast-server (`ANALYSIS__MDCAST_*`): the
//! markdown, its metadata and its images (an asset bundle, negotiated by
//! digest) in, the PDF out. At most `concurrency` renders at once in this
//! process for members ([`Lane::Member`]); anonymous downloads of shares
//! ([`Lane::Public`]) have their own `max(1, concurrency / 2)` slots, so they
//! cannot starve the members' exports. A render waits at most
//! [`QUEUE_WAIT`] for its turn and takes at most [`TIMEOUT`] in all. Every
//! failure — not configured, busy, unreachable, refused, a render error — is
//! `503 pdf_unavailable` with the cause only logged (mdcast's messages may
//! name internals).

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, anyhow};
use bytes::Bytes;
use mdcast_client::mdcast_api::{DocMeta, Target};
use mdcast_client::{AssetBundle, Client, request};
use tokio::sync::Semaphore;

use crate::config::MdcastConfig;
use crate::error::AppError;

/// The code of every PDF failure (503).
pub const UNAVAILABLE: &str = "pdf_unavailable";
/// The longest wait for a free render slot.
pub const QUEUE_WAIT: Duration = Duration::from_secs(10);
/// One render in all: its HTTP exchanges (blob negotiation included).
pub const TIMEOUT: Duration = Duration::from_secs(60);

/// A document to render.
#[derive(Clone, Debug)]
pub struct Document {
    pub title: String,
    /// `YYYY-MM-DD`.
    pub date: String,
    pub markdown: String,
    /// Asset key (as the markdown names it) → bytes.
    pub images: Vec<(String, Bytes)>,
}

/// Whose render: its slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    /// A member's export.
    Member,
    /// An anonymous download of a share.
    Public,
}

/// A failed render: `503 pdf_unavailable`.
#[derive(Debug)]
pub struct Failed {
    /// No slot was free in time (nothing was rendered).
    pub busy: bool,
    error: AppError,
}

impl From<Failed> for AppError {
    fn from(f: Failed) -> Self {
        f.error
    }
}

/// The mdcast client and the render slots of this process.
#[derive(Clone, Debug)]
pub struct Renderer {
    client: Client,
    slots: Arc<Semaphore>,
    public_slots: Arc<Semaphore>,
}

impl Renderer {
    /// Builds the client (no network).
    pub fn new(cfg: &MdcastConfig) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .build()
            .context("build the mdcast HTTP client")?;
        // mdcast-client insists on a token; a server without a bearer gate
        // ignores the header.
        let token = cfg.token.as_ref().map_or("unauthenticated", |t| t.expose());
        let client = Client::builder(cfg.url.as_str())
            .token(token)
            .http_client(http)
            .build()
            .context("ANALYSIS__MDCAST_URL")?;
        let slots = usize::try_from(cfg.concurrency.max(1)).unwrap_or(1);
        Ok(Self {
            client,
            slots: Arc::new(Semaphore::new(slots)),
            public_slots: Arc::new(Semaphore::new(public_slots(slots))),
        })
    }

    /// `doc` as a PDF in one of the render slots of `lane`.
    pub async fn pdf(&self, doc: Document, lane: Lane) -> Result<Bytes, Failed> {
        let slots = match lane {
            Lane::Member => &self.slots,
            Lane::Public => &self.public_slots,
        };
        let busy = |cause| Failed {
            busy: true,
            error: down(cause),
        };
        let _slot = tokio::time::timeout(QUEUE_WAIT, slots.acquire())
            .await
            .map_err(|_| {
                busy(anyhow!(
                    "no {lane:?} render slot free within {QUEUE_WAIT:?}"
                ))
            })?
            .map_err(|e| busy(e.into()))?;
        self.render(doc).await.map_err(|cause| Failed {
            busy: false,
            error: down(cause),
        })
    }

    async fn render(&self, doc: Document) -> anyhow::Result<Bytes> {
        let mut req = request::markdown(doc.markdown, Target::Pdf);
        req.meta = DocMeta {
            title: Some(doc.title),
            date: Some(doc.date),
            ..DocMeta::default()
        };
        let mut bundle = AssetBundle::new();
        for (key, bytes) in doc.images {
            bundle.insert(key, bytes);
        }
        let artifact = tokio::time::timeout(TIMEOUT, self.client.render(req, &bundle))
            .await
            .map_err(|_| anyhow!("mdcast render took over {TIMEOUT:?}"))?
            .map_err(|e| anyhow!(e).context("mdcast render"))?;
        if !artifact.bytes.starts_with(b"%PDF-") {
            return Err(anyhow!(
                "mdcast answered {} (not a PDF)",
                artifact.content_type
            ));
        }
        Ok(artifact.bytes)
    }
}

/// The public slots of `slots` member slots.
fn public_slots(slots: usize) -> usize {
    (slots / 2).max(1)
}

/// `503 pdf_unavailable`, the cause logged.
pub fn down(cause: anyhow::Error) -> AppError {
    AppError::ServiceDown(UNAVAILABLE, cause)
}

/// The renderer, or `503 pdf_unavailable` when none is configured.
pub fn configured(renderer: Option<&Renderer>) -> Result<&Renderer, AppError> {
    renderer.ok_or_else(|| down(anyhow!("ANALYSIS__MDCAST_URL is not set")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Secret;

    fn cfg(url: &str) -> MdcastConfig {
        MdcastConfig {
            url: url::Url::parse(url).expect("url"),
            token: Some(Secret::new("t")),
            concurrency: 1,
        }
    }

    #[test]
    fn a_missing_renderer_is_unavailable() {
        let e = configured(None).expect_err("none");
        assert_eq!(e.code(), UNAVAILABLE);
        assert_eq!(e.status(), axum::http::StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn an_unreachable_server_is_unavailable() {
        // Nothing listens on port 1.
        let r = Renderer::new(&cfg("http://127.0.0.1:1")).expect("renderer");
        let doc = Document {
            title: "T".into(),
            date: "2026-12-19".into(),
            markdown: "# T".into(),
            images: Vec::new(),
        };
        let e = r.pdf(doc, Lane::Public).await.expect_err("unreachable");
        assert!(!e.busy);
        assert_eq!(AppError::from(e).code(), UNAVAILABLE);
    }

    #[test]
    fn public_downloads_get_half_the_slots() {
        assert_eq!(public_slots(1), 1);
        assert_eq!(public_slots(4), 2);
        assert_eq!(public_slots(5), 2);
        assert_eq!(public_slots(64), 32);
    }

    #[tokio::test]
    async fn the_public_lane_cannot_starve_members() {
        let mut c = cfg("http://127.0.0.1:1");
        c.concurrency = 4;
        let r = Renderer::new(&c).expect("renderer");
        let _held = r
            .public_slots
            .clone()
            .acquire_many_owned(2)
            .await
            .expect("public");
        assert_eq!(r.public_slots.available_permits(), 0);
        assert_eq!(r.slots.available_permits(), 4);
    }
}
