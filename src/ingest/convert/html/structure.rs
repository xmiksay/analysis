//! The emitter side of start tags, the spec's simple implied closings and
//! what an end tag closes.

use html5ever::tokenizer::Tag;
use html5ever::{LocalName, local_name};

use super::super::emit::Sep;
use super::super::escape;
use super::super::tags;
use super::{Converter, Open, Opened, attr};

static LI: [LocalName; 1] = [local_name!("li")];
static DT_DD: [LocalName; 2] = [local_name!("dt"), local_name!("dd")];
static TR: [LocalName; 1] = [local_name!("tr")];
static TABLE: [LocalName; 1] = [local_name!("table")];
static CELL: [LocalName; 2] = [local_name!("td"), local_name!("th")];
static ROW_SCOPE: [LocalName; 2] = [local_name!("tr"), local_name!("table")];
static P: [LocalName; 1] = [local_name!("p")];
static TABLE_SCOPE: [LocalName; 3] = [
    local_name!("table"),
    local_name!("template"),
    local_name!("html"),
];
static PRE: [LocalName; 2] = [local_name!("pre"), local_name!("listing")];

/// The spec's boundary of an `li` / `dd` / `dt` start tag's implied closing.
fn bounds_item(o: &Open) -> bool {
    tags::is_special(&o.name)
        && !matches!(
            o.name,
            local_name!("address") | local_name!("div") | local_name!("p")
        )
}

fn bounds_scope(o: &Open) -> bool {
    tags::bounds_scope(&o.name)
}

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

    /// [`Self::open`] for the element an include selector matched outside
    /// every included one: inside a table it starts the table its rows are
    /// in (a `tr`, `tbody`, …), inside a `pre` the code block.
    pub(super) fn open_included(&mut self, name: &LocalName, tag: &Tag) -> Opened {
        if tags::is_dropped(name) || self.stack.len() >= self.max_depth {
            return self.open(name, tag);
        }
        let within = |names: &[LocalName]| self.stack.iter().any(|o| names.contains(&o.name));
        match *name {
            local_name!("tr")
            | local_name!("tbody")
            | local_name!("thead")
            | local_name!("tfoot")
                if within(&TABLE) && self.emit.table_start() =>
            {
                if *name == local_name!("tr") {
                    self.emit.row_start();
                }
                Opened::Table
            }
            _ if within(&PRE) && self.emit.pre_start() => Opened::Pre,
            _ => self.open(name, tag),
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
    /// `dd` (not past a special element), `tr`, `td` / `th` close their open
    /// sibling; a heading closes an open heading right above.
    pub(super) fn implied_closings(&mut self, name: &LocalName) {
        let is = |names: &'static [LocalName]| move |o: &Open| names.contains(&o.name);
        match *name {
            local_name!("li") => self.close_up_to(is(&LI), bounds_item),
            local_name!("dt") | local_name!("dd") => self.close_up_to(is(&DT_DD), bounds_item),
            local_name!("tr") => self.close_up_to(is(&TR), is(&TABLE)),
            local_name!("td") | local_name!("th") => self.close_up_to(is(&CELL), is(&ROW_SCOPE)),
            _ => {}
        }
        if tags::closes_p(name) {
            let button_scope = |o: &Open| bounds_scope(o) || o.name == local_name!("button");
            self.close_up_to(is(&P), button_scope);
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

    /// What the end tag of a pushed element closes, by the spec's scopes and
    /// never reopening anything: a special element's up to it within its
    /// scope; a formatting element's up to it (the adoption agency in short);
    /// any other's up to it unless a special element is open above it.
    pub(super) fn end_tag(&mut self, name: &LocalName) {
        let named = |o: &Open| o.name == *name;
        match *name {
            // Later content stays where it is (an excluded element too).
            local_name!("body") | local_name!("html") => {}
            _ if tags::heading_level(name).is_some() => {
                self.close_up_to(|o| tags::heading_level(&o.name).is_some(), bounds_scope);
            }
            // Dropped content (foreign, `select`, …) ends at its own end tag.
            _ if tags::is_dropped(name) => self.close_up_to(named, |_| false),
            local_name!("li") => self.close_up_to(named, |o| {
                bounds_scope(o) || matches!(o.name, local_name!("ul") | local_name!("ol"))
            }),
            local_name!("p") => self.close_up_to(named, |o| {
                bounds_scope(o) || o.name == local_name!("button")
            }),
            _ if tags::is_table_part(name) => {
                self.close_up_to(named, |o| TABLE_SCOPE.contains(&o.name));
            }
            // The spec takes a `form` out of the middle of the stack, its
            // content staying open; only a current `form` is closed here.
            local_name!("form") => {
                if self.stack.last().is_some_and(named) {
                    self.pop();
                }
            }
            _ if tags::is_special(name) => self.close_up_to(named, bounds_scope),
            _ if tags::is_formatting(name) => self.close_formatting(name),
            _ => self.close_up_to(named, |o| tags::is_special(&o.name)),
        }
    }

    /// The spec keeps the special element open above a formatting element
    /// (its "furthest block") with its content; here the elements up to the
    /// formatting element are popped — unless that would end an excluded or
    /// dropped element: then the end tag is ignored (more is left out, never
    /// less).
    fn close_formatting(&mut self, name: &LocalName) {
        let mut found = None;
        for (i, o) in self.stack.iter().enumerate().rev() {
            if o.name == *name {
                found = Some(i);
                break;
            }
            if bounds_scope(o) {
                return;
            }
        }
        let Some(i) = found else { return };
        let above = self.stack.get(i + 1..).unwrap_or_default();
        let furthest_block = above.iter().any(|o| tags::is_special(&o.name));
        let drops = above
            .iter()
            .any(|o| matches!(o.opened, Opened::Excluded | Opened::Drop));
        if furthest_block && drops {
            return;
        }
        while self.stack.len() > i {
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
