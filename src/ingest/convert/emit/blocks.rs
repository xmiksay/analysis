//! Block constructs and atomic inline ones (code spans, images) of the
//! [`Emitter`]. Each `*_start` returning `bool` must be paired with its end
//! exactly when it returned `true`.

use url::Url;

use super::super::escape::{self, LinePos};
use super::{Container, Emitter, List, Raw, Sep, Table, push_prefix};

impl Emitter {
    /// Starts an inline code span; `false` inside code already.
    pub fn code_start(&mut self) -> bool {
        if self.raw.is_some() || self.full {
            return false;
        }
        self.raw = Some(Raw::Code(String::new()));
        self.raw_overflow = false;
        self.after_cr = false;
        true
    }

    /// Writes the open code span, if any (whole or not at all).
    pub fn end_code(&mut self) {
        if !matches!(self.raw, Some(Raw::Code(_))) {
            return;
        }
        let Some(Raw::Code(buf)) = self.raw.take() else {
            return;
        };
        let content = buf.trim();
        if self.raw_overflow {
            self.full = true;
        }
        if content.is_empty() || self.full {
            return;
        }
        // Right after text the span could join a GFM autolink before it
        // (`www.a.b` + `` `x` `` → one link) or its backticks a delimiter
        // run: a space unless at a line start (or after whitespace).
        if !self.out.ends_with(char::is_whitespace) {
            self.soft_space();
        }
        let start = self.begin(true);
        self.out.push_str(&escape::code_span(content));
        self.pos = LinePos::Mid;
        if self.commit(start) {
            self.text_chars += content.chars().count();
        }
    }

    /// Starts a code block; `false` inside code or a table cell.
    pub fn pre_start(&mut self) -> bool {
        if self.raw.is_some() || self.cell > 0 || self.full {
            return false;
        }
        self.block(Sep::Blank);
        self.raw = Some(Raw::Pre(String::new()));
        self.raw_overflow = false;
        self.after_cr = false;
        true
    }

    /// Writes the open code block, if any: fenced, every line prefixed, cut to
    /// the free space.
    pub fn end_pre(&mut self) {
        if !matches!(self.raw, Some(Raw::Pre(_))) {
            return;
        }
        let Some(Raw::Pre(buf)) = self.raw.take() else {
            return;
        };
        let mut cut = self.raw_overflow;
        // A newline right after `<pre>` is not content (HTML).
        let content = buf.strip_prefix('\n').unwrap_or(&buf).trim_end();
        if content.trim().is_empty() || self.full {
            self.full |= cut;
            self.block(Sep::Blank);
            return;
        }
        let fence = escape::fence(content);
        let start = self.begin(false);
        self.out.push_str(&fence);
        let mut line_prefix = String::from("\n");
        let depth = self.containers.len();
        push_prefix(&mut self.containers, &mut line_prefix, depth, false);
        let closing = line_prefix.len() + fence.len();
        for line in content.split('\n') {
            let room = self
                .limit
                .saturating_sub(self.out.len() + self.reserve + closing + line_prefix.len());
            if room == 0 {
                cut = true;
                break;
            }
            self.out.push_str(&line_prefix);
            let kept = super::super::head(line, room);
            self.out.push_str(kept);
            self.text_chars += kept.chars().count();
            if kept.len() < line.len() {
                cut = true;
                break;
            }
        }
        self.out.push_str(&line_prefix);
        self.out.push_str(&fence);
        if self.commit(start) {
            self.full |= cut;
            self.line_has_content = true;
            self.block(Sep::Blank);
        }
    }

    /// Starts a heading of `level` (1–6); `false` inside code or a table
    /// cell.
    pub fn heading_start(&mut self, level: usize) -> bool {
        if self.raw.is_some() || self.cell > 0 {
            self.soft_space();
            return false;
        }
        self.block(Sep::Blank);
        self.lead = Some(format!("{} ", "#".repeat(level.clamp(1, 6))));
        self.heading = true;
        true
    }

    pub fn heading_end(&mut self) {
        self.block(Sep::Blank);
        self.heading = false;
    }

    /// Starts a block quote; `false` in a table cell or beyond the depth.
    pub fn quote_start(&mut self) -> bool {
        self.block(Sep::Blank);
        if self.cell > 0 || self.quotes >= self.max_depth {
            return false;
        }
        self.containers.push(Container::Quote);
        self.quotes += 1;
        true
    }

    pub fn quote_end(&mut self) {
        self.quotes = self.quotes.saturating_sub(1);
        self.pop_container();
        self.block(Sep::Blank);
    }

    fn pop_container(&mut self) {
        self.end_code();
        self.containers.pop();
        self.list_ended = None;
        self.sep_depth = self.sep_depth.min(self.containers.len());
    }

    /// Starts a list (`start`: the first number of an ordered one); `false`
    /// in a table cell or beyond the list depth (its items are flattened).
    pub fn list_start(&mut self, ordered: Option<u64>) -> bool {
        let in_item = matches!(self.containers.last(), Some(Container::Item { .. }));
        self.block(if in_item { Sep::Line } else { Sep::Blank });
        if self.cell > 0 || self.lists.len() >= self.max_list_depth {
            return false;
        }
        self.lists.push(List {
            ordered: ordered.is_some(),
            // CommonMark list numbers have at most 9 digits.
            next: ordered.unwrap_or(1).min(999_999_999),
        });
        true
    }

    pub fn list_end(&mut self) {
        self.lists.pop();
        let in_item = matches!(self.containers.last(), Some(Container::Item { .. }));
        if in_item {
            // A line only: the item may end here (`- a\n  - b\n- c`).
            self.block(Sep::Line);
            self.list_ended = Some(self.containers.len());
        } else {
            self.block(Sep::Blank);
        }
    }

    /// Starts an item of the innermost list; `false` without one (or in a
    /// table cell): the item is a paragraph then.
    pub fn item_start(&mut self) -> bool {
        let Some(list) = self.lists.last_mut().filter(|_| self.cell == 0) else {
            self.block(Sep::Blank);
            return false;
        };
        let marker = if list.ordered {
            let n = list.next;
            list.next = (n + 1).min(999_999_999);
            format!("{n}. ")
        } else {
            "- ".to_string()
        };
        self.block(Sep::Line);
        self.containers.push(Container::Item {
            indent: marker.len(),
            marker: Some(marker),
        });
        true
    }

    pub fn item_end(&mut self) {
        self.pop_container();
        self.block(Sep::Line);
    }

    /// Starts a table (rows as lines, cells joined by ` | `); `false` inside
    /// a table cell.
    pub fn table_start(&mut self) -> bool {
        if self.cell > 0 || self.table.is_some() {
            self.soft_space();
            return false;
        }
        self.block(Sep::Blank);
        self.table = Some(Table { rows: 0, cells: 0 });
        true
    }

    pub fn table_end(&mut self) {
        self.block(Sep::Blank);
        self.table = None;
    }

    /// A row of the open table (a line break after the previous one).
    pub fn row_start(&mut self) {
        if self.cell > 0 {
            self.soft_space();
            return;
        }
        let Some(table) = &mut self.table else { return };
        table.rows += 1;
        table.cells = 0;
        self.cell_seps = 0;
        self.hard_break_in_table();
    }

    fn hard_break_in_table(&mut self) {
        if self.line_has_content && !self.at_block_start {
            self.hard_break = true;
            self.space = false;
        }
    }

    /// A cell of the open row; `false` outside a table or inside a cell.
    pub fn cell_start(&mut self) -> bool {
        if self.cell > 0 {
            self.soft_space();
            return false;
        }
        let Some(table) = &mut self.table else {
            return false;
        };
        if table.cells > 0 {
            self.cell_seps += 1;
        }
        table.cells += 1;
        self.cell += 1;
        true
    }

    pub fn cell_end(&mut self) {
        self.end_code();
        self.cell = self.cell.saturating_sub(1);
    }

    /// A thematic break.
    pub fn rule(&mut self) {
        if self.cell > 0 || self.full {
            self.soft_space();
            return;
        }
        self.block(Sep::Blank);
        if matches!(self.raw, Some(Raw::Pre(_))) {
            return;
        }
        let start = self.begin(false);
        self.out.push_str("---");
        if self.commit(start) {
            self.block(Sep::Blank);
        }
    }

    /// An image (`src` already allowed) or, without one, its alt text.
    pub fn image(&mut self, src: Option<&Url>, alt: &str) {
        let Some(src) = src else {
            self.text(alt);
            return;
        };
        if self.raw.is_some() || self.full {
            return;
        }
        let start = self.begin(true);
        self.out.push_str("![");
        let alt = escape::normalize(alt, &mut false);
        let mut chars = alt
            .split_whitespace()
            .flat_map(|w| " ".chars().chain(w.chars()));
        // Words joined by single spaces (the first separator skipped).
        chars.next();
        let mut chars = chars.peekable();
        while let Some(c) = chars.next() {
            escape::push_char(&mut self.out, c, chars.peek().copied(), LinePos::Mid, false);
        }
        self.out.push_str("](");
        self.out.push_str(&escape::destination(src));
        self.out.push(')');
        self.pos = LinePos::Mid;
        self.commit(start);
    }
}
