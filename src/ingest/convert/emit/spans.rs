//! Inline spans of the [`Emitter`]: strong, emphasis and links, opened
//! lazily before their first content and reopened after a block boundary.

use super::super::escape;
use super::{Emitter, LinePos};

pub(super) enum SpanKind {
    Strong,
    Emph,
    /// A link: its escaped destination.
    Link(String),
}

impl SpanKind {
    pub(super) fn opener(&self) -> &'static str {
        match self {
            SpanKind::Strong => "**",
            SpanKind::Emph => "*",
            SpanKind::Link(_) => "[",
        }
    }

    pub(super) fn closer_len(&self) -> usize {
        match self {
            SpanKind::Strong => 2,
            SpanKind::Emph => 1,
            SpanKind::Link(dest) => dest.len() + 3,
        }
    }

    pub(super) fn push_closer(&self, out: &mut String) {
        match self {
            SpanKind::Strong => out.push_str("**"),
            SpanKind::Emph => out.push('*'),
            SpanKind::Link(dest) => {
                out.push_str("](");
                out.push_str(dest);
                out.push(')');
            }
        }
    }
}

pub(super) struct Span {
    pub(super) kind: SpanKind,
    /// Where its opener was written; `None` while not (re)opened.
    pub(super) at: Option<usize>,
}

impl Emitter {
    /// The output cut back to `at` (and before a link left incomplete), full.
    pub(super) fn cut(&mut self, at: usize) {
        let link = self
            .spans
            .iter()
            .find(|s| matches!(s.kind, SpanKind::Link(_)))
            .and_then(|s| s.at);
        let at = link.map_or(at, |l| l.min(at));
        for span in &mut self.spans {
            if span.at.is_some_and(|p| p >= at) {
                span.at = None;
                self.reserve = self.reserve.saturating_sub(span.kind.closer_len());
            }
        }
        self.out.truncate(at);
        self.full = true;
    }

    /// Writes the closers of the opened spans (they reopen with the next
    /// content).
    pub(super) fn close_spans(&mut self) {
        for span in self.spans.iter_mut().rev() {
            if span.at.take().is_some() {
                span.kind.push_closer(&mut self.out);
                self.reserve = self.reserve.saturating_sub(span.kind.closer_len());
            }
        }
    }

    /// Opens strong (`true`) or emphasis; `false` when ignored (inside code,
    /// or the same kind is open already).
    pub fn span_start(&mut self, strong: bool) -> bool {
        let same = |s: &Span| match s.kind {
            SpanKind::Strong => strong,
            SpanKind::Emph => !strong,
            SpanKind::Link(_) => false,
        };
        if self.raw.is_some() || self.spans.iter().any(same) {
            return false;
        }
        let kind = if strong {
            SpanKind::Strong
        } else {
            SpanKind::Emph
        };
        self.spans.push(Span { kind, at: None });
        true
    }

    /// Opens a link to `url`; `false` when ignored (inside code or a link).
    pub fn link_start(&mut self, url: &url::Url) -> bool {
        let in_link = self
            .spans
            .iter()
            .any(|s| matches!(s.kind, SpanKind::Link(_)));
        if self.raw.is_some() || in_link {
            return false;
        }
        let kind = SpanKind::Link(escape::destination(url));
        self.spans.push(Span { kind, at: None });
        true
    }

    /// Closes the innermost span (one [`Self::span_start`] / [`Self::link_start`]
    /// returned `true` for).
    pub fn span_end(&mut self) {
        self.end_code();
        if let Some(span) = self.spans.pop()
            && span.at.is_some()
        {
            span.kind.push_closer(&mut self.out);
            self.reserve = self.reserve.saturating_sub(span.kind.closer_len());
            self.pos = LinePos::Mid;
        }
    }
}
