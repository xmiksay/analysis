//! PDF documents through an mdcast-server (`ANALYSIS__MDCAST_*`): the
//! markdown, its metadata and its images (an asset bundle, negotiated by
//! digest) in, the PDF out. At most `concurrency` renders at once in this
//! process; a render waits at most [`QUEUE_WAIT`] for its turn. Every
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
/// One render's HTTP exchange (blob negotiation included).
const TIMEOUT: Duration = Duration::from_secs(60);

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

/// The mdcast client and the render slots of this process.
#[derive(Clone, Debug)]
pub struct Renderer {
    client: Client,
    slots: Arc<Semaphore>,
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
        })
    }

    /// `doc` as a PDF in one of the render slots.
    pub async fn pdf(&self, doc: Document) -> Result<Bytes, AppError> {
        let _slot = tokio::time::timeout(QUEUE_WAIT, self.slots.acquire())
            .await
            .map_err(|_| down(anyhow!("no render slot free within {QUEUE_WAIT:?}")))?
            .map_err(|e| down(e.into()))?;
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
        let artifact = self
            .client
            .render(req, &bundle)
            .await
            .map_err(|e| down(anyhow!(e).context("mdcast render")))?;
        if !artifact.bytes.starts_with(b"%PDF-") {
            return Err(down(anyhow!(
                "mdcast answered {} (not a PDF)",
                artifact.content_type
            )));
        }
        Ok(artifact.bytes)
    }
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
        let e = r.pdf(doc).await.expect_err("unreachable");
        assert_eq!(e.code(), UNAVAILABLE);
    }
}
