//! Attacker-controlled HTML and markdown (feed summaries, article pages) →
//! stored markdown.
//!
//! Every input goes the same way: its nesting capped ([`depth::limit`], a
//! linear pass), sanitized (ammonia's allow-list: no scripts, styles, frames,
//! objects or event handlers survive, link and image URLs keep only `http` /
//! `https` / `mailto`, relative ones resolved against the page or dropped
//! without one), then converted by `htmd`, which escapes markup-like text and
//! emits no raw HTML (a bare `<pre>` becomes a fenced block). Plain text is
//! HTML-escaped first; markdown is rendered to HTML first (`pulldown-cmark`)
//! and so never stored verbatim. The UI must still render the stored markdown
//! with raw HTML disabled and the same URL allow-list: both layers are required.

use std::collections::HashSet;

use ammonia::UrlRelative;
use htmd::HtmlToMarkdown;
use htmd::options::{NestingDepthLimit, Options};
use url::Url;

use super::depth::{self, MAX_DEPTH};

/// Elements removed together with their content (ammonia keeps the text of
/// other disallowed elements).
const DROP_WITH_CONTENT: &[&str] = &[
    "script", "style", "iframe", "noscript", "object", "embed", "template", "svg", "math",
    "canvas", "frameset", "frame", "title",
];

/// `html` reduced to the allow-listed tags and safe URLs.
pub fn sanitize(html: &str, base: Option<&Url>) -> String {
    let mut b = ammonia::Builder::default();
    b.url_schemes(HashSet::from(["http", "https", "mailto"]))
        .clean_content_tags(DROP_WITH_CONTENT.iter().copied().collect())
        .link_rel(None);
    match base {
        Some(u) => b.url_relative(UrlRelative::RewriteWithBase(u.clone())),
        None => b.url_relative(UrlRelative::Deny),
    };
    b.clean(html).to_string()
}

fn converter() -> HtmlToMarkdown {
    let options = Options {
        bare_pre_as_code_block: true,
        // A second guard behind `depth::limit` (the tree builder may add a few
        // levels): deeper subtrees are skipped, never walked recursively.
        nesting_depth_limit: NestingDepthLimit::Omit(MAX_DEPTH * 2),
        ..Options::default()
    };
    HtmlToMarkdown::builder().options(options).build()
}

/// `html` (depth-capped, sanitized) as markdown; empty when nothing readable is left.
pub fn to_markdown(html: &str, base: Option<&Url>) -> String {
    convert(&sanitize(&depth::limit(html).html, base))
}

/// [`to_markdown`] and the length of the sanitized text (markup not counted,
/// a whitespace run counted once).
pub fn to_markdown_measured(html: &str, base: Option<&Url>) -> (String, usize) {
    let clean = sanitize(&depth::limit(html).html, base);
    let text_chars = depth::limit(&clean).text_chars;
    (convert(&clean), text_chars)
}

fn convert(clean: &str) -> String {
    // The converter only fails on I/O of its writer, which is a String here.
    converter()
        .convert(clean)
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// Plain text as markdown: markup-like text stays text; blank lines
/// separate paragraphs, a single newline is a line break.
pub fn text_to_markdown(text: &str) -> String {
    let mut html = String::with_capacity(text.len() + 64);
    let mut para: Vec<String> = Vec::new();
    // A trailing empty line ends the last paragraph.
    for line in text.lines().map(str::trim).chain([""]) {
        if !line.is_empty() {
            para.push(escape(line));
        } else if !para.is_empty() {
            html.push_str("<p>");
            html.push_str(&para.join("<br>"));
            html.push_str("</p>");
            para.clear();
        }
    }
    to_markdown(&html, None)
}

/// Untrusted markdown re-rendered through the HTML path (raw HTML in it is
/// sanitized like any other). The rendered HTML is cut to
/// [`ARTICLE_INPUT_MAX`] too: nested containers (`> > …`) render to ~13×
/// their size, which would cost the HTML stages seconds.
pub fn markdown_to_markdown(md: &str, base: Option<&Url>) -> String {
    let opts =
        pulldown_cmark::Options::ENABLE_TABLES | pulldown_cmark::Options::ENABLE_STRIKETHROUGH;
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, pulldown_cmark::Parser::new_ext(md, opts));
    to_markdown(head(&html, ARTICLE_INPUT_MAX), base)
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
    out
}

/// At most `max` bytes of `text`, cut at a char boundary (input caps).
pub fn head(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Plain text in one line: whitespace runs collapsed (titles).
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// At most `max` characters; a cut text ends with `…` (counted).
pub fn cut_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let keep: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{keep}…")
}

/// [`cut_chars`] for markdown: a cut never leaves a partial link / image, an
/// open code span or a dangling escape (which would escape the `…`).
pub fn cut_markdown(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut keep: String = text.chars().take(max.saturating_sub(1)).collect();
    if let Some(i) = unfinished_start(&keep) {
        let link = keep.as_bytes().get(i) == Some(&b'[');
        keep.truncate(i);
        if link && keep.ends_with('!') {
            keep.pop();
        }
    }
    let backslashes = keep.len() - keep.trim_end_matches('\\').len();
    if backslashes % 2 == 1 {
        keep.pop();
    }
    format!("{}…", keep.trim_end())
}

/// Where the first link / image or code span left unfinished at the end of
/// `md` starts. A code span (a backtick run up to the next run of the same
/// length) is skipped: a `[` in it is text.
fn unfinished_start(md: &str) -> Option<usize> {
    let b = md.as_bytes();
    let mut opens: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'`' => {
                let run = backtick_run(&b[i..]);
                match closing_run(b, i + run, run) {
                    Some(end) => {
                        i = end;
                        continue;
                    }
                    None => return Some(opens.first().copied().unwrap_or(i)),
                }
            }
            b'[' => opens.push(i),
            b']' if b.get(i + 1) == Some(&b'(') => match md[i + 2..].find(')') {
                Some(j) => {
                    opens.pop();
                    i += 2 + j;
                }
                None => return Some(opens.first().copied().unwrap_or(i)),
            },
            b']' => {
                opens.pop();
            }
            _ => {}
        }
        i += 1;
    }
    opens.first().copied()
}

fn backtick_run(b: &[u8]) -> usize {
    b.iter().take_while(|&&c| c == b'`').count()
}

/// The end of the first run of exactly `len` backticks from `from`.
fn closing_run(b: &[u8], from: usize, len: usize) -> Option<usize> {
    let mut i = from;
    while i < b.len() {
        if b[i] == b'`' {
            let run = backtick_run(&b[i..]);
            if run == len {
                return Some(i + run);
            }
            i += run;
        } else {
            i += 1;
        }
    }
    None
}

/// Appended to an article cut at the size cap.
pub const TRUNCATED: &str = "\n\n*[Article truncated]*";

/// At most `max` bytes (a char boundary), with [`TRUNCATED`] when cut.
pub fn cut_bytes(text: String, max: usize) -> String {
    if text.len() <= max {
        return text;
    }
    format!(
        "{}{TRUNCATED}",
        head(&text, max.saturating_sub(TRUNCATED.len()))
    )
}

/// What an article response is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Html,
    Markdown,
}

/// The input of an article conversion: a longer page is cut to it first
/// (the stored markdown is capped at 1 MiB anyway), so conversion time and
/// memory stay bounded.
pub const ARTICLE_INPUT_MAX: usize = 2 * 1024 * 1024;

/// A whole article page (its `<body>`, no content filtering; at most
/// [`ARTICLE_INPUT_MAX`] bytes of it) as markdown, at most `max` bytes; `Err`
/// with a short reason when nothing readable is left.
pub fn article_markdown(
    text: &str,
    format: Format,
    url: &Url,
    max: usize,
) -> Result<String, &'static str> {
    let text = head(text, ARTICLE_INPUT_MAX);
    let md = match format {
        Format::Html => to_markdown(text, Some(url)),
        Format::Markdown => markdown_to_markdown(text, Some(url)),
    };
    if md.is_empty() {
        return Err("no readable content");
    }
    Ok(cut_bytes(md, max))
}

#[cfg(test)]
mod tests;
