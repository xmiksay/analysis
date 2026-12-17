//! Drives html5ever's tokenizer (no tree builder) over the input in pieces,
//! for a [`Handler`].
//!
//! The tokenizer itself has one superlinear spot: each attribute of a tag is
//! checked against the tag's earlier ones (quadratic in a tag's attribute
//! count; 2 MiB of one tag's attributes take ~50 s). So no single construct
//! may keep the tokenizer busy for long: when [`MAX_STALL`] bytes pass
//! without a token (only a tag, comment or doctype accumulates that long),
//! the construct is abandoned and the input resumes with a fresh tokenizer
//! (the handler's state is kept) after it, judged by how it starts:
//!
//! - a comment: after the next `-->` (or `--!>`);
//! - a start tag of a raw-text element (`script`, `style`, `title`,
//!   `textarea`, `xmp`, `iframe`, `noembed`, `noframes`, `plaintext`) or of
//!   `svg`, `math`, `template`: at its end tag, the content skipped;
//! - anything else (a tag, doctype, `<!…`, `<?…`): after the next `>`.
//!
//! Every search starts where the feeding stopped: the input is never fed
//! twice. The input is fed in pieces that end before each `<` (and at most
//! [`CHUNK`] bytes), so the stalled construct starts at the first piece that
//! opens one after the last markup token. Text and raw text are emitted as
//! they are read, so they never stall.

use std::cell::{Cell, RefCell};

use html5ever::LocalName;
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{
    BufferQueue, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};

use super::{head, tags};

/// Bytes fed to the tokenizer at once at most.
const CHUNK: usize = 2 * 1024;
/// Bytes without a token after which the construct being read is abandoned.
pub const MAX_STALL: usize = 8 * 1024;

pub trait Handler {
    /// One token; what the tokenizer reads next.
    fn token(&mut self, token: Token) -> TokenSinkResult<()>;
    /// Tokens processed (parse errors not counted).
    fn tokens(&self) -> usize;
    /// Nothing more is wanted (a limit was reached).
    fn stopped(&self) -> bool;
    /// The tokenizer was replaced after a stall: it reads markup again.
    fn resync(&mut self);
}

struct Sink<'a, H> {
    handler: &'a RefCell<H>,
    /// Tags, comments and doctypes seen (the ends of constructs).
    markup: Cell<usize>,
}

impl<H: Handler> TokenSink for Sink<'_, H> {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        if matches!(
            token,
            Token::TagToken(_) | Token::CommentToken(_) | Token::DoctypeToken(_)
        ) {
            self.markup.set(self.markup.get() + 1);
        }
        let mut h = self.handler.borrow_mut();
        if h.stopped() {
            return TokenSinkResult::Continue;
        }
        h.token(token)
    }
}

/// The end of the piece starting at `from`: before the next `<`, at most
/// [`CHUNK`] bytes (at a char boundary).
fn piece_end(input: &str, from: usize) -> usize {
    let mut end = (from + CHUNK).min(input.len());
    while !input.is_char_boundary(end) {
        end += 1;
    }
    let bytes = input.as_bytes();
    let next_lt = bytes
        .get(from + 1..end)
        .and_then(|b| b.iter().position(|&c| c == b'<'));
    next_lt.map_or(end, |i| from + 1 + i)
}

/// Whether a `<` at the start of `s` opens a construct in the data state (a
/// tag, end tag, comment, doctype or bogus comment; not `</>`).
fn opens_construct(s: &str) -> bool {
    let mut b = s.bytes();
    if b.next() != Some(b'<') {
        return false;
    }
    match b.next() {
        Some(c) if c.is_ascii_alphabetic() || c == b'!' || c == b'?' => true,
        Some(b'/') => b.next() != Some(b'>'),
        _ => false,
    }
}

/// Feeds `input` to tokenizers driving `handler` until its end or the
/// handler stops; the end of input reaches it as `EOFToken`.
pub fn run<H: Handler>(input: &str, handler: &RefCell<H>) {
    let mut pos = 0;
    loop {
        let sink = Sink {
            handler,
            markup: Cell::new(0),
        };
        let tok = Tokenizer::new(sink, TokenizerOpts::default());
        let queue = BufferQueue::default();
        let mut stalled = 0;
        // Where the construct still being read started, if one is.
        let mut open = None;
        loop {
            if handler.borrow().stopped() {
                return;
            }
            let end = piece_end(input, pos);
            let Some(piece) = input.get(pos..end).filter(|p| !p.is_empty()) else {
                tok.end();
                return;
            };
            let tokens = handler.borrow().tokens();
            let markup = tok.sink.markup.get();
            queue.push_back(StrTendril::from(piece));
            // The sink never asks for a script to run: the piece is consumed.
            let _ = tok.feed(&queue);
            if tok.sink.markup.get() != markup {
                open = None;
            } else if open.is_none() && opens_construct(piece) {
                open = Some(pos);
            }
            pos = end;
            if handler.borrow().tokens() == tokens {
                stalled += piece.len();
            } else {
                stalled = 0;
            }
            if stalled >= MAX_STALL {
                break;
            }
        }
        pos = resume(input, open, pos);
        handler.borrow_mut().resync();
    }
}

/// Where reading resumes after abandoning the construct at `open`, the input
/// fed up to `fed`.
fn resume(input: &str, open: Option<usize>, fed: usize) -> usize {
    let s = open.and_then(|at| input.get(at..)).unwrap_or_default();
    // A match may straddle `fed`: searches start a little before it.
    let from = |back: usize| head(input, fed.saturating_sub(back)).len();
    let rest = |from: usize| input.get(from..).unwrap_or_default();
    if s.starts_with("<!--") {
        let from = from(3).max(open.unwrap_or_default() + 4);
        let end = ["-->", "--!>"]
            .iter()
            .filter_map(|e| rest(from).find(e).map(|i| from + i + e.len()))
            .min();
        return end.unwrap_or(input.len());
    }
    if let Some(name) = start_tag_name(s).filter(tags::skipped_whole) {
        let from = from(name.len() + 1).max(open.unwrap_or_default() + 1);
        return end_tag(input, from, &name).unwrap_or(input.len());
    }
    rest(fed).find('>').map_or(input.len(), |i| fed + i + 1)
}

/// The (lower-case) name of the start tag `s` starts with.
fn start_tag_name(s: &str) -> Option<LocalName> {
    let name = s.strip_prefix('<')?;
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let len = name
        .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
        .unwrap_or(name.len());
    Some(LocalName::from(name.get(..len)?.to_ascii_lowercase()))
}

/// The position of the first end tag `</name` (any case) at or after `from`.
fn end_tag(input: &str, from: usize, name: &str) -> Option<usize> {
    let bytes = input.as_bytes();
    let rest = input.get(from..)?;
    rest.match_indices("</").map(|(i, _)| from + i).find(|&i| {
        let at = i + 2;
        let ends = bytes
            .get(at + name.len())
            .is_none_or(|b| b.is_ascii_whitespace() || *b == b'/' || *b == b'>');
        bytes
            .get(at..at + name.len())
            .is_some_and(|n| n.eq_ignore_ascii_case(name.as_bytes()))
            && ends
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_end_before_each_lt() {
        assert_eq!(piece_end("ab<c<d", 0), 2);
        assert_eq!(piece_end("ab<c<d", 2), 4);
        assert_eq!(piece_end("ab<c<d", 4), 6);
        let long = "x".repeat(CHUNK + 5);
        assert_eq!(piece_end(&long, 0), CHUNK);
    }

    #[test]
    fn constructs_are_recognised() {
        for s in ["<a", "<!--", "<!doctype", "<?x", "</a", "</ x"] {
            assert!(opens_construct(s), "{s}");
        }
        for s in ["</>", "<3", "< a", "<", "a<b"] {
            assert!(!opens_construct(s), "{s}");
        }
        assert_eq!(start_tag_name("<SCRIPT x>").as_deref(), Some("script"));
        assert_eq!(start_tag_name("<svg>").as_deref(), Some("svg"));
        assert_eq!(start_tag_name("</svg>"), None);
        let s = "a</scriptx></SCRIPT >";
        assert_eq!(end_tag(s, 0, "script"), Some(11));
        assert_eq!(end_tag("</script", 0, "script"), Some(0));
        assert_eq!(end_tag("</scrip", 0, "script"), None);
    }
}
