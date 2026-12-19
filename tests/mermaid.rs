//! Mermaid renders in a child process (`analysis render-mermaid`) under hard
//! limits: diagrams render, errors are messages, the known blow-ups end in an
//! error within bounded time (memory, CPU, output, wall clock) and are not
//! rendered twice. No database.

use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use analysis::render::mermaid::{Limits, Mermaid};
use std::io::Write;

const BIN: &str = env!("CARGO_BIN_EXE_analysis");

fn mermaid(limits: Limits) -> Mermaid {
    Mermaid::new(BIN.into(), limits)
}

/// A gantt axis of one-day ticks over years 1–9999 (a ~600 MB string); its
/// dates not `YYYY-MM-DD`, so only the child's limits stop it.
const GANTT_BOMB: &str = "gantt\ndateFormat DD-MM-YYYY\ntickInterval 1day\nsection S\n\
                          T :a, 01-01-0001, 31-12-9999\n";

/// States nested `depth` deep.
fn nested_states(depth: usize) -> String {
    format!(
        "stateDiagram-v2\n{}A --> B\n{}",
        (0..depth)
            .map(|i| format!("state {i} {{\n"))
            .collect::<String>(),
        "}\n".repeat(depth)
    )
}

/// Runs the child directly: its exit status.
fn child(memory_mb: u64, cpu_secs: u64, source: &str) -> (std::process::ExitStatus, Duration) {
    let started = Instant::now();
    let mut c = Command::new(BIN)
        .args(["render-mermaid", "--memory-mb", &memory_mb.to_string()])
        .args(["--cpu-secs", &cpu_secs.to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn");
    c.stdin
        .take()
        .expect("stdin")
        .write_all(source.as_bytes())
        .expect("write");
    (c.wait().expect("wait"), started.elapsed())
}

#[tokio::test]
async fn renders_and_reports_errors() {
    let m = mermaid(Limits::default());
    let svg = m.render("pie\n\"A\" : 1\n\"B\" : 2\n").await.expect("pie");
    assert!(svg.starts_with("<svg"), "{svg}");
    let err = m.render("not a diagram at all").await.expect_err("bad");
    assert!(err.message.starts_with("diagram error"), "{err:?}");
    assert!(!err.temporary);
    let wide = format!(
        "flowchart LR\n{}",
        (0..1500)
            .map(|i| format!("n{i}-->n{}\n", i + 1))
            .collect::<String>()
    );
    assert!(m.render(&wide).await.is_ok());
}

#[tokio::test]
async fn deep_or_huge_inputs_end_in_an_error_not_a_crash() {
    let m = mermaid(Limits::default());
    // Refused before a process: the known shapes.
    for src in [
        nested_states(4000),
        format!(
            "flowchart TD\n{}A-->B\n{}",
            (0..2000).map(|i| format!("subgraph s{i}\n")).collect::<String>(),
            "end\n".repeat(2000)
        ),
        "gantt\ndateFormat YYYY-MM-DD\ntickInterval 1day\nsection S\nT :a, 0001-01-01, 9999-12-31\n"
            .to_string(),
    ] {
        let started = Instant::now();
        let err = m.render(&src).await.expect_err("refused");
        assert!(err.message.contains("too"), "{err:?}");
        assert!(started.elapsed() < Duration::from_millis(100));
    }
    // Past the pre-checks: the child's memory limit ends it.
    let started = Instant::now();
    let err = m.render(GANTT_BOMB).await.expect_err("bomb");
    assert_eq!(err.message, "diagram too complex to render");
    assert!(!err.temporary);
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    // Sent again: remembered, no second process.
    let started = Instant::now();
    assert_eq!(m.render(GANTT_BOMB).await.expect_err("again"), err);
    assert!(started.elapsed() < Duration::from_millis(50));
}

#[test]
fn the_child_limits_hold() {
    // Memory: the allocation past RLIMIT_AS aborts the child.
    let (status, took) = child(256, 30, GANTT_BOMB);
    assert_eq!(status.signal(), Some(6), "{status:?}");
    assert!(took < Duration::from_secs(10), "{took:?}");
    // CPU: SIGXCPU at the soft limit.
    let (status, took) = child(512, 1, &nested_states(4000));
    assert_eq!(status.signal(), Some(24), "{status:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");
}

#[tokio::test]
async fn output_and_wall_clock_are_capped() {
    let small = mermaid(Limits {
        max_output: 100,
        ..Limits::default()
    });
    let err = small
        .render("pie\n\"A\" : 1\n\"B\" : 2\n")
        .await
        .expect_err("too large");
    assert_eq!(err.message, "diagram too complex to render");

    let hasty = mermaid(Limits {
        timeout: Duration::from_millis(200),
        ..Limits::default()
    });
    let started = Instant::now();
    let err = hasty.render(GANTT_BOMB).await.expect_err("timeout");
    assert!(err.temporary, "{err:?}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
}
