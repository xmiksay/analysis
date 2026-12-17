//! HTML tokens → [`Emitter`] calls: a fixed-capacity element stack, the
//! spec's simple implied closings (never a reconstruction), an allow-list of
//! tags with markdown; the rest is ignored, its text kept.

use std::cell::RefCell;

use html5ever::tokenizer::{Tag, TagKind, Token, TokenSinkResult};
use html5ever::{LocalName, local_name};
use url::Url;

use super::Limits;
use super::emit::{Emitter, Sep};
use super::escape;
use super::tags;
use super::tokens::{self, Handler};

static LI: [LocalName; 1] = [local_name!("li")];
static LIST_SCOPE: [LocalName; 3] = [local_name!("ul"), local_name!("ol"), local_name!("table")];
static DT_DD: [LocalName; 2] = [local_name!("dt"), local_name!("dd")];
static DL_SCOPE: [LocalName; 2] = [local_name!("dl"), local_name!("table")];
static TR: [LocalName; 1] = [local_name!("tr")];
static TABLE: [LocalName; 1] = [local_name!("table")];
static CELL: [LocalName; 2] = [local_name!("td"), local_name!("th")];
static ROW_SCOPE: [LocalName; 2] = [local_name!("tr"), local_name!("table")];
static P: [LocalName; 1] = [local_name!("p")];
static P_SCOPE: [LocalName; 3] = [local_name!("table"), local_name!("td"), local_name!("th")];

/// What an open element started in the emitter (ended when it is popped).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opened {
    Nothing,
    /// Content dropped until it ends.
    Drop,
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
}

struct Converter<'a> {
    emit: &'a mut Emitter,
    base: Option<&'a Url>,
    stack: Vec<Open>,
    max_depth: usize,
    max_tokens: usize,
    tokens: usize,
    /// Open [`Opened::Drop`] elements.
    dropping: usize,
    /// A dropped element open beyond the stack's capacity and how many of
    /// its name are open: content is dropped until its end tag.
    overflow_drop: Option<(LocalName, usize)>,
    /// Inside the raw text of a dropped element (`<script>` …): its text is
    /// left out until the next tag (its end tag), on the stack or not.
    raw_drop: bool,
    /// A `head` is open (any other start tag closes it).
    head_open: bool,
}

/// Converts `input` through `emit`; the tokens processed.
pub fn convert(input: &str, base: Option<&Url>, limits: &Limits, emit: &mut Emitter) -> usize {
    let conv = RefCell::new(Converter {
        emit,
        base,
        // The capacity is the depth limit (allocated up to a sane bound).
        stack: Vec::with_capacity(limits.max_depth.min(1024)),
        max_depth: limits.max_depth,
        max_tokens: limits.max_tokens,
        tokens: 0,
        dropping: 0,
        overflow_drop: None,
        raw_drop: false,
        head_open: false,
    });
    tokens::run(input, &conv);
    let mut conv = conv.into_inner();
    while !conv.stack.is_empty() {
        conv.pop();
    }
    conv.tokens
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
            Token::CharacterTokens(t) if !self.raw_drop && !self.is_dropping() => {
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
        if self.is_dropping() {
            // Foreign content (`<svg>`) honors `/>`.
            if !tags::is_void(name) && !tag.self_closing {
                self.push(&tag.name, Opened::Drop);
            }
            return switch;
        }
        self.implied_closings(name);
        match *name {
            local_name!("br") => self.emit.hard_break(),
            local_name!("hr") => self.emit.rule(),
            local_name!("img") => self.image(tag),
            _ if tags::is_void(name) => {}
            _ => {
                let opened = self.open(name, tag);
                self.push(&tag.name, opened);
            }
        }
        switch
    }

    /// The emitter side of a start tag (before it is pushed).
    fn open(&mut self, name: &LocalName, tag: &Tag) -> Opened {
        if tags::is_dropped(name) {
            return Opened::Drop;
        }
        if self.stack.len() >= self.max_depth {
            return Opened::Nothing;
        }
        let started = |yes: bool, opened: Opened| if yes { opened } else { Opened::Nothing };
        match *name {
            // Markup inside a code block is ignored (only `br` is a newline).
            _ if self.emit.in_pre() => Opened::Nothing,
            _ if tags::is_block(name) => {
                self.emit.block(Sep::Blank);
                Opened::Block
            }
            local_name!("b") | local_name!("strong") => {
                started(self.emit.span_start(true), Opened::Span)
            }
            local_name!("i") | local_name!("em") => {
                started(self.emit.span_start(false), Opened::Span)
            }
            local_name!("a") => {
                let url = attr(tag, "href").and_then(|h| escape::allowed_url(h, self.base, true));
                started(url.is_some_and(|u| self.emit.link_start(&u)), Opened::Span)
            }
            local_name!("code") => started(self.emit.code_start(), Opened::Code),
            local_name!("pre") | local_name!("xmp") | local_name!("listing") => {
                started(self.emit.pre_start(), Opened::Pre)
            }
            local_name!("blockquote") => started(self.emit.quote_start(), Opened::Quote),
            local_name!("ul") | local_name!("ol") => {
                let start = attr(tag, "start").and_then(|s| s.trim().parse::<u64>().ok());
                let ordered = (*name == local_name!("ol")).then(|| start.unwrap_or(1));
                Opened::List(self.emit.list_start(ordered))
            }
            local_name!("li") => self.item(),
            local_name!("table") => started(self.emit.table_start(), Opened::Table),
            local_name!("tr") => {
                self.emit.row_start();
                Opened::Nothing
            }
            local_name!("td") | local_name!("th") => started(self.emit.cell_start(), Opened::Cell),
            _ => match tags::heading_level(name) {
                Some(level) => started(self.emit.heading_start(level), Opened::Heading),
                None => Opened::Nothing,
            },
        }
    }

    /// An `li`: an item of its list if that list nests, else a paragraph.
    fn item(&mut self) -> Opened {
        let list = self
            .stack
            .iter()
            .rev()
            .find(|o| matches!(o.opened, Opened::List(_)))
            .map(|o| o.opened);
        if list == Some(Opened::List(true)) && self.emit.item_start() {
            Opened::Item
        } else {
            self.emit.block(Sep::Blank);
            Opened::Block
        }
    }

    fn image(&mut self, tag: &Tag) {
        let src = attr(tag, "src").and_then(|s| escape::allowed_url(s, self.base, false));
        self.emit
            .image(src.as_ref(), attr(tag, "alt").unwrap_or_default());
    }

    /// The spec's simple cases: a block closes an open `p`; `li`, `dt` /
    /// `dd`, `tr`, `td` / `th` close their open sibling; a heading closes an
    /// open heading right above.
    fn implied_closings(&mut self, name: &LocalName) {
        let is = |names: &'static [LocalName]| move |o: &Open| names.contains(&o.name);
        match *name {
            local_name!("li") => self.close_up_to(is(&LI), is(&LIST_SCOPE)),
            local_name!("dt") | local_name!("dd") => self.close_up_to(is(&DT_DD), is(&DL_SCOPE)),
            local_name!("tr") => self.close_up_to(is(&TR), is(&TABLE)),
            local_name!("td") | local_name!("th") => self.close_up_to(is(&CELL), is(&ROW_SCOPE)),
            _ => {}
        }
        if tags::closes_p(name) {
            self.close_up_to(is(&P), is(&P_SCOPE));
        }
        if tags::heading_level(name).is_some()
            && self
                .stack
                .last()
                .is_some_and(|o| tags::heading_level(&o.name).is_some())
        {
            self.pop();
        }
    }

    /// Pops up to and including the innermost element matching `target`,
    /// unless a `boundary` element is open above it. O(depth).
    fn close_up_to(&mut self, target: impl Fn(&Open) -> bool, boundary: impl Fn(&Open) -> bool) {
        let mut found = None;
        for (i, o) in self.stack.iter().enumerate().rev() {
            if target(o) {
                found = Some(i);
                break;
            }
            if boundary(o) {
                return;
            }
        }
        if let Some(i) = found {
            while self.stack.len() > i {
                self.pop();
            }
        }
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
        match *name {
            // `</br>` is a `<br>` in browsers.
            local_name!("br") if self.dropping == 0 => self.emit.hard_break(),
            // Any heading end closes the open heading.
            _ if tags::heading_level(name).is_some() => {
                self.close_up_to(|o| tags::heading_level(&o.name).is_some(), |_| false);
            }
            _ => self.close_up_to(|o| o.name == *name, |_| false),
        }
    }

    fn is_dropping(&self) -> bool {
        self.dropping > 0 || self.overflow_drop.is_some()
    }

    fn push(&mut self, name: &LocalName, opened: Opened) {
        // Beyond the capacity the structure is ignored (its text is kept),
        // except that a dropped element's content stays dropped.
        if self.stack.len() >= self.max_depth {
            match &mut self.overflow_drop {
                Some((root, open)) if root == name => *open += 1,
                Some(_) => {}
                None if opened == Opened::Drop && self.dropping == 0 => {
                    self.overflow_drop = Some((name.clone(), 1));
                }
                None => {}
            }
            return;
        }
        if opened == Opened::Drop {
            self.dropping += 1;
        }
        self.head_open |= *name == local_name!("head");
        self.stack.push(Open {
            name: name.clone(),
            opened,
        });
    }

    fn pop(&mut self) {
        let Some(open) = self.stack.pop() else { return };
        if open.name == local_name!("head") {
            self.head_open = false;
        }
        let e = &mut *self.emit;
        match open.opened {
            Opened::Nothing => {}
            Opened::Drop => self.dropping = self.dropping.saturating_sub(1),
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
    }
}

fn attr<'t>(tag: &'t Tag, name: &str) -> Option<&'t str> {
    tag.attrs
        .iter()
        .find(|a| &*a.name.local == name)
        .map(|a| &*a.value)
}
