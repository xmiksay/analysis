//! Caps the element nesting of attacker-controlled HTML before anything builds
//! a tree of it: html5ever's tree builder scans its open-element stack per tag
//! (quadratic in the depth) and htmd converts recursively (a deep enough page
//! overflows the stack and aborts the process).
//!
//! One linear pass over html5ever's **tokenizer** (no tree) re-emits the page
//! as balanced markup: every open element is closed explicitly (LIFO), a
//! stray end tag is dropped, elements deeper than [`MAX_DEPTH`] lose their
//! tags (their text stays), comments and doctypes are dropped. Because the
//! output closes everything explicitly, the tree builder's depth stays close
//! to the counted one (formatting elements are never left open for it to
//! reconstruct over and over). The ingest runtime's large thread stack is the
//! backstop.

use std::cell::RefCell;
use std::collections::HashMap;

use html5ever::tendril::StrTendril;
use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{
    BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};
use html5ever::{LocalName, local_name};

/// The deepest element nesting kept.
pub const MAX_DEPTH: usize = 64;

/// Elements without content or end tag.
const VOID: &[&str] = &[
    "area", "base", "basefont", "bgsound", "br", "col", "embed", "frame", "hr", "img", "input",
    "keygen", "link", "meta", "param", "source", "track", "wbr",
];

/// Elements whose start tag closes an open one of the same group right above
/// (`<li>a<li>b` are siblings, not nested).
const SELF_CLOSING_GROUPS: &[&[&str]] = &[
    &["li"],
    &["dt", "dd"],
    &["td", "th"],
    &["tr"],
    &["option"],
    &["p"],
];

/// Block elements whose start tag closes an open `<p>` right above.
const CLOSES_P: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "details",
    "div",
    "dl",
    "fieldset",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
];

#[derive(Default)]
struct State {
    out: String,
    /// Characters of text, a whitespace run counted once.
    text_chars: usize,
    in_space: bool,
    /// Every open element, also those beyond the cap (not emitted).
    stack: Vec<LocalName>,
    /// How many of each name are open: a stray end tag is rejected in O(1).
    open: HashMap<LocalName, usize>,
}

impl State {
    fn push(&mut self, name: LocalName, tag: &Tag) {
        if self.stack.len() < MAX_DEPTH {
            self.start_tag(tag);
        }
        *self.open.entry(name.clone()).or_default() += 1;
        self.stack.push(name);
    }

    fn pop(&mut self) {
        let Some(name) = self.stack.pop() else { return };
        if self.stack.len() < MAX_DEPTH {
            self.out.push_str("</");
            self.out.push_str(&name);
            self.out.push('>');
        }
        if let Some(n) = self.open.get_mut(&name) {
            *n -= 1;
        }
    }

    fn top_is(&self, names: &[&str]) -> bool {
        self.stack.last().is_some_and(|t| names.contains(&&**t))
    }

    fn start_tag(&mut self, tag: &Tag) {
        self.out.push('<');
        self.out.push_str(&tag.name);
        for a in &tag.attrs {
            let name = &*a.name.local;
            // A name the tokenizer accepted but that would re-tokenize otherwise.
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_:.".contains(&b))
            {
                continue;
            }
            self.out.push(' ');
            self.out.push_str(name);
            self.out.push_str("=\"");
            for c in a.value.chars() {
                match c {
                    '&' => self.out.push_str("&amp;"),
                    '"' => self.out.push_str("&quot;"),
                    c => self.out.push(c),
                }
            }
            self.out.push('"');
        }
        self.out.push('>');
    }

    fn text(&mut self, text: &str) {
        for c in text.chars() {
            let space = c.is_whitespace();
            if !(space && self.in_space) {
                self.text_chars += 1;
            }
            self.in_space = space;
            match c {
                '&' => self.out.push_str("&amp;"),
                '<' => self.out.push_str("&lt;"),
                '>' => self.out.push_str("&gt;"),
                c => self.out.push(c),
            }
        }
    }

    /// A start tag; what the tokenizer reads next (raw text of `<script>` …).
    fn start(&mut self, tag: &Tag) -> TokenSinkResult<()> {
        let name = tag.name.clone();
        if VOID.contains(&&*name) {
            if self.stack.len() < MAX_DEPTH {
                self.start_tag(tag);
            }
            return TokenSinkResult::Continue;
        }
        for group in SELF_CLOSING_GROUPS {
            if group.contains(&&*name) && self.top_is(group) {
                self.pop();
            }
        }
        if CLOSES_P.contains(&&*name) && self.top_is(&["p"]) {
            self.pop();
        }
        // A self-closing slash on an HTML element is ignored by parsers: it
        // stays open, so it is counted as open here too.
        self.push(name.clone(), tag);
        match name {
            local_name!("title") | local_name!("textarea") => {
                TokenSinkResult::RawData(RawKind::Rcdata)
            }
            local_name!("style")
            | local_name!("xmp")
            | local_name!("iframe")
            | local_name!("noembed")
            | local_name!("noframes")
            | local_name!("noscript") => TokenSinkResult::RawData(RawKind::Rawtext),
            local_name!("script") => TokenSinkResult::RawData(RawKind::ScriptData),
            local_name!("plaintext") => TokenSinkResult::Plaintext,
            _ => TokenSinkResult::Continue,
        }
    }

    fn end(&mut self, name: &LocalName) {
        if self.open.get(name).copied().unwrap_or(0) == 0 {
            return;
        }
        // Amortized O(1): every element is popped once.
        while let Some(top) = self.stack.last() {
            let found = top == name;
            self.pop();
            if found {
                break;
            }
        }
    }
}

struct Sink(RefCell<State>);

impl TokenSink for Sink {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut st = self.0.borrow_mut();
        match token {
            Token::TagToken(tag) => match tag.kind {
                TagKind::StartTag => return st.start(&tag),
                TagKind::EndTag => st.end(&tag.name),
            },
            Token::CharacterTokens(t) => st.text(&t),
            Token::EOFToken => {
                while !st.stack.is_empty() {
                    st.pop();
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

/// HTML re-emitted by [`limit`].
pub struct Limited {
    /// Balanced, at most [`MAX_DEPTH`] elements deep.
    pub html: String,
    /// The length of its text (raw text of `<script>` / `<style>` … included).
    pub text_chars: usize,
}

/// `html` re-emitted balanced, at most [`MAX_DEPTH`] elements deep.
pub fn limit(html: &str) -> Limited {
    let tok = Tokenizer::new(Sink(RefCell::default()), TokenizerOpts::default());
    let input = BufferQueue::default();
    input.push_back(StrTendril::from(html));
    // The sink never asks for a script to run: the tokenizer consumes it all.
    let _ = tok.feed(&input);
    tok.end();
    let st = tok.sink.0.take();
    Limited {
        html: st.out,
        text_chars: st.text_chars,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limit_html(html: &str) -> String {
        limit(html).html
    }

    #[test]
    fn counts_text() {
        assert_eq!(limit("<p>a  b</p>\n\n<p>c &amp; d</p>").text_chars, 9);
    }

    fn depth(html: &str) -> usize {
        let (mut d, mut max) = (0usize, 0);
        let mut rest = html;
        while let Some(i) = rest.find('<') {
            rest = &rest[i + 1..];
            if rest.starts_with('/') {
                d -= 1;
            } else {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric())
                    .collect();
                if !VOID.contains(&name.as_str()) {
                    d += 1;
                    max = max.max(d);
                }
            }
        }
        assert_eq!(d, 0, "unbalanced: {html}");
        max
    }

    #[test]
    fn balances_and_keeps_text() {
        assert_eq!(limit_html("<p>a<b>b</p>c"), "<p>a<b>b</b></p>c");
        assert_eq!(limit_html("<div>x</span></div>"), "<div>x</div>");
        assert_eq!(
            limit_html("<ul><li>a<li>b</ul>"),
            "<ul><li>a</li><li>b</li></ul>"
        );
        assert_eq!(limit_html("<p>a<div>b</div>"), "<p>a</p><div>b</div>");
        assert_eq!(limit_html("a<br/>b<!-- c --><!doctype html>"), "a<br>b");
        assert_eq!(
            limit_html(r#"<a href="x&quot;y" o"n=1>1 &lt; 2</a>"#),
            r#"<a href="x&quot;y">1 &lt; 2</a>"#
        );
        // Raw text is not markup: the `<b>` inside a script stays text.
        assert_eq!(
            limit_html("<script>if (a<b) x()</script>"),
            "<script>if (a&lt;b) x()</script>"
        );
    }

    #[test]
    fn caps_the_depth_linearly() {
        for n in [10_000, 100_000] {
            let start = std::time::Instant::now();
            for open in ["<div>", "<div/>", "<b id=1>", "<p><span>"] {
                let out = limit_html(&format!("{}deep{}", open.repeat(n), "</div>".repeat(n)));
                assert!(depth(&out) <= MAX_DEPTH, "{open}");
                assert!(out.contains("deep"));
            }
            // Generous for an unoptimized build under a parallel test run; a
            // quadratic pass would take hours at 100 000.
            assert!(start.elapsed().as_secs() < 30, "{n}: {:?}", start.elapsed());
        }
    }
}
