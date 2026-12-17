//! The plain text of an HTML fragment (titles): one linear pass over
//! html5ever's tokenizer, no tree. Entities are decoded by the tokenizer;
//! scripts, styles and other raw text are left out; block and cell tags
//! separate words.

use std::cell::RefCell;

use html5ever::tendril::StrTendril;
use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{
    BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};

/// Raw-text elements whose content is not readable text.
const NOT_TEXT: &[&str] = &[
    "script", "style", "xmp", "iframe", "noembed", "noframes", "noscript",
];

/// Tags that separate words.
const BREAKS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "br",
    "dd",
    "div",
    "dl",
    "dt",
    "figcaption",
    "figure",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "li",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "td",
    "th",
    "tr",
    "ul",
];

#[derive(Default)]
struct State {
    out: String,
    /// Inside a [`NOT_TEXT`] element (raw text: nothing nests in it).
    skipping: bool,
}

struct Sink(RefCell<State>);

impl TokenSink for Sink {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut st = self.0.borrow_mut();
        match token {
            Token::TagToken(tag) => {
                let name = &*tag.name;
                if BREAKS.contains(&name) {
                    st.out.push(' ');
                }
                let raw = NOT_TEXT.contains(&name);
                match tag.kind {
                    TagKind::StartTag if raw => {
                        st.skipping = true;
                        return TokenSinkResult::RawData(RawKind::Rawtext);
                    }
                    TagKind::StartTag if name == "plaintext" => {
                        return TokenSinkResult::Plaintext;
                    }
                    TagKind::EndTag if raw => st.skipping = false,
                    _ => {}
                }
            }
            Token::CharacterTokens(t) if !st.skipping => st.out.push_str(&t),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

/// The text of `html` in one line: whitespace runs collapsed.
pub fn html_line(html: &str) -> String {
    let tok = Tokenizer::new(Sink(RefCell::default()), TokenizerOpts::default());
    let input = BufferQueue::default();
    input.push_back(StrTendril::from(html));
    // The sink never asks for a script to run: the tokenizer consumes it all.
    let _ = tok.feed(&input);
    tok.end();
    let out = tok.sink.0.take().out;
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_of_html() {
        assert_eq!(
            html_line("<b>Big</b>&amp;<i>small</i> &lt;tag&gt; [x](y) *z*"),
            "Big&small <tag> [x](y) *z*"
        );
        assert_eq!(html_line("<p>a</p><p>b</p>c<br>d"), "a b c d");
        assert_eq!(
            html_line("x<script>if (a<b) y()</script><style>p{}</style> z"),
            "x z"
        );
        assert_eq!(html_line("  \n "), "");
        // Unclosed raw text swallows the rest, as in a browser.
        assert_eq!(html_line("a<script>b"), "a");
    }
}
