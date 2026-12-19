//! Mermaid diagrams through `mermaid-svg` (pure Rust), each in a child
//! process: the source is untrusted and the renderer's cost is not bounded
//! (a tiny gantt can build a 600 MB string, deep nesting burns minutes of
//! CPU), so only a killable process with hard limits contains it.
//!
//! - The child is this binary (`analysis render-mermaid`, [`child`]): it sets
//!   `RLIMIT_AS` ([`Limits::memory_mb`], `ANALYSIS__MERMAID_MEMORY_MB`) and
//!   `RLIMIT_CPU` before reading the source from stdin; stdout carries the SVG.
//! - The server waits [`Limits::timeout`] at most, reads [`Limits::max_output`]
//!   bytes at most, and kills the child past either: its slot frees at once.
//! - At most [`SLOTS`] children at once per process; a render waits [`WAIT`]
//!   for one.
//! - [`precheck`] refuses the known blow-ups without a process.
//! - A source that hit a limit is remembered ([`negative`]) for
//!   [`NEGATIVE_TTL`]: sent again, it costs nothing.

pub mod child;
mod negative;
pub mod precheck;

use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, Command};
use tokio::sync::Semaphore;

use self::negative::Negative;
use super::Failure;

/// Renders at once per process.
pub const SLOTS: usize = 2;
/// How long a render waits for a slot.
const WAIT: Duration = Duration::from_secs(5);
/// How long a failure that burnt a limit is remembered.
pub const NEGATIVE_TTL: Duration = Duration::from_secs(10 * 60);
/// `ANALYSIS__MERMAID_MEMORY_MB` when unset.
pub const DEFAULT_MEMORY_MB: u64 = 512;

/// The hard limits of one render.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The child's address space (`RLIMIT_AS`), MiB.
    pub memory_mb: u64,
    /// The child's CPU time (`RLIMIT_CPU`), seconds.
    pub cpu_secs: u64,
    /// Wall clock until the child is killed.
    pub timeout: Duration,
    /// Bytes of SVG; more and the child is killed.
    pub max_output: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory_mb: DEFAULT_MEMORY_MB,
            cpu_secs: 5,
            timeout: Duration::from_secs(10),
            max_output: super::sanitize::MAX_INPUT,
        }
    }
}

#[derive(Clone)]
pub struct Mermaid {
    program: Arc<PathBuf>,
    limits: Limits,
    slots: Arc<Semaphore>,
    negative: Arc<Negative>,
}

/// How a child ended.
enum Ended {
    Exited(ExitStatus, Vec<u8>),
    TooLarge,
    TimedOut,
}

const TOO_COMPLEX: &str = "diagram too complex to render";

impl Mermaid {
    /// Children run `program render-mermaid` (the server: its own binary).
    pub fn new(program: PathBuf, limits: Limits) -> Self {
        Self {
            program: Arc::new(program),
            limits,
            slots: Arc::new(Semaphore::new(SLOTS)),
            negative: Arc::default(),
        }
    }

    /// The diagram's SVG (not sanitized yet), or why not.
    pub async fn render(&self, source: &str) -> Result<String, Failure> {
        if let Some(why) = precheck::refused(source) {
            return Err(Failure::permanent(why));
        }
        let key: [u8; 32] = Sha256::digest(source.as_bytes()).into();
        if let Some(f) = self.negative.get(&key, Instant::now()) {
            return Err(f);
        }
        let _slot = tokio::time::timeout(WAIT, self.slots.clone().acquire_owned())
            .await
            .map_err(|_| Failure::temporary("diagram renderer busy, try again"))?
            .map_err(|_| Failure::temporary("diagram renderer closed"))?;
        let started = Instant::now();
        let ended = match self.run(source).await {
            Ok(e) => e,
            Err(e) => {
                tracing::error!(error = %format!("{e:#}"), "mermaid child failed");
                return Err(Failure::temporary(
                    "diagram renderer unavailable, try again",
                ));
            }
        };
        let (result, remember) = classify(ended);
        if let Err(f) = &result
            && remember
        {
            tracing::warn!(
                ms = started.elapsed().as_millis() as u64,
                why = %f.message,
                "mermaid render hit a limit"
            );
            self.negative
                .put(key, f.clone(), NEGATIVE_TTL, Instant::now());
        }
        result
    }

    /// One child for `source`: spawned, fed, read and reaped (killed past a limit).
    async fn run(&self, source: &str) -> anyhow::Result<Ended> {
        use anyhow::Context as _;
        let l = self.limits;
        let mut child = Command::new(self.program.as_path())
            .arg("render-mermaid")
            .arg("--memory-mb")
            .arg(l.memory_mb.to_string())
            .arg("--cpu-secs")
            .arg(l.cpu_secs.to_string())
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("spawn {}", self.program.display()))?;
        let ended = tokio::time::timeout(l.timeout, feed(&mut child, source, l.max_output)).await;
        match ended {
            Ok(Ok(Some(out))) => {
                let status = child.wait().await.context("wait for the child")?;
                Ok(Ended::Exited(status, out))
            }
            Ok(Ok(None)) => {
                kill(&mut child).await;
                Ok(Ended::TooLarge)
            }
            Ok(Err(e)) => {
                kill(&mut child).await;
                Err(e)
            }
            Err(_) => {
                kill(&mut child).await;
                Ok(Ended::TimedOut)
            }
        }
    }
}

/// Writes the source, reads stdout to its end; `None`: past `max` bytes.
async fn feed(child: &mut Child, source: &str, max: usize) -> anyhow::Result<Option<Vec<u8>>> {
    use anyhow::Context as _;
    let mut stdin = child.stdin.take().context("child stdin")?;
    let stdout = child.stdout.take().context("child stdout")?;
    let write = async move {
        // A child that dies early closes the pipe: its exit status tells why.
        let _ = stdin.write_all(source.as_bytes()).await;
    };
    let mut out = Vec::new();
    let mut limited = stdout.take(max as u64 + 1);
    let read = limited.read_to_end(&mut out);
    let ((), read) = tokio::join!(write, read);
    read.context("read the child's stdout")?;
    Ok((out.len() <= max).then_some(out))
}

async fn kill(child: &mut Child) {
    if let Err(e) = child.kill().await {
        tracing::warn!(error = %e, "kill the mermaid child");
    }
}

/// The outcome of a child; whether the failure is remembered (it hit a limit).
fn classify(ended: Ended) -> (Result<String, Failure>, bool) {
    let (status, out) = match ended {
        // The server may be overloaded rather than the diagram heavy: retry
        // later, but not before the negative cache forgets it.
        Ended::TimedOut => {
            return (
                Err(Failure::temporary(
                    "diagram took too long to render, try again later",
                )),
                true,
            );
        }
        Ended::TooLarge => return (Err(Failure::permanent(TOO_COMPLEX)), true),
        Ended::Exited(status, out) => (status, out),
    };
    let text = || String::from_utf8_lossy(&out).into_owned();
    match (status.code(), status.signal()) {
        (Some(0), _) => match String::from_utf8(out) {
            Ok(svg) => (Ok(svg), false),
            Err(_) => (
                Err(Failure::permanent("diagram could not be rendered")),
                false,
            ),
        },
        (Some(child::EXIT_DIAGRAM_ERROR), _) => (
            Err(Failure::permanent(format!("diagram error: {}", text()))),
            false,
        ),
        (Some(child::EXIT_INPUT), _) => (Err(Failure::permanent("diagram source refused")), false),
        (Some(child::EXIT_LIMITS), _) => {
            tracing::error!("mermaid child could not set its limits");
            (
                Err(Failure::temporary(
                    "diagram renderer unavailable, try again",
                )),
                false,
            )
        }
        // SIGXCPU / SIGKILL: the CPU limit; SIGABRT: an allocation past the
        // memory limit; SIGSEGV / SIGBUS: the stack; no memory left for the
        // output. A panic: exit 101.
        (Some(child::EXIT_OUTPUT), _) => (Err(Failure::permanent(TOO_COMPLEX)), true),
        (_, Some(_)) => (Err(Failure::permanent(TOO_COMPLEX)), true),
        (_, None) => (
            Err(Failure::permanent("diagram could not be rendered")),
            true,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exited(raw: i32) -> Ended {
        Ended::Exited(ExitStatus::from_raw(raw), b"bad arrow".to_vec())
    }

    #[test]
    fn child_endings_are_classified() {
        let (r, remember) = classify(Ended::Exited(ExitStatus::from_raw(0), b"<svg/>".to_vec()));
        assert_eq!(r.ok().as_deref(), Some("<svg/>"));
        assert!(!remember);
        // Exit codes sit in the high byte of a wait status.
        let (r, remember) = classify(exited(child::EXIT_DIAGRAM_ERROR << 8));
        let f = r.expect_err("diagram error");
        assert_eq!(f.message, "diagram error: bad arrow");
        assert!(!f.temporary && !remember);
        let (r, _) = classify(exited(child::EXIT_LIMITS << 8));
        assert!(r.expect_err("limits").temporary);
        // Killed by a signal (SIGXCPU = 24, SIGABRT = 6): a limit, remembered.
        for sig in [24, 9, 6, 11] {
            let (r, remember) = classify(exited(sig));
            let f = r.expect_err("signal");
            assert_eq!(f.message, TOO_COMPLEX);
            assert!(!f.temporary && remember, "{sig}");
        }
        let (r, remember) = classify(Ended::TimedOut);
        assert!(r.expect_err("timeout").temporary && remember);
        let (r, remember) = classify(Ended::TooLarge);
        assert!(!r.expect_err("large").temporary && remember);
    }
}
