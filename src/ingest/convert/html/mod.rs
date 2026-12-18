//! HTML tokens → [`Emitter`] calls: a fixed-capacity element stack, the
//! spec's simple implied closings (never a reconstruction), an allow-list of
//! tags with markdown; the rest is ignored, its text kept.

mod structure;

use std::cell::RefCell;
use std::collections::HashMap;

use html5ever::tokenizer::{Tag, TagKind, Token, TokenSinkResult};
use html5ever::{LocalName, local_name};
use url::Url;

use super::Limits;
use super::emit::{Emitter, Sep};
use super::select::{Filter, Hit, Matcher};
use super::tags;
use super::tokens::{self, Handler};

/// What an open element started in the emitter (ended when it is popped).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opened {
    Nothing,
    /// Content dropped until it ends (`script`, `template`, … or inside one).
    Drop,
    /// Content dropped until it ends: an element an exclude selector matched,
    /// or inside one. Unlike [`Opened::Drop`] it still ends implicitly (an
    /// excluded `li` at the next `li`, an excluded `p` at a block).
    Excluded,
    Block,
    Heading,
    Span,
    Code,
    Pre,
    Quote,
    /// A list (`true`: it nests in the emitter; `false`: flattened).
    List(bool),
    Item,
    Table,
    Cell,
}

struct Open {
    name: LocalName,
    opened: Opened,
    /// The selectors' state ([`Matcher::step`]); empty without a filter.
    state: Vec<u64>,
    /// The outermost element an include selector matched.
    include: bool,
}

struct Converter<'a> {
    emit: &'a mut Emitter,
    base: Option<&'a Url>,
    stack: Vec<Open>,
    max_depth: usize,
    max_tokens: usize,
    tokens: usize,
    /// Open [`Opened::Drop`] and [`Opened::Excluded`] elements.
    dropping: usize,
    /// Open [`Opened::Drop`] elements.
    hard_dropping: usize,
    /// A dropped element open beyond the stack's capacity and how many of
    /// its name are open: content is dropped until its end tag.
    overflow_drop: Option<(LocalName, usize)>,
    /// Elements open beyond the stack's capacity, by name: their end tags
    /// close them, never a pushed element (an excluded ancestor would end
    /// early). Popping a pushed element ends them all.
    unpushed: HashMap<LocalName, usize>,
    /// Inside the raw text of a dropped element (`<script>` …): its text is
    /// left out until the next tag (its end tag), on the stack or not.
    raw_drop: bool,
    /// A `head` is open (any other start tag closes it).
    head_open: bool,
    matcher: Option<Matcher<'a>>,
    /// The filter has include selectors: only included content is emitted.
    has_include: bool,
    /// An included element is open.
    including: bool,
    /// The emitter's text characters when the included element opened.
    include_chars: usize,
    /// Text was emitted inside an included element (an empty match — a
    /// script-rendered shell — does not count).
    include_matched: bool,
}

/// Converts `input` through `emit`; the tokens processed and whether an
/// include selector matched (`true` without include selectors).
pub fn convert(
    input: &str,
    base: Option<&Url>,
    limits: &Limits,
    filter: &Filter,
    emit: &mut Emitter,
) -> (usize, bool) {
    let conv = RefCell::new(Converter {
        emit,
        base,
        // The capacity is the depth limit (allocated up to a sane bound).
        stack: Vec::with_capacity(limits.max_depth.min(1024)),
        max_depth: limits.max_depth,
        max_tokens: limits.max_tokens,
        tokens: 0,
        dropping: 0,
        hard_dropping: 0,
        overflow_drop: None,
        unpushed: HashMap::new(),
        raw_drop: false,
        head_open: false,
        matcher: Matcher::new(filter),
        has_include: !filter.include.is_empty(),
        including: false,
        include_chars: 0,
        include_matched: false,
    });
    tokens::run(input, &conv);
    let mut conv = conv.into_inner();
    while !conv.stack.is_empty() {
        conv.pop();
    }
    (conv.tokens, !conv.has_include || conv.include_matched)
}

impl Handler for Converter<'_> {
    fn token(&mut self, token: Token) -> TokenSinkResult<()> {
        if !matches!(token, Token::ParseError(_)) {
            self.tokens += 1;
        }
        if self.tokens > self.max_tokens {
            return TokenSinkResult::Continue;
        }
        match token {
            Token::TagToken(tag) => {
                self.raw_drop = false;
                match tag.kind {
                    TagKind::StartTag => return self.start(&tag),
                    TagKind::EndTag => self.end(&tag.name),
                }
            }
            Token::CharacterTokens(t) if !self.raw_drop && !self.is_dropping() && self.inside() => {
                self.emit.text(&t);
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }

    fn tokens(&self) -> usize {
        self.tokens
    }

    fn stopped(&self) -> bool {
        self.tokens > self.max_tokens || self.emit.is_full()
    }

    fn resync(&mut self) {
        self.raw_drop = false;
    }
}

impl Converter<'_> {
    fn start(&mut self, tag: &Tag) -> TokenSinkResult<()> {
        let name = &tag.name;
        let switch = tags::switch(name);
        if tags::is_dropped(name) && !matches!(switch, TokenSinkResult::Continue) {
            self.raw_drop = true;
        }
        if self.head_open && !tags::in_head(name) {
            self.close_up_to(|o| o.name == local_name!("head"), |_| false);
        }
        // Only excluded elements open: they end implicitly like any other.
        // Beyond the stack's capacity the structure is ignored.
        if self.hard_dropping == 0 && self.overflow_drop.is_none() && self.unpushed.is_empty() {
            self.implied_closings(name);
        }
        if self.is_dropping() {
            // Foreign content (`<svg>`) honors `/>`.
            if !tags::is_void(name) && !tag.self_closing {
                let opened = if self.hard_dropping > 0 || tags::is_dropped(name) {
                    Opened::Drop
                } else {
                    Opened::Excluded
                };
                self.push(&tag.name, opened);
            }
            return switch;
        }
        let (state, hit) = self.select(tag);
        if hit.exclude {
            if !tags::is_void(name) {
                let opened = if tags::is_dropped(name) {
                    Opened::Drop
                } else {
                    Opened::Excluded
                };
                self.push(&tag.name, opened);
            }
            return switch;
        }
        let entering = hit.include && !self.including;
        if !entering && !self.inside() {
            // Outside every included element: the structure only (a dropped
            // element's content stays dropped, included or not).
            if !tags::is_void(name) {
                let opened = if tags::is_dropped(name) {
                    Opened::Drop
                } else {
                    Opened::Nothing
                };
                self.push_with(&tag.name, opened, state, false);
            }
            return switch;
        }
        if entering {
            self.include_chars = self.emit.text_chars();
            self.emit.block(Sep::Blank);
        }
        match *name {
            local_name!("br") => self.emit.hard_break(),
            local_name!("hr") => self.emit.rule(),
            local_name!("img") => self.image(tag),
            _ if tags::is_void(name) => {}
            _ => {
                let opened = if entering {
                    self.open_included(name, tag)
                } else {
                    self.open(name, tag)
                };
                self.push_with(&tag.name, opened, state, entering);
                return switch;
            }
        }
        // An included void element stands alone.
        if entering {
            self.include_matched |= self.emit.text_chars() > self.include_chars;
            self.emit.block(Sep::Blank);
        }
        switch
    }

    /// The selectors' state of a start tag and what it matches; nothing
    /// matches beyond the stack's capacity.
    fn select(&self, tag: &Tag) -> (Vec<u64>, Hit) {
        match &self.matcher {
            Some(m) if self.stack.len() < self.max_depth => {
                m.step(tag, self.stack.last().map(|o| o.state.as_slice()))
            }
            _ => (Vec::new(), Hit::default()),
        }
    }

    /// Content here is emitted (no include selectors, or inside an included element).
    fn inside(&self) -> bool {
        !self.has_include || self.including
    }

    fn end(&mut self, name: &LocalName) {
        if let Some((root, open)) = &mut self.overflow_drop {
            if root == name {
                *open -= 1;
                if *open == 0 {
                    self.overflow_drop = None;
                }
            }
            return;
        }
        if let Some(open) = self.unpushed.get_mut(name) {
            *open -= 1;
            if *open == 0 {
                self.unpushed.remove(name);
            }
            return;
        }
        match *name {
            // `</br>` is a `<br>` in browsers.
            local_name!("br") if self.dropping == 0 && self.inside() => self.emit.hard_break(),
            local_name!("br") => {}
            _ => self.end_tag(name),
        }
    }

    fn is_dropping(&self) -> bool {
        self.dropping > 0 || self.overflow_drop.is_some()
    }

    fn push(&mut self, name: &LocalName, opened: Opened) {
        self.push_with(name, opened, Vec::new(), false);
    }

    fn push_with(&mut self, name: &LocalName, opened: Opened, state: Vec<u64>, include: bool) {
        // Beyond the capacity the structure is ignored (its text is kept),
        // except that a dropped element's content stays dropped.
        if self.stack.len() >= self.max_depth {
            match &mut self.overflow_drop {
                Some((root, open)) if root == name => *open += 1,
                Some(_) => {}
                None if matches!(opened, Opened::Drop | Opened::Excluded) && self.dropping == 0 => {
                    self.overflow_drop = Some((name.clone(), 1));
                }
                None => *self.unpushed.entry(name.clone()).or_default() += 1,
            }
            return;
        }
        match opened {
            Opened::Drop => {
                self.dropping += 1;
                self.hard_dropping += 1;
            }
            Opened::Excluded => self.dropping += 1,
            _ => {}
        }
        self.head_open |= *name == local_name!("head");
        self.including |= include;
        self.stack.push(Open {
            name: name.clone(),
            opened,
            state,
            include,
        });
    }

    fn pop(&mut self) {
        let Some(open) = self.stack.pop() else { return };
        if !self.unpushed.is_empty() {
            self.unpushed.clear();
        }
        if open.name == local_name!("head") {
            self.head_open = false;
        }
        let e = &mut *self.emit;
        match open.opened {
            Opened::Nothing => {}
            Opened::Drop => {
                self.dropping = self.dropping.saturating_sub(1);
                self.hard_dropping = self.hard_dropping.saturating_sub(1);
            }
            Opened::Excluded => self.dropping = self.dropping.saturating_sub(1),
            Opened::Block => e.block(Sep::Blank),
            Opened::Heading => e.heading_end(),
            Opened::Span => e.span_end(),
            Opened::Code => e.end_code(),
            Opened::Pre => e.end_pre(),
            Opened::Quote => e.quote_end(),
            Opened::List(nested) => {
                if nested {
                    e.list_end();
                } else {
                    e.block(Sep::Blank);
                }
            }
            Opened::Item => e.item_end(),
            Opened::Table => e.table_end(),
            Opened::Cell => e.cell_end(),
        }
        if open.include {
            self.including = false;
            self.include_matched |= e.text_chars() > self.include_chars;
            e.block(Sep::Blank);
        }
    }
}

fn attr<'t>(tag: &'t Tag, name: &str) -> Option<&'t str> {
    tag.attrs
        .iter()
        .find(|a| &*a.name.local == name)
        .map(|a| &*a.value)
}
