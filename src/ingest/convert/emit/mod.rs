//! The markdown writer both input formats drive: block structure (quotes,
//! list items, headings, tables, code) with lazy separators and line
//! prefixes, inline spans opened lazily (an empty one leaves no trace),
//! escaped text and a hard output cap.
//!
//! Output cap: every write of content (with the pending structure before it)
//! is all or nothing, and the closers of the opened spans stay reserved, so a
//! cut can always close them. Once full, nothing is written but closers.

mod blocks;
mod spans;

use self::spans::Span;
use super::Limits;
use super::escape::{self, LinePos};

/// A pending separator before the next block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sep {
    /// A new line (list items, nested lists).
    Line,
    /// A blank line (paragraphs).
    Blank,
}

enum Container {
    Quote,
    /// A list item: its content indent and its marker, until the first line
    /// of content writes it.
    Item {
        indent: usize,
        marker: Option<String>,
    },
}

/// Content collected before it is written as a whole.
enum Raw {
    /// An inline code span (whitespace collapsed).
    Code(String),
    /// A code block (verbatim).
    Pre(String),
}

struct List {
    ordered: bool,
    next: u64,
}

struct Table {
    rows: usize,
    cells: usize,
}

pub struct Emitter {
    out: String,
    limit: usize,
    full: bool,
    /// Bytes of the closers of the opened spans.
    reserve: usize,
    max_depth: usize,
    max_list_depth: usize,
    containers: Vec<Container>,
    quotes: usize,
    lists: Vec<List>,
    /// Content starts a new block: separator and line prefix are pending.
    at_block_start: bool,
    sep: Sep,
    /// The containers the pending blank line belongs to.
    sep_depth: usize,
    /// A nested list ended in the item at this depth: content that follows in
    /// that item needs a blank line, or it continues the list's last item
    /// lazily. Cleared when a container closes.
    list_ended: Option<usize>,
    /// A heading marker before the block's first content.
    lead: Option<String>,
    heading: bool,
    pos: LinePos,
    line_has_content: bool,
    space: bool,
    hard_break: bool,
    cell_seps: usize,
    spans: Vec<Span>,
    raw: Option<Raw>,
    /// Raw content beyond the free space was not kept.
    raw_overflow: bool,
    /// The last text ended with a `\r` ([`escape::normalize`]).
    after_cr: bool,
    table: Option<Table>,
    /// Open table cells: block structure inside is flattened to spaces.
    cell: usize,
    text_chars: usize,
}

impl Emitter {
    pub fn new(limits: &Limits) -> Self {
        Emitter {
            out: String::new(),
            limit: limits.output_bytes,
            full: false,
            reserve: 0,
            max_depth: limits.max_depth,
            max_list_depth: limits.max_list_depth,
            containers: Vec::new(),
            quotes: 0,
            lists: Vec::new(),
            at_block_start: true,
            sep: Sep::Line,
            sep_depth: 0,
            list_ended: None,
            lead: None,
            heading: false,
            pos: LinePos::Start,
            line_has_content: false,
            space: false,
            hard_break: false,
            cell_seps: 0,
            spans: Vec::new(),
            raw: None,
            raw_overflow: false,
            after_cr: false,
            table: None,
            cell: 0,
            text_chars: 0,
        }
    }

    pub fn is_full(&self) -> bool {
        self.full
    }

    /// Inside a code block: block structure is ignored.
    pub fn in_pre(&self) -> bool {
        matches!(self.raw, Some(Raw::Pre(_)))
    }

    pub fn text_chars(&self) -> usize {
        self.text_chars
    }

    /// Bytes still free for content.
    fn free(&self) -> usize {
        self.limit
            .saturating_sub(self.out.len())
            .saturating_sub(self.reserve)
    }

    /// Text: collapsed whitespace, escaped (verbatim inside a code block).
    /// All text content enters here: line endings are normalised once for
    /// every path (escaped, code span, code block).
    pub fn text(&mut self, text: &str) {
        if self.full {
            return;
        }
        let text = escape::normalize(text, &mut self.after_cr);
        if self.raw.is_some() {
            self.raw_text(&text);
            return;
        }
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if c.is_whitespace() {
                self.soft_space();
                continue;
            }
            let start = self.begin(true);
            self.pos = escape::push_char(
                &mut self.out,
                c,
                chars.peek().copied(),
                self.pos,
                self.heading,
            );
            self.text_chars += 1;
            if !self.commit(start) {
                return;
            }
        }
    }

    fn raw_text(&mut self, text: &str) {
        let free = self.free();
        let Some(raw) = &mut self.raw else { return };
        let (buf, collapse) = match raw {
            Raw::Code(b) => (b, true),
            Raw::Pre(b) => (b, false),
        };
        for c in text.chars() {
            if buf.len() + c.len_utf8() > free {
                self.raw_overflow = true;
                return;
            }
            if collapse && c.is_whitespace() {
                if !buf.ends_with(' ') {
                    buf.push(' ');
                }
            } else {
                buf.push(c);
            }
        }
    }

    /// A space before the next content on this line, if any.
    pub fn soft_space(&mut self) {
        match &mut self.raw {
            Some(Raw::Code(b)) if !b.ends_with(' ') => b.push(' '),
            Some(_) => {}
            None if self.line_has_content && !self.at_block_start => self.space = true,
            None => {}
        }
    }

    /// A hard line break before the next content of this block.
    pub fn hard_break(&mut self) {
        self.after_cr = false;
        match &mut self.raw {
            Some(Raw::Pre(b)) => b.push('\n'),
            Some(Raw::Code(_)) => self.soft_space(),
            None if self.heading || self.cell > 0 => self.soft_space(),
            None if self.line_has_content && !self.at_block_start => {
                self.hard_break = true;
                self.space = false;
            }
            None => {}
        }
    }

    /// Ends the current block; the next content starts after `sep`.
    pub fn block(&mut self, sep: Sep) {
        self.end_code();
        if matches!(self.raw, Some(Raw::Pre(_))) {
            return;
        }
        if self.cell > 0 {
            self.soft_space();
            return;
        }
        self.close_spans();
        self.lead = None;
        self.hard_break = false;
        self.space = false;
        self.cell_seps = 0;
        if self.at_block_start {
            self.sep = self.sep.max(sep);
            self.sep_depth = self.sep_depth.min(self.containers.len());
        } else {
            self.at_block_start = true;
            self.sep = sep;
            self.sep_depth = self.containers.len();
        }
    }

    /// Writes what is pending before content: the separator and line prefix
    /// (and heading marker) of a new block; with `inline` also a line break,
    /// cell separators, a space and the openers of the spans. Returns where
    /// the write started.
    fn begin(&mut self, inline: bool) -> usize {
        let start = self.out.len();
        if self.at_block_start {
            let depth = self.containers.len();
            if self.list_ended.take() == Some(depth) {
                self.sep = Sep::Blank;
                self.sep_depth = depth;
            }
            if !self.out.is_empty() {
                self.out.push('\n');
                if self.sep == Sep::Blank {
                    self.prefix(self.sep_depth, false);
                    let trimmed = self.out.trim_end_matches(' ').len();
                    self.out.truncate(trimmed);
                    self.out.push('\n');
                }
            }
            self.prefix(self.containers.len(), true);
            if let Some(lead) = self.lead.take() {
                self.out.push_str(&lead);
            }
            self.at_block_start = false;
            self.pos = LinePos::Start;
            self.line_has_content = true;
            self.space = false;
            self.hard_break = false;
        }
        if !inline {
            return start;
        }
        if self.hard_break {
            self.out.push_str("\\\n");
            self.prefix(self.containers.len(), false);
            self.pos = LinePos::Start;
            self.hard_break = false;
            self.space = false;
        }
        if self.cell_seps > 0 {
            // ` | ` once, ` |` per empty cell skipped before; never a bare `|`
            // at a line start (a GFM table delimiter row: `| --`).
            for i in 0..self.cell_seps {
                let lead = if i == 0 && self.pos == LinePos::Start {
                    '\\'
                } else {
                    ' '
                };
                self.out.push(lead);
                self.out.push('|');
            }
            self.out.push(' ');
            self.cell_seps = 0;
            self.space = false;
            self.pos = LinePos::Mid;
        }
        if self.space {
            self.out.push(' ');
            self.text_chars += 1;
            self.space = false;
        }
        for span in &mut self.spans {
            if span.at.is_none() {
                span.at = Some(self.out.len());
                self.out.push_str(span.kind.opener());
                self.reserve += span.kind.closer_len();
                self.pos = LinePos::Mid;
            }
        }
        start
    }

    /// The line prefix of the first `depth` containers; `markers` writes the
    /// pending list markers (the first line of an item).
    fn prefix(&mut self, depth: usize, markers: bool) {
        push_prefix(&mut self.containers, &mut self.out, depth, markers);
    }

    /// Keeps a write that started at `start` if it fits; else undoes it and
    /// marks the output full.
    fn commit(&mut self, start: usize) -> bool {
        if self.out.len() + self.reserve <= self.limit {
            return true;
        }
        self.cut(start);
        false
    }

    /// The markdown: pending code written (or cut), spans closed, trimmed.
    pub fn finish(mut self) -> String {
        self.end_code();
        self.end_pre();
        self.close_spans();
        let len = self.out.trim_end().len();
        self.out.truncate(len);
        self.out
    }
}

fn push_prefix(containers: &mut [Container], out: &mut String, depth: usize, markers: bool) {
    for c in containers.iter_mut().take(depth) {
        match c {
            Container::Quote => out.push_str("> "),
            Container::Item { indent, marker } => match marker.take_if(|_| markers) {
                Some(m) => out.push_str(&m),
                None => out.extend(std::iter::repeat_n(' ', *indent)),
            },
        }
    }
}
