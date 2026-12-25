//! Inputs that amplify a tree builder (formatting-element reconstruction,
//! adoption agency, deep nesting) or the tokenizer (attributes) stay linear:
//! the output (uncapped) at most 4× the input, each well within seconds of CPU
//! time even in an unoptimized build under a parallel test run.

use std::time::{Duration, Instant};

use super::*;

const MIB2: usize = 2 * 1024 * 1024;

/// `prefix`, then `unit(i)` until 2 MiB.
fn fill(prefix: &str, unit: impl Fn(usize) -> String) -> String {
    let mut s = String::from(prefix);
    let mut i = 0;
    while s.len() < MIB2 {
        s += &unit(i);
        i += 1;
    }
    s
}

fn bold60() -> String {
    (0..60).map(|i| format!("<b id={i}>")).collect()
}

/// The CPU time this thread has run (Linux `schedstat`, ns; `None`
/// elsewhere: wall-clock time then). What blows up is the conversion's
/// work, so its CPU time is the bound: wall-clock time also counts the
/// waits for a CPU on a loaded machine and failed there (load ~66).
fn cpu_time() -> Option<Duration> {
    let stat = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    let ns = stat.split_whitespace().next()?.parse().ok()?;
    Some(Duration::from_nanos(ns))
}

fn assert_linear(name: &str, input: &str, format: Format) -> Output {
    assert_linear_with(name, input, format, &Filter::default())
}

fn assert_linear_with(name: &str, input: &str, format: Format, filter: &Filter) -> Output {
    let limits = Limits {
        output_bytes: usize::MAX,
        ..Limits::default()
    };
    let (wall, cpu) = (Instant::now(), cpu_time());
    let out = convert(input, format, None, &limits, filter);
    let took = match (cpu, cpu_time()) {
        (Some(before), Some(after)) => after.saturating_sub(before),
        _ => wall.elapsed(),
    };
    assert!(
        out.markdown.len() <= 4 * input.len().min(MIB2),
        "{name}: {} bytes out",
        out.markdown.len()
    );
    // ~0.2 s CPU in a release build; the tree builder took 13–30 s and 3–5 GB.
    assert!(took < Duration::from_secs(10), "{name}: {took:?}");
    out
}

#[test]
fn reconstruction_patterns() {
    let html = fill(&format!("<ul><li>{}", bold60()), |_| "<li>x".into());
    let out = assert_linear("li + 60 b", &html, Format::Html);
    assert!(
        out.markdown.starts_with("- x\n- x\n"),
        "{:?}",
        out.markdown.get(..40)
    );
    let html = fill(&format!("<p>{}", bold60()), |_| "<div>x</div>".into());
    assert_linear("p + 60 b + div", &html, Format::Html);
    let html = fill("", |i| format!("<b id={i}><i id={i}><p>x</b>"));
    assert_linear("misnested b / i", &html, Format::Html);
}

#[test]
fn deep_nesting() {
    let n = 100_000;
    for open in ["<div>", "<blockquote>", "<ul><li>", "<b id=1>", "<p><span>"] {
        let html = format!("{}deep{}", open.repeat(n), "</div>".repeat(n));
        let out = assert_linear(open, &html, Format::Html);
        assert!(out.markdown.contains("deep"), "{open}");
    }
    let md = "> ".repeat(MIB2 / 2) + "deep";
    assert_linear("> × 1M", &md, Format::Markdown);
    let md = fill("", |_| format!("{}x\n\n", "> ".repeat(100)));
    assert_linear("100 > per paragraph", &md, Format::Markdown);
    let md = fill("", |_| "> * ".into());
    assert_linear("> * × 0.5M", &md, Format::Markdown);
}

#[test]
fn one_tag_with_many_attributes() {
    // The tokenizer compares each attribute with the tag's earlier ones.
    // Its `>` lies beyond the input cap.
    let html = fill("<p>before</p><a", |i| format!(" a{i}")) + ">after";
    let out = assert_linear("attributes", &html, Format::Html);
    assert_eq!(out.markdown, "before");
    let mut html = fill("<p>before</p>", |i| {
        let attrs: String = (0..2000).map(|j| format!(" a{j}")).collect();
        format!("<a{attrs} id={i}>x</a>")
    });
    html.push_str("<p>end");
    let out = assert_linear("tags of 2000 attributes", &html, Format::Html);
    assert!(
        out.markdown.starts_with("before\n\nx"),
        "{:?}",
        out.markdown.get(..20)
    );
    // A big construct is abandoned; reading resumes after its `>`.
    let html = format!(
        "a<img src=\"data:{}\">b<!-- {} -->c",
        "x".repeat(100_000),
        "y".repeat(100_000)
    );
    assert_eq!(md(&html), "abc");
}

#[test]
fn an_abandoned_construct_is_skipped_by_its_kind() {
    let big = "y".repeat(20 * 1024);
    // A comment: up to its `-->`, the markup inside never read.
    assert_eq!(
        md(&format!("a<!-- {big} <b>bold</b> <p>x --> <p>c")),
        "a\n\nc"
    );
    assert_eq!(md(&format!("a<!-- {big} <b>x</b> --!>c")), "ac");
    // A raw-text or dropped element: up to its end tag, content skipped.
    for name in ["script", "style", "textarea", "title", "svg", "SVG", "xmp"] {
        let html =
            format!("a<{name} data-x=\"{big}\">alert('<p>in') <b>x</b> &lt;i&gt;</{name}>after");
        assert_eq!(md(&html), "aafter", "{name}");
        // `xmp` separates words.
        let plain = if name == "xmp" { "a after" } else { "aafter" };
        assert_eq!(plain_text(&html, &Limits::default()), plain, "{name}");
    }
    // Unclosed: the rest is skipped.
    assert_eq!(md(&format!("a<style x=\"{big}\">b <p>c")), "a");
    // Any other tag or a doctype: after the next `>`.
    assert_eq!(md(&format!("a<p x=\"{big}\">b")), "ab");
    assert_eq!(md(&format!("a<!doctype {big}>b")), "ab");
    // `</>` opens nothing: the comment after it is what stalls.
    assert_eq!(md(&format!("a</>b<!-- {big} <p>x -->c")), "abc");
}

/// 20 include and 20 exclude selectors of the largest shape (16 compounds),
/// every compound matching, over deep nesting and many classed tags.
#[test]
fn selectors_stay_linear() {
    let deep = vec!["div.c[k]"; 16].join(" ");
    let child = vec!["div"; 16].join(" > ");
    let mut include = vec![deep.as_str(); 10];
    include.extend(vec![child.as_str(); 10]);
    let exclude = vec![".never .c > div#x"; 20];
    let filter = super::select::filter(&include, &exclude);
    let tag = "<div class='a b c d e f g h' k=1 id=i>";
    let html = fill("", |i| format!("{tag}x{i}"));
    let out = assert_linear_with("nested classed divs", &html, Format::Html, &filter);
    assert!(
        out.markdown.contains("x100"),
        "{:?}",
        out.markdown.get(..40)
    );
    let html = fill("", |_| format!("{tag}y</div>"));
    assert_linear_with("flat classed divs", &html, Format::Html, &filter);
    let html = fill("", |_| "<p class=c>z</p>".into());
    assert_linear_with("unmatched paragraphs", &html, Format::Html, &filter);
}

/// 20 include and 20 exclude selectors of the most parts (32), over tags
/// carrying every class and attribute named: each part check is a bit test.
#[test]
fn selector_parts_stay_linear() {
    let classes: Vec<String> = (0..24).map(|i| format!("c{i}")).collect();
    let attrs: Vec<String> = (0..8).map(|i| format!("a{i}")).collect();
    let selector = format!(
        "div.{}{}",
        classes.join("."),
        attrs.iter().map(|a| format!("[{a}=v]")).collect::<String>()
    );
    let near = selector.replace("[a7=v]", "[a7=w]");
    let filter = super::select::filter(&vec![selector.as_str(); 20], &vec![near.as_str(); 20]);
    let tag = format!(
        "<div class='{}' {}>",
        classes.join(" "),
        attrs.iter().map(|a| format!("{a}=v ")).collect::<String>()
    );
    let html = fill("", |i| format!("{tag}x{i}</div>"));
    let out = assert_linear_with("many-part selectors", &html, Format::Html, &filter);
    assert!(
        out.markdown.contains("x100"),
        "{:?}",
        out.markdown.get(..40)
    );
}
