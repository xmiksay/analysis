//! `analysis render-mermaid` (hidden): one diagram in a child process of the
//! server. Its own limits come first, before a byte of the untrusted source is
//! read: `RLIMIT_AS` (an allocation past it aborts the process),
//! `RLIMIT_CPU` (`SIGXCPU`, then `SIGKILL` a second later), no core dumps.
//! The source comes on stdin; stdout carries the SVG (exit 0) or the
//! parser's message (exit [`EXIT_DIAGRAM_ERROR`]).

use std::io::{Read, Write};

use rlimit::Resource;

use crate::render::MAX_SOURCE;

/// The diagram has an error: stdout is its message.
pub const EXIT_DIAGRAM_ERROR: i32 = 3;
/// The input is not UTF-8 or over [`MAX_SOURCE`].
pub const EXIT_INPUT: i32 = 4;
/// The limits could not be set: nothing was rendered.
pub const EXIT_LIMITS: i32 = 5;
/// The output could not be written (the server stopped reading, or no
/// memory left for it).
pub const EXIT_OUTPUT: i32 = 6;

const MIB: u64 = 1024 * 1024;

fn limit(memory_mb: u64, cpu_secs: u64) -> std::io::Result<()> {
    rlimit::setrlimit(Resource::CORE, 0, 0)?;
    let bytes = memory_mb.saturating_mul(MIB);
    rlimit::setrlimit(Resource::AS, bytes, bytes)?;
    rlimit::setrlimit(Resource::CPU, cpu_secs, cpu_secs.saturating_add(1))
}

/// Exit code and stdout of one source (pure but for the renderer itself).
pub fn outcome(source: &[u8]) -> (i32, String) {
    let Ok(src) = std::str::from_utf8(source) else {
        return (EXIT_INPUT, String::new());
    };
    if src.len() > MAX_SOURCE {
        return (EXIT_INPUT, String::new());
    }
    match mermaid_svg::render(src) {
        Ok(svg) => (0, svg),
        Err(e) => (EXIT_DIAGRAM_ERROR, e.to_string()),
    }
}

/// The subcommand: limits, stdin, render, stdout; the process exit code.
pub fn run(memory_mb: u64, cpu_secs: u64) -> i32 {
    if let Err(e) = limit(memory_mb, cpu_secs) {
        eprintln!("render-mermaid: set the limits: {e}");
        return EXIT_LIMITS;
    }
    let mut source = Vec::new();
    // One byte past the cap tells an oversized input apart.
    if std::io::stdin()
        .lock()
        .take(MAX_SOURCE as u64 + 1)
        .read_to_end(&mut source)
        .is_err()
    {
        return EXIT_INPUT;
    }
    let (code, out) = outcome(&source);
    let mut stdout = std::io::stdout().lock();
    if stdout
        .write_all(out.as_bytes())
        .and_then(|()| stdout.flush())
        .is_err()
    {
        return EXIT_OUTPUT;
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcomes_by_input() {
        let (code, svg) = outcome(b"pie\n\"A\" : 1\n\"B\" : 2\n");
        assert_eq!(code, 0);
        assert!(svg.starts_with("<svg"), "{svg}");
        let (code, msg) = outcome(b"not a diagram at all");
        assert_eq!(code, EXIT_DIAGRAM_ERROR);
        assert!(!msg.is_empty());
        assert_eq!(outcome(&[0xff, 0xfe]).0, EXIT_INPUT);
        assert_eq!(outcome(&vec![b'%'; MAX_SOURCE + 1]).0, EXIT_INPUT);
    }
}
