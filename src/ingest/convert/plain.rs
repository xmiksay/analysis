//! The plain text of HTML (titles): the tokenizer's text, dropped elements
//! left out, word-separating tags as spaces, whitespace collapsed.

use std::cell::RefCell;

use html5ever::tokenizer::{TagKind, Token, TokenSinkResult};

use super::Limits;
use super::tags;
use super::tokens::{self, Handler};

struct Plain {
    out: String,
    limit: usize,
    full: bool,
    space: bool,
    max_tokens: usize,
    tokens: usize,
    /// Open dropped elements (counted by name, no stack: titles are small
    /// and only the text matters).
    dropping: usize,
    raw_drop: bool,
}

/// `html` as one line of text, at most `limits.output_bytes`.
pub fn text(html: &str, limits: &Limits) -> String {
    let plain = RefCell::new(Plain {
        out: String::new(),
        limit: limits.output_bytes,
        full: false,
        space: false,
        max_tokens: limits.max_tokens,
        tokens: 0,
        dropping: 0,
        raw_drop: false,
    });
    tokens::run(html, &plain);
    plain.into_inner().out
}

impl Plain {
    fn push_text(&mut self, text: &str) {
        for c in text.chars() {
            if c.is_whitespace() {
                self.space = !self.out.is_empty();
                continue;
            }
            let extra = usize::from(self.space) + c.len_utf8();
            if self.out.len() + extra > self.limit {
                self.full = true;
                return;
            }
            if self.space {
                self.out.push(' ');
                self.space = false;
            }
            self.out.push(c);
        }
    }
}

impl Handler for Plain {
    fn token(&mut self, token: Token) -> TokenSinkResult<()> {
        if !matches!(token, Token::ParseError(_)) {
            self.tokens += 1;
        }
        match token {
            Token::TagToken(tag) => {
                self.raw_drop = false;
                let name = &tag.name;
                if tags::separates_words(name) {
                    self.space = !self.out.is_empty();
                }
                let dropped = tags::is_dropped(name) && !tags::is_void(name);
                match tag.kind {
                    TagKind::StartTag => {
                        let switch = tags::switch(name);
                        if dropped && !matches!(switch, TokenSinkResult::Continue) {
                            self.raw_drop = true;
                        } else if dropped && !tag.self_closing {
                            self.dropping += 1;
                        }
                        return switch;
                    }
                    TagKind::EndTag if dropped && !tags::switch_is_raw(name) => {
                        self.dropping = self.dropping.saturating_sub(1);
                    }
                    TagKind::EndTag => {}
                }
            }
            Token::CharacterTokens(t) if !self.raw_drop && self.dropping == 0 => {
                self.push_text(&t);
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }

    fn tokens(&self) -> usize {
        self.tokens
    }

    fn stopped(&self) -> bool {
        self.full || self.tokens > self.max_tokens
    }

    fn resync(&mut self) {
        self.raw_drop = false;
    }
}
