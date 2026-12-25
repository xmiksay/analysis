//! What the two kinds of child process share (mermaid renders,
//! `render::mermaid`; PDF extractions, `attachments::pdf`): the hard limits a
//! child sets on itself before it reads untrusted input, and the server's
//! kill.

use rlimit::Resource;
use tokio::process::Child;

const MIB: u64 = 1024 * 1024;

/// The signal of `RLIMIT_CPU` (Linux).
pub const SIGXCPU: i32 = 24;

/// No core dumps, `memory_mb` of address space (`RLIMIT_AS`: an allocation
/// past it fails or aborts the process), `cpu_secs` of CPU (`SIGXCPU`, then
/// `SIGKILL` a second later).
pub fn limit(memory_mb: u64, cpu_secs: u64) -> std::io::Result<()> {
    rlimit::setrlimit(Resource::CORE, 0, 0)?;
    let bytes = memory_mb.saturating_mul(MIB);
    rlimit::setrlimit(Resource::AS, bytes, bytes)?;
    rlimit::setrlimit(Resource::CPU, cpu_secs, cpu_secs.saturating_add(1))
}

/// Kills and reaps `child` (`what` names it in the log).
pub async fn kill(child: &mut Child, what: &str) {
    if let Err(e) = child.kill().await {
        tracing::warn!(error = %e, "kill the {what} child");
    }
}
