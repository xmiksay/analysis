//! Charts and diagrams in markdown (phase 10): ```` ```chart ```` blocks —
//! our own SVG line chart of the space's series ([`chart`]) — and
//! ```` ```mermaid ```` blocks ([`mermaid`]), rendered on the server, every
//! SVG passed through the allowlist sanitizer ([`sanitize`]) before it
//! leaves. A failure (bad syntax, unknown series, a broken diagram) is an
//! error box, never an error status. `POST /api/render` ([`routes`]) serves
//! the SPA; shares and PDF exports freeze the blocks as images ([`fences`]).
//! Results are cached in memory ([`cache`]): diagrams for a day, charts for
//! 60 s or until a series of their space is written
//! ([`Renderer::forget_charts`]); a temporary failure is not cached. A chart
//! is drawn wide or narrow ([`ChartLayout`], part of the cache key).

pub use self::chart::ChartLayout;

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
    /// A chart's drawing: `wide` (default, 800 px) or `narrow` (400 px with
    /// larger labels, for phones). A diagram ignores it.
    #[serde(default)]
    pub layout: ChartLayout,
}

/// A rendered block: sanitized SVG.
#[derive(Clone, Debug)]
pub struct Rendered {
    pub svg: Arc<str>,
    /// An error box: why the block could not be drawn.
    pub error: Option<Arc<str>>,
    /// The error may pass (renderer busy, timed out, the database down): a
    /// share does not freeze it.
    pub temporary: bool,
}

/// Why a block could not be drawn: a message for its reader; `temporary`:
/// another try may succeed (never cached).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub message: String,
    pub temporary: bool,
}

impl Failure {
    pub fn permanent(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            temporary: false,
        }
    }

    pub fn temporary(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            temporary: true,
        }
    }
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

fn key(kind: RenderKind, layout: ChartLayout, space_id: Option<Uuid>, source: &str) -> Key {
    let mut h = Sha256::new();
    h.update([kind as u8, layout as u8]);
    h.update(space_id.map(|s| *s.as_bytes()).unwrap_or_default());
    h.update(source.as_bytes());
    h.finalize().into()
}

/// Renders blocks: the cache and the mermaid slots of the process.
pub struct Renderer {
    cache: Cache,
    mermaid: Mermaid,
}

impl Renderer {
    pub fn new(mermaid: Mermaid) -> Self {
        Self {
            cache: Cache::default(),
            mermaid,
        }
    }

    /// Mermaid children run this very binary (`render-mermaid`) with
    /// `memory_mb` of address space.
    pub fn for_this_binary(memory_mb: u64) -> anyhow::Result<Self> {
        use anyhow::Context as _;
        let exe = std::env::current_exe().context("the path of this binary")?;
        let limits = mermaid::Limits {
            memory_mb,
            ..mermaid::Limits::default()
        };
        Ok(Self::new(Mermaid::new(exe, limits)))
    }

    /// Forgets the space's cached charts: its series changed.
    pub fn forget_charts(&self, space_id: Uuid) {
        self.cache.forget_space(space_id);
    }

    /// The block's sanitized SVG (an error box when it cannot be drawn); a
    /// chart reads the series of `space_id` and is drawn in `layout`.
    pub async fn render(
        &self,
        db: &impl ConnectionTrait,
        space_id: Uuid,
        kind: RenderKind,
        source: &str,
        layout: ChartLayout,
    ) -> Rendered {
        let space = (kind == RenderKind::Chart).then_some(space_id);
        // A diagram has one drawing: both layouts share it.
        let layout = if space.is_some() {
            layout
        } else {
            ChartLayout::Wide
        };
        let k = key(kind, layout, space, source);
        if let Some((svg, error)) = self.cache.get(&k, Instant::now()) {
            return Rendered {
                svg,
                error,
                temporary: false,
            };
        }
        // Read before the data: a write meanwhile keeps this drawing out of the cache.
        let space = space.map(|s| (s, self.cache.generation(s)));
        let drawn = self.draw(db, space_id, kind, source, layout).await;
        let (svg, failure) = match drawn.map(|svg| sanitize::sanitize(&svg)) {
            Ok(Ok(svg)) => (svg, None),
            Ok(Err(refused)) => {
                tracing::warn!(?refused, ?kind, "rendered SVG refused by the sanitizer");
                let f = Failure::permanent("the drawing could not be made safe");
                (boxed(kind, &f.message), Some(f))
            }
            Err(f) => (boxed(kind, &f.message), Some(f)),
        };
        let svg: Arc<str> = svg.into();
        let temporary = failure.as_ref().is_some_and(|f| f.temporary);
        let error: Option<Arc<str>> = failure.map(|f| f.message.into());
        if !temporary {
            let ttl = match kind {
                RenderKind::Chart => CHART_TTL,
                RenderKind::Mermaid => MERMAID_TTL,
            };
            self.cache
                .put(k, space, svg.clone(), error.clone(), ttl, Instant::now());
        }
        Rendered {
            svg,
            error,
            temporary,
        }
    }

    /// The unsanitized SVG, or why not.
    async fn draw(
        &self,
        db: &impl ConnectionTrait,
        space_id: Uuid,
        kind: RenderKind,
        source: &str,
        layout: ChartLayout,
    ) -> Result<String, Failure> {
        if source.len() > MAX_SOURCE {
            return Err(Failure::permanent("source over 64 KiB"));
        }
        match kind {
            RenderKind::Mermaid => self.mermaid.render(source).await,
            RenderKind::Chart => match chart::render(db, space_id, source, layout).await {
                Ok(svg) => Ok(svg),
                Err(chart::Failed::Spec(msg)) => Err(Failure::permanent(msg)),
                Err(chart::Failed::Internal(e)) => {
                    // Logged by `into_body`; the reader sees no cause.
                    let _ = e.into_body();
                    Err(Failure::temporary("chart unavailable, try again"))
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
    fn keys_separate_kinds_layouts_and_spaces() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let (wide, narrow) = (ChartLayout::Wide, ChartLayout::Narrow);
        assert_ne!(
            key(RenderKind::Chart, wide, Some(a), "x"),
            key(RenderKind::Chart, wide, Some(b), "x")
        );
        assert_ne!(
            key(RenderKind::Chart, wide, None, "x"),
            key(RenderKind::Mermaid, wide, None, "x")
        );
        assert_ne!(
            key(RenderKind::Chart, wide, Some(a), "x"),
            key(RenderKind::Chart, narrow, Some(a), "x")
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
