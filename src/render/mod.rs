//! Charts and diagrams in markdown (phase 10): ```` ```chart ```` blocks —
//! our own SVG line chart of the space's series ([`chart`]) — and
//! ```` ```mermaid ```` blocks ([`mermaid`]), rendered on the server, every
//! SVG passed through the allowlist sanitizer ([`sanitize`]) before it
//! leaves. A failure (bad syntax, unknown series, a broken diagram) is an
//! error box, never an error status. `POST /api/render` ([`routes`]) serves
//! the SPA; shares and PDF exports freeze the blocks as images ([`fences`]).
//! Results are cached in memory ([`cache`]): diagrams for a day, charts for
//! 60 s (their data change).

pub mod cache;
pub mod chart;
pub mod fences;
pub mod mermaid;
pub mod routes;
pub mod sanitize;

use std::sync::Arc;
use std::time::{Duration, Instant};

use sea_orm::ConnectionTrait;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use utoipa::ToSchema;
use uuid::Uuid;

use self::cache::{Cache, Key};
use self::mermaid::Mermaid;

/// Bytes of a block's source.
pub const MAX_SOURCE: usize = 64 * 1024;
const MERMAID_TTL: Duration = Duration::from_secs(24 * 3600);
const CHART_TTL: Duration = Duration::from_secs(60);

/// What a block draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum RenderKind {
    /// A line chart of the space's series (the ```` ```chart ```` body).
    Chart,
    /// A mermaid diagram.
    Mermaid,
}

impl RenderKind {
    /// The kind of a fenced block's info string (its first word).
    pub fn of_info(info: &str) -> Option<Self> {
        match info.split_whitespace().next()? {
            "chart" => Some(Self::Chart),
            "mermaid" => Some(Self::Mermaid),
            _ => None,
        }
    }
}

/// `POST /api/render`.
#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RenderInput {
    pub kind: RenderKind,
    /// The block's body (without the fences), ≤ 64 KiB.
    pub source: String,
}

/// A rendered block: sanitized SVG.
#[derive(Clone, Debug)]
pub struct Rendered {
    pub svg: Arc<str>,
    /// An error box: why the block could not be drawn.
    pub error: Option<Arc<str>>,
}

/// `text` safe as XML character data or a quoted attribute value.
pub fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// The SVG shown instead of a block that cannot be drawn.
pub fn error_box(kind: RenderKind, message: &str) -> String {
    let what = match kind {
        RenderKind::Chart => "Chart",
        RenderKind::Mermaid => "Diagram",
    };
    let msg: String = message.chars().take(160).collect();
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 800 48\" width=\"100%\" \
         role=\"img\" aria-label=\"{what} error\" font-family=\"sans-serif\" font-size=\"13\">\
         <rect x=\"0.5\" y=\"0.5\" width=\"799\" height=\"47\" rx=\"4\" fill=\"#fef2f2\" \
         stroke=\"#fca5a5\"/><text x=\"12\" y=\"29\" fill=\"#991b1b\">{what}: {}</text></svg>",
        xml_escape(&msg)
    )
}

fn key(kind: RenderKind, space_id: Option<Uuid>, source: &str) -> Key {
    let mut h = Sha256::new();
    h.update([kind as u8]);
    h.update(space_id.map(|s| *s.as_bytes()).unwrap_or_default());
    h.update(source.as_bytes());
    h.finalize().into()
}

/// Renders blocks: the cache and the mermaid slots of the process.
#[derive(Default)]
pub struct Renderer {
    cache: Cache,
    mermaid: Mermaid,
}

impl Renderer {
    /// The block's sanitized SVG (an error box when it cannot be drawn); a
    /// chart reads the series of `space_id`.
    pub async fn render(
        &self,
        db: &impl ConnectionTrait,
        space_id: Uuid,
        kind: RenderKind,
        source: &str,
    ) -> Rendered {
        let space = (kind == RenderKind::Chart).then_some(space_id);
        let k = key(kind, space, source);
        if let Some((svg, error)) = self.cache.get(&k, Instant::now()) {
            return Rendered { svg, error };
        }
        let (drawn, cache) = self.draw(db, space_id, kind, source).await;
        let (svg, error) = match drawn.map(|svg| sanitize::sanitize(&svg)) {
            Ok(Ok(svg)) => (svg, None),
            Ok(Err(refused)) => {
                tracing::warn!(?refused, ?kind, "rendered SVG refused by the sanitizer");
                let msg = "the drawing could not be made safe";
                (boxed(kind, msg), Some(msg.to_string()))
            }
            Err(msg) => (boxed(kind, &msg), Some(msg)),
        };
        let svg: Arc<str> = svg.into();
        let error: Option<Arc<str>> = error.map(Into::into);
        if cache {
            let ttl = match kind {
                RenderKind::Chart => CHART_TTL,
                RenderKind::Mermaid => MERMAID_TTL,
            };
            self.cache
                .put(k, svg.clone(), error.clone(), ttl, Instant::now());
        }
        Rendered { svg, error }
    }

    /// The unsanitized SVG or a message; whether the outcome may be cached
    /// (not a transient failure).
    async fn draw(
        &self,
        db: &impl ConnectionTrait,
        space_id: Uuid,
        kind: RenderKind,
        source: &str,
    ) -> (Result<String, String>, bool) {
        if source.len() > MAX_SOURCE {
            return (Err("source over 64 KiB".into()), true);
        }
        match kind {
            RenderKind::Mermaid => {
                let r = self.mermaid.render(source).await;
                let transient = matches!(&r, Err(m) if !m.starts_with("diagram error"));
                (r, !transient)
            }
            RenderKind::Chart => match chart::render(db, space_id, source).await {
                Ok(svg) => (Ok(svg), true),
                Err(chart::Failed::Spec(msg)) => (Err(msg), true),
                Err(chart::Failed::Internal(e)) => {
                    // Logged by `into_body`; the reader sees no cause.
                    let _ = e.into_body();
                    (Err("chart unavailable, try again".into()), false)
                }
            },
        }
    }
}

/// An error box, through the sanitizer like every SVG sent.
fn boxed(kind: RenderKind, message: &str) -> String {
    sanitize::sanitize(&error_box(kind, message)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_boxes_escape_the_message() {
        let svg = boxed(RenderKind::Chart, "unknown series `<script>`");
        assert!(
            svg.contains("Chart: unknown series `&lt;script&gt;`"),
            "{svg}"
        );
        assert!(!svg.contains("<script"), "{svg}");
        assert!(svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
    }

    #[test]
    fn keys_separate_kinds_and_spaces() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        assert_ne!(
            key(RenderKind::Chart, Some(a), "x"),
            key(RenderKind::Chart, Some(b), "x")
        );
        assert_ne!(
            key(RenderKind::Chart, None, "x"),
            key(RenderKind::Mermaid, None, "x")
        );
        assert_eq!(
            RenderKind::of_info("mermaid  {theme}"),
            Some(RenderKind::Mermaid)
        );
        assert_eq!(RenderKind::of_info("chart"), Some(RenderKind::Chart));
        assert_eq!(RenderKind::of_info("rust"), None);
        assert_eq!(RenderKind::of_info(""), None);
    }
}
