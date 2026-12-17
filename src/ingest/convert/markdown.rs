//! Markdown events (pulldown-cmark) → [`Emitter`] calls: the input is never
//! passed through, only re-emitted; raw HTML in it is dropped.

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag};
use url::Url;

use super::Limits;
use super::emit::{Emitter, Sep};
use super::escape;

/// How an event's container was started (ended alike).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Opened {
    Nothing,
    Block,
    Heading,
    Span,
    Pre,
    Quote,
    List(bool),
    Item,
    Table,
    Cell,
    /// An image: its alt text is collected, not emitted.
    Image,
}

struct Converter<'a> {
    emit: &'a mut Emitter,
    base: Option<&'a Url>,
    /// One entry per open container event (pulldown-cmark nests them
    /// properly); its depth is bounded by the input, its effect by the
    /// emitter's limits.
    stack: Vec<Opened>,
    /// The image being read: its URL (if allowed) and alt text.
    image: Option<(Option<Url>, String)>,
}

/// Converts `input` through `emit`; the events processed.
pub fn convert(input: &str, base: Option<&Url>, limits: &Limits, emit: &mut Emitter) -> usize {
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
    let mut conv = Converter {
        emit,
        base,
        stack: Vec::new(),
        image: None,
    };
    let mut events = 0;
    for event in Parser::new_ext(input, opts) {
        events += 1;
        if events > limits.max_tokens || conv.emit.is_full() {
            break;
        }
        conv.event(event);
    }
    while let Some(opened) = conv.stack.pop() {
        conv.close(opened);
    }
    events
}

impl Converter<'_> {
    fn event(&mut self, event: Event) {
        if let Some((_, alt)) = &mut self.image {
            match event {
                Event::Text(t) | Event::Code(t) => alt.push_str(&t),
                Event::SoftBreak | Event::HardBreak => alt.push(' '),
                Event::End(_) => self.end(),
                Event::Start(tag) => self.start(tag),
                _ => {}
            }
            return;
        }
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(_) => self.end(),
            Event::Text(t) => self.emit.text(&t),
            Event::Code(t) => {
                if self.emit.code_start() {
                    self.emit.text(&t);
                    self.emit.end_code();
                } else {
                    self.emit.text(&t);
                }
            }
            Event::InlineMath(t) | Event::DisplayMath(t) => self.emit.text(&t),
            Event::SoftBreak => self.emit.soft_space(),
            Event::HardBreak => self.emit.hard_break(),
            Event::Rule => self.emit.rule(),
            // Raw HTML (and footnote / task markers) are not rendered.
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        let e = &mut *self.emit;
        let started = |yes: bool, opened: Opened| if yes { opened } else { Opened::Nothing };
        let opened = if self.image.is_some() {
            // Nested in an image's alt text: structure ignored.
            Opened::Nothing
        } else {
            match tag {
                Tag::Paragraph
                | Tag::DefinitionList
                | Tag::DefinitionListTitle
                | Tag::DefinitionListDefinition
                | Tag::FootnoteDefinition(_)
                | Tag::HtmlBlock
                | Tag::MetadataBlock(_) => {
                    e.block(Sep::Blank);
                    Opened::Block
                }
                Tag::Heading { level, .. } => {
                    started(e.heading_start(level_of(level)), Opened::Heading)
                }
                Tag::BlockQuote(_) => started(e.quote_start(), Opened::Quote),
                Tag::CodeBlock(_) => started(e.pre_start(), Opened::Pre),
                Tag::List(start) => Opened::List(e.list_start(start)),
                Tag::Item => {
                    let nested = self.stack.iter().rev().find_map(|o| match o {
                        Opened::List(n) => Some(*n),
                        _ => None,
                    });
                    if nested == Some(true) && e.item_start() {
                        Opened::Item
                    } else {
                        e.block(Sep::Blank);
                        Opened::Block
                    }
                }
                Tag::Table(_) => started(e.table_start(), Opened::Table),
                Tag::TableHead | Tag::TableRow => {
                    e.row_start();
                    Opened::Nothing
                }
                Tag::TableCell => started(e.cell_start(), Opened::Cell),
                Tag::Emphasis => started(e.span_start(false), Opened::Span),
                Tag::Strong => started(e.span_start(true), Opened::Span),
                Tag::Link { dest_url, .. } => {
                    let url = escape::allowed_url(&dest_url, self.base, true);
                    started(url.is_some_and(|u| e.link_start(&u)), Opened::Span)
                }
                Tag::Image { dest_url, .. } => {
                    let url = escape::allowed_url(&dest_url, self.base, false);
                    self.image = Some((url, String::new()));
                    Opened::Image
                }
                Tag::Strikethrough | Tag::Superscript | Tag::Subscript => Opened::Nothing,
            }
        };
        self.stack.push(opened);
    }

    fn end(&mut self) {
        if let Some(opened) = self.stack.pop() {
            self.close(opened);
        }
    }

    fn close(&mut self, opened: Opened) {
        let e = &mut *self.emit;
        match opened {
            Opened::Nothing => {}
            Opened::Block => e.block(Sep::Blank),
            Opened::Heading => e.heading_end(),
            Opened::Span => e.span_end(),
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
            Opened::Image => {
                if let Some((url, alt)) = self.image.take() {
                    e.image(url.as_ref(), &alt);
                }
            }
        }
    }
}

fn level_of(level: HeadingLevel) -> usize {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}
