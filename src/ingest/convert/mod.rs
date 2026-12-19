//! Untrusted HTML, markdown or plain text → safe markdown, in one streaming
//! pass with hard limits.
//!
//! Self-contained (a crate candidate): it depends only on `std`,
//! `html5ever`'s **tokenizer**, `pulldown-cmark`, `url` and its own modules
//! (`src/layering/converter.rs` checks this).
//!
//! # Why no tree
//!
//! A DOM tree builder (html5ever's `tree_builder`) reconstructs open
//! formatting elements at every block and runs the adoption agency for
//! misnested ones: hostile input amplifies 50–85× in time and memory. Here
//! the tokenizer's tokens drive an emitter directly: an element stack of
//! fixed capacity ([`Limits::max_depth`]), simple implied closing (a block
//! closes an open `p`, `li` the previous `li` …) and nothing ever reopened.
//! Every token costs O(depth) at most, so the work is linear in the input.
//!
//! # Invariants of the output
//!
//! - Text is always escaped: outside code spans and fences there is no raw
//!   `<`, and no markup the input did not ask for through allow-listed tags.
//! - Links and images only point to `http` / `https` (links also `mailto`)
//!   URLs, relative ones resolved against `base` (dropped without one).
//! - At most [`Limits::output_bytes`]; a cut closes the open constructs
//!   (a link cut short is dropped, code is never left open).
//!
//! HTML may be reduced by a [`Filter`] of CSS selectors (`select`): the
//! content of excluded elements is dropped like a `script`'s; with include
//! selectors only the content of the outermost matching elements is emitted
//! ([`Stats::include_matched`] tells whether any matched).
//!
//! The consumer must still render the markdown with raw HTML disabled and the
//! same URL allow-list: this is one parser's view of hostile input.
//!
//! # Usage
//!
//! ```ignore
//! let out = convert(html, Format::Html, Some(&page_url), &Limits::default(), &filter);
//! if out.truncated { /* mark the cut */ }
//! ```

mod emit;
mod escape;
mod html;
mod images;
mod markdown;
mod plain;
mod select;
mod tags;
mod tokens;

use url::Url;

use self::emit::Emitter;
pub use self::images::{ALT_MAX, ImageAction, defuse_html, growth_max, rewrite_images};
pub use self::select::{Filter, Selector, SelectorError};

/// What the input is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// An HTML document or fragment.
    Html,
    /// CommonMark (+ tables); raw HTML in it is dropped.
    Markdown,
    /// Plain text: blank lines separate paragraphs, a newline is a line break.
    Text,
}

/// Hard limits of one conversion.
#[derive(Clone, Debug)]
pub struct Limits {
    /// The input is cut to this many bytes (at a char boundary) first.
    pub input_bytes: usize,
    /// The output never exceeds this many bytes.
    pub output_bytes: usize,
    /// Open elements tracked (HTML) / block quotes kept (markdown); deeper
    /// structure is ignored, its text kept.
    pub max_depth: usize,
    /// Nested lists kept; deeper items are flattened into the deepest one.
    pub max_list_depth: usize,
    /// Tokens (HTML) or events (markdown) processed; the rest is cut.
    pub max_tokens: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            input_bytes: 2 * 1024 * 1024,
            output_bytes: 1024 * 1024,
            max_depth: 64,
            max_list_depth: 8,
            max_tokens: 2_000_000,
        }
    }
}

/// What a conversion saw.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Characters of text written (markup and escapes not counted, a
    /// whitespace run counted once).
    pub text_chars: usize,
    /// Tokens (HTML) or events (markdown) processed.
    pub tokens: usize,
    /// An include selector of the [`Filter`] matched an element with text; `true`
    /// without include selectors and for markdown or text (never filtered).
    pub include_matched: bool,
}

/// The result of [`convert`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    /// Trimmed markdown; empty when nothing readable was left.
    pub markdown: String,
    /// The input, output or token limit cut the conversion short.
    pub truncated: bool,
    pub stats: Stats,
}

/// `input` as safe markdown within `limits`; relative URLs resolve against
/// `base`, HTML is reduced by `filter`. Never panics, linear in the input.
pub fn convert(
    input: &str,
    format: Format,
    base: Option<&Url>,
    limits: &Limits,
    filter: &Filter,
) -> Output {
    let cut = head(input, limits.input_bytes);
    let mut emit = Emitter::new(limits);
    let (tokens, include_matched) = match format {
        Format::Html => html::convert(cut, base, limits, filter, &mut emit),
        Format::Markdown => (markdown::convert(cut, base, limits, &mut emit), true),
        Format::Text => {
            text(cut, &mut emit);
            (0, true)
        }
    };
    let truncated = cut.len() < input.len() || tokens > limits.max_tokens || emit.is_full();
    let text_chars = emit.text_chars();
    Output {
        markdown: emit.finish(),
        truncated,
        stats: Stats {
            text_chars,
            tokens,
            include_matched,
        },
    }
}

/// The plain text of an HTML fragment in one line (titles): entities decoded,
/// scripts, styles and other dropped elements left out, blocks separating
/// words, whitespace runs collapsed; at most [`Limits::output_bytes`].
pub fn plain_text(input_html: &str, limits: &Limits) -> String {
    plain::text(head(input_html, limits.input_bytes), limits)
}

fn text(input: &str, emit: &mut Emitter) {
    // A lone `\r` ends a line too.
    for line in escape::normalize(input, &mut false).lines() {
        if emit.is_full() {
            return;
        }
        if line.trim().is_empty() {
            emit.block(emit::Sep::Blank);
        } else {
            emit.hard_break();
            emit.text(line);
        }
    }
}

/// At most `max` bytes of `text`, cut at a char boundary.
pub fn head(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or_default()
}

#[cfg(test)]
mod tests;
