//! The emitter side of start tags and the spec's simple implied closings.

use html5ever::tokenizer::Tag;
use html5ever::{LocalName, local_name};

use super::super::emit::Sep;
use super::super::escape;
use super::super::tags;
use super::{Converter, Open, Opened, attr};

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

impl Converter<'_> {
    /// The emitter side of a start tag (before it is pushed).
    pub(super) fn open(&mut self, name: &LocalName, tag: &Tag) -> Opened {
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

    pub(super) fn image(&mut self, tag: &Tag) {
        let src = attr(tag, "src").and_then(|s| escape::allowed_url(s, self.base, false));
        self.emit
            .image(src.as_ref(), attr(tag, "alt").unwrap_or_default());
    }

    /// The spec's simple cases: a block closes an open `p`; `li`, `dt` /
    /// `dd`, `tr`, `td` / `th` close their open sibling; a heading closes an
    /// open heading right above.
    pub(super) fn implied_closings(&mut self, name: &LocalName) {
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
    pub(super) fn close_up_to(
        &mut self,
        target: impl Fn(&Open) -> bool,
        boundary: impl Fn(&Open) -> bool,
    ) {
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
}
