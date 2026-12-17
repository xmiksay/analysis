//! Drives html5ever's tokenizer (no tree builder) over the input in chunks,
//! for a [`Handler`].
//!
//! The tokenizer itself has one superlinear spot: each attribute of a tag is
//! checked against the tag's earlier ones (quadratic in a tag's attribute
//! count; 2 MiB of one tag's attributes take ~50 s). So no single tag may
//! keep the tokenizer busy for long: when [`MAX_STALL`] bytes pass without a
//! token (only a tag, comment or doctype accumulates that long), the
//! construct is abandoned, the input resumes after the next `>` with a fresh
//! tokenizer (the handler's state is kept). Text and raw text are emitted as
//! they are read, so they never stall.

use std::cell::RefCell;

use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{
    BufferQueue, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};

/// Bytes fed to the tokenizer at once.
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

struct Sink<'a, H>(&'a RefCell<H>);

impl<H: Handler> TokenSink for Sink<'_, H> {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        let mut h = self.0.borrow_mut();
        if h.stopped() {
            return TokenSinkResult::Continue;
        }
        h.token(token)
    }
}

/// The end of the char-boundary chunk starting at `from`.
fn chunk_end(input: &str, from: usize) -> usize {
    let mut end = (from + CHUNK).min(input.len());
    while !input.is_char_boundary(end) {
        end += 1;
    }
    end
}

/// Feeds `input` to tokenizers driving `handler` until its end or the
/// handler stops; the end of input reaches it as `EOFToken`.
pub fn run<H: Handler>(input: &str, handler: &RefCell<H>) {
    let mut pos = 0;
    loop {
        let tok = Tokenizer::new(Sink(handler), TokenizerOpts::default());
        let queue = BufferQueue::default();
        let mut stalled = 0;
        loop {
            if handler.borrow().stopped() {
                return;
            }
            let Some(chunk) = input.get(pos..chunk_end(input, pos)) else {
                tok.end();
                return;
            };
            if chunk.is_empty() {
                tok.end();
                return;
            }
            let before = handler.borrow().tokens();
            queue.push_back(StrTendril::from(chunk));
            // The sink never asks for a script to run: the chunk is consumed.
            let _ = tok.feed(&queue);
            pos += chunk.len();
            if handler.borrow().tokens() == before {
                stalled += chunk.len();
            } else {
                stalled = 0;
            }
            if stalled >= MAX_STALL {
                break;
            }
        }
        let rest = input.get(pos..).unwrap_or_default();
        pos += rest.find('>').map_or(rest.len(), |i| i + 1);
        handler.borrow_mut().resync();
    }
}
