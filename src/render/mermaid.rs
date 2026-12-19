//! Mermaid diagrams through `mermaid-svg` (pure Rust): the source is
//! untrusted, so a render runs on the blocking pool under a timeout, with a
//! panic caught, and at most [`SLOTS`] at once per process — a render past
//! its timeout keeps its slot until it really ends, so runaway inputs cannot
//! pile up threads.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Semaphore;

/// Renders at once per process.
pub const SLOTS: usize = 2;
/// How long one render may take.
const TIMEOUT: Duration = Duration::from_secs(5);
/// How long a render waits for a slot.
const WAIT: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct Mermaid {
    slots: Arc<Semaphore>,
}

impl Default for Mermaid {
    fn default() -> Self {
        Self {
            slots: Arc::new(Semaphore::new(SLOTS)),
        }
    }
}

impl Mermaid {
    /// The diagram's SVG (not sanitized yet), or why not (a message for its
    /// reader: the parser's error, a timeout, a crash).
    pub async fn render(&self, source: &str) -> Result<String, String> {
        let permit = tokio::time::timeout(WAIT, self.slots.clone().acquire_owned())
            .await
            .map_err(|_| "diagram renderer busy, try again".to_string())?
            .map_err(|_| "diagram renderer closed".to_string())?;
        let src = source.to_string();
        let job = tokio::task::spawn_blocking(move || {
            let _slot = permit;
            catch_unwind(AssertUnwindSafe(|| mermaid_svg::render(&src)))
        });
        match tokio::time::timeout(TIMEOUT, job).await {
            Err(_) => {
                tracing::warn!("mermaid render timed out");
                Err("diagram took too long to render".into())
            }
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "mermaid render task failed");
                Err("diagram could not be rendered".into())
            }
            Ok(Ok(Err(_))) => {
                tracing::warn!("mermaid render panicked");
                Err("diagram could not be rendered".into())
            }
            Ok(Ok(Ok(Err(e)))) => Err(format!("diagram error: {e}")),
            Ok(Ok(Ok(Ok(svg)))) => Ok(svg),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn renders_and_reports_errors() {
        let m = Mermaid::default();
        let svg = m.render("pie\n\"A\" : 1\n\"B\" : 2\n").await.expect("pie");
        assert!(svg.starts_with("<svg"), "{svg}");
        let err = m.render("not a diagram at all").await.expect_err("bad");
        assert!(err.starts_with("diagram error"), "{err}");
    }

    #[tokio::test]
    async fn deep_or_huge_inputs_end_in_an_error_not_a_crash() {
        let m = Mermaid::default();
        let nested = format!(
            "flowchart TD\n{}A-->B\n{}",
            "subgraph s\n".repeat(2000),
            "end\n".repeat(2000)
        );
        let _ = m.render(&nested).await;
        let wide = format!(
            "flowchart LR\n{}",
            (0..3000)
                .map(|i| format!("n{i}-->n{}\n", i + 1))
                .collect::<String>()
        );
        let _ = m.render(&wide).await;
    }
}
